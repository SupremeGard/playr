//! TMDB metadata client (movies / TV), with no fake data.
//!
//! The API key comes from the persisted Settings value first, else the
//! environment (`TMDB_API_KEY`, falling back to `PLAYR_TMDB_API_KEY`); the
//! resolved key is cached in-process (see the cache notes at `api_key`).
//! When neither is set every network function is a
//! no-op: [`search`], [`trending`] and [`popular`] return an empty vector
//! and [`details`] returns `None`. Callers must render that as "no
//! metadata configured", never substitute placeholder titles.
//!
//! Successful TMDB responses are cached in memory (see the TTL-cache
//! notes at `LIST_TTL`): list results for `LIST_TTL`, details for
//! `DETAILS_TTL`, serving the stale entry when a refetch fails.
//!
//! All network functions are blocking; run them on a background executor.
//! Failures (transport, HTTP status, malformed JSON) are logged at
//! `debug!` and collapse to empty/`None` — they never panic and never
//! fabricate a result.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use tracing::debug;

use super::ProfileContext;
use crate::search::{get_text, percent_encode, shared_agent};

/// TMDB API base for v3 endpoints.
const API_BASE: &str = "https://api.themoviedb.org/3";
/// Poster image base (w500).
const POSTER_BASE: &str = "https://image.tmdb.org/t/p/w500";
/// Backdrop image base (w780).
const BACKDROP_BASE: &str = "https://image.tmdb.org/t/p/w780";
/// Maximum number of top-billed cast names kept on a [`TmdbTitle`].
const MAX_CAST_NAMES: usize = 10;

// ---------------------------------------------------------------------------
// DTO
// ---------------------------------------------------------------------------

/// One TMDB movie or TV title as the UI sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbTitle {
    /// TMDB id (unique within `media_type`).
    pub id: i64,
    /// `movie` or `tv` (the `series` alias is normalised to `tv`).
    pub media_type: String,
    /// Display title (`title` for movies, `name` for TV).
    pub title: String,
    /// Release / first-air year, when TMDB reports a usable date.
    pub year: Option<i64>,
    /// Synopsis, empty when TMDB has none.
    pub overview: String,
    /// Absolute poster URL (w500), `None` when TMDB has no poster path.
    pub poster_url: Option<String>,
    /// Absolute backdrop URL (w780), `None` when TMDB has no backdrop path.
    pub backdrop_url: Option<String>,
    /// `vote_average`, or `0.0` when absent.
    pub rating: f64,
    /// TMDB genre ids (see [`genre_name`]).
    pub genre_ids: Vec<i64>,
    /// Top-billed cast names (up to 10), empty when unknown.
    pub cast: Vec<String>,
}

/// One page of a TMDB list response (issue #37): the parsed titles plus
/// the server-reported paging fields. `page`/`total_pages` are TMDB's
/// 1-based values; when the payload omits them, `page` defaults to 1 and
/// `total_pages` to that page, so [`TmdbPage::has_next`] is false rather
/// than paging blindly. Titles are already adult-filtered at parse time
/// ([`parse_title`] rejects `adult == true`).
#[derive(Debug, Clone, PartialEq)]
pub struct TmdbPage {
    /// Parsed (non-adult) titles on this page, in server order.
    pub titles: Vec<TmdbTitle>,
    /// 1-based page number this payload reports (1 when absent).
    pub page: u32,
    /// Total pages the server reports for this list (the fetched page
    /// when absent).
    pub total_pages: u32,
}

impl TmdbPage {
    /// Whether a further page exists after this one.
    #[must_use]
    pub const fn has_next(&self) -> bool {
        self.page < self.total_pages
    }
}

// ---------------------------------------------------------------------------
// Pure parsing (unit-testable, no network)
// ---------------------------------------------------------------------------

/// Normalise a caller-supplied media type to TMDB's `movie` / `tv`.
///
/// Accepts `movie`, `tv` and the UI's `series` alias (case-insensitive,
/// surrounding whitespace ignored). Anything else is `None`.
fn normalize_media_type(media_type: &str) -> Option<&'static str> {
    match media_type.trim().to_ascii_lowercase().as_str() {
        "movie" => Some("movie"),
        "tv" | "series" => Some("tv"),
        _ => None,
    }
}

/// Integer id from a JSON value (`id` / genre ids arrive as numbers,
/// occasionally as unsigned or numeric strings in fixtures).
fn json_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|number| i64::try_from(number).ok()))
        .or_else(|| {
            value
                .as_str()
                .and_then(|text| text.trim().parse::<i64>().ok())
        })
}

/// First non-empty string among `value[key]` for `keys`, in order.
fn first_non_empty_str<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .filter_map(|key| value.get(*key))
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|text| !text.is_empty())
}

/// Join an image base with a TMDB image path (`/abc.jpg`); `None` when the
/// path is absent, null, or empty.
fn image_url(path: Option<&Value>, base: &str) -> Option<String> {
    let path = path.and_then(Value::as_str)?.trim();
    if path.is_empty() {
        return None;
    }
    if path.starts_with('/') {
        Some(format!("{base}{path}"))
    } else {
        Some(format!("{base}/{path}"))
    }
}

/// Release year from the leading `YYYY` of a TMDB date field.
fn parse_year(value: &Value, media_type: &str) -> Option<i64> {
    let keys: [&str; 2] = if media_type == "tv" {
        ["first_air_date", "release_date"]
    } else {
        ["release_date", "first_air_date"]
    };
    for key in keys {
        let Some(text) = value.get(key).and_then(Value::as_str) else {
            continue;
        };
        let prefix: String = text.trim().chars().take(4).collect();
        if prefix.chars().count() == 4 && prefix.chars().all(|ch| ch.is_ascii_digit()) {
            if let Ok(year) = prefix.parse::<i64>() {
                return Some(year);
            }
        }
    }
    None
}

/// Genre ids from `genre_ids` (search/trending), falling back to the
/// `genres[].id` objects a details payload carries.
fn parse_genre_ids(value: &Value) -> Vec<i64> {
    let mut ids: Vec<i64> = value
        .get("genre_ids")
        .and_then(Value::as_array)
        .map_or_default(|items| items.iter().filter_map(json_i64).collect());
    if ids.is_empty() {
        if let Some(genres) = value.get("genres").and_then(Value::as_array) {
            ids = genres
                .iter()
                .filter_map(|genre| genre.get("id"))
                .filter_map(json_i64)
                .collect();
        }
    }
    ids
}

/// Top-billed cast names from a details payload's `credits.cast[]`, sorted
/// by `order` ascending (entries without an `order` go last, keeping their
/// relative order), capped at [`MAX_CAST_NAMES`]. Entries without a
/// non-empty `name` are skipped; a payload with no usable credits yields an
/// empty vec.
fn parse_cast(value: &Value) -> Vec<String> {
    let Some(entries) = value
        .get("credits")
        .and_then(|credits| credits.get("cast"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut cast: Vec<(Option<i64>, String)> = entries
        .iter()
        .filter_map(|entry| {
            let name = entry.get("name").and_then(Value::as_str)?.trim();
            if name.is_empty() {
                return None;
            }
            Some((entry.get("order").and_then(json_i64), name.to_string()))
        })
        .collect();
    // `sort_by_key` is stable, so equal keys (including two missing
    // orders) keep their payload order.
    cast.sort_by_key(|(order, _name)| (order.is_none(), *order));
    cast.truncate(MAX_CAST_NAMES);
    cast.into_iter().map(|(_order, name)| name).collect()
}

/// Parse one TMDB movie/TV JSON object into a [`TmdbTitle`]. Pure: no
/// network, no environment.
///
/// `media_type` is the caller's media type (`movie`, `tv`, or the alias
/// `series`); when it is unrecognised, a `media_type` field on the payload
/// itself (trending `all` results) is honoured. Returns `None` when there
/// is no usable id, no display title, or no recognisable media type.
///
/// Adult blocking is strict: a payload with `adult == true` is rejected
/// (`None`) here, whatever the caller asked for (see
/// `crate::moderation`); a missing or `false` flag parses normally.
///
/// Field rules: title from `title`/`name` (plus `original_*` fallbacks),
/// year from the leading digits of `release_date` / `first_air_date`,
/// `rating` from `vote_average` (`0.0` when absent), poster/backdrop URLs
/// prefixed with the w500/w780 image bases (`None` on a null path), genre
/// ids from `genre_ids` or a details payload's `genres[].id`, and cast
/// names from a details payload's `credits.cast[]` (empty when absent).
#[must_use]
pub fn parse_title(value: &Value, media_type: &str) -> Option<TmdbTitle> {
    // Strict moderation: TMDB's own adult flag is authoritative here.
    if value.get("adult").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let kind = normalize_media_type(media_type).or_else(|| {
        value
            .get("media_type")
            .and_then(Value::as_str)
            .and_then(normalize_media_type)
    })?;
    let id = json_i64(value.get("id")?)?;
    let title_keys: [&str; 4] = if kind == "tv" {
        ["name", "title", "original_name", "original_title"]
    } else {
        ["title", "name", "original_title", "original_name"]
    };
    let title = first_non_empty_str(value, &title_keys)?.to_string();
    Some(TmdbTitle {
        id,
        media_type: kind.to_string(),
        title,
        year: parse_year(value, kind),
        overview: value
            .get("overview")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        poster_url: image_url(value.get("poster_path"), POSTER_BASE),
        backdrop_url: image_url(value.get("backdrop_path"), BACKDROP_BASE),
        rating: value
            .get("vote_average")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        genre_ids: parse_genre_ids(value),
        cast: parse_cast(value),
    })
}

/// TMDB pages are 1-based; clamp a caller-supplied 0 to the first page.
const fn normalize_page(page: u32) -> u32 {
    if page == 0 {
        1
    } else {
        page
    }
}

/// Parse a TMDB list payload into one [`TmdbPage`]: titles via
/// [`parse_results`] (adult-filtered), `page`/`total_pages` from the
/// payload when present. Missing/invalid `page` defaults to 1 and
/// missing/invalid `total_pages` defaults to the page itself, so
/// pagination stops instead of looping on an unpaged payload. Pure.
fn parse_page(value: &Value, media_type: &str) -> TmdbPage {
    let page = value
        .get("page")
        .and_then(json_i64)
        .and_then(|page| u32::try_from(page).ok())
        .map_or(1, normalize_page);
    let total_pages = value
        .get("total_pages")
        .and_then(json_i64)
        .and_then(|total| u32::try_from(total).ok())
        .filter(|total| *total >= page)
        .unwrap_or(page);
    TmdbPage {
        titles: parse_results(value, media_type),
        page,
        total_pages,
    }
}

/// Parse a `/search/person` payload (issue #64): every person's
/// `known_for` titles, flattened in payload order and deduplicated by
/// (media type, id). Each title goes through [`parse_title`] with an
/// unrecognised caller media type, so its media type comes from the
/// payload itself — and the parse-time adult rejection applies to
/// person results exactly as to title search. Pure.
fn parse_person_results(value: &Value) -> Vec<TmdbTitle> {
    let mut titles: Vec<TmdbTitle> = Vec::new();
    let Some(people) = value.get("results").and_then(Value::as_array) else {
        return titles;
    };
    for person in people {
        let Some(known_for) = person.get("known_for").and_then(Value::as_array) else {
            continue;
        };
        for item in known_for {
            let Some(title) = parse_title(item, "") else {
                continue;
            };
            if !titles
                .iter()
                .any(|kept| kept.media_type == title.media_type && kept.id == title.id)
            {
                titles.push(title);
            }
        }
    }
    titles
}

/// Parse a TMDB list payload (`results` array) into titles.
fn parse_results(value: &Value, media_type: &str) -> Vec<TmdbTitle> {
    value
        .get("results")
        .and_then(Value::as_array)
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(|item| parse_title(item, media_type))
                .collect()
        })
}

