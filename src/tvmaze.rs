//! TVMaze metadata: show lookup and episode lists for season rollover.
//!
//! Watch history alone cannot say what comes after the last watched
//! episode: whether a season has run out is unknowable from history by
//! itself. This module supplies the missing episode-count metadata from
//! the TVMaze API (<https://api.tvmaze.com>), which is free and needs no
//! API key:
//!
//! * `GET /search/shows?q=<title>` returns `[{score, show: {id, name, ...}}]`,
//!   best score first (verified live against `api.tvmaze.com`).
//! * `GET /shows/{id}/episodes` returns
//!   `[{id, name, season, number, airdate, ...}]` (also verified live).
//!
//! The parsers are pure functions over [`serde_json::Value`] and the
//! rollover logic ([`next_after`]) is pure over the parsed episode list, so
//! everything but the thin fetchers ([`search_show`], [`episodes`],
//! [`next_for_title`]) is testable without network. Parsers are defensive,
//! in the codebase style: unknown fields are ignored, malformed entries are
//! skipped, and a malformed top-level shape yields `None`/empty — never a
//! panic.
//!
//! Episode-list caching: TVMaze throttles anonymous API use per IP, and
//! `run --next` calls [`episodes`] on every invocation, so episode lists are
//! cached on disk per show id instead of being refetched each time
//! ([`search_show`] is *not* cached — it is one cheap request whose result
//! the cache key depends on).
//!
//! * Location: `<dir>/tvmaze-episodes-<id>.json`, where `<dir>` is
//!   `$PLAYR_TVMAZE_CACHE_DIR` when set and non-empty, else the parent
//!   directory of [`crate::history::canonical_history_path`] (shared state dir,
//!   `<state_home>/playr/`; see [`episodes_cache_path`]/`default_cache_dir`).
//! * Format (version 1): `{"version":1,"fetched_at":<unix secs>,
//!   "episodes":[{"season":s,"episode":e,"name":...,"image":...,
//!   "runtime":...,"airdate":...},...]}`; a missing, unreadable, or
//!   malformed cache file is treated as no cache. The episode-artwork
//!   fields (issue #24) are additive optionals inside version 1: a
//!   missing/`null` key decodes as `None`, so pre-artwork cache files
//!   stay readable with no version bump — they simply show no episode
//!   thumbnails until the TTL refresh replaces them.
//! * TTL: [`EPISODE_CACHE_TTL_SECS`] (7 days). A fresh entry is served
//!   without any network request; a `fetched_at` in the future (clock skew)
//!   counts as fresh.
//! * Refresh policy: a stale or missing entry triggers a fetch. Only
//!   non-empty fetched lists are cached (an empty list from the API is
//!   suspicious, so it is returned uncached and rechecked next time).
//!   Writing the cache is best-effort: a write failure is logged at
//!   `debug!` and the fetched list is still returned. If the fetch fails
//!   and a stale entry exists, the stale list is returned (logged at
//!   `debug!`) instead of the error — a slightly old episode list beats no
//!   rollover at all; with no cache at all the fetch error propagates, and
//!   `--next` then reports no verified next episode instead of guessing
//!   (issue #52).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use tracing::debug;

use crate::error::{Error, Result};
use crate::search::{env_or, get_text, percent_encode};

/// Default TVMaze API base URL (no trailing slash).
const DEFAULT_API: &str = "https://api.tvmaze.com";

/// How long a cached episode list is served without refetching: 7 days, in
/// seconds. Episode lists change only when a show airs new episodes or
/// TVMaze corrects its data, so a week is a generous freshness window that
/// keeps `--next` well clear of TVMaze's per-IP throttling.
pub(crate) const EPISODE_CACHE_TTL_SECS: u64 = 7 * 24 * 60 * 60;

/// Current on-disk episode-cache format version, written as `"version"`.
/// Stays `1` for the episode-artwork fields (issue #24): they are
/// additive optionals, so pre-artwork files decode with `None` art and
/// older readers ignore the new keys — no incompatible shape change.
const CACHE_FORMAT_VERSION: u64 = 1;

/// A show found by title search: the TVMaze numeric id plus its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShowRef {
    /// TVMaze show id, for the episodes endpoint.
    pub id: u64,
    /// Show name as TVMaze spells it.
    pub name: String,
    /// Poster image URL (`image.original`, else `image.medium`), when
    /// TVMaze has artwork for the show.
    pub image: Option<String>,
}

/// One episode in a show's episode list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EpisodeInfo {
    /// Season number. Season `0` (specials) is kept when the entry has an
    /// episode number; it sorts before season `1` lexicographically.
    pub season: u32,
    /// Episode number within the season.
    pub episode: u32,
    /// Episode title, when TVMaze gives one.
    pub name: Option<String>,
    /// Episode still URL: TVMaze `image.medium` preferred, else
    /// `image.original`, when the episode has artwork (issue #24).
    pub image: Option<String>,
    /// Runtime in minutes (`runtime`), when TVMaze gives a usable one.
    pub runtime: Option<u32>,
    /// Airdate (`YYYY-MM-DD`), when TVMaze gives a non-blank one.
    pub airdate: Option<String>,
}

/// Parse a `/search/shows` response into the best (highest-score) valid show.
///
/// The API returns hits best-score-first, so normally this is the first
/// entry; preferring the highest `score` among *valid* entries also skips
/// malformed hits (missing `show`, `id`, or a blank `name`). An entry with a
/// missing/non-numeric score counts as lowest, so a scoreless first hit still
/// wins over nothing. A non-array top level or an empty array yields `None`.
#[must_use]
pub(crate) fn parse_show_search(value: &Value) -> Option<ShowRef> {
    let hits = value.as_array()?;
    let mut best: Option<(f64, ShowRef)> = None;
    for hit in hits {
        let Some(show) = parse_show_ref(hit.get("show")) else {
            continue;
        };
        let score = hit
            .get("score")
            .and_then(Value::as_f64)
            .unwrap_or(f64::NEG_INFINITY);
        let replace = match &best {
            None => true,
            Some((best_score, _)) => score > *best_score,
        };
        if replace {
            best = Some((score, show));
        }
    }
    best.map(|(_, show)| show)
}