// ---------------------------------------------------------------------------
// Genres
// ---------------------------------------------------------------------------

/// Display name for a TMDB genre id, or `None` when unknown.
///
/// `media_type` (`movie` / `tv` / `series`) prefers the type-specific table
/// for ids whose name differs by type; the combined movie+TV table is the
/// fallback, so an id valid in either catalogue resolves. Unknown ids —
/// including an unrecognised `media_type` with an unknown id — are `None`.
#[must_use]
pub fn genre_name(id: i64, media_type: &str) -> Option<&'static str> {
    let kind = normalize_media_type(media_type);
    match (kind, id) {
        // Ids whose TMDB name exists only in one catalogue.
        (Some("tv"), 10759) => Some("Action & Adventure"),
        (Some("tv"), 10765) => Some("Sci-Fi & Fantasy"),
        (Some("tv"), 10768) => Some("War & Politics"),
        (Some("movie"), 878) => Some("Science Fiction"),
        (Some("movie"), 10770) => Some("TV Movie"),
        _ => combined_genre_name(id),
    }
}

/// Combined TMDB genre table (movie ids and TV ids; shared ids carry the
/// same name in both catalogues).
const fn combined_genre_name(id: i64) -> Option<&'static str> {
    Some(match id {
        28 => "Action",
        12 => "Adventure",
        16 => "Animation",
        35 => "Comedy",
        80 => "Crime",
        99 => "Documentary",
        18 => "Drama",
        10751 => "Family",
        14 => "Fantasy",
        36 => "History",
        27 => "Horror",
        10762 => "Kids",
        10402 => "Music",
        9648 => "Mystery",
        10763 => "News",
        10764 => "Reality",
        10749 => "Romance",
        10766 => "Soap",
        10767 => "Talk",
        53 => "Thriller",
        37 => "Western",
        10752 => "War",
        // Type-specific ids, reachable regardless of the caller's type.
        878 => "Science Fiction",
        10759 => "Action & Adventure",
        10765 => "Sci-Fi & Fantasy",
        10768 => "War & Politics",
        10770 => "TV Movie",
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Network (blocking: call from a background executor)
// ---------------------------------------------------------------------------

/// Whether a TMDB API key is configured (Settings or env, no network;
/// resolves through the cached key, so this is a memory read after the
/// first call).
///
/// Lets the UI distinguish "TMDB not configured" (hide TMDB sections,
/// show a hint) from "configured but no results".
#[must_use]
pub fn has_api_key(ctx: &ProfileContext) -> bool {
    api_key(ctx).is_some()
}

/// Resolve the effective TMDB key: the Settings value wins over the
/// environment (UI settings are authoritative, as with playback), blank
/// counts as unset. Pure.
fn resolve_api_key(configured: Option<&String>, env: Option<String>) -> Option<String> {
    let pick = |value: &str| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    configured
        .and_then(|value| pick(value))
        .or_else(|| env.and_then(|value| pick(&value)))
}

/// [`resolve_api_key`] over the two env vars named explicitly, so the
/// full precedence is pure-testable: settings, then `TMDB_API_KEY`, then
/// `PLAYR_TMDB_API_KEY`. The env vars are coalesced by *presence* (as
/// before this cache): a present-but-blank `TMDB_API_KEY` is the env
/// value and does not fall through to `PLAYR_TMDB_API_KEY`, while a
/// blank settings value does fall through to the environment.
fn resolve_api_key_from(
    configured: Option<&String>,
    env_tmdb: Option<String>,
    env_playr: Option<String>,
) -> Option<String> {
    resolve_api_key(configured, env_tmdb.or(env_playr))
}

/// In-process cache of the *resolved* TMDB key, keyed by profile slug.
///
/// `Unresolved` means unpopulated; `Resolved { key: None, .. }` is a
/// cached "no key" so repeated calls for the same slug never re-read
/// the settings file or environment. A request for a different slug
/// than the cached one reloads (each profile's settings file carries
/// its own key; the boot ctx is process-stable, so in the app the
/// slug never flips mid-session — the slug keying keeps the cache
/// correct if it ever does, e.g. across tests). The lock is held
/// across the single-flight load on a miss only: that makes a
/// concurrent invalidation either happen before the load (the load
/// then re-reads fresh state) or after the store (clearing it), so a
/// stale store can never overwrite an invalidation. The lock is held
/// only for that load itself on a miss — a cache hit drops it without
/// any IO, and no network work happens under it. A poisoned lock is
/// recovered rather than panicking — callers here never panic on
/// failure.
#[derive(Debug, Default)]
enum CachedKey {
    #[default]
    Unresolved,
    Resolved {
        /// Slug the key was resolved for (`None` = default profile).
        slug: Option<String>,
        /// The resolved key (`None` = no key configured).
        key: Option<String>,
    },
}

#[derive(Debug, Default)]
struct ApiKeyCache {
    resolved: std::sync::Mutex<CachedKey>,
}

impl ApiKeyCache {
    fn get_or_load_for(
        &self,
        slug: Option<&str>,
        load: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        let mut slot = self
            .resolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let CachedKey::Resolved {
            slug: cached_slug,
            key,
        } = &*slot
        {
            if cached_slug.as_deref() == slug {
                return key.clone();
            }
        }
        let resolved = load();
        *slot = CachedKey::Resolved {
            slug: slug.map(ToOwned::to_owned),
            key: resolved.clone(),
        };
        resolved
    }

    fn invalidate(&self) {
        let mut slot = self
            .resolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = CachedKey::Unresolved;
    }
}

/// The process-wide resolved-key cache, created on first use.
static API_KEY_CACHE: std::sync::OnceLock<ApiKeyCache> = std::sync::OnceLock::new();

fn api_key_cache() -> &'static ApiKeyCache {
    API_KEY_CACHE.get_or_init(ApiKeyCache::default)
}

/// Drop the cached resolved TMDB key so the next [`api_key`] re-reads
/// the settings file and environment. Called by
/// `settings_service::save` after a successful persist.
///
/// Caveat (mirroring the `OnceLock` note in `crate::moderation`):
/// hand-edits to `vistora-settings.json` and environment changes are
/// *not* seen until settings are next saved through the app or the
/// process restarts — restart to reload them, which is acceptable for
/// a desktop app.
pub(crate) fn invalidate_api_key_cache() {
    api_key_cache().invalidate();
    // The TTL caches hold data fetched with the previous key, so a
    // settings save clears them too (the per-entry key fingerprint in
    // [`key_fingerprint`] additionally guards every entry, in case the
    // resolved key changes without this hook).
    list_cache().invalidate();
    details_cache().invalidate();
}

/// Resolve the key from disk + environment (the cache-miss path only):
/// the persisted Settings value first, else `TMDB_API_KEY` / falling
/// back to `PLAYR_TMDB_API_KEY`.
fn load_resolved_api_key(ctx: &ProfileContext) -> Option<String> {
    let configured = crate::vistora::services::settings_service::load(ctx).tmdb_api_key;
    let env_tmdb = std::env::var("TMDB_API_KEY").ok();
    let env_playr = std::env::var("PLAYR_TMDB_API_KEY").ok();
    resolve_api_key_from(configured.as_ref(), env_tmdb, env_playr)
}

/// TMDB API key for `ctx`'s profile: the cached resolved key (see
/// [`ApiKeyCache`], slug-keyed); repeated calls for the same slug are
/// pure memory reads and never re-read the settings file.
fn api_key(ctx: &ProfileContext) -> Option<String> {
    api_key_cache().get_or_load_for(ctx.slug(), || load_resolved_api_key(ctx))
}

/// Append the (percent-encoded) API key to `url`, choosing `?` or `&`
/// separator depending on whether `url` already carries a query string.
fn with_api_key(url: &str, key: &str) -> String {
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}api_key={}", percent_encode(key, false))
}

/// Replacement text for a redacted `api_key` value in log output.
const REDACTED: &str = "REDACTED";