fn parse_show_ref(show: Option<&Value>) -> Option<ShowRef> {
    let show = show?;
    let id = show.get("id").and_then(Value::as_u64)?;
    let name = show.get("name").and_then(Value::as_str)?.trim();
    if name.is_empty() {
        return None;
    }
    let image = show
        .get("image")
        .and_then(|image| image.get("original").or_else(|| image.get("medium")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(ToString::to_string);
    Some(ShowRef {
        id,
        name: name.to_string(),
        image,
    })
}

/// Parse a `/shows/{id}/episodes` response into episodes sorted by
/// `(season, episode)`.
///
/// Entries missing `season` or `number`, or with a `number` that is `null`
/// or not a non-negative integer, are skipped: TVMaze uses a null episode
/// number for unnumbered specials/extras that have no `(season, episode)`
/// coordinate to resume from. Season `0` entries *with* a number are kept
/// (see [`EpisodeInfo::season`]). A missing/`null`/blank `name` becomes
/// `None`; likewise a missing/`null`/blank `image.medium` falls back to
/// `image.original` (else `None`), a missing/unusable `runtime` becomes
/// `None`, and a missing/`null`/blank `airdate` becomes `None` (issue
/// #24). A non-array top level yields an empty list. The sort is stable,
/// so duplicate coordinates keep their API order.
#[must_use]
pub(crate) fn parse_episodes(value: &Value) -> Vec<EpisodeInfo> {
    let Some(entries) = value.as_array() else {
        return Vec::new();
    };
    let mut episodes: Vec<EpisodeInfo> = entries.iter().filter_map(parse_episode).collect();
    episodes.sort_by_key(|episode| (episode.season, episode.episode));
    episodes
}

fn parse_episode(entry: &Value) -> Option<EpisodeInfo> {
    let season = u32_field(entry, "season")?;
    let episode = u32_field(entry, "number")?;
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    Some(EpisodeInfo {
        season,
        episode,
        name,
        image: episode_image(entry),
        runtime: u32_field(entry, "runtime"),
        airdate: optional_string_field(entry, "airdate"),
    })
}

/// A trimmed, non-empty string field, or `None` when the field is
/// missing, `null`, not a string, or blank.
fn optional_string_field(entry: &Value, key: &str) -> Option<String> {
    entry
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

/// Episode still URL from the entry's `image` object: `medium` (the
/// thumbnail-sized still) preferred, `original` as fallback. A blank or
/// non-string preferred size falls back; nothing usable yields `None`.
fn episode_image(entry: &Value) -> Option<String> {
    let image = entry.get("image")?;
    let usable = |candidate: Option<&Value>| {
        candidate.and_then(Value::as_str).and_then(|url| {
            let url = url.trim();
            (!url.is_empty()).then(|| url.to_string())
        })
    };
    usable(image.get("medium")).or_else(|| usable(image.get("original")))
}

/// A non-negative integer field within `u32`, or `None` when the field is
/// missing, `null`, negative, fractional, or out of range.
fn u32_field(entry: &Value, key: &str) -> Option<u32> {
    entry
        .get(key)?
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
}

/// The `(season, episode)` after `(season, episode)` in `episodes`.
///
/// Returns the smallest `(s, e)` in the list strictly greater (lexicographic
///ally) than the input — the next known episode, whether that is the next
/// episode in the same season, episode 1 of the next season, or the first
/// episode after a gap in numbering. The input need not itself be in the
/// list, and the list need not be sorted, though [`parse_episodes`] output
/// always is.
///
/// `None` means the input is at or after the last known episode: the series
/// (as far as TVMaze knows) has ended. The caller reports the series
/// finished; when TVMaze provided no list at all, callers such as
/// `--next` report "no verified next episode" instead of guessing
/// `episode + 1` (issue #52).
#[must_use]
pub(crate) fn next_after(
    episodes: &[EpisodeInfo],
    season: u32,
    episode: u32,
) -> Option<(u32, u32)> {
    episodes
        .iter()
        .map(|entry| (entry.season, entry.episode))
        .filter(|candidate| *candidate > (season, episode))
        .min()
}

/// The TVMaze title of `(season, episode)`, when the episode is listed and
/// has a name.
#[must_use]
pub(crate) fn episode_title(episodes: &[EpisodeInfo], season: u32, episode: u32) -> Option<&str> {
    episodes
        .iter()
        .find(|entry| entry.season == season && entry.episode == episode)
        .and_then(|entry| entry.name.as_deref())
}

/// How many episodes of `season` are in the list.
#[must_use]
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "reserved for episode-list enrichment; no production caller yet, unit tests pin the counting"
    )
)]
pub(crate) fn season_episode_count(episodes: &[EpisodeInfo], season: u32) -> usize {
    episodes
        .iter()
        .filter(|entry| entry.season == season)
        .count()
}

/// Unix seconds now, saturating to `0` before the epoch (same policy as
/// [`crate::history::HistoryEntry::now`]).
fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Whether a cache entry stamped `fetched_at` is still fresh at `now`
/// (both Unix seconds, injected so tests control the clock).
///
/// Fresh means younger than [`EPISODE_CACHE_TTL_SECS`]: an age of exactly
/// the TTL is already stale. A `fetched_at` in the future counts as fresh
/// (age saturates to zero) — clock skew between machines sharing a state
/// dir, or a clock that was briefly wrong when the cache was written,
/// should not cause a refetch storm or discard a just-written entry.
#[must_use]
pub(crate) const fn cache_fresh(fetched_at: u64, now: u64) -> bool {
    now.saturating_sub(fetched_at) < EPISODE_CACHE_TTL_SECS
}

/// The cache file for `show_id` under `cache_dir`:
/// `<dir>/tvmaze-episodes-<id>.json`.
///
/// Pure: it reads no environment. The caller passes the resolved directory
/// ([`default_cache_dir`]'s result); `None` yields the bare relative file
/// name, mirroring [`crate::history::history_path`]'s `None` case.
#[must_use]
pub(crate) fn episodes_cache_path(show_id: u64, cache_dir: Option<PathBuf>) -> PathBuf {
    cache_dir
        .unwrap_or_default()
        .join(format!("tvmaze-episodes-{show_id}.json"))
}

/// The episode-cache directory for this process (see
/// [`default_cache_dir`]), exposed for the Vistora storage
/// diagnostics/clear (issue #68): note the default is the shared
/// state dir, so clears must stay pattern-scoped to
/// [`is_episode_cache_file_name`].
#[must_use]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the feature-gated Vistora storage diagnostics/clear path calls this; CLI-only builds never call it"
    )
)]
pub(crate) fn cache_dir() -> PathBuf {
    default_cache_dir()
}