/// Percent-decode `text` (`%XX` bytes, lossy UTF-8); invalid escapes are
/// left as-is. Used only to recognise an `api_key` parameter name in its
/// encoded spellings — never on the secret value itself.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex_value = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let decoded = if bytes[index] == b'%' && index + 2 < bytes.len() {
            match (hex_value(bytes[index + 1]), hex_value(bytes[index + 2])) {
                (Some(high), Some(low)) => Some(high << 4 | low),
                _ => None,
            }
        } else {
            None
        };
        if let Some(byte) = decoded {
            out.push(byte);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether a raw query parameter name spells `api_key` (percent-decoded,
/// case-insensitive — defensive: TMDB only ever sends the literal name).
fn is_api_key_name(raw_name: &str) -> bool {
    percent_decode(raw_name).eq_ignore_ascii_case("api_key")
}

/// Copy of `url` with the value of every `api_key` query parameter
/// replaced by [`REDACTED`]; everything else (path, other parameters and
/// their order/encoding, fragment) is preserved byte-for-byte, and a URL
/// without an `api_key` parameter is returned unchanged. Pure.
///
/// This is the only form in which a keyed TMDB request URL may reach a
/// log line: the raw URL carries the credential as `?api_key=...`.
fn redact_api_key(url: &str) -> String {
    // The query string is the span between the first `?` and any `#`
    // fragment; a `?` inside the fragment is not a query.
    let fragment_at = url.find('#').unwrap_or(url.len());
    let Some(query_at) = url[..fragment_at].find('?') else {
        return url.to_string();
    };
    let (head, rest) = url.split_at(query_at + 1);
    let (query, fragment) = rest.split_at(rest.find('#').unwrap_or(rest.len()));
    let mut redacted = String::with_capacity(url.len());
    redacted.push_str(head);
    for (index, segment) in query.split('&').enumerate() {
        if index > 0 {
            redacted.push('&');
        }
        let name = segment.split('=').next().unwrap_or_default();
        if is_api_key_name(name) {
            redacted.push_str("api_key=");
            redacted.push_str(REDACTED);
        } else {
            redacted.push_str(segment);
        }
    }
    redacted.push_str(fragment);
    redacted
}

/// Copy of free `text` (typically an error's `Display`) with the value of
/// every `api_key=` assignment replaced by [`REDACTED`].
///
/// Needed because [`crate::search::get_text`] embeds the raw request URL
/// in its error detail, so logging `%error` verbatim would leak the key
/// even with the `url` log field redacted. A value runs until the next
/// `&`, whitespace, quote, or similar delimiter, so surrounding prose
/// and following parameters survive; text without an `api_key=`
/// assignment is returned unchanged. Pure.
fn redact_api_key_in_text(text: &str) -> String {
    const fn is_delimiter(byte: u8) -> bool {
        matches!(
            byte,
            b'&' | b' '
                | b'\t'
                | b'\r'
                | b'\n'
                | b'\''
                | b'"'
                | b'<'
                | b'>'
                | b'`'
                | b','
                | b';'
                | b')'
                | b']'
                | b'}'
        )
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied_up_to = 0;
    let mut search_from = 0;
    while let Some(relative) = text[search_from..].find('=') {
        let eq = search_from + relative;
        // Parameter name: back to the preceding delimiter (a `?`/`&`
        // starting a parameter, whitespace before `name=...` in prose,
        // a quote/bracket, or the start of the text). A literal `=`
        // inside the token (e.g. `other=api_key=...`) keeps the token
        // from matching, mirroring query parsing.
        let mut start = eq;
        while start > 0 && !is_delimiter(bytes[start - 1]) && bytes[start - 1] != b'?' {
            start -= 1;
        }
        if start < copied_up_to || !is_api_key_name(&text[start..eq]) {
            search_from = eq + 1;
            continue;
        }
        let value_start = eq + 1;
        let mut value_end = value_start;
        while value_end < bytes.len() && !is_delimiter(bytes[value_end]) {
            value_end += 1;
        }
        out.push_str(&text[copied_up_to..=eq]);
        out.push_str(REDACTED);
        copied_up_to = value_end;
        search_from = value_end;
    }
    out.push_str(&text[copied_up_to..]);
    out
}

/// GET `url` as JSON via `crate::search::get_text` (30 s timeout, shared
/// user agent, 10 MiB cap — the same failure shape as every search engine).
/// Any failure is logged at `debug!` and becomes `None`.
///
/// `url` carries the TMDB key (`?api_key=...`), and `get_text` embeds the
/// raw URL in its error detail, so both the `url` field and the error
/// text are logged only in redacted form ([`redact_api_key`] /
/// [`redact_api_key_in_text`]).
fn get_json(url: &str) -> Option<Value> {
    let text = match get_text(url) {
        Ok(text) => text,
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: TMDB request failed"
            );
            return None;
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: TMDB response was not JSON"
            );
            None
        }
    }
}

// ---------------------------------------------------------------------------
// In-memory TTL cache (search / trending / popular / details)
// ---------------------------------------------------------------------------
//
// Mirrors the TVMaze disk cache's freshness policy
// (`crate::tvmaze`: fresh entry served without network; a failed refetch
// serves the stale entry; no entry + failure propagates the failure) but
// in memory only and with TMDB-appropriate TTLs — a persistent disk cache
// is a later slice. Entries live only for the process lifetime, so
// `Instant` (monotonic, no persistence) is the right clock.

/// TTL for list results (search / trending / popular): 15 minutes.
///
/// Trending is "today's" list and popular/search results shift as TMDB
/// ingests ratings and releases, so a quarter-hour keeps on-screen lists
/// current while collapsing the repeated identical requests the UI makes
/// while browsing (home sections, repeated searches).
const LIST_TTL: Duration = Duration::from_mins(15);

/// TTL for a single title's details: 6 hours.
///
/// Acceptable staleness: details carry a title's metadata plus its top-
/// billed cast, which changes at most when a cast/re-credit change lands
/// or a poster is replaced — all rare, and none of it breaks browsing.
/// Six hours keeps a long browsing session off the network for repeat
/// visits to the same title while still refreshing within a day.
const DETAILS_TTL: Duration = Duration::from_hours(6);

/// Maximum entries kept per cache (lists and details separately).
///
/// The map is otherwise unbounded by construction (every distinct search
/// term adds an entry), so this caps growth: inserting into a cache that
/// already holds more than this many entries clears it wholesale first.
/// Crude — a clear loses every entry, including fresh ones — but bounded,
/// simple, and unreachable in normal use (512 distinct searches/details
/// in one process, each entry holding at most a page of titles).
const CACHE_MAX_ENTRIES: usize = 512;

/// Stable, non-secret fingerprint of a resolved API key (FNV-1a 64-bit
/// over its bytes).
///
/// Entries remember the fingerprint of the key they were fetched with; a
/// different resolved key is a miss (and never serves the other key's
/// stale entry), so removing/rotating the key mid-session cannot keep
/// serving TMDB data fetched under the old key. This is a cache-validity
/// tag, not a credential safeguard — collisions only risk serving a
/// cache entry fetched with a different key until its TTL expires, and
/// [`invalidate_api_key_cache`] clearing the caches on settings save is
/// the primary invalidation path. Pure and deterministic (unlike
/// `DefaultHasher`, whose instance keys are not stable by contract).
fn key_fingerprint(key: &str) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Which TMDB request a cache entry answers, mirroring the public
/// functions one-to-one so results never cross between them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum CacheKey {
    Search {
        media_type: &'static str,
        /// The trimmed query, as sent to TMDB.
        query: String,
        /// The single-year filter, when the search carried one (#64).
        year: Option<i64>,
    },
    PersonSearch {
        /// The trimmed person name, as sent to TMDB.
        query: String,
    },
    Trending {
        media_type: &'static str,
        page: u32,
    },
    Popular {
        media_type: &'static str,
        page: u32,
    },
    Details {
        media_type: &'static str,
        id: i64,
    },
}

#[derive(Debug)]
struct CacheEntry<V> {
    fetched_at: Instant,
    fingerprint: u64,
    value: V,
}

/// Process-wide in-memory TTL cache of already-parsed (hence already
/// adult-filtered: [`parse_title`] rejects `adult == true` at parse time,
/// before anything reaches this cache) TMDB results.
///
/// `get` semantics, mirroring `crate::tvmaze`'s disk cache:
///
/// * fresh hit (`now - fetched_at < ttl`, same key fingerprint): served
///   without calling `loader`;
/// * miss or expired: `loader` runs; `Some` replaces the entry (subject
///   to the size cap) and is returned, `None` (the fetch/parse failure
///   shape of [`get_json`]) serves the stale entry when one exists under
///   the same fingerprint, else propagates `None` so callers keep their
///   existing empty/`None` behaviour — and caches nothing, so the next
///   call retries the fetch;
/// * fingerprint mismatch: treated as no entry for both hit and stale.
///
/// Locking mirrors [`ApiKeyCache`] (a `Mutex` behind `OnceLock`, poison
/// recovered via `into_inner`) with one deliberate difference: the lock
/// is *not* held across `loader`. The key cache's load is a quick disk
/// read, single-flight there; these loaders are 30 s network requests,
/// and holding the lock across one would block fresh hits for unrelated
/// keys behind a slow fetch. The cost is that two concurrent misses for
/// the same key may both fetch (last store wins) — wasted work, never
/// wrong data. `loader` must not re-enter this cache.
#[derive(Debug)]
struct TtlCache<V> {
    entries: std::sync::Mutex<HashMap<CacheKey, CacheEntry<V>>>,
    max_entries: usize,
}

impl<V> TtlCache<V> {
    fn new(max_entries: usize) -> Self {
        Self {
            entries: std::sync::Mutex::new(HashMap::new()),
            max_entries,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<CacheKey, CacheEntry<V>>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn invalidate(&self) {
        self.lock().clear();
    }
}

impl<V: Clone> TtlCache<V> {
    fn get(
        &self,
        key: CacheKey,
        now: Instant,
        ttl: Duration,
        fingerprint: u64,
        loader: impl FnOnce() -> Option<V>,
    ) -> Option<V> {
        {
            let entries = self.lock();
            if let Some(entry) = entries.get(&key) {
                if entry.fingerprint == fingerprint
                    && now.saturating_duration_since(entry.fetched_at) < ttl
                {
                    return Some(entry.value.clone());
                }
            }
        }
        // Miss/expired/mismatched: fetch with no lock held (see type docs).
        if let Some(value) = loader() {
            {
                let mut entries = self.lock();
                if entries.len() > self.max_entries {
                    debug!(
                        len = entries.len(),
                        max = self.max_entries,
                        "metadata: TMDB cache exceeded cap; clearing all entries"
                    );
                    entries.clear();
                }
                entries.insert(
                    key,
                    CacheEntry {
                        fetched_at: now,
                        fingerprint,
                        value: value.clone(),
                    },
                );
            }
            Some(value)
        } else {
            // Serve stale (re-read under the lock, so a concurrently
            // stored fresh entry wins over our older snapshot too).
            let stale = {
                let entries = self.lock();
                entries
                    .get(&key)
                    .filter(|entry| entry.fingerprint == fingerprint)
                    .map(|entry| entry.value.clone())
            };
            if stale.is_some() {
                debug!("metadata: TMDB fetch failed; serving stale cached result");
            }
            stale
        }
    }
}

/// The process-wide caches, created on first use. List entries are
/// [`TmdbPage`]s (search wraps its single page as page 1 of 1).
static LIST_CACHE: std::sync::OnceLock<TtlCache<TmdbPage>> = std::sync::OnceLock::new();
static DETAILS_CACHE: std::sync::OnceLock<TtlCache<TmdbTitle>> = std::sync::OnceLock::new();

fn list_cache() -> &'static TtlCache<TmdbPage> {
    LIST_CACHE.get_or_init(|| TtlCache::new(CACHE_MAX_ENTRIES))
}

fn details_cache() -> &'static TtlCache<TmdbTitle> {
    DETAILS_CACHE.get_or_init(|| TtlCache::new(CACHE_MAX_ENTRIES))
}

/// Search TMDB for `query` within `media_type` (`movie` or `tv`; `series`
/// is accepted as an alias for `tv`).
///
/// Blocking network work — call from a background executor. Results are
/// cached in memory for `LIST_TTL`; a failed refetch serves the stale
/// cached list when one exists. Returns an empty vec when no API key is
/// configured, the media type or query is unusable, or the request fails
/// with nothing cached.
#[must_use]
pub fn search(ctx: &ProfileContext, query: &str, media_type: &str) -> Vec<TmdbTitle> {
    search_with_year(ctx, query, media_type, None)
}

/// [`search`] with an optional single-year filter (issue #64): `year`
/// rides TMDB's own year parameter (see `search_url`) and is part of
/// the cache key, so a year-filtered search never serves an unfiltered
/// cache entry. `None` is exactly [`search`].
#[must_use]
pub fn search_with_year(
    ctx: &ProfileContext,
    query: &str,
    media_type: &str,
    year: Option<i64>,
) -> Vec<TmdbTitle> {
    let Some(kind) = normalize_media_type(media_type) else {
        debug!(
            media_type,
            "metadata: ignoring search for unknown media type"
        );
        return Vec::new();
    };
    if query.trim().is_empty() {
        return Vec::new();
    }
    let Some(key) = api_key(ctx) else {
        debug!("metadata: no TMDB API key configured; search skipped");
        return Vec::new();
    };
    let url = search_url(kind, query, year, &key);
    // Cache the parsed (post-adult-filter) list only; a `None` from
    // `get_json` is a fetch failure, so the cache serves any stale entry
    // instead and `unwrap_or_default` keeps the empty-on-failure contract.
    list_cache()
        .get(
            CacheKey::Search {
                media_type: kind,
                query: query.trim().to_string(),
                year,
            },
            Instant::now(),
            LIST_TTL,
            key_fingerprint(&key),
            || {
                get_json(&url).map(|value| TmdbPage {
                    titles: parse_results(&value, kind),
                    page: 1,
                    total_pages: 1,
                })
            },
        )
        .map_or_else(Vec::new, |page| page.titles)
}

/// URL for the title-search endpoint (issue #64): `year` adds TMDB's
/// year filter (`year=` for movies, `first_air_date_year=` for TV)
/// when set, and is omitted entirely otherwise so [`search`] URLs are
/// byte-identical to before. `kind` is the normalised `movie`/`tv`.
/// Pure.
fn search_url(kind: &str, query: &str, year: Option<i64>, key: &str) -> String {
    let mut url = format!(
        "{API_BASE}/search/{kind}?query={}&include_adult=false",
        percent_encode(query.trim(), false)
    );
    if let Some(year) = year {
        let param = if kind == "movie" {
            "year"
        } else {
            "first_air_date_year"
        };
        url.push('&');
        url.push_str(param);
        url.push('=');
        url.push_str(&year.to_string());
    }
    url.push_str("&page=1");
    with_api_key(&url, key)
}

/// URL for the person-search endpoint (issue #64), with the API key
/// appended via [`with_api_key`]. Pure.
fn person_search_url(name: &str, key: &str) -> String {
    let base = format!(
        "{API_BASE}/search/person?query={}&include_adult=false&page=1",
        percent_encode(name.trim(), false)
    );
    with_api_key(&base, key)
}

/// Search TMDB people by name and return their `known_for` titles
/// (issue #64), flattened via `parse_person_results` (adult-filtered
/// at parse time, like every other TMDB path).
///
/// Blocking network work — call from a background executor. Cached in
/// the shared list cache for `LIST_TTL` under the person query; a
/// failed refetch serves the stale cached list when one exists.
/// Returns an empty vec when no API key is configured, the name is
/// blank, or the request fails with nothing cached — the honest
/// degradation when TMDB is unavailable (callers surface local hits
/// and title search only).
#[must_use]
pub fn search_person(ctx: &ProfileContext, name: &str) -> Vec<TmdbTitle> {
    if name.trim().is_empty() {
        return Vec::new();
    }
    let Some(key) = api_key(ctx) else {
        debug!("metadata: no TMDB API key configured; person search skipped");
        return Vec::new();
    };
    let url = person_search_url(name, &key);
    list_cache()
        .get(
            CacheKey::PersonSearch {
                query: name.trim().to_string(),
            },
            Instant::now(),
            LIST_TTL,
            key_fingerprint(&key),
            || {
                get_json(&url).map(|value| TmdbPage {
                    titles: parse_person_results(&value),
                    page: 1,
                    total_pages: 1,
                })
            },
        )
        .map_or_else(Vec::new, |page| page.titles)
}

/// URL for the trending endpoint for an already-normalised `kind`
/// (`movie` / `tv`) and 1-based `page`, with the API key appended via
/// [`with_api_key`]. Pure.
fn trending_url(kind: &str, key: &str, page: u32) -> String {
    let base = format!(
        "{API_BASE}/trending/{kind}/day?page={}",
        normalize_page(page)
    );
    with_api_key(&base, key)
}

/// Today's trending titles, page 1 (the historical Home behaviour).
/// See [`trending_page`].
#[must_use]
pub fn trending(ctx: &ProfileContext, media_type: &str) -> Vec<TmdbTitle> {
    trending_page(ctx, media_type, 1).map_or_else(Vec::new, |page| page.titles)
}

/// One 1-based page of today's trending titles for `media_type`
/// (`movie` or `tv`; `series` is accepted as an alias for `tv`; `page`
/// 0 clamps to 1), with the server-reported `total_pages`.
///
/// Blocking network work — call from a background executor. Cached per
/// (media type, page) for `LIST_TTL`; a failed refetch serves the
/// stale cached page when one exists. Returns `None` — distinct from a
/// genuinely empty page — when no API key is configured, the media type
/// is unusable, or the request fails with nothing cached, so callers
/// doing "load more" can keep their existing items and offer a retry.
#[must_use]
pub fn trending_page(ctx: &ProfileContext, media_type: &str, page: u32) -> Option<TmdbPage> {
    let Some(kind) = normalize_media_type(media_type) else {
        debug!(
            media_type,
            "metadata: ignoring trending for unknown media type"
        );
        return None;
    };
    let Some(key) = api_key(ctx) else {
        debug!("metadata: no TMDB API key configured; trending skipped");
        return None;
    };
    let page = normalize_page(page);
    let url = trending_url(kind, &key, page);
    list_cache().get(
        CacheKey::Trending {
            media_type: kind,
            page,
        },
        Instant::now(),
        LIST_TTL,
        key_fingerprint(&key),
        || get_json(&url).map(|value| parse_page(&value, kind)),
    )
}

/// URL for the popular-titles endpoint for an already-normalised `kind`
/// (`movie` / `tv`) and 1-based `page`, with the API key appended via
/// [`with_api_key`]. Pure.
fn popular_url(kind: &str, key: &str, page: u32) -> String {
    let base = format!("{API_BASE}/{kind}/popular?page={}", normalize_page(page));
    with_api_key(&base, key)
}

/// Popular titles, page 1 (the historical Home behaviour).
/// See [`popular_page`].
#[must_use]
pub fn popular(ctx: &ProfileContext, media_type: &str) -> Vec<TmdbTitle> {
    popular_page(ctx, media_type, 1).map_or_else(Vec::new, |page| page.titles)
}