/// Whether `name` is one of this module's episode-cache files:
/// `tvmaze-episodes-<digits>.json`. Pure.
#[must_use]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the feature-gated Vistora storage diagnostics/clear path calls this; CLI-only builds never call it"
    )
)]
pub(crate) fn is_episode_cache_file_name(name: &str) -> bool {
    let Some(inner) = name
        .strip_prefix("tvmaze-episodes-")
        .and_then(|rest| rest.strip_suffix(".json"))
    else {
        return false;
    };
    !inner.is_empty() && inner.bytes().all(|byte| byte.is_ascii_digit())
}

/// The episode-cache directory for this process, resolving the environment
/// at the edge: `$PLAYR_TVMAZE_CACHE_DIR` when set and non-empty (after
/// trimming), otherwise the parent directory of the canonical history
/// path — the shared `<state_home>/playr/` directory. The cache is
/// global metadata, deliberately not per-profile (#32).
fn default_cache_dir() -> PathBuf {
    if let Ok(value) = env::var("PLAYR_TVMAZE_CACHE_DIR") {
        let value = value.trim();
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    crate::history::canonical_history_path()
        .parent()
        .map_or_else(PathBuf::new, Path::to_path_buf)
}

/// A decoded episode-list cache entry: when it was fetched, and what came
/// back from the API then.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CachedEpisodes {
    fetched_at: u64,
    episodes: Vec<EpisodeInfo>,
}

/// Encode an episode list as a version-1 cache document (see the module
/// docs for the shape). Absent optional fields (`name`, `image`,
/// `runtime`, `airdate`) carry explicit `null`s; the art fields are
/// additive optionals, so older readers ignore the unknown keys and this
/// reader decodes their absence as `None` — no version bump needed.
fn encode_episodes_cache(episodes: &[EpisodeInfo], fetched_at: u64) -> Value {
    let mut object = Map::new();
    object.insert("version".to_string(), Value::from(CACHE_FORMAT_VERSION));
    object.insert("fetched_at".to_string(), Value::from(fetched_at));
    object.insert(
        "episodes".to_string(),
        Value::Array(
            episodes
                .iter()
                .map(|episode| {
                    let mut entry = Map::new();
                    entry.insert("season".to_string(), Value::from(episode.season));
                    entry.insert("episode".to_string(), Value::from(episode.episode));
                    entry.insert(
                        "name".to_string(),
                        episode
                            .name
                            .as_ref()
                            .map_or(Value::Null, |name| Value::String(name.clone())),
                    );
                    entry.insert(
                        "image".to_string(),
                        episode
                            .image
                            .as_ref()
                            .map_or(Value::Null, |url| Value::String(url.clone())),
                    );
                    entry.insert(
                        "runtime".to_string(),
                        episode.runtime.map_or(Value::Null, Value::from),
                    );
                    entry.insert(
                        "airdate".to_string(),
                        episode
                            .airdate
                            .as_ref()
                            .map_or(Value::Null, |date| Value::String(date.clone())),
                    );
                    Value::Object(entry)
                })
                .collect(),
        ),
    );
    Value::Object(object)
}

/// Decode a version-1 cache document, or `None` when it is not one — a
/// non-object top level, a missing/unknown `version`, a missing or
/// non-integer `fetched_at`, or a missing/non-array `episodes` (each logged
/// at `debug!`, in the [`crate::history`] style). Individually malformed
/// episode entries are skipped (also logged) so one bad record does not
/// discard the rest; unknown fields are ignored everywhere. A missing or
/// `null`/blank `name` decodes as `None`. The additive art fields
/// (`image`/`runtime`/`airdate`) decode the same forgiving way — a
/// missing, `null`, blank, or malformed value becomes `None` for that
/// field alone, so a pre-artwork (version-1) cache file decodes with no
/// thumbnails instead of being discarded.
fn decode_episodes_cache(value: &Value) -> Option<CachedEpisodes> {
    let object = value.as_object()?;
    let version = object.get("version").and_then(Value::as_u64);
    if version != Some(CACHE_FORMAT_VERSION) {
        debug!(
            version = ?object.get("version"),
            supported = CACHE_FORMAT_VERSION,
            "tvmaze cache: missing or unsupported version; treating as missing"
        );
        return None;
    }
    let Some(fetched_at) = object.get("fetched_at").and_then(Value::as_u64) else {
        debug!("tvmaze cache: missing or non-integer fetched_at; treating as missing");
        return None;
    };
    let Some(raw_episodes) = object.get("episodes").and_then(Value::as_array) else {
        debug!("tvmaze cache: missing or non-array episodes; treating as missing");
        return None;
    };
    let mut episodes = Vec::with_capacity(raw_episodes.len());
    for raw in raw_episodes {
        match decode_cached_episode(raw) {
            Some(episode) => episodes.push(episode),
            None => {
                debug!(entry = %raw, "tvmaze cache: skipping malformed episode entry");
            }
        }
    }
    Some(CachedEpisodes {
        fetched_at,
        episodes,
    })
}

fn decode_cached_episode(entry: &Value) -> Option<EpisodeInfo> {
    let season = u32_field(entry, "season")?;
    let episode = u32_field(entry, "episode")?;
    let name = match entry.get("name") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let name = value.as_str()?.trim();
            if name.is_empty() {
                None
            } else {
                Some(name.to_string())
            }
        }
    };
    Some(EpisodeInfo {
        season,
        episode,
        name,
        // Additive art fields: absent/`null`/blank/malformed degrade to
        // None per field (old-format cache files stay readable).
        image: optional_string_field(entry, "image"),
        runtime: u32_field(entry, "runtime"),
        airdate: optional_string_field(entry, "airdate"),
    })
}

/// Load the cache entry at `path`. A missing, unreadable, unparseable, or
/// malformed file is `None` (treated as no cache), logged at `debug!`.
fn load_episode_cache(path: &Path) -> Option<CachedEpisodes> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            debug!(path = %path.display(), %error, "tvmaze cache: not readable; treating as missing");
            return None;
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => decode_episodes_cache(&value),
        Err(error) => {
            debug!(path = %path.display(), %error, "tvmaze cache: unparseable JSON; treating as missing");
            None
        }
    }
}

/// Write `episodes` (stamped `fetched_at`) to `path`, creating the parent
/// directory when needed and going through a sibling temporary file +
/// rename, like [`crate::history::save`], so a crash mid-write cannot leave
/// a half-written cache behind (a corrupt cache would only be treated as
/// missing anyway, but atomicity keeps concurrent readers whole).
fn write_episode_cache(
    path: &Path,
    episodes: &[EpisodeInfo],
    fetched_at: u64,
) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(&encode_episodes_cache(episodes, fetched_at))
        .map_err(|source| std::io::Error::new(std::io::ErrorKind::InvalidData, source))?;
    let text = format!("{text}\n");

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    // Unique O_EXCL sibling temp (pid+nanos+seq, issue #71), renamed
    // over `path` by the shared helper; the temp is cleaned on failure.
    crate::util::atomic_write_unique(path, text.as_bytes(), crate::util::FileMode::User)
}