/// One 1-based page of popular titles for `media_type` (`movie` or
/// `tv`; `series` is accepted as an alias for `tv`; `page` 0 clamps to
/// 1), with the server-reported `total_pages`.
///
/// Blocking network work — call from a background executor. Cached per
/// (media type, page) for `LIST_TTL`; a failed refetch serves the
/// stale cached page when one exists. Returns `None` — distinct from a
/// genuinely empty page — when no API key is configured, the media type
/// is unusable, or the request fails with nothing cached, so callers
/// doing "load more" can keep their existing items and offer a retry.
#[must_use]
pub fn popular_page(ctx: &ProfileContext, media_type: &str, page: u32) -> Option<TmdbPage> {
    let Some(kind) = normalize_media_type(media_type) else {
        debug!(
            media_type,
            "metadata: ignoring popular for unknown media type"
        );
        return None;
    };
    let Some(key) = api_key(ctx) else {
        debug!("metadata: no TMDB API key configured; popular skipped");
        return None;
    };
    let page = normalize_page(page);
    let url = popular_url(kind, &key, page);
    list_cache().get(
        CacheKey::Popular {
            media_type: kind,
            page,
        },
        Instant::now(),
        LIST_TTL,
        key_fingerprint(&key),
        || get_json(&url).map(|value| parse_page(&value, kind)),
    )
}

/// Full details for one title (`media_type` as in [`search`], `id` is the
/// TMDB id). Genre ids come from the details payload's `genres[].id`, and
/// cast names from its `credits.cast[]` (requested via
/// `append_to_response=credits`).
///
/// Blocking network work — call from a background executor. Cached for
/// `DETAILS_TTL`; a failed refetch serves the stale cached details when
/// one exists. Returns `None` when no API key is configured, the media
/// type is unusable, the payload has no usable (non-adult) title, or the
/// request fails with nothing cached.
#[must_use]
pub fn details(ctx: &ProfileContext, media_type: &str, id: i64) -> Option<TmdbTitle> {
    let kind = normalize_media_type(media_type)?;
    let key = api_key(ctx)?;
    // The `?` here means `with_api_key` appends with `&`, keeping exactly
    // one `?` separator in the final URL.
    let base = format!("{API_BASE}/{kind}/{id}?append_to_response=credits");
    let url = with_api_key(&base, &key);
    // Only a successfully parsed (post-adult-filter) title is cached; a
    // fetch failure — or an unparseable/adult payload — is a loader
    // `None`, so any stale entry is served instead of propagating.
    details_cache().get(
        CacheKey::Details {
            media_type: kind,
            id,
        },
        Instant::now(),
        DETAILS_TTL,
        key_fingerprint(&key),
        || get_json(&url).and_then(|value| parse_title(&value, kind)),
    )
}

// ---------------------------------------------------------------------------
// Wikipedia artwork fallback (no API key required)
// ---------------------------------------------------------------------------

/// Spaceless comparison key for title matching ("Spider-Man" == "Spiderman").
fn compact_title_key(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for ch in title.chars() {
        if ch == '\'' || ch == '’' {
            continue;
        }
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        }
    }
    out
}

/// Page titles from a Wikipedia `list=search` payload, in rank order. Pure.
fn parse_wikipedia_titles(value: &Value) -> Vec<String> {
    value
        .get("query")
        .and_then(|query| query.get("search"))
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |rows| {
            rows.iter()
                .filter_map(|row| row.get("title").and_then(Value::as_str))
                .map(ToString::to_string)
                .collect()
        })
}

/// Best page title for `want_title`: first exact compact match, else the
/// top search hit whose compact title overlaps the query, else the first
/// hit. Pure.
fn pick_wikipedia_title(titles: &[String], want_title: &str) -> Option<String> {
    let want = compact_title_key(want_title);
    titles
        .iter()
        .find(|title| compact_title_key(title) == want)
        .or_else(|| {
            titles.iter().find(|title| {
                let key = compact_title_key(title);
                !key.is_empty() && (key.contains(&want) || want.contains(&key))
            })
        })
        .or_else(|| titles.first())
        .cloned()
}

/// Lead-image URL from a Wikipedia `prop=pageimages` payload. Pure.
fn parse_wikipedia_image(value: &Value) -> Option<String> {
    value
        .get("query")?
        .get("pages")?
        .as_object()?
        .values()
        .find_map(|page| {
            page.get("thumbnail")
                .and_then(|thumb| thumb.get("source"))
                .and_then(Value::as_str)
        })
        .map(ToString::to_string)
}

/// GET a Wikipedia API URL as JSON with a descriptive User-Agent.
///
/// Wikimedia's robot policy requires an identifying UA (app name +
/// contact URL); the shared browser UA used by `get_text` gets HTTP 429
/// from `en.wikipedia.org`. Verified live: descriptive UA 200, browser
/// UA 429 (2026-12-12). Any failure becomes `None` (debug-logged).
fn get_wikipedia_json(url: &str) -> Option<Value> {
    const WIKIPEDIA_USER_AGENT: &str = "Vistora/1.9.0 (https://github.com/SupremeGard/playr)";
    // Wikipedia URLs carry no key, but log them through the same
    // redaction as the TMDB paths so no request URL is ever logged raw.
    let mut response = match shared_agent()
        .get(url)
        .header("User-Agent", WIKIPEDIA_USER_AGENT)
        .call()
    {
        Ok(response) => response,
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: Wikipedia request failed"
            );
            return None;
        }
    };
    let bytes = match response
        .body_mut()
        .with_config()
        .limit(2_000_000)
        .read_to_vec()
    {
        Ok(bytes) => bytes,
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: Wikipedia body read failed"
            );
            return None;
        }
    };
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(value) => Some(value),
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: Wikipedia response was not JSON"
            );
            None
        }
    }
}