/// TVMaze API base URL: `$PLAYR_TVMAZE_API` when set and non-blank, else the
/// built-in default. A trailing slash is trimmed so joining never doubles it.
fn api_base() -> String {
    env_or("PLAYR_TVMAZE_API", DEFAULT_API)
        .trim_end()
        .trim_end_matches('/')
        .to_string()
}

/// Title-search URL: `{base}/search/shows?q=<title>`.
fn search_url(title: &str) -> String {
    search_url_with_base(&api_base(), title)
}

fn search_url_with_base(base: &str, title: &str) -> String {
    format!(
        "{base}/search/shows?q={}",
        percent_encode(title.trim(), false)
    )
}

/// Episode-list URL: `{base}/shows/{id}/episodes`.
fn episodes_url(show_id: u64) -> String {
    episodes_url_with_base(&api_base(), show_id)
}

fn episodes_url_with_base(base: &str, show_id: u64) -> String {
    format!("{base}/shows/{show_id}/episodes")
}

/// Read a JSON document from `url` via the shared search HTTP helper, so
/// transport failures arrive as [`Error::SearchRequestFailed`] like every
/// other engine, and unreadable JSON as [`Error::SearchJson`].
fn get_json(url: &str) -> Result<Value> {
    let text = get_text(url)?;
    serde_json::from_str(&text).map_err(|source| Error::SearchJson {
        service: "TVMaze",
        source,
    })
}

/// Search TVMaze for `title`, returning the best valid show, if any.
///
/// An empty/blank title is `Ok(None)` without a request. A well-formed
/// response with no valid hit is also `Ok(None)`; only transport and JSON
/// failures are errors.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when the request fails and
/// [`Error::SearchJson`] when the response is not readable JSON.
pub(crate) fn search_show(title: &str) -> Result<Option<ShowRef>> {
    if title.trim().is_empty() {
        return Ok(None);
    }
    let value = get_json(&search_url(title))?;
    Ok(parse_show_search(&value))
}

/// Fetch the full (sorted) episode list for a TVMaze show id from the API,
/// bypassing the cache. A well-formed response with an unexpected shape
/// parses to an empty list; only transport and JSON failures are errors.
fn fetch_episodes_from_api(show_id: u64) -> Result<Vec<EpisodeInfo>> {
    let value = get_json(&episodes_url(show_id))?;
    Ok(parse_episodes(&value))
}

/// The full (sorted) episode list for a TVMaze show id, served through the
/// on-disk cache described in the module docs:
///
/// * a fresh cache entry ([`cache_fresh`]) is returned without any network
///   request;
/// * a stale or missing entry is refetched — a non-empty result replaces
///   the cache (best-effort: a write failure is logged at `debug!` and the
///   fetched list is still returned), while an empty result is returned
///   uncached, since an empty episode list from the API is suspicious and
///   should be rechecked next time rather than pinned for the whole TTL;
/// * if the refetch fails and a stale entry exists, the stale list is
///   returned instead of the error (logged at `debug!`).
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when the request fails and
/// [`Error::SearchJson`] when the response is not readable JSON, but only
/// when there is no (stale) cache entry to fall back on.
pub(crate) fn episodes(show_id: u64) -> Result<Vec<EpisodeInfo>> {
    let cache_path = episodes_cache_path(show_id, Some(default_cache_dir()));
    let cached = load_episode_cache(&cache_path);
    if let Some(entry) = &cached
        && cache_fresh(entry.fetched_at, now_secs())
    {
        debug!(
            show_id,
            fetched_at = entry.fetched_at,
            "tvmaze cache: fresh episode list served from cache"
        );
        return Ok(entry.episodes.clone());
    }

    match fetch_episodes_from_api(show_id) {
        Ok(episodes) => {
            if episodes.is_empty() {
                debug!(
                    show_id,
                    "tvmaze cache: empty episode list from API; returning it uncached"
                );
            } else if let Err(error) = write_episode_cache(&cache_path, &episodes, now_secs()) {
                debug!(path = %cache_path.display(), %error, "tvmaze cache: could not write cache; returning fetched list anyway");
            }
            Ok(episodes)
        }
        Err(error) => match cached {
            Some(entry) => {
                debug!(show_id, fetched_at = entry.fetched_at, %error, "tvmaze cache: fetch failed; serving stale episode list");
                Ok(entry.episodes)
            }
            None => Err(error),
        },
    }
}

/// The episode after `(season, episode)` for the show titled `title`:
/// search, fetch its episodes, then [`next_after`].
///
/// `Ok(None)` covers both "no such show" and "at/after the final episode";
/// callers that must tell those apart (unverified vs. finished) should
/// use [`search_show`]/[`episodes`] directly. Errors from either request
/// propagate unchanged.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] when a request fails and
/// [`Error::SearchJson`] when a response is not readable JSON.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "reserved for episode-list enrichment; --next and the Vistora episode service compose search_show+episodes+next_after directly so 'no such show' stays distinguishable from 'series finished'"
    )
)]
pub(crate) fn next_for_title(title: &str, season: u32, episode: u32) -> Result<Option<(u32, u32)>> {
    let Some(show) = search_show(title)? else {
        return Ok(None);
    };
    let episodes = episodes(show.id)?;
    Ok(next_after(&episodes, season, episode))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::{Mutex, MutexGuard};

    use proptest::prelude::*;
    use serde_json::json;

    use super::*;

    // Trimmed shapes verified live against api.tvmaze.com (search for
    // "Dark" -> id 17861 first; episodes of show 1 / of Dark), with the
    // many decorative fields (image, summary, _links, ...) dropped.
    const SEARCH_JSON: &str = r#"[
        {"score": 0.8814062, "show": {"id": 17861, "name": "Dark", "premiered": "2017-12-01", "image": {"medium": "https://example.com/dark-medium.jpg", "original": "https://example.com/dark-original.jpg"}}},
        {"score": 0.6744027, "show": {"id": 61315, "name": "Dark Matter", "premiered": "2024-05-08"}}
    ]"#;

    const EPISODES_JSON: &str = r#"[
        {"id": 1, "name": "Pilot", "season": 1, "number": 1, "type": "regular", "airdate": "2013-06-24"},
        {"id": 2, "name": "The Fire", "season": 1, "number": 2, "type": "regular", "airdate": "2013-07-01"},
        {"id": 3, "name": "Manhunt", "season": 1, "number": 3, "type": "regular", "airdate": "2013-07-08"}
    ]"#;

    #[cfg(unix)]
    #[test]
    fn write_episode_cache_does_not_follow_symlink_at_the_old_temp_name() {
        // Issue #71, same shape as the backup regression test.
        let dir = tempfile::tempdir().expect("tempdir");
        let victim = dir.path().join("victim.txt");
        fs::write(&victim, "untouched").expect("seed victim");
        let cache_path = dir.path().join("tvmaze-episodes-1.json");
        let old_temp = dir
            .path()
            .join(format!("tvmaze-episodes-1.json.{}.tmp", std::process::id()));
        std::os::unix::fs::symlink(&victim, &old_temp).expect("plant symlink");
        write_episode_cache(&cache_path, &[ep(1, 1, Some("Pilot"))], 100)
            .expect("cache write succeeds");
        assert_eq!(
            fs::read_to_string(&victim).expect("read victim"),
            "untouched",
            "cache write must not write through the planted symlink"
        );
        assert!(cache_path.exists(), "cache landed at the destination");
    }

    fn ep(season: u32, episode: u32, name: Option<&str>) -> EpisodeInfo {
        EpisodeInfo {
            season,
            episode,
            name: name.map(str::to_string),
            image: None,
            runtime: None,
            airdate: None,
        }
    }

    fn ep_art(
        season: u32,
        episode: u32,
        name: Option<&str>,
        image: Option<&str>,
        runtime: Option<u32>,
        airdate: Option<&str>,
    ) -> EpisodeInfo {
        EpisodeInfo {
            season,
            episode,
            name: name.map(str::to_string),
            image: image.map(str::to_string),
            runtime,
            airdate: airdate.map(str::to_string),
        }
    }

    fn dark_episodes() -> Vec<EpisodeInfo> {
        vec![
            ep(1, 1, Some("Geheimnisse")),
            ep(1, 2, Some("Lügen")),
            ep(1, 3, Some("Gestern und Heute")),
            ep(2, 1, Some("Anfänge und Enden")),
            ep(2, 2, Some("Dunkle Materie")),
            ep(3, 8, Some("Das Paradies")),
        ]
    }

    #[test]
    fn search_parses_best_hit_from_live_shaped_fixture() {
        let value: Value = serde_json::from_str(SEARCH_JSON).expect("fixture is JSON");
        assert_eq!(
            parse_show_search(&value),
            Some(ShowRef {
                id: 17861,
                name: "Dark".to_string(),
                image: Some("https://example.com/dark-original.jpg".to_string()),
            })
        );
    }

    #[test]
    fn search_prefers_highest_score_and_skips_malformed_hits() {
        let value = json!([
            {"show": {"id": 1, "name": "Scoreless"}},
            {"score": 0.9, "show": {"name": "Missing Id"}},
            {"score": 0.8, "show": {"id": 2, "name": "   "}},
            {"score": 0.5, "show": {"id": 3, "name": "Low"}},
            {"score": 0.7, "show": {"id": 4, "name": "Higher"}},
            {"score": 0.99},
            null,
            "junk",
        ]);
        assert_eq!(
            parse_show_search(&value),
            Some(ShowRef {
                id: 4,
                name: "Higher".to_string(),
                image: None,
            })
        );
    }

    #[test]
    fn search_empty_or_malformed_is_none() {
        for value in [
            json!([]),
            json!(null),
            json!({}),
            json!(42),
            json!([{"score": 1.0, "show": {"id": "17861", "name": "String Id"}}]),
            json!([{"score": 1.0, "show": {"id": -1, "name": "Negative"}}]),
        ] {
            assert_eq!(parse_show_search(&value), None, "input: {value}");
        }
    }

    #[test]
    fn episodes_parse_sorted_from_live_shaped_fixture() {
        let value: Value = serde_json::from_str(EPISODES_JSON).expect("fixture is JSON");
        assert_eq!(
            parse_episodes(&value),
            vec![
                ep_art(1, 1, Some("Pilot"), None, None, Some("2013-06-24")),
                ep_art(1, 2, Some("The Fire"), None, None, Some("2013-07-01")),
                ep_art(1, 3, Some("Manhunt"), None, None, Some("2013-07-08")),
            ]
        );
    }

    #[test]
    fn episodes_parse_image_medium_preferred_runtime_and_airdate() {
        // Real TVMaze episode shape (issue #24): each entry may carry
        // `image: {medium, original}`, `runtime` (minutes, nullable),
        // and `airdate` (blank when unknown). Medium is preferred for
        // thumbnails, original is the fallback.
        let value = json!([
            {"id": 1, "name": "Pilot", "season": 1, "number": 1,
             "airdate": "2024-01-01", "runtime": 42,
             "image": {"medium": "https://img.example.com/ep1-medium.jpg",
                       "original": "https://img.example.com/ep1-original.jpg"}},
            {"id": 2, "name": "Original Only", "season": 1, "number": 2,
             "airdate": "2024-01-08", "runtime": 45,
             "image": {"original": "https://img.example.com/ep2-original.jpg"}},
            {"id": 3, "name": "Medium Only", "season": 1, "number": 3,
             "airdate": "", "runtime": null,
             "image": {"medium": "https://img.example.com/ep3-medium.jpg"}},
            {"id": 4, "name": "No Art", "season": 1, "number": 4,
             "airdate": "2024-01-22"},
            {"id": 5, "name": "Blank Medium Falls Back", "season": 1, "number": 5,
             "runtime": "long",
             "image": {"medium": "  ", "original": "https://img.example.com/ep5-original.jpg"}},
            {"id": 6, "name": "Null Image", "season": 1, "number": 6,
             "airdate": null, "runtime": 30.5, "image": null},
        ]);
        assert_eq!(
            parse_episodes(&value),
            vec![
                ep_art(
                    1,
                    1,
                    Some("Pilot"),
                    Some("https://img.example.com/ep1-medium.jpg"),
                    Some(42),
                    Some("2024-01-01"),
                ),
                ep_art(
                    1,
                    2,
                    Some("Original Only"),
                    Some("https://img.example.com/ep2-original.jpg"),
                    Some(45),
                    Some("2024-01-08"),
                ),
                ep_art(
                    1,
                    3,
                    Some("Medium Only"),
                    Some("https://img.example.com/ep3-medium.jpg"),
                    None,
                    None,
                ),
                ep_art(1, 4, Some("No Art"), None, None, Some("2024-01-22")),
                ep_art(
                    1,
                    5,
                    Some("Blank Medium Falls Back"),
                    Some("https://img.example.com/ep5-original.jpg"),
                    None,
                    None,
                ),
                ep_art(1, 6, Some("Null Image"), None, None, None),
            ]
        );
    }

    #[test]
    fn episodes_skip_unnumbered_and_malformed_entries() {
        let value = json!([
            {"name": "S02E01", "season": 2, "number": 1},
            {"name": "Unnumbered special", "season": 1, "number": null},
            {"name": "Missing number", "season": 1},
            {"name": "Missing season", "number": 4},
            {"name": "Negative", "season": -1, "number": 1},
            {"name": "Fractional", "season": 1, "number": 2.5},
            {"name": " S01E01 ", "season": 1, "number": 1},
            {"name": null, "season": 1, "number": 3},
            null,
        ]);
        assert_eq!(
            parse_episodes(&value),
            vec![
                ep(1, 1, Some("S01E01")),
                ep(1, 3, None),
                ep(2, 1, Some("S02E01")),
            ]
        );
    }

    #[test]
    fn episodes_keep_numbered_season_zero_specials_first() {
        let value = json!([
            {"name": "Pilot", "season": 1, "number": 1},
            {"name": "Behind the scenes", "season": 0, "number": 2},
            {"name": "Unnumbered extra", "season": 0, "number": null},
        ]);
        let episodes = parse_episodes(&value);
        assert_eq!(
            episodes,
            vec![ep(0, 2, Some("Behind the scenes")), ep(1, 1, Some("Pilot")),]
        );
        // Lexicographic: rollover out of the special lands on S01E01.
        assert_eq!(next_after(&episodes, 0, 2), Some((1, 1)));
        assert_eq!(next_after(&episodes, 0, 1), Some((0, 2)));
    }

    #[test]
    fn episodes_non_array_top_level_is_empty() {
        for value in [json!(null), json!({}), json!(42), json!("nope")] {
            assert_eq!(parse_episodes(&value), Vec::new(), "input: {value}");
        }
    }

    #[test]
    fn next_after_mid_season_and_season_finale_rollover() {
        let episodes = dark_episodes();
        assert_eq!(next_after(&episodes, 1, 1), Some((1, 2)));
        // Season finale (3 of 3 listed) rolls into the next season.
        assert_eq!(next_after(&episodes, 1, 3), Some((2, 1)));
        assert_eq!(next_after(&episodes, 2, 2), Some((3, 8)));
    }

    #[test]
    fn next_after_gaps_before_first_and_after_last() {
        let episodes = dark_episodes();
        // Before the first episode: the first episode is next.
        assert_eq!(next_after(&episodes, 1, 0), Some((1, 1)));
        assert_eq!(next_after(&episodes, 0, 9), Some((1, 1)));
        // Episode gap: (2,2) listed, next known is (3,8) — a gap in the
        // numbering/seasons does not invent episodes.
        assert_eq!(next_after(&episodes, 2, 7), Some((3, 8)));
        // At/past the final episode: series ended.
        assert_eq!(next_after(&episodes, 3, 8), None);
        assert_eq!(next_after(&episodes, 9, 9), None);
        assert_eq!(next_after(&[], 1, 1), None);
    }

    #[test]
    fn next_after_does_not_require_sorted_input() {
        let mut episodes = dark_episodes();
        episodes.reverse();
        assert_eq!(next_after(&episodes, 1, 3), Some((2, 1)));
    }

    #[test]
    fn episode_title_and_season_count() {
        let episodes = dark_episodes();
        assert_eq!(episode_title(&episodes, 3, 8), Some("Das Paradies"));
        assert_eq!(episode_title(&episodes, 3, 9), None);
        let nameless = vec![ep(1, 1, None)];
        assert_eq!(episode_title(&nameless, 1, 1), None);
        assert_eq!(season_episode_count(&episodes, 1), 3);
        assert_eq!(season_episode_count(&episodes, 2), 2);
        assert_eq!(season_episode_count(&episodes, 7), 0);
    }

    #[test]
    fn blank_title_short_circuits_without_a_request() {
        // Ok(None) by construction: no URL is built, so no network is used.
        assert_eq!(search_show("").expect("blank title is Ok"), None);
        assert_eq!(search_show("   ").expect("blank title is Ok"), None);
        assert_eq!(next_for_title("", 1, 1).expect("blank title is Ok"), None);
    }

    #[test]
    fn url_builders_encode_and_join() {
        assert_eq!(
            search_url_with_base("https://api.tvmaze.com", "the office (us)"),
            "https://api.tvmaze.com/search/shows?q=the%20office%20%28us%29"
        );
        assert_eq!(
            search_url_with_base("https://api.tvmaze.com", "  Dark & Co  "),
            "https://api.tvmaze.com/search/shows?q=Dark%20%26%20Co"
        );
        assert_eq!(
            episodes_url_with_base("https://api.tvmaze.com", 17861),
            "https://api.tvmaze.com/shows/17861/episodes"
        );
        // Env-backed builders keep the same suffixes (base may be overridden).
        assert!(search_url("Dark").ends_with("/search/shows?q=Dark"));
        assert!(episodes_url(42).ends_with("/shows/42/episodes"));
    }

    /// Serializes the env-touching cache tests (env is process-global) and
    /// restores the previous values on drop.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        _lock: MutexGuard<'static, ()>,
        previous_cache_dir: Option<std::ffi::OsString>,
        previous_api: Option<std::ffi::OsString>,
    }

    impl EnvGuard {
        #[expect(
            unsafe_code,
            reason = "edition 2024 makes env::set_var unsafe; ENV_LOCK serializes the mutation"
        )]
        fn set(cache_dir: &Path, api: &str) -> Self {
            let lock = ENV_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let guard = Self {
                _lock: lock,
                previous_cache_dir: env::var_os("PLAYR_TVMAZE_CACHE_DIR"),
                previous_api: env::var_os("PLAYR_TVMAZE_API"),
            };
            // SAFETY: `lock` (transferred into the guard) holds ENV_LOCK
            // until drop, serializing every test that mutates these
            // variables; drop restores them via `restore_env`.
            unsafe {
                env::set_var("PLAYR_TVMAZE_CACHE_DIR", cache_dir);
                env::set_var("PLAYR_TVMAZE_API", api);
            }
            guard
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            restore_env("PLAYR_TVMAZE_CACHE_DIR", self.previous_cache_dir.as_ref());
            restore_env("PLAYR_TVMAZE_API", self.previous_api.as_ref());
        }
    }

    #[expect(
        unsafe_code,
        reason = "edition 2024 makes env::set_var/remove_var unsafe; only called from EnvGuard::drop under ENV_LOCK"
    )]
    fn restore_env(name: &str, value: Option<&std::ffi::OsString>) {
        // SAFETY: the sole caller is `EnvGuard::drop`, which runs while
        // the guard still holds ENV_LOCK, so no other test mutates these
        // variables concurrently.
        match value {
            Some(value) => unsafe { env::set_var(name, value) },
            None => unsafe { env::remove_var(name) },
        }
    }

    /// Serve `body` as JSON to exactly one request on a loopback port and
    /// return the base URL to point `$PLAYR_TVMAZE_API` at.
    fn serve_once(body: &str) -> String {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind one-shot server");
        let base = format!(
            "http://127.0.0.1:{}",
            listener.local_addr().expect("server addr").port()
        );
        let body = body.to_string();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut head: Vec<u8> = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            head.extend_from_slice(&buf[..n]);
                            if head.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        base
    }

    fn seed_cache(dir: &Path, show_id: u64, episodes: &[EpisodeInfo], fetched_at: u64) {
        fs::create_dir_all(dir).expect("cache dir");
        let path = episodes_cache_path(show_id, Some(dir.to_path_buf()));
        let text = serde_json::to_string_pretty(&encode_episodes_cache(episodes, fetched_at))
            .expect("cache encodes");
        fs::write(&path, text).expect("seed cache file");
    }

    #[test]
    fn episode_cache_file_name_pattern_is_strict() {
        // Issue #68: the storage clear over the shared state dir
        // must match only our cache files, never state files.
        assert!(is_episode_cache_file_name("tvmaze-episodes-1.json"));
        assert!(is_episode_cache_file_name("tvmaze-episodes-17861.json"));
        assert!(!is_episode_cache_file_name("tvmaze-episodes-.json"));
        assert!(!is_episode_cache_file_name("tvmaze-episodes-x.json"));
        assert!(!is_episode_cache_file_name("tvmaze-episodes-1.json.bak"));
        assert!(!is_episode_cache_file_name("history.json"));
        assert!(!is_episode_cache_file_name("vistora-settings.json"));
        assert!(!cache_dir().as_os_str().is_empty());
    }

    #[test]
    fn cache_path_joins_the_given_dir() {
        assert_eq!(
            episodes_cache_path(17861, Some(PathBuf::from("/state/playr"))),
            PathBuf::from("/state/playr/tvmaze-episodes-17861.json")
        );
        assert_eq!(
            episodes_cache_path(42, None),
            PathBuf::from("tvmaze-episodes-42.json")
        );
    }

    #[test]
    fn cache_roundtrip_includes_nameless_episodes() {
        let episodes = vec![
            ep(1, 1, Some("Pilot")),
            ep(1, 2, None),
            ep(2, 1, Some("Back")),
        ];
        let value = encode_episodes_cache(&episodes, 1_700_000_000);
        assert_eq!(value.get("version"), Some(&json!(1)));
        assert_eq!(value.get("fetched_at"), Some(&json!(1_700_000_000)));
        assert_eq!(
            value
                .get("episodes")
                .and_then(|eps| eps.get(1))
                .and_then(|e| e.get("name")),
            Some(&Value::Null)
        );
        assert_eq!(
            decode_episodes_cache(&value),
            Some(CachedEpisodes {
                fetched_at: 1_700_000_000,
                episodes,
            })
        );
        // Missing-name and hand-written shapes decode the same way.
        let hand_written = json!({
            "version": 1, "fetched_at": 5,
            "episodes": [{"season": 3, "episode": 8}]
        });
        assert_eq!(
            decode_episodes_cache(&hand_written),
            Some(CachedEpisodes {
                fetched_at: 5,
                episodes: vec![ep(3, 8, None)],
            })
        );
    }

    #[test]
    fn cache_roundtrip_preserves_image_runtime_and_airdate() {
        let episodes = vec![
            ep_art(
                1,
                1,
                Some("Pilot"),
                Some("https://img.example.com/ep1-medium.jpg"),
                Some(42),
                Some("2024-01-01"),
            ),
            ep_art(1, 2, None, None, None, None),
        ];
        let value = encode_episodes_cache(&episodes, 1_700_000_100);
        // Additive optional keys: absent art encodes as explicit nulls.
        let first = value
            .get("episodes")
            .and_then(|eps| eps.get(0))
            .expect("first cached episode");
        assert_eq!(
            first.get("image"),
            Some(&json!("https://img.example.com/ep1-medium.jpg"))
        );
        assert_eq!(first.get("runtime"), Some(&json!(42)));
        assert_eq!(first.get("airdate"), Some(&json!("2024-01-01")));
        let second = value
            .get("episodes")
            .and_then(|eps| eps.get(1))
            .expect("second cached episode");
        assert_eq!(second.get("image"), Some(&Value::Null));
        assert_eq!(second.get("runtime"), Some(&Value::Null));
        assert_eq!(second.get("airdate"), Some(&Value::Null));
        assert_eq!(
            decode_episodes_cache(&value),
            Some(CachedEpisodes {
                fetched_at: 1_700_000_100,
                episodes,
            })
        );
    }

    #[test]
    fn cache_old_format_without_new_fields_decodes_as_none() {
        // Decision (issue #24): the new fields are additive optionals in
        // the SAME version-1 format — a missing key decodes as None, so
        // pre-artwork cache files stay readable (they simply show no
        // thumbnails until their TTL refresh). No version bump.
        let old_format = json!({
            "version": 1, "fetched_at": 5,
            "episodes": [
                {"season": 3, "episode": 8, "name": "Das Paradies"},
                {"season": 3, "episode": 9, "name": null},
                {"season": 3, "episode": 10}
            ]
        });
        assert_eq!(
            decode_episodes_cache(&old_format),
            Some(CachedEpisodes {
                fetched_at: 5,
                episodes: vec![
                    ep(3, 8, Some("Das Paradies")),
                    ep(3, 9, None),
                    ep(3, 10, None),
                ],
            })
        );
        // Malformed optional art fields degrade to None per-field rather
        // than discarding the whole episode coordinate.
        let degraded = json!({
            "version": 1, "fetched_at": 6,
            "episodes": [
                {"season": 1, "episode": 1, "name": "Pilot",
                 "image": 42, "runtime": "long", "airdate": 20_240_101},
                {"season": 1, "episode": 2, "name": "Next",
                 "image": "  ", "runtime": -3, "airdate": "  "}
            ]
        });
        assert_eq!(
            decode_episodes_cache(&degraded),
            Some(CachedEpisodes {
                fetched_at: 6,
                episodes: vec![ep(1, 1, Some("Pilot")), ep(1, 2, Some("Next")),],
            })
        );
    }

    #[test]
    fn cache_decode_malformed_documents_are_none() {
        for value in [
            json!(null),
            json!([]),
            json!({}),
            json!({"version": 99, "fetched_at": 1, "episodes": []}),
            json!({"version": "1", "fetched_at": 1, "episodes": []}),
            json!({"version": 1, "episodes": []}),
            json!({"version": 1, "fetched_at": "now", "episodes": []}),
            json!({"version": 1, "fetched_at": 1}),
            json!({"version": 1, "fetched_at": 1, "episodes": {}}),
        ] {
            assert_eq!(decode_episodes_cache(&value), None, "input: {value}");
        }
        // Individually malformed entries are skipped, not fatal.
        let partial = json!({
            "version": 1, "fetched_at": 7,
            "episodes": [
                {"season": 1, "episode": 1, "name": "Pilot"},
                {"season": "one", "episode": 2},
                {"season": 1, "episode": 3, "name": 42},
                null
            ]
        });
        assert_eq!(
            decode_episodes_cache(&partial),
            Some(CachedEpisodes {
                fetched_at: 7,
                episodes: vec![ep(1, 1, Some("Pilot"))],
            })
        );
    }

    #[test]
    fn cache_ttl_fresh_stale_and_future_boundaries() {
        let fetched_at = 1_000_000;
        assert!(cache_fresh(fetched_at, fetched_at));
        assert!(cache_fresh(
            fetched_at,
            fetched_at + EPISODE_CACHE_TTL_SECS - 1
        ));
        assert!(!cache_fresh(
            fetched_at,
            fetched_at + EPISODE_CACHE_TTL_SECS
        ));
        assert!(!cache_fresh(
            fetched_at,
            fetched_at + EPISODE_CACHE_TTL_SECS + 1
        ));
        // Clock skew: a stamp in the future is fresh, however far ahead.
        assert!(cache_fresh(fetched_at, fetched_at - 1));
        assert!(cache_fresh(u64::MAX, 0));
        assert!(!cache_fresh(0, u64::MAX));
    }

    #[test]
    fn episodes_fresh_cache_short_circuits_without_network() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Port 1 refuses connections: any network attempt would fail.
        let _env = EnvGuard::set(dir.path(), "http://127.0.0.1:1");
        let seeded = dark_episodes();
        seed_cache(dir.path(), 17861, &seeded, now_secs());

        assert_eq!(episodes(17861).expect("fresh cache serves"), seeded);
    }

    #[test]
    fn episodes_stale_cache_is_served_when_the_fetch_fails() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _env = EnvGuard::set(dir.path(), "http://127.0.0.1:1");
        let seeded = dark_episodes();
        // fetched_at = 0 is stale under any real clock.
        seed_cache(dir.path(), 17861, &seeded, 0);

        assert_eq!(episodes(17861).expect("stale cache rescues"), seeded);
    }

    #[test]
    fn episodes_malformed_cache_is_treated_as_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _env = EnvGuard::set(dir.path(), "http://127.0.0.1:1");
        let path = episodes_cache_path(17861, Some(dir.path().to_path_buf()));
        fs::write(&path, "{not json").expect("write corrupt cache");
        assert_eq!(load_episode_cache(&path), None);

        // No usable cache + unreachable API: the structured error propagates.
        assert!(episodes(17861).is_err());
    }

    #[test]
    fn episodes_stale_cache_is_refreshed_from_the_api() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = serve_once(EPISODES_JSON);
        let _env = EnvGuard::set(dir.path(), &base);
        seed_cache(dir.path(), 17861, &dark_episodes(), 0);
        let before = now_secs();

        let fetched = episodes(17861).expect("fetch succeeds");
        assert_eq!(
            fetched,
            vec![
                ep_art(1, 1, Some("Pilot"), None, None, Some("2013-06-24")),
                ep_art(1, 2, Some("The Fire"), None, None, Some("2013-07-01")),
                ep_art(1, 3, Some("Manhunt"), None, None, Some("2013-07-08")),
            ]
        );

        // The cache now holds the fetched list, stamped fresh.
        let path = episodes_cache_path(17861, Some(dir.path().to_path_buf()));
        let cached = load_episode_cache(&path).expect("cache rewritten");
        assert_eq!(cached.episodes, fetched);
        assert!(cached.fetched_at >= before && cache_fresh(cached.fetched_at, now_secs()));
    }

    #[test]
    fn episodes_empty_api_list_is_returned_uncached() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base = serve_once("[]");
        let _env = EnvGuard::set(dir.path(), &base);

        assert_eq!(episodes(17861).expect("empty list is Ok"), Vec::new());
        let path = episodes_cache_path(17861, Some(dir.path().to_path_buf()));
        assert!(
            !path.exists(),
            "empty lists must not be pinned in the cache"
        );
    }

    proptest::proptest! {
        #[test]
        fn next_after_is_the_smallest_listed_episode_after_the_input(
            pairs in prop::collection::vec((0u32..4, 0u32..6), 0..20),
            input in (0u32..4, 0u32..6),
        ) {
            let mut episodes: Vec<EpisodeInfo> = pairs
                .iter()
                .map(|&(season, episode)| ep(season, episode, None))
                .collect();
            episodes.sort_by_key(|entry| (entry.season, entry.episode));
            episodes.dedup_by_key(|entry| (entry.season, entry.episode));

            let result = next_after(&episodes, input.0, input.1);
            // Ground truth: first listed episode strictly after the input.
            let expected = episodes
                .iter()
                .map(|entry| (entry.season, entry.episode))
                .find(|candidate| *candidate > input);
            prop_assert_eq!(result, expected);
            if let Some(next) = result {
                prop_assert!(next > input);
                prop_assert!(episodes.iter().any(|entry| (entry.season, entry.episode) == next));
            }
            // Lookup helpers agree and never panic on generated lists.
            let _ = episode_title(&episodes, input.0, input.1);
            let _ = season_episode_count(&episodes, input.0);
        }

        #[test]
        fn parsers_never_panic_on_arbitrary_text(text in ".*") {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                let _ = parse_show_search(&value);
                let _ = parse_episodes(&value);
            }
        }
    }
}