/// Poster URL from Wikipedia's lead image for `title`, no API key needed.
///
/// Two requests (search, then page image); blocking network work \u2014 call
/// from a background executor. Returns `None` on any failure or when no
/// page/image matches. Images come from `upload.wikimedia.org` via the
/// shared artwork cache when fetched by the caller.
#[must_use]
pub fn wikipedia_poster_url(title: &str, year: Option<i64>, media_type: &str) -> Option<String> {
    let kind = normalize_media_type(media_type)?;
    let qualifier = if kind == "movie" {
        "film"
    } else {
        "television series"
    };
    let term = year.map_or_else(
        || format!("{title} {qualifier}"),
        |year| format!("{title} {year} {qualifier}"),
    );
    let search_url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit=5&format=json",
        percent_encode(&term, false)
    );
    let search = get_wikipedia_json(&search_url)?;
    let page_title = pick_wikipedia_title(&parse_wikipedia_titles(&search), title)?;
    let image_url = format!(
        "https://en.wikipedia.org/w/api.php?action=query&prop=pageimages&piprop=thumbnail&pithumbsize=600&titles={}&format=json",
        percent_encode(&page_title, false)
    );
    let images = get_wikipedia_json(&image_url)?;
    parse_wikipedia_image(&images)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parse_full_movie() {
        let value = json!({
            "id": 27205,
            "title": "Inception",
            "release_date": "2010-07-15",
            "overview": "A thief who steals corporate secrets.",
            "poster_path": "/9gk7adHYeDvHkCSEqAvQNLV5Uge.jpg",
            "backdrop_path": "/s3TBrRGB1iav7gFOCNx3H31MoES.jpg",
            "vote_average": 8.364,
            "genre_ids": [28, 878, 12]
        });
        let parsed = parse_title(&value, "movie").expect("full movie parses");
        assert_eq!(parsed.id, 27205);
        assert_eq!(parsed.media_type, "movie");
        assert_eq!(parsed.title, "Inception");
        assert_eq!(parsed.year, Some(2010));
        assert_eq!(parsed.overview, "A thief who steals corporate secrets.");
        assert_eq!(
            parsed.poster_url.as_deref(),
            Some("https://image.tmdb.org/t/p/w500/9gk7adHYeDvHkCSEqAvQNLV5Uge.jpg")
        );
        assert_eq!(
            parsed.backdrop_url.as_deref(),
            Some("https://image.tmdb.org/t/p/w780/s3TBrRGB1iav7gFOCNx3H31MoES.jpg")
        );
        assert!((parsed.rating - 8.364).abs() < f64::EPSILON);
        assert_eq!(parsed.genre_ids, vec![28, 878, 12]);
    }

    #[test]
    fn parse_tv_uses_name_and_first_air_date() {
        let value = json!({
            "id": 1399,
            "name": "Game of Thrones",
            "first_air_date": "2011-04-17",
            "overview": "",
            "poster_path": null,
            "backdrop_path": "/suopoADq0k8YZr7dQX8bD5J9M8L.jpg",
            "genre_ids": [10765, 18]
        });
        // The `series` alias normalises to `tv`.
        let parsed = parse_title(&value, "series").expect("tv parses");
        assert_eq!(parsed.media_type, "tv");
        assert_eq!(parsed.title, "Game of Thrones");
        assert_eq!(parsed.year, Some(2011));
        assert_eq!(parsed.poster_url, None);
        assert_eq!(
            parsed.backdrop_url.as_deref(),
            Some("https://image.tmdb.org/t/p/w780/suopoADq0k8YZr7dQX8bD5J9M8L.jpg")
        );
        // Absent vote_average defaults to 0.0.
        assert_eq!(parsed.rating, 0.0);
    }

    #[test]
    fn parse_null_images_and_missing_fields_default() {
        let value = json!({
            "id": 42,
            "title": "Minimal",
            "poster_path": null,
            "backdrop_path": null
        });
        let parsed = parse_title(&value, "movie").expect("minimal movie parses");
        assert_eq!(parsed.year, None);
        assert_eq!(parsed.overview, "");
        assert_eq!(parsed.poster_url, None);
        assert_eq!(parsed.backdrop_url, None);
        assert_eq!(parsed.rating, 0.0);
        assert_eq!(parsed.genre_ids.len(), 0);
        assert_eq!(parsed.cast.len(), 0);
    }

    #[test]
    fn parse_rejects_adult_true_but_allows_false_or_missing() {
        // Strict moderation: `adult == true` is dropped outright.
        assert_eq!(
            parse_title(
                &json!({ "id": 7, "title": "Adult Film", "adult": true }),
                "movie"
            ),
            None
        );
        assert_eq!(
            parse_title(
                &json!({ "id": 7, "name": "Adult Show", "adult": true }),
                "tv"
            ),
            None
        );
        // Explicit false and a missing flag both parse normally.
        let parsed = parse_title(
            &json!({ "id": 7, "title": "Clean Film", "adult": false }),
            "movie",
        )
        .expect("adult=false parses");
        assert_eq!(parsed.title, "Clean Film");
        let parsed = parse_title(&json!({ "id": 8, "title": "Flagless Film" }), "movie")
            .expect("missing adult flag parses");
        assert_eq!(parsed.title, "Flagless Film");
        // A non-boolean adult value is not `true`, so it does not reject.
        let parsed = parse_title(
            &json!({ "id": 9, "title": "Odd Flag Film", "adult": "true" }),
            "movie",
        )
        .expect("non-boolean adult flag does not reject");
        assert_eq!(parsed.title, "Odd Flag Film");
        // Trending-style payloads carry the flag too, via their own type.
        assert_eq!(
            parse_title(
                &json!({ "id": 10, "title": "T", "media_type": "movie", "adult": true }),
                "all"
            ),
            None
        );
    }

    #[test]
    fn parse_rejects_missing_id_or_title() {
        assert_eq!(parse_title(&json!({ "title": "No Id" }), "movie"), None);
        assert_eq!(parse_title(&json!({ "id": 7 }), "movie"), None);
        assert_eq!(
            parse_title(&json!({ "id": 7, "title": "  " }), "movie"),
            None
        );
        // Unrecognised media type with no payload media_type to fall back on.
        assert_eq!(
            parse_title(&json!({ "id": 7, "title": "Unknown" }), "book"),
            None
        );
    }

    #[test]
    fn parse_details_genres_objects() {
        let value = json!({
            "id": 603,
            "title": "The Matrix",
            "release_date": "1999-03-31",
            "genres": [{ "id": 28, "name": "Action" }, { "id": 878, "name": "Science Fiction" }]
        });
        let parsed = parse_title(&value, "movie").expect("details payload parses");
        assert_eq!(parsed.genre_ids, vec![28, 878]);
        assert_eq!(parsed.year, Some(1999));
    }

    #[test]
    fn parse_bad_year_is_none_not_panic() {
        let value = json!({ "id": 1, "title": "Dateless", "release_date": "soon" });
        assert_eq!(parse_title(&value, "movie").expect("parses").year, None);
        let empty = json!({ "id": 1, "title": "Dateless", "release_date": "" });
        assert_eq!(parse_title(&empty, "movie").expect("parses").year, None);
    }

    #[test]
    fn parse_cast_sorts_by_order_and_skips_missing_names() {
        let value = json!({
            "id": 603,
            "title": "The Matrix",
            "credits": {
                "cast": [
                    { "name": "Third", "order": 2 },
                    { "order": 0 },
                    { "name": "First", "order": 0 },
                    { "name": "   ", "order": 0 },
                    { "name": "Second", "order": 1 },
                    { "name": "No Order A" },
                    { "name": "No Order B" }
                ]
            }
        });
        let parsed = parse_title(&value, "movie").expect("details payload parses");
        // Ordered entries first by `order`; the two without an `order`
        // keep their relative payload order at the end.
        assert_eq!(
            parsed.cast,
            vec!["First", "Second", "Third", "No Order A", "No Order B"]
        );
    }

    #[test]
    fn parse_cast_caps_at_ten_after_sorting() {
        let cast: Vec<_> = (0..12)
            .rev()
            .map(|order| json!({ "name": format!("Actor {order:02}"), "order": order }))
            .collect();
        let value = json!({
            "id": 1,
            "title": "Ensemble",
            "credits": { "cast": cast }
        });
        let parsed = parse_title(&value, "movie").expect("details payload parses");
        assert_eq!(parsed.cast.len(), 10);
        assert_eq!(
            parsed.cast,
            (0..10)
                .map(|order| format!("Actor {order:02}"))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn parse_cast_missing_credits_is_empty() {
        for value in [
            json!({ "id": 1, "title": "No Credits" }),
            json!({ "id": 1, "title": "No Cast", "credits": {} }),
            json!({ "id": 1, "title": "Null Cast", "credits": { "cast": null } }),
        ] {
            let parsed = parse_title(&value, "movie").expect("payload parses");
            assert_eq!(parsed.cast.len(), 0);
        }
    }

    #[test]
    fn search_url_adds_the_year_filter_per_kind() {
        // Movie: `year=`; TV: `first_air_date_year=`; none: no year param.
        let movie = search_url("movie", "Dune", Some(2021), "KEY");
        assert!(movie.contains("year=2021"), "{movie}");
        assert!(movie.contains("/search/movie?query=Dune"), "{movie}");
        let tv = search_url("tv", "Dune", Some(2021), "KEY");
        assert!(tv.contains("first_air_date_year=2021"), "{tv}");
        assert!(tv.contains("/search/tv?query=Dune"), "{tv}");
        let plain = search_url("movie", "Dune", None, "KEY");
        assert!(!plain.contains("year="), "{plain}");
        assert_eq!(
            plain,
            "https://api.themoviedb.org/3/search/movie?query=Dune&include_adult=false&page=1&api_key=KEY"
        );
    }

    #[test]
    fn person_search_url_builds_expected_endpoint() {
        let url = person_search_url("Timothee Chalamet", "KEY");
        assert!(
            url.starts_with("https://api.themoviedb.org/3/search/person?query=Timothee%20Chalamet"),
            "{url}"
        );
        assert!(url.contains("include_adult=false"), "{url}");
        assert!(url.contains("&api_key=KEY"), "{url}");
    }

    #[test]
    fn parse_person_results_flattens_known_for_and_rejects_adult() {
        // Moderation regression (issue #64): a blocked/adult title in
        // person results must never surface through this path — the
        // same parse-time filter as title search.
        let value = json!({
            "results": [
                {
                    "id": 1_190_668,
                    "name": "Timothee Chalamet",
                    "known_for": [
                        {"id": 693_134, "media_type": "movie", "title": "Dune: Part Two", "release_date": "2024-03-01", "genre_ids": [878, 12]},
                        {"id": 999, "media_type": "movie", "title": "Hot.Porn.Stars.XXX.2023", "adult": true, "release_date": "2023-01-01"},
                        {"id": 693_134, "media_type": "movie", "title": "Dune: Part Two", "release_date": "2024-03-01"}
                    ]
                },
                {
                    "id": 500,
                    "name": "Timothee Chalamet",
                    "known_for": [
                        {"id": 1399, "media_type": "tv", "name": "Call My Agent", "first_air_date": "2015-10-14"}
                    ]
                },
                {"id": 501, "name": "No Known For"}
            ]
        });
        let titles = parse_person_results(&value);
        let names: Vec<&str> = titles.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(names, ["Dune: Part Two", "Call My Agent"]);
        assert!(titles.iter().all(|t| t.title != "Hot.Porn.Stars.XXX.2023"));
        assert_eq!(titles[0].media_type, "movie");
        assert_eq!(titles[1].media_type, "tv");
        assert_eq!(titles[1].year, Some(2015));
    }

    #[test]
    fn parse_person_results_tolerates_junk_payloads() {
        for value in [
            json!({}),
            json!({"results": null}),
            json!({"results": [42, "x"]}),
        ] {
            assert!(parse_person_results(&value).is_empty(), "{value}");
        }
    }

    #[test]
    fn popular_url_builds_expected_endpoint() {
        assert_eq!(
            popular_url("movie", "KEY", 1),
            "https://api.themoviedb.org/3/movie/popular?page=1&api_key=KEY"
        );
        assert_eq!(
            popular_url("tv", "KEY", 1),
            "https://api.themoviedb.org/3/tv/popular?page=1&api_key=KEY"
        );
    }

    #[test]
    fn paged_urls_carry_page_param_and_popular_page1_shape() {
        assert_eq!(
            popular_url("movie", "KEY", 1),
            "https://api.themoviedb.org/3/movie/popular?page=1&api_key=KEY"
        );
        assert_eq!(
            popular_url("tv", "KEY", 3),
            "https://api.themoviedb.org/3/tv/popular?page=3&api_key=KEY"
        );
        assert_eq!(
            trending_url("movie", "KEY", 2),
            "https://api.themoviedb.org/3/trending/movie/day?page=2&api_key=KEY"
        );
        // Page 0 is clamped to TMDB's 1-based first page.
        assert_eq!(
            trending_url("tv", "KEY", 0),
            "https://api.themoviedb.org/3/trending/tv/day?page=1&api_key=KEY"
        );
    }

    #[test]
    fn parse_page_reads_total_pages_and_filters_adult() {
        let value = json!({
            "page": 2,
            "total_pages": 7,
            "total_results": 140,
            "results": [
                { "id": 1, "title": "Keep", "release_date": "2020-01-01" },
                { "id": 2, "title": "Drop", "adult": true }
            ]
        });
        let page = parse_page(&value, "movie");
        assert_eq!(page.page, 2);
        assert_eq!(page.total_pages, 7);
        assert_eq!(page.titles.len(), 1, "adult=true rejected at parse");
        assert_eq!(page.titles[0].title, "Keep");
        assert!(page.has_next());
    }

    #[test]
    fn parse_page_defaults_when_paging_fields_missing() {
        let value = json!({ "results": [{ "id": 1, "title": "Only" }] });
        let page = parse_page(&value, "movie");
        assert_eq!(page.page, 1);
        // Unknown total defaults to the fetched page itself: listing
        // stops instead of paging blindly forever.
        assert_eq!(page.total_pages, 1);
        assert!(!page.has_next());
        let last = TmdbPage {
            titles: Vec::new(),
            page: 3,
            total_pages: 3,
        };
        assert!(!last.has_next());
    }

    #[test]
    fn popular_parse_path_via_parse_results() {
        let value = json!({
            "results": [
                { "id": 1399, "name": "Game of Thrones", "first_air_date": "2011-04-17" },
                { "id": 42, "name": "Second Show", "genre_ids": [18] }
            ]
        });
        // The `series` alias normalises to `tv` on the popular path too.
        let parsed = parse_results(&value, "series");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].media_type, "tv");
        assert_eq!(parsed[0].title, "Game of Thrones");
        assert_eq!(parsed[1].genre_ids, vec![18]);
        assert!(parsed.iter().all(|title| title.cast.is_empty()));
    }

    #[test]
    fn with_api_key_keeps_single_question_mark_for_details_url() {
        let base = "https://api.themoviedb.org/3/movie/603?append_to_response=credits";
        let url = with_api_key(base, "KEY");
        assert_eq!(
            url,
            "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=KEY"
        );
        assert_eq!(url.matches('?').count(), 1);
    }

    #[test]
    fn redact_api_key_table() {
        // Only param.
        assert_eq!(
            redact_api_key("https://api.themoviedb.org/3/movie/popular?api_key=SECRET"),
            "https://api.themoviedb.org/3/movie/popular?api_key=REDACTED"
        );
        // Key in the middle: separators and neighbours preserved.
        assert_eq!(
            redact_api_key(
                "https://api.themoviedb.org/3/search/movie?query=inception&api_key=SECRET&page=1"
            ),
            "https://api.themoviedb.org/3/search/movie?query=inception&api_key=REDACTED&page=1"
        );
        // Key at the end (the details-URL shape).
        assert_eq!(
            redact_api_key(
                "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=SECRET"
            ),
            "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=REDACTED"
        );
        // Empty value, and a bare `api_key` with no `=`.
        assert_eq!(
            redact_api_key("https://x.test/?api_key=&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        assert_eq!(
            redact_api_key("https://x.test/?api_key&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        // Encoded variants: percent-encoded value (incl. encoded `&`/`=`
        // inside it) is replaced whole; percent-encoded / differently
        // cased parameter names still match (defensive redaction).
        assert_eq!(
            redact_api_key("https://x.test/?api_key=ab%2Fcd%3D%26ef&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        assert_eq!(
            redact_api_key("https://x.test/?api%5Fkey=SECRET&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        assert_eq!(
            redact_api_key("https://x.test/?API_KEY=SECRET"),
            "https://x.test/?api_key=REDACTED"
        );
        // Value containing `=` is replaced whole.
        assert_eq!(
            redact_api_key("https://x.test/?api_key=a=b=c&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        // Repeated key params are all redacted.
        assert_eq!(
            redact_api_key("https://x.test/?api_key=ONE&api_key=TWO"),
            "https://x.test/?api_key=REDACTED&api_key=REDACTED"
        );
        // Fragment is preserved and never treated as query.
        assert_eq!(
            redact_api_key("https://x.test/?api_key=SECRET#frag"),
            "https://x.test/?api_key=REDACTED#frag"
        );
        assert_eq!(
            redact_api_key("https://x.test/path#?api_key=SECRET"),
            "https://x.test/path#?api_key=SECRET"
        );
        // No key: unchanged (incl. no query, empty query, other params,
        // and a merely similar param name).
        for url in [
            "https://x.test/path",
            "https://x.test/path?",
            "https://x.test/?query=inception&page=1",
            "https://x.test/?api_key_extra=SECRET&my_api_key=SECRET2",
            "https://x.test/?other=api_key%3DSECRET",
            "",
        ] {
            assert_eq!(redact_api_key(url), url, "input: {url:?}");
        }
    }

    #[test]
    fn redact_api_key_in_text_removes_key_from_error_detail() {
        // `crate::search::get_text` embeds the raw request URL (with the
        // key) in its error detail; logging `%error` verbatim would leak
        // the key even if the `url` field itself were redacted.
        assert_eq!(
            redact_api_key_in_text(
                "request to https://api.themoviedb.org/3/movie/popular?api_key=SECRET failed with HTTP 401"
            ),
            "request to https://api.themoviedb.org/3/movie/popular?api_key=REDACTED failed with HTTP 401"
        );
        // Key in the middle of the embedded URL: following params and
        // prose survive.
        assert_eq!(
            redact_api_key_in_text(
                "request to https://x.test/?a=1&api_key=SECRET&b=2 failed: boom"
            ),
            "request to https://x.test/?a=1&api_key=REDACTED&b=2 failed: boom"
        );
        // Encoded parameter name in free text still matches (its
        // original spelling is preserved; only the value is replaced).
        assert_eq!(
            redact_api_key_in_text("failed ?api%5Fkey=SECRET&page=1 boom"),
            "failed ?api%5Fkey=REDACTED&page=1 boom"
        );
        // No key: unchanged.
        for text in ["request to https://x.test/?a=1 failed", "no url at all", ""] {
            assert_eq!(redact_api_key_in_text(text), text, "input: {text:?}");
        }
    }

    #[test]
    fn resolve_api_key_prefers_settings_then_env_and_skips_blanks() {
        let settings = "settings-key".to_string();
        assert_eq!(
            resolve_api_key(Some(&settings), Some("env-key".to_string())).as_deref(),
            Some("settings-key")
        );
        let blank = "  ".to_string();
        assert_eq!(
            resolve_api_key(Some(&blank), Some("env-key".to_string())).as_deref(),
            Some("env-key")
        );
        assert_eq!(resolve_api_key(None, None), None);
        assert_eq!(resolve_api_key(None, Some("  ".to_string())), None);
        assert_eq!(
            resolve_api_key(None, Some("  env-key  ".to_string())).as_deref(),
            Some("env-key")
        );
    }

    #[test]
    fn resolve_api_key_from_precedence_table() {
        let s = |v: &str| Some(v.to_string());
        // Settings wins over both env vars; blank settings falls through.
        assert_eq!(
            resolve_api_key_from(s("settings").as_ref(), s("tmdb"), s("playr")).as_deref(),
            Some("settings")
        );
        assert_eq!(
            resolve_api_key_from(s("  ").as_ref(), s("tmdb"), s("playr")).as_deref(),
            Some("tmdb")
        );
        // TMDB wins over PLAYR_TMDB_API_KEY.
        assert_eq!(
            resolve_api_key_from(None, s("tmdb"), s("playr")).as_deref(),
            Some("tmdb")
        );
        assert_eq!(
            resolve_api_key_from(None, None, s("playr")).as_deref(),
            Some("playr")
        );
        // Empty/blank everywhere is no key.
        assert_eq!(resolve_api_key_from(s("").as_ref(), None, None), None);
        assert_eq!(resolve_api_key_from(s("  ").as_ref(), s(""), s("  ")), None);
        assert_eq!(resolve_api_key_from(None, None, None), None);
        // Current coalescing pinned: a present-but-blank TMDB_API_KEY
        // counts as the env value and does not fall through to PLAYR_*.
        assert_eq!(resolve_api_key_from(None, s("  "), s("playr")), None);
        // Surrounding whitespace is trimmed from whichever source wins.
        assert_eq!(
            resolve_api_key_from(s("  settings  ").as_ref(), s("tmdb"), s("playr")).as_deref(),
            Some("settings")
        );
        assert_eq!(
            resolve_api_key_from(None, s("  tmdb  "), s("playr")).as_deref(),
            Some("tmdb")
        );
    }

    #[test]
    fn api_key_cache_hit_avoids_second_load_and_invalidate_reloads() {
        use std::cell::Cell;

        let cache = ApiKeyCache::default();
        let calls = Cell::new(0_usize);
        let first = cache.get_or_load_for(None, || {
            calls.set(calls.get() + 1);
            Some(format!("key-{}", calls.get()))
        });
        assert_eq!(first.as_deref(), Some("key-1"));
        // Cache hit: the loader must not run again (no second disk read).
        let second = cache.get_or_load_for(None, || {
            calls.set(calls.get() + 1);
            Some(format!("key-{}", calls.get()))
        });
        assert_eq!(second.as_deref(), Some("key-1"));
        assert_eq!(calls.get(), 1);

        cache.invalidate();
        let third = cache.get_or_load_for(None, || {
            calls.set(calls.get() + 1);
            Some(format!("key-{}", calls.get()))
        });
        assert_eq!(third.as_deref(), Some("key-2"));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn api_key_cache_caches_none_without_reloading() {
        use std::cell::Cell;

        let cache = ApiKeyCache::default();
        let calls = Cell::new(0_usize);
        for _ in 0..3 {
            assert_eq!(
                cache.get_or_load_for(None, || {
                    calls.set(calls.get() + 1);
                    None
                }),
                None
            );
        }
        // Even a resolved "no key" is cached; only invalidation reloads.
        assert_eq!(calls.get(), 1);
        cache.invalidate();
        assert_eq!(
            cache.get_or_load_for(None, || {
                calls.set(calls.get() + 1);
                None
            }),
            None
        );
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn api_key_cache_reloads_when_slug_changes() {
        // Issue #85 S6: the cache is slug-keyed — a different slug
        // reloads (each profile's settings carry their own key),
        // the same slug hits, and flipping back reloads again
        // (single-slot cache).
        use std::cell::Cell;

        let cache = ApiKeyCache::default();
        let calls = Cell::new(0_usize);
        let load = |calls: &Cell<usize>, label: &str| {
            calls.set(calls.get() + 1);
            Some(format!("{label}-{}", calls.get()))
        };

        assert_eq!(
            cache
                .get_or_load_for(Some("alice"), || load(&calls, "alice"))
                .as_deref(),
            Some("alice-1")
        );
        // Same slug: hit, loader does not run.
        assert_eq!(
            cache
                .get_or_load_for(Some("alice"), || load(&calls, "alice"))
                .as_deref(),
            Some("alice-1")
        );
        assert_eq!(calls.get(), 1);
        // Different slug: reloads and serves that profile's key.
        assert_eq!(
            cache
                .get_or_load_for(Some("bob"), || load(&calls, "bob"))
                .as_deref(),
            Some("bob-2")
        );
        // Default profile (`None`) is its own slug key.
        assert_eq!(
            cache
                .get_or_load_for(None, || load(&calls, "default"))
                .as_deref(),
            Some("default-3")
        );
        assert_eq!(
            cache
                .get_or_load_for(None, || load(&calls, "default"))
                .as_deref(),
            Some("default-3")
        );
        assert_eq!(calls.get(), 3);
        // Flipping back to alice reloads (the single slot held bob,
        // then default, meanwhile).
        assert_eq!(
            cache
                .get_or_load_for(Some("alice"), || load(&calls, "alice"))
                .as_deref(),
            Some("alice-4")
        );
        assert_eq!(calls.get(), 4);
    }

    fn sample_title(id: i64) -> TmdbTitle {
        TmdbTitle {
            id,
            media_type: "movie".to_string(),
            title: format!("Title {id}"),
            year: Some(2000),
            overview: String::new(),
            poster_url: None,
            backdrop_url: None,
            rating: 7.0,
            genre_ids: vec![28],
            cast: Vec::new(),
        }
    }

    #[test]
    fn ttl_cache_fresh_hit_skips_loader_and_expired_refetches() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let key = CacheKey::Search {
            media_type: "movie",
            query: "inception".to_string(),
            year: None,
        };
        let t0 = Instant::now();
        let ttl = Duration::from_mins(15);
        let calls = Cell::new(0_usize);

        let first = cache.get(key.clone(), t0, ttl, 1, || {
            calls.set(calls.get() + 1);
            Some(vec![sample_title(1)])
        });
        assert_eq!(first, Some(vec![sample_title(1)]));
        assert_eq!(calls.get(), 1);

        let second = cache.get(key.clone(), t0 + Duration::from_mins(14), ttl, 1, || {
            calls.set(calls.get() + 1);
            Some(vec![sample_title(2)])
        });
        assert_eq!(second, Some(vec![sample_title(1)]));
        assert_eq!(calls.get(), 1);

        let third = cache.get(key.clone(), t0 + ttl, ttl, 1, || {
            calls.set(calls.get() + 1);
            Some(vec![sample_title(2)])
        });
        assert_eq!(third, Some(vec![sample_title(2)]));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn ttl_cache_error_with_stale_serves_stale_and_error_without_entry_is_none() {
        use std::cell::Cell;
        use std::time::Duration;

        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let key = CacheKey::Trending {
            media_type: "movie",
            page: 1,
        };

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let calls = Cell::new(0_usize);
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 7, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(1)])
            }),
            Some(vec![sample_title(1)])
        );
        let stale = cache.get(
            key.clone(),
            t0 + ttl + Duration::from_secs(5),
            ttl,
            7,
            || {
                calls.set(calls.get() + 1);
                None
            },
        );
        assert_eq!(calls.get(), 2);
        assert_eq!(stale, Some(vec![sample_title(1)]));

        let empty_cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let miss_calls = Cell::new(0_usize);
        for expected_calls in 1..=2 {
            assert_eq!(
                empty_cache.get(key.clone(), t0, ttl, 7, || {
                    miss_calls.set(miss_calls.get() + 1);
                    None
                }),
                None
            );
            assert_eq!(miss_calls.get(), expected_calls);
        }
    }

    #[test]
    fn ttl_cache_fingerprint_mismatch_is_miss_and_never_serves_stale() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<TmdbTitle> = TtlCache::new(512);
        let key = CacheKey::Details {
            media_type: "movie",
            id: 603,
        };
        let t0 = Instant::now();
        let ttl = Duration::from_hours(6);
        let calls = Cell::new(0_usize);

        assert_eq!(
            cache.get(key.clone(), t0, ttl, 1, || {
                calls.set(calls.get() + 1);
                Some(sample_title(603))
            }),
            Some(sample_title(603))
        );
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 2, || {
                calls.set(calls.get() + 1);
                None
            }),
            None
        );
        assert_eq!(calls.get(), 2);
        let mut replacement = sample_title(603);
        replacement.title = "Replacement".to_string();
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 2, || {
                calls.set(calls.get() + 1);
                Some(replacement.clone())
            }),
            Some(replacement)
        );
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 1, || {
                calls.set(calls.get() + 1);
                None
            }),
            None
        );
        assert_eq!(calls.get(), 4);
    }

    #[test]
    fn ttl_cache_keys_distinguish_kind_query_type_and_id() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let calls = Cell::new(0_usize);
        let keys = vec![
            CacheKey::Search {
                media_type: "movie",
                query: "dune".to_string(),
                year: None,
            },
            CacheKey::Search {
                media_type: "tv",
                query: "dune".to_string(),
                year: None,
            },
            CacheKey::Search {
                media_type: "movie",
                query: "inception".to_string(),
                year: None,
            },
            CacheKey::Trending {
                media_type: "movie",
                page: 1,
            },
            CacheKey::Trending {
                media_type: "movie",
                page: 2,
            },
            CacheKey::Popular {
                media_type: "movie",
                page: 1,
            },
        ];
        for (index, key) in keys.iter().enumerate() {
            let id = i64::try_from(index).expect("small index");
            let value = cache.get(key.clone(), t0, ttl, 3, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(id)])
            });
            assert_eq!(value, Some(vec![sample_title(id)]));
        }
        assert_eq!(calls.get(), keys.len());
        for key in &keys {
            assert!(cache
                .get(key.clone(), t0, ttl, 3, || {
                    calls.set(calls.get() + 1);
                    None
                })
                .is_some());
        }
        assert_eq!(calls.get(), keys.len());
    }

    #[test]
    fn ttl_cache_returns_clone_and_invalidate_clears() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let key = CacheKey::Popular {
            media_type: "tv",
            page: 1,
        };
        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let calls = Cell::new(0_usize);

        let mut first = cache
            .get(key.clone(), t0, ttl, 9, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(1)])
            })
            .expect("first loads");
        first.push(sample_title(999));
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 9, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(2)])
            }),
            Some(vec![sample_title(1)])
        );
        assert_eq!(calls.get(), 1);

        cache.invalidate();
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 9, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(2)])
            }),
            Some(vec![sample_title(2)])
        );
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn ttl_cache_cap_clears_all_when_exceeded() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(2);
        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let calls = Cell::new(0_usize);
        let make_key = |id: i64| CacheKey::Details {
            media_type: "movie",
            id,
        };
        for id in 1..=4 {
            assert!(cache
                .get(make_key(id), t0, ttl, 5, || {
                    calls.set(calls.get() + 1);
                    Some(vec![sample_title(id)])
                })
                .is_some());
        }
        let before = calls.get();
        assert_eq!(
            cache.get(make_key(1), t0, ttl, 5, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(1)])
            }),
            Some(vec![sample_title(1)])
        );
        assert_eq!(calls.get(), before + 1);
    }

    #[test]
    fn ttl_constants_and_key_fingerprint() {
        assert_eq!(LIST_TTL, std::time::Duration::from_mins(15));
        assert_eq!(DETAILS_TTL, std::time::Duration::from_hours(6));
        assert_eq!(CACHE_MAX_ENTRIES, 512);
        assert_eq!(key_fingerprint("key-a"), key_fingerprint("key-a"));
        assert_ne!(key_fingerprint("key-a"), key_fingerprint("key-b"));
        assert_ne!(key_fingerprint("key-a"), key_fingerprint("key-a "));
    }

    #[test]
    fn wikipedia_parsers_pick_title_and_lead_image() {
        let search = json!({
            "query": {"search": [
                {"title": "Spider-Man"},
                {"title": "Spider-Man: No Way Home"},
                {"title": "Spider-Man: Homecoming"}
            ]}
        });
        let titles = parse_wikipedia_titles(&search);
        assert_eq!(titles.len(), 3);
        // Compact exact match beats rank order.
        assert_eq!(
            pick_wikipedia_title(&titles, "Spiderman No Way Home").as_deref(),
            Some("Spider-Man: No Way Home")
        );
        // Overlap fallback when nothing matches exactly.
        assert_eq!(
            pick_wikipedia_title(&titles, "No Way Home").as_deref(),
            Some("Spider-Man: No Way Home")
        );
        assert_eq!(pick_wikipedia_title(&[], "X"), None);

        let images = json!({
            "query": {"pages": {"123": {"thumbnail": {
                "source": "https://upload.wikimedia.org/poster.jpg",
                "width": 600
            }}}}
        });
        assert_eq!(
            parse_wikipedia_image(&images).as_deref(),
            Some("https://upload.wikimedia.org/poster.jpg")
        );
        assert_eq!(
            parse_wikipedia_image(&json!({"query": {"pages": {}}})),
            None
        );
        assert_eq!(
            compact_title_key("Spider-Man: No Way Home"),
            "spidermannowayhome"
        );
    }

    #[test]
    #[ignore = "live network: run manually to debug Wikipedia artwork"]
    fn wikipedia_live_debug() {
        crate::vistora::ensure_tls_provider_for_test();
        let url = wikipedia_poster_url("Elephants Dream", Some(2006), "movie");
        eprintln!("wikipedia poster url: {url:?}");
        assert!(url.is_some());
        // Commercial-film posters are non-free images: Wikipedia's API
        // returns no thumbnail for e.g. Spider-Man: No Way Home. Those
        // titles need TMDB (key) or a local sidecar instead.
        let spidey = wikipedia_poster_url("Spiderman No Way Home", Some(2021), "movie");
        eprintln!("spiderman poster url (expected None): {spidey:?}");
    }

    #[test]
    fn genre_names_resolve_and_unknown_is_none() {
        assert_eq!(genre_name(28, "movie"), Some("Action"));
        assert_eq!(genre_name(10765, "tv"), Some("Sci-Fi & Fantasy"));
        assert_eq!(genre_name(878, "movie"), Some("Science Fiction"));
        assert_eq!(genre_name(16, "series"), Some("Animation"));
        assert_eq!(genre_name(999_999, "movie"), None);
        assert_eq!(genre_name(-1, "tv"), None);
    }
}
