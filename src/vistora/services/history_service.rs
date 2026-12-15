//! History reads and writes over `crate::history` (the CLI's watch history, shared).
//!
//! Loading is filesystem work and belongs on a background executor; the
//! pure derivations (watched checks) are safe anywhere and are exposed
//! over an in-memory snapshot.

use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::ProfileContext;
use super::{kind_label_for, MediaKind, MediaRef};
use crate::history::{self, HistoryKind};
use crate::vistora::services::catalog_service::{watched_key_title, watched_key_tmdb};

/// One history row as the UI renders it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryItem {
    /// Title as played.
    pub title: String,
    /// `movie` or `episode`.
    pub kind_label: String,
    /// Structured kind (issue #90 slice 2): `Movie`/`Episode` from the
    /// backend `HistoryKind`; `kind_label` remains the display string,
    /// stored verbatim by `from_entry` as today (`"movie"`/`"episode"` —
    /// note `kind_label_for(MediaKind::Episode)` is `"series"`, which has
    /// no HistoryItem equivalent spelling), and `kind` mirrors it
    /// structurally for gates.
    pub kind: MediaKind,
    /// `S01E02` for episodes with numbers, else `None`.
    pub episode_label: Option<String>,
    /// Resume position in seconds, when the player reported one.
    pub position_secs: Option<u64>,
    /// When it was played, in Unix seconds.
    pub played_at: u64,
    /// TMDB id recorded at play time (#29), when known.
    pub tmdb_id: Option<String>,
    /// Genres recorded at play time (#29); empty when unknown.
    pub genres: Vec<String>,
    /// Full duration in seconds, when the playing path knew it (#53);
    /// `None` when unknown (legacy entries, external players) — never
    /// guessed.
    pub duration_secs: Option<u64>,
    /// Known completion state (#53): `Some(true)` when a session is
    /// known to have ended; `None` when unknown. See
    /// `history::HistoryEntry::completed`.
    pub completed: Option<bool>,
    /// Accumulated watched seconds across recorded plays (#53); `0`
    /// when nothing was tracked.
    pub watched_secs: u64,
    /// Recorded plays of this dedup key (#53); `0` = not tracked
    /// (legacy entries predate tracking), never a fabricated count.
    pub play_count: u32,
}

impl HistoryItem {
    fn from_entry(entry: &history::HistoryEntry) -> Self {
        let episode_label = match (entry.season, entry.episode) {
            (Some(season), Some(episode)) => Some(format!("S{season:02}E{episode:02}")),
            (Some(season), None) => Some(format!("S{season:02}")),
            _ => None,
        };
        let (kind_label, kind) = match entry.kind {
            HistoryKind::Movie => ("movie", MediaKind::Movie),
            HistoryKind::Episode => ("episode", MediaKind::Episode),
        };
        Self {
            title: entry.title.clone(),
            kind_label: kind_label.to_string(),
            kind,
            episode_label,
            position_secs: entry.position_secs,
            played_at: entry.played_at,
            tmdb_id: entry.tmdb_id.clone(),
            genres: entry.genres.clone(),
            duration_secs: entry.duration_secs,
            completed: entry.completed,
            watched_secs: entry.watched_secs,
            play_count: entry.play_count,
        }
    }
}

/// The history file the CLI also uses (`history::default_history_path`).
///
/// Env-based and CLI-adjacent: Vistora's GUI load/record paths do not
/// use this — they take a [`ProfileContext`] and resolve
/// [`ProfileContext::history_path`] through [`checked_history_path`].
/// Kept unchanged for CLI-adjacent callers/tests.
#[must_use]
pub fn history_path() -> PathBuf {
    history::default_history_path()
}

/// [`ProfileContext::history_path`] gated by the issue #51 fail-closed
/// symlink-containment check: `None` when the profile dir fails
/// containment, so Vistora load/record paths never read or write
/// through a symlinked profile dir. The `ctx` slug is valid by
/// construction (validated once at boot/unlock), so no env-profile
/// validity check remains here; containment is still gated. Loaders
/// map `None` to their empty/`None` result; recording becomes a
/// no-op (matching the existing save-failures-are-ignored rule).
fn checked_history_path(ctx: &ProfileContext) -> Option<PathBuf> {
    let path = ctx.history_path();
    history::validate_profile_containment(&path).ok()?;
    Some(path)
}

/// Load history through [`checked_history_path`]; `None` when blocked.
fn load_checked(ctx: &ProfileContext) -> Option<history::History> {
    checked_history_path(ctx).map(|path| history::load(&path))
}

/// Episode coordinates for a played title, derived from its
/// `episode_label` (`S01E02`, `S01`, …) via [`crate::release::parse`].
///
/// Mirrors the CLI's `record_history` in `run.rs` exactly: a label with a
/// season is an [`HistoryKind::Episode`] entry (episode number when the
/// label carries one); anything else — no label, an unparseable label, or
/// an episode number with no season — is a movie. The title is stored
/// verbatim by the caller, never re-parsed here, so a label-less local
/// file (title = file stem) keeps recording as a movie and its resume
/// lookup keeps matching it that way.
fn kind_season_episode(episode_label: Option<&str>) -> (HistoryKind, Option<u32>, Option<u32>) {
    let Some(info) = episode_label.map(crate::release::parse) else {
        return (HistoryKind::Movie, None, None);
    };
    match info.season {
        Some(season) => (HistoryKind::Episode, Some(season), info.episode),
        None => (HistoryKind::Movie, None, None),
    }
}

/// Record an embedded-player watch for `title`.
///
/// `episode_label` is the played media's own `SxxExx` label when known
/// (see `kind_season_episode`); `title` is stored verbatim — for
/// episodes callers pass the clean series title, matching the CLI's
/// episode entries, so the core dedup key `(normalized title, kind,
/// season, episode)` keeps movies and episodes of the same title apart
/// and [`watched_episodes`]/[`resume_position_secs`] find the entry.
///
/// `subtitle_pref` is deliberately not set: GUI recording has never
/// recorded an explicit subtitle choice (the integrated player has no
/// subtitle-choice surface yet); that remains a residual gap, unchanged
/// by this slice. Save failures are ignored, matching the CLI's
/// non-fatal history handling.
///
/// This is the metadata-free entry point: it records no `tmdb_id` /
/// `genres`. Callers that played a media carrying them (a `MediaRef`'s
/// `external_ids.tmdb` / `genres`) should use
/// [`record_play_with_metadata`] instead.
pub fn record_play(
    ctx: &ProfileContext,
    title: &str,
    episode_label: Option<&str>,
    position_secs: u64,
) {
    record_play_with_metadata(ctx, title, episode_label, position_secs, None, &[]);
}

/// Like [`record_play`], plus the played media's TMDB id and genres.
///
/// `tmdb_id` is the played `MediaRef`'s `external_ids.tmdb` (a string
/// such as `"1399"`, or `None` when the source knew none) and `genres`
/// its genre names (empty when unknown). Both are stored additively on
/// the history entry (format version 1, not part of the dedup key), so a
/// later metadata-aware play enriches the entry a plain play would have
/// recorded without changing which entry it dedups against.
pub fn record_play_with_metadata(
    ctx: &ProfileContext,
    title: &str,
    episode_label: Option<&str>,
    position_secs: u64,
    tmdb_id: Option<&str>,
    genres: &[String],
) {
    record_play_with_subtitle_pref(
        ctx,
        title,
        episode_label,
        position_secs,
        tmdb_id,
        genres,
        None,
    );
}

/// Playback facts a session knows about itself at record time (#53).
///
/// Every field is honest-or-absent: `duration_secs` is `Some` only when
/// the player reported a positive duration, `completed` is `Some(true)`
/// only when the session is known to have ended (`None` otherwise —
/// external-player sessions and un-ended embedded sessions record no
/// completion knowledge), and `watched_secs` is the measured session
/// elapsed (`0` when session timing was unavailable). `play_count` is
/// deliberately not here: `History::record` assigns it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PlayFacts {
    /// Player-reported duration in whole seconds, when known.
    pub duration_secs: Option<u64>,
    /// Known completion state; `None` = unknown.
    pub completed: Option<bool>,
    /// Measured watched seconds this session; `0` = untracked.
    pub watched_secs: u64,
}

/// Like [`record_play_with_metadata`], plus an explicit subtitle
/// preference (#35): `Some` only when the user explicitly chose a
/// subtitle state during the play (toggle/delay/size touch), so
/// automatic choices record nothing — mirroring
/// `derive_subtitle_pref`'s explicit-intent rule.
pub(crate) fn record_play_with_subtitle_pref(
    ctx: &ProfileContext,
    title: &str,
    episode_label: Option<&str>,
    position_secs: u64,
    tmdb_id: Option<&str>,
    genres: &[String],
    subtitle_pref: Option<history::SubtitlePref>,
) {
    record_play_with_facts(
        ctx,
        title,
        episode_label,
        position_secs,
        tmdb_id,
        genres,
        subtitle_pref,
        PlayFacts::default(),
    );
}

/// Like [`record_play_with_subtitle_pref`], plus the session's
/// playback facts (#53, see [`PlayFacts`]).
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors the existing record_play chain's explicit parameters, now plus the threaded ProfileContext"
)]
pub(crate) fn record_play_with_facts(
    ctx: &ProfileContext,
    title: &str,
    episode_label: Option<&str>,
    position_secs: u64,
    tmdb_id: Option<&str>,
    genres: &[String],
    subtitle_pref: Option<history::SubtitlePref>,
    facts: PlayFacts,
) {
    let Some(path) = checked_history_path(ctx) else {
        return;
    };
    // Re-validate containment for the write itself (the dir may have
    // been swapped since the load check; see the TOCTOU note on
    // `history::check_profile_dir`).
    if history::ensure_profile_containment(&path).is_err() {
        return;
    }
    let mut loaded = history::load(&path);
    loaded.record(play_entry_with_facts(
        title,
        episode_label,
        position_secs,
        tmdb_id,
        genres,
        subtitle_pref,
        facts,
    ));
    let _ = history::save(&path, &loaded);
}

/// Pure core of [`record_play_with_metadata`]: the entry one play records.
///
/// Coordinates come from [`kind_season_episode`]; `tmdb_id`/`genres` are
/// attached verbatim via the entry builders (`None`/empty for a play
/// whose source knew neither).
fn play_entry(
    title: &str,
    episode_label: Option<&str>,
    position_secs: u64,
    tmdb_id: Option<&str>,
    genres: &[String],
) -> history::HistoryEntry {
    let (kind, season, episode) = kind_season_episode(episode_label);
    history::HistoryEntry::now_with_position(
        title.to_owned(),
        kind,
        season,
        episode,
        Some(position_secs),
    )
    .with_tmdb_id(tmdb_id.map(ToString::to_string))
    .with_genres(genres.to_vec())
}

/// [`play_entry`] plus an explicit subtitle preference (#35) and the
/// session's playback facts (#53).
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors the existing record_play chain's explicit parameters"
)]
pub(crate) fn play_entry_with_facts(
    title: &str,
    episode_label: Option<&str>,
    position_secs: u64,
    tmdb_id: Option<&str>,
    genres: &[String],
    subtitle_pref: Option<history::SubtitlePref>,
    facts: PlayFacts,
) -> history::HistoryEntry {
    play_entry(title, episode_label, position_secs, tmdb_id, genres)
        .with_subtitle_pref(subtitle_pref)
        .with_duration_secs(facts.duration_secs)
        .with_completed(facts.completed)
        .with_watched_secs(facts.watched_secs)
}

/// Load history, most recently played first.
#[must_use]
pub fn list_recent(ctx: &ProfileContext) -> Vec<HistoryItem> {
    let Some(loaded) = load_checked(ctx) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = loaded.entries.iter().collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.played_at));
    entries.into_iter().map(HistoryItem::from_entry).collect()
}

/// Watched `(season, episode)` pairs for `title`, sorted and deduplicated.
///
/// Reads numeric coordinates straight from the history core (never parses
/// the `SxxExx` display label), for the episode service's watched marking.
#[must_use]
pub fn watched_episodes(ctx: &ProfileContext, title: &str) -> Vec<(u32, u32)> {
    let Some(loaded) = load_checked(ctx) else {
        return Vec::new();
    };
    watched_from_entries(&loaded.entries, title)
}

/// Pure core of [`watched_episodes`] over already-loaded entries.
fn watched_from_entries(entries: &[history::HistoryEntry], title: &str) -> Vec<(u32, u32)> {
    let needle = crate::util::normalize(title);
    let mut pairs: Vec<(u32, u32)> = entries
        .iter()
        .filter(|entry| entry.kind == HistoryKind::Episode)
        .filter(|entry| crate::util::normalize(&entry.title) == needle)
        .filter_map(|entry| Some((entry.season?, entry.episode?)))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    pairs
}

/// The greatest watched `(season, episode)` for `title`, when any.
#[must_use]
pub fn greatest_watched(ctx: &ProfileContext, title: &str) -> Option<(u32, u32)> {
    watched_episodes(ctx, title).into_iter().max()
}

/// Saved resume position for `title` (and `episode_label` like "S01E02"
/// when present), in seconds.
///
/// Loads the shared history file and delegates to `resume_from_entries`.
/// This is a small synchronous file read + JSON parse (the history file is
/// a few KB of entries), so it is acceptable on the UI thread at playback
/// start, like the settings load; callers needing it off-thread can still
/// spawn it as usual.
///
/// A position of 3 seconds or less is reported as `None` (start over);
/// the caller additionally guards against a position near the end of the
/// media once the duration is known.
#[must_use]
pub fn resume_position_secs(
    ctx: &ProfileContext,
    title: &str,
    episode_label: Option<&str>,
) -> Option<u64> {
    let loaded = load_checked(ctx)?;
    resume_from_entries(&loaded.entries, title, episode_label)
}

/// Pure core of [`resume_position_secs`] over already-loaded entries.
///
/// Matching is by `util::normalize`d title. When `episode_label` parses
/// via [`crate::release::parse`] to both a season and an episode, only
/// episode entries with exactly that `(season, episode)` are candidates;
/// otherwise only movie entries are candidates (episode entries are
/// ignored, so a movie never resumes into an episode's position and vice
/// versa). Among candidates that carry a `position_secs`, the most
/// recently played (`max played_at`, ties going to the entry recorded
/// last, matching `History::last_played`) wins; its position is returned
/// only when greater than 3 seconds.
/// Whether two titles denote the same work for resume matching
/// (issue #78): release-clean titles equal (normalized), with year
/// compatibility checked when both sides carry a year — so a legacy
/// raw-stem row (`Sintel.2010.1080p`) resumes onto the clean ref
/// (`Sintel`), while `Movie 2020` never resumes onto `Movie 2021`.
/// Falls back to plain normalized equality when a clean title is
/// empty (bare-year titles like `1917`).
fn titles_match_for_resume(a: &str, b: &str) -> bool {
    let parsed_a = crate::release::parse(a);
    let parsed_b = crate::release::parse(b);
    let clean_a = crate::util::normalize(&parsed_a.clean_title);
    let clean_b = crate::util::normalize(&parsed_b.clean_title);
    if clean_a.is_empty() || clean_b.is_empty() {
        return crate::util::normalize(a) == crate::util::normalize(b);
    }
    if clean_a != clean_b {
        return false;
    }
    match (parsed_a.year, parsed_b.year) {
        (Some(year_a), Some(year_b)) => year_a == year_b,
        _ => true,
    }
}

fn resume_from_entries(
    entries: &[history::HistoryEntry],
    title: &str,
    episode_label: Option<&str>,
) -> Option<u64> {
    let parsed = episode_label.map(crate::release::parse);
    let episode_coords = parsed
        .as_ref()
        .and_then(|info| Some((info.season?, info.episode?)));
    let is_candidate = |entry: &history::HistoryEntry| {
        if !titles_match_for_resume(&entry.title, title) {
            return false;
        }
        match episode_coords {
            Some((season, episode)) => {
                entry.kind == HistoryKind::Episode
                    && entry.season == Some(season)
                    && entry.episode == Some(episode)
            }
            None => entry.kind == HistoryKind::Movie,
        }
    };
    entries
        .iter()
        .filter(|entry| is_candidate(entry))
        .filter(|entry| entry.position_secs.is_some())
        .max_by_key(|entry| entry.played_at)
        .and_then(|entry| entry.position_secs)
        .filter(|secs| *secs > 3)
}

/// Resume positions for `title`, keyed for page rendering: `""` for the
/// movie/non-episode entry, `"S01E02"` for each episode item that carries
/// a usable position.
///
/// Pure over an already-loaded snapshot: `items` is expected in
/// [`list_recent`] order (`played_at` descending, stable), so ties on
/// `played_at` resolve to the later snapshot entry, matching
/// `resume_from_entries`. Only positions `resume_from_entries` accepts
/// appear (carried, most recently played wins, greater than 3 seconds);
/// position-less items never shadow an older positioned one, and the
/// greater-than-3-seconds filter is applied after the most recent entry
/// per label is selected (so a newest position of 3 seconds or less
/// shadows older ones). Episode items contribute a label only when
/// their `episode_label` parses to both a season and an episode.
#[must_use]
pub fn resume_positions_from_items(items: &[HistoryItem], title: &str) -> HashMap<String, u64> {
    let mut best: HashMap<String, (u64, u64)> = HashMap::new();
    for item in items {
        if !titles_match_for_resume(&item.title, title) {
            continue;
        }
        let Some(position_secs) = item.position_secs else {
            continue;
        };
        let label = match item.kind_label.as_str() {
            "movie" => String::new(),
            "episode" => {
                let Some(episode_label) = item.episode_label.as_deref() else {
                    continue;
                };
                let info = crate::release::parse(episode_label);
                let (Some(season), Some(episode)) = (info.season, info.episode) else {
                    continue;
                };
                format!("S{season:02}E{episode:02}")
            }
            _ => continue,
        };
        let replaces = best
            .get(&label)
            .is_none_or(|(played_at, _)| item.played_at >= *played_at);
        if replaces {
            best.insert(label, (item.played_at, position_secs));
        }
    }
    best.into_iter()
        .filter_map(|(label, (_, secs))| (secs > 3).then_some((label, secs)))
        .collect()
}

/// Whether a history row is known to have been watched to completion
/// (issue #61): the recorded `completed == Some(true)` fact, or — when
/// both the resume position and a positive duration are known — a
/// position at/past the duration. There is no pre-existing watched
/// derivation to mirror (the Continue Watching predicate only excludes
/// `completed == Some(true)`); this OR rule is the catalog filter's
/// definition, documented here where the facts live. Unknown facts
/// (legacy entries, external players) are never guessed as completed.
#[must_use]
pub fn history_item_is_completed(item: &HistoryItem) -> bool {
    if item.completed == Some(true) {
        return true;
    }
    matches!(
        (item.position_secs, item.duration_secs),
        (Some(position), Some(duration)) if duration > 0 && position >= duration
    )
}

/// The watched-key set for the catalog watched filter (issue #61):
/// keys (see `catalog_service::watched_key_title` /
/// `watched_key_tmdb`) for every completed row (see
/// [`history_item_is_completed`]). Title keys use the same
/// `util::normalize` matching as the resume/watched helpers above;
/// TMDB keys use the `movie` bucket for movie rows and the `series`
/// bucket for episode rows (history rows carry no other kind), and a
/// blank/whitespace TMDB id contributes no key. Granularity is the
/// title/series: one completed episode marks its series title watched.
/// Pure — callers pass the already-loaded history snapshot.
#[must_use]
pub fn completed_watched_keys(items: &[HistoryItem]) -> HashSet<String> {
    let mut keys = HashSet::new();
    for item in items {
        if !history_item_is_completed(item) {
            continue;
        }
        let title_key = watched_key_title(&item.title);
        if title_key != "title:" {
            keys.insert(title_key);
        }
        if let Some(tmdb) = item
            .tmdb_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            let bucket = if item.kind == MediaKind::Episode {
                "series"
            } else {
                "movie"
            };
            keys.insert(watched_key_tmdb(bucket, tmdb));
        }
    }
    keys
}

/// Completed `(season, episode)` coordinates per normalized title
/// (issue #63): the per-episode companion to [`completed_watched_keys`]
/// (which is series-granular) for the Library's local series grouping.
/// Only rows [`history_item_is_completed`] counts and whose
/// `episode_label` parses to both a season and an episode contribute;
/// keys are `util::normalize`d titles, matching the resume/watched
/// helpers. Pure — callers pass the already-loaded history snapshot.
#[must_use]
pub fn completed_episode_coords(
    items: &[HistoryItem],
) -> std::collections::BTreeMap<String, std::collections::BTreeSet<(u32, u32)>> {
    let mut coords: std::collections::BTreeMap<String, std::collections::BTreeSet<(u32, u32)>> =
        std::collections::BTreeMap::new();
    for item in items {
        if !history_item_is_completed(item) {
            continue;
        }
        let Some(info) = item.episode_label.as_deref().map(crate::release::parse) else {
            continue;
        };
        let (Some(season), Some(episode)) = (info.season, info.episode) else {
            continue;
        };
        coords
            .entry(crate::util::normalize(&item.title))
            .or_default()
            .insert((season, episode));
    }
    coords
}

/// Format a resume position as `09:06` under an hour (minutes
/// zero-padded, issue #80 B7a) or `1:23:04` at/above an hour
/// (hours unpadded, minutes/seconds zero-padded); empty when unknown.
#[must_use]
pub fn format_position(position_secs: Option<u64>) -> String {
    let Some(mut secs) = position_secs else {
        return String::new();
    };
    let hours = secs / 3600;
    secs %= 3600;
    let minutes = secs / 60;
    let seconds = secs % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Exact-match hero enrichment from pools Home already holds (library,
/// trending, popular — all display-filtered upstream). Matching mirrors
/// the remote-poster strictness (#50): normalized-title equality plus
/// kind compatibility. History rows carry no year, so no year check is
/// possible here; a non-unique title simply keeps its monogram rather
/// than borrowing a possibly-wrong poster. No network call happens here.
/// Kinds compare through [`kind_label_for`] on both structured kinds
/// (issue #90 slice 2), so an `Episode` history row matches a
/// `Series`/`Season`/`Episode` pool ref and a `Movie` row a `Movie` one.
pub fn hero_match<'a, B: Borrow<MediaRef>>(
    latest: &HistoryItem,
    pool: &'a [B],
) -> Option<&'a MediaRef> {
    let wanted = crate::util::normalize(&latest.title);
    if wanted.is_empty() {
        return None;
    }
    let wanted_kind = kind_label_for(latest.kind);
    pool.iter().find_map(|media| {
        let media: &MediaRef = media.borrow();
        (crate::util::normalize(&media.title) == wanted
            && kind_label_for(media.kind) == wanted_kind)
            .then_some(media)
    })
}

/// Resume fraction for a card overlay, only when both numbers are
/// known (#56). Position beyond a known duration clamps to 1.0.
pub fn progress_fraction(position_secs: Option<u64>, duration_secs: Option<u64>) -> Option<f32> {
    let position = position_secs?;
    let duration = duration_secs?;
    if duration == 0 {
        return None;
    }
    #[allow(
        clippy::cast_precision_loss,
        reason = "u64 playback position/duration seconds convert to f64 for the display resume fraction; any precision loss is irrelevant after clamping to 0.0..=1.0 on the next line"
    )]
    let fraction = position as f64 / duration as f64;
    #[allow(
        clippy::cast_possible_truncation,
        reason = "fraction is clamped to 0.0..=1.0 immediately before the f64-to-f32 cast, so truncation cannot overflow; only overlay display precision is lost"
    )]
    Some(fraction.clamp(0.0, 1.0) as f32)
}

/// Whether a history row belongs in "Continue watching" (#56): an
/// episode that has been started (episodes track position per episode),
/// or any row with a resume point. Rows known to be completed are
/// excluded even when a stale resume point survived, so a finished
/// title never nags for attention. Unknown completion (`None`) keeps
/// the row resumable rather than hiding real progress.
#[must_use]
pub fn is_in_progress(item: &HistoryItem) -> bool {
    if item.completed == Some(true) {
        return false;
    }
    item.position_secs.is_some() || item.kind == MediaKind::Episode
}

#[cfg(test)]
mod tests {
    use super::*;

    fn movie(title: &str, played_at: u64, position_secs: Option<u64>) -> history::HistoryEntry {
        history::HistoryEntry::movie(title, played_at).with_position(position_secs)
    }

    fn episode(
        title: &str,
        season: u32,
        episode: u32,
        played_at: u64,
        position_secs: Option<u64>,
    ) -> history::HistoryEntry {
        history::HistoryEntry::episode(title, Some(season), Some(episode), played_at)
            .with_position(position_secs)
    }

    #[test]
    fn resume_matches_movie_by_normalized_title() {
        let entries = vec![
            movie("Sintel", 100, Some(436)),
            movie("Other Film", 999, Some(12)),
        ];
        assert_eq!(resume_from_entries(&entries, "sintel", None), Some(436));
        assert_eq!(resume_from_entries(&entries, "SINTEL!", None), Some(436));
        assert_eq!(resume_from_entries(&entries, "Unknown", None), None);
    }

    #[test]
    fn resume_matches_episode_by_season_episode_label() {
        let entries = vec![
            episode("Dark", 1, 2, 100, Some(1200)),
            episode("Dark", 1, 3, 200, Some(999)),
            movie("Dark", 300, Some(42)),
        ];
        assert_eq!(
            resume_from_entries(&entries, "dark", Some("S01E02")),
            Some(1200)
        );
        assert_eq!(
            resume_from_entries(&entries, "Dark", Some("S01E03")),
            Some(999)
        );
        assert_eq!(resume_from_entries(&entries, "Dark", Some("S02E01")), None);
    }

    #[test]
    fn resume_for_a_movie_ignores_episode_entries() {
        let only_episode = vec![episode("Dark", 1, 2, 100, Some(1200))];
        assert_eq!(resume_from_entries(&only_episode, "Dark", None), None);

        // The newer episode entry must not shadow the movie entry.
        let entries = vec![
            movie("Dark", 100, Some(42)),
            episode("Dark", 1, 2, 200, Some(1200)),
        ];
        assert_eq!(resume_from_entries(&entries, "Dark", None), Some(42));
    }

    #[test]
    fn resume_is_none_without_a_position() {
        let entries = vec![movie("Sintel", 100, None)];
        assert_eq!(resume_from_entries(&entries, "Sintel", None), None);
        let entries = vec![episode("Dark", 1, 2, 100, None)];
        assert_eq!(resume_from_entries(&entries, "Dark", Some("S01E02")), None);
    }

    #[test]
    fn resume_is_none_at_or_below_three_seconds() {
        for position in [0, 1, 3] {
            let entries = vec![movie("Sintel", 100, Some(position))];
            assert_eq!(
                resume_from_entries(&entries, "Sintel", None),
                None,
                "position {position}"
            );
        }
        let entries = vec![movie("Sintel", 100, Some(4))];
        assert_eq!(resume_from_entries(&entries, "Sintel", None), Some(4));
    }

    #[test]
    fn resume_picks_most_recent_positioned_candidate() {
        let entries = vec![
            movie("Sintel", 100, Some(100)),
            movie("Sintel", 300, Some(300)),
            movie("Sintel", 200, Some(200)),
        ];
        assert_eq!(resume_from_entries(&entries, "Sintel", None), Some(300));

        // A newer entry without a position does not shadow an older
        // positioned one: candidates are only entries carrying a position.
        let entries = vec![movie("Sintel", 100, Some(100)), movie("Sintel", 999, None)];
        assert_eq!(resume_from_entries(&entries, "Sintel", None), Some(100));
    }

    #[test]
    fn format_position_zero_pads_minutes_under_an_hour() {
        assert_eq!(format_position(None), "");
        assert_eq!(format_position(Some(0)), "00:00");
        assert_eq!(format_position(Some(4)), "00:04");
        assert_eq!(format_position(Some(65)), "01:05");
        assert_eq!(format_position(Some(546)), "09:06");
        assert_eq!(format_position(Some(3599)), "59:59");
        assert_eq!(format_position(Some(3600)), "1:00:00");
        assert_eq!(format_position(Some(3661)), "1:01:01");
    }

    #[test]
    fn play_coords_derive_episode_from_label() {
        // No label: a movie (the pre-existing GUI behaviour).
        assert_eq!(kind_season_episode(None), (HistoryKind::Movie, None, None));
        // Full episode label: an episode entry with both numbers.
        assert_eq!(
            kind_season_episode(Some("S01E02")),
            (HistoryKind::Episode, Some(1), Some(2))
        );
        // Season-only label: still an episode entry (mirrors the CLI's
        // `record_history`, which keys on `season.is_some()`), with no
        // episode number.
        assert_eq!(
            kind_season_episode(Some("S01")),
            (HistoryKind::Episode, Some(1), None)
        );
        // Unparseable / episode-number-only labels carry no season, so
        // they stay movies, exactly as the CLI treats them.
        assert_eq!(
            kind_season_episode(Some("not an episode")),
            (HistoryKind::Movie, None, None)
        );
        assert_eq!(
            kind_season_episode(Some("E02")),
            (HistoryKind::Movie, None, None)
        );
    }

    #[test]
    fn gui_episode_play_marks_watched_resumes_and_spares_the_movie_entry() {
        // A GUI episode play as the details rows now produce it: clean
        // series title + the episode's own `SxxExx` label. Recording it
        // via the derived coords must behave exactly like a CLI episode
        // recording.
        let (kind, season, episode) = kind_season_episode(Some("S01E02"));
        assert_eq!(kind, HistoryKind::Episode);
        let mut loaded = history::History::default();
        loaded.record(movie("Dark", 100, Some(42)));
        loaded.record(
            history::HistoryEntry::episode("Dark", season, episode, 200).with_position(Some(1200)),
        );

        // (a) The episode shows up as watched for the clean series title.
        assert_eq!(watched_from_entries(&loaded.entries, "Dark"), vec![(1, 2)]);
        // (b) Per-episode resume finds it by clean title + label.
        assert_eq!(
            resume_from_entries(&loaded.entries, "Dark", Some("S01E02")),
            Some(1200)
        );
        // (c) It does not collide with the same-titled movie entry: two
        // entries survive, and movie resume still sees the movie's
        // position, not the episode's.
        assert_eq!(loaded.entries.len(), 2);
        assert_eq!(resume_from_entries(&loaded.entries, "Dark", None), Some(42));
    }

    #[test]
    fn play_entry_carries_tmdb_id_and_genres_from_the_played_media() {
        // A TMDB-sourced play: the entry keeps the played media's tmdb id
        // and genres alongside the derived coords and position.
        let entry = play_entry(
            "Dark",
            Some("S01E02"),
            1200,
            Some("1399"),
            &["Drama".to_string(), "Sci-Fi & Fantasy".to_string()],
        );
        assert_eq!(entry.kind, HistoryKind::Episode);
        assert_eq!(entry.season, Some(1));
        assert_eq!(entry.episode, Some(2));
        assert_eq!(entry.position_secs, Some(1200));
        assert_eq!(entry.tmdb_id.as_deref(), Some("1399"));
        assert_eq!(entry.genres, ["Drama", "Sci-Fi & Fantasy"]);

        // The plain record_play path (no metadata known): None / empty,
        // exactly like a pre-metadata entry.
        let plain = play_entry("Sintel", None, 42, None, &[]);
        assert_eq!(plain.kind, HistoryKind::Movie);
        assert_eq!(plain.tmdb_id, None);
        assert_eq!(plain.genres, [] as [String; 0]);
    }

    #[test]
    fn play_entry_with_facts_carries_duration_completed_and_watched() {
        let facts = PlayFacts {
            duration_secs: Some(5400),
            completed: Some(true),
            watched_secs: 1234,
        };
        let entry = play_entry_with_facts(
            "Dark",
            Some("S01E02"),
            1200,
            Some("1399"),
            &["Drama".to_string()],
            None,
            facts,
        );
        assert_eq!(entry.duration_secs, Some(5400));
        assert_eq!(entry.completed, Some(true));
        assert_eq!(entry.watched_secs, 1234);
        // play_count is assigned by `History::record`, not the builder:
        // an unrecorded entry is still untracked (0).
        assert_eq!(entry.play_count, 0);

        // The plain path tracks nothing: facts stay absent/zero and the
        // entry carries no play_count until recorded.
        let plain =
            play_entry_with_facts("Sintel", None, 42, None, &[], None, PlayFacts::default());
        assert_eq!(plain.duration_secs, None);
        assert_eq!(plain.completed, None);
        assert_eq!(plain.watched_secs, 0);
        assert_eq!(plain.play_count, 0);

        // `record` applies the semantics: first tracked play = 1, a
        // replay accumulates watched_secs without duplicating.
        let mut loaded = history::History::default();
        loaded.record(entry.clone());
        assert_eq!(loaded.entries[0].play_count, 1);
        loaded.record(entry);
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].play_count, 2);
        assert_eq!(loaded.entries[0].watched_secs, 2468);
    }

    #[test]
    fn history_item_carries_play_facts_from_the_core_entry() {
        let entry = history::HistoryEntry::movie("Sintel", 100)
            .with_position(Some(42))
            .with_duration_secs(Some(5400))
            .with_completed(Some(true))
            .with_watched_secs(1500);
        let mut entry = entry;
        entry.play_count = 4;
        let item = HistoryItem::from_entry(&entry);
        assert_eq!(item.duration_secs, Some(5400));
        assert_eq!(item.completed, Some(true));
        assert_eq!(item.watched_secs, 1500);
        assert_eq!(item.play_count, 4);

        // Legacy/untracked entry: facts are absent/zero, never guessed.
        let legacy = HistoryItem::from_entry(&history::HistoryEntry::movie("Old", 10));
        assert_eq!(legacy.duration_secs, None);
        assert_eq!(legacy.completed, None);
        assert_eq!(legacy.watched_secs, 0);
        assert_eq!(legacy.play_count, 0);
    }

    #[test]
    fn from_entry_sets_structured_kind_mirroring_the_label() {
        // Issue #90 slice 2: the structured kind mirrors the backend
        // HistoryKind, and the legacy label stays verbatim.
        let movie_item = HistoryItem::from_entry(&movie("Sintel", 100, Some(42)));
        assert_eq!(movie_item.kind, MediaKind::Movie);
        assert_eq!(movie_item.kind_label, "movie");
        let episode_item = HistoryItem::from_entry(&episode("Dark", 1, 2, 200, Some(1200)));
        assert_eq!(episode_item.kind, MediaKind::Episode);
        assert_eq!(episode_item.kind_label, "episode");
    }

    #[test]
    fn resume_without_a_full_episode_label_falls_back_to_movie_entries() {
        let entries = vec![
            movie("Dark", 100, Some(42)),
            episode("Dark", 1, 2, 200, Some(1200)),
        ];
        for label in [None, Some("S01"), Some("not an episode")] {
            assert_eq!(
                resume_from_entries(&entries, "Dark", label),
                Some(42),
                "label {label:?}"
            );
        }
    }

    #[test]
    fn resume_positions_from_items_keys_movie_empty_and_episodes_by_label() {
        use std::collections::HashMap;
        let entries = vec![
            movie("Dark", 100, Some(42)),
            episode("Dark", 1, 2, 100, Some(600)),
            episode("Dark", 1, 2, 200, Some(1200)),
            episode("Dark", 1, 3, 200, Some(3)),
            episode("Dark", 1, 4, 200, None),
            episode("Other", 1, 2, 200, Some(999)),
        ];
        let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
        let expected: HashMap<String, u64> = [(String::new(), 42), ("S01E02".to_string(), 1200)]
            .into_iter()
            .collect();
        // Most recent positioned episode wins; <=3s and position-less
        // entries are omitted; other titles never leak in.
        let positions = resume_positions_from_items(&items, "dark");
        assert_eq!(positions, expected);
        assert!(resume_positions_from_items(&items, "Unknown").is_empty());
        // Equivalence spot-check against the entries core on the shared
        // fixture (which remains for `resume_position_secs`).
        assert_eq!(
            positions.get("").copied(),
            resume_from_entries(&entries, "Dark", None)
        );
        assert_eq!(
            positions.get("S01E02").copied(),
            resume_from_entries(&entries, "Dark", Some("S01E02"))
        );
    }

    #[test]
    fn resume_positions_from_items_newer_positionless_entry_does_not_shadow() {
        let entries = [movie("Sintel", 100, Some(100)), movie("Sintel", 999, None)];
        let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
        let positions = resume_positions_from_items(&items, "Sintel");
        assert_eq!(positions.get(""), Some(&100));
    }

    #[test]
    fn resume_positions_from_items_newest_at_or_below_three_shadows_older() {
        let entries = [
            episode("Dark", 1, 2, 100, Some(600)),
            episode("Dark", 1, 2, 200, Some(3)),
        ];
        let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
        let positions = resume_positions_from_items(&items, "Dark");
        assert!(!positions.contains_key("S01E02"));
        assert!(positions.is_empty());
    }

    #[test]
    fn resume_positions_from_items_breaks_played_at_ties_toward_later_snapshot_entry() {
        let entries = [
            episode("Dark", 1, 2, 200, Some(600)),
            episode("Dark", 1, 2, 200, Some(900)),
        ];
        let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
        let positions = resume_positions_from_items(&items, "Dark");
        assert_eq!(positions.get("S01E02"), Some(&900));
    }

    #[test]
    fn resume_positions_from_items_season_only_and_episodeless_episodes_contribute_no_label() {
        let entries = [
            history::HistoryEntry::episode("Dark", Some(1), None, 100).with_position(Some(600)),
            history::HistoryEntry::episode("Dark", None, None, 100).with_position(Some(600)),
        ];
        let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
        let positions = resume_positions_from_items(&items, "Dark");
        assert!(!positions.contains_key("S01"));
        assert!(!positions.contains_key(""));
        assert!(positions.is_empty());
    }

    // ---- Issue #78: resume matching across pre-#63 raw-stem titles ----

    #[test]
    fn resume_matches_raw_stem_history_onto_clean_title() {
        // Legacy rows recorded under the raw file stem resume onto
        // today's clean ref title (the #63 consequence).
        let entries = vec![
            movie("Sintel.2010.1080p.BluRay.x264", 100, Some(436)),
            movie("Dark.S01E02.720p.WEB-DL", 100, Some(50)),
        ];
        assert_eq!(resume_from_entries(&entries, "Sintel", None), Some(436));
        // A needle still carrying its year matches the raw row too.
        assert_eq!(
            resume_from_entries(&entries, "Sintel 2010", None),
            Some(436)
        );
        // Episode rows key by clean series title + coords.
        let eps = vec![episode("Dark.S01E02.720p", 1, 2, 100, Some(600))];
        assert_eq!(resume_from_entries(&eps, "Dark", Some("S01E02")), Some(600));
    }

    #[test]
    fn resume_positions_from_items_matches_raw_stem_episode_onto_clean_title() {
        let eps = [episode("Dark.S01E02.720p", 1, 2, 100, Some(600))];
        let items: Vec<HistoryItem> = eps.iter().map(HistoryItem::from_entry).collect();
        let positions = resume_positions_from_items(&items, "Dark");
        assert_eq!(positions.get("S01E02"), Some(&600));
    }

    #[test]
    fn resume_never_crosses_remake_years() {
        let entries = vec![movie("Remake (2020).1080p", 100, Some(436))];
        assert_eq!(resume_from_entries(&entries, "Remake 2021", None), None);
        assert_eq!(
            resume_from_entries(&entries, "Remake (2020)", None),
            Some(436)
        );
        // Bare-year titles keep plain normalized matching (clean form
        // is empty after year extraction).
        let year_title = vec![movie("1917", 100, Some(60))];
        assert_eq!(resume_from_entries(&year_title, "1917", None), Some(60));
        assert_eq!(resume_from_entries(&year_title, "1918", None), None);
    }

    // ---- Issue #61: completed-watched keys for the catalog filter ----

    fn history_item(
        title: &str,
        kind_label: &str,
        tmdb_id: Option<&str>,
        position_secs: Option<u64>,
        duration_secs: Option<u64>,
        completed: Option<bool>,
    ) -> HistoryItem {
        HistoryItem {
            title: title.to_string(),
            kind_label: kind_label.to_string(),
            kind: MediaKind::from_legacy_label(kind_label).unwrap_or(MediaKind::Generic),
            episode_label: None,
            position_secs,
            played_at: 0,
            tmdb_id: tmdb_id.map(ToString::to_string),
            genres: Vec::new(),
            duration_secs,
            completed,
            watched_secs: 0,
            play_count: 0,
        }
    }

    #[test]
    fn issue61_history_item_is_completed_from_facts() {
        use super::history_item_is_completed;
        // Explicit known completion wins on its own.
        assert!(history_item_is_completed(&history_item(
            "A",
            "movie",
            None,
            Some(10),
            None,
            Some(true)
        )));
        // Position at/past a known positive duration counts as watched
        // even without an explicit completed flag.
        assert!(history_item_is_completed(&history_item(
            "A",
            "movie",
            None,
            Some(100),
            Some(100),
            None
        )));
        assert!(history_item_is_completed(&history_item(
            "A",
            "movie",
            None,
            Some(101),
            Some(100),
            Some(false)
        )));
        // Mid-playback, unknown facts, and zero duration are not watched.
        assert!(!history_item_is_completed(&history_item(
            "A",
            "movie",
            None,
            Some(50),
            Some(100),
            None
        )));
        assert!(!history_item_is_completed(&history_item(
            "A",
            "movie",
            None,
            Some(100),
            Some(0),
            None
        )));
        assert!(!history_item_is_completed(&history_item(
            "A", "movie", None, None, None, None
        )));
        assert!(!history_item_is_completed(&history_item(
            "A",
            "movie",
            None,
            Some(50),
            None,
            Some(false)
        )));
    }

    #[test]
    fn issue61_completed_watched_keys_only_from_completed_items() {
        use super::completed_watched_keys;
        use crate::vistora::services::catalog_service::{watched_key_title, watched_key_tmdb};
        let items = vec![
            history_item(
                "Sintel!",
                "movie",
                Some(" 42 "),
                Some(5400),
                Some(5400),
                None,
            ),
            history_item("Dark", "episode", Some("1399"), None, None, Some(true)),
            history_item("Halfway", "movie", None, Some(50), Some(100), None),
            history_item("Unknown Facts", "movie", None, None, None, None),
        ];
        let keys = completed_watched_keys(&items);
        assert!(keys.contains(&watched_key_title("sintel")));
        assert!(keys.contains(&watched_key_tmdb("movie", "42")));
        assert!(keys.contains(&watched_key_title("Dark")));
        assert!(keys.contains(&watched_key_tmdb("series", "1399")));
        assert!(!keys.contains(&watched_key_title("Halfway")));
        assert!(!keys.contains(&watched_key_title("Unknown Facts")));
        assert_eq!(keys.len(), 4);
    }

    #[test]
    fn issue63_completed_episode_coords_only_from_completed_episode_rows() {
        use super::completed_episode_coords;
        let mut watched_ep = history_item("Dark", "episode", None, None, None, Some(true));
        watched_ep.episode_label = Some("S01E02".to_string());
        let mut unfinished_ep = history_item("Dark", "episode", None, Some(10), Some(100), None);
        unfinished_ep.episode_label = Some("S01E03".to_string());
        let movie = history_item("Dark", "movie", None, None, None, Some(true));
        let items = vec![watched_ep, unfinished_ep, movie];
        let coords = completed_episode_coords(&items);
        assert_eq!(
            coords.get(&crate::util::normalize("Dark")),
            Some(&std::collections::BTreeSet::from([(1_u32, 2_u32)])),
            "only the completed episode row contributes its coordinate"
        );
        assert_eq!(coords.len(), 1);
    }

    // ---- Issue #91: hero_match / progress_fraction / is_in_progress moved
    // from pages/home.rs and pages/history.rs ----

    #[test]
    fn hero_match_requires_normalized_title_and_kind() {
        let pool = vec![
            MediaRef {
                title: "Wrong Year".to_string(),
                kind: MediaKind::Movie,
                ..MediaRef::default()
            },
            MediaRef {
                title: "Anchor Film (2021)".to_string(),
                kind: MediaKind::Movie,
                ..MediaRef::default()
            },
        ];
        assert!(
            hero_match(
                &history_item("anchor film 2021", "movie", None, None, None, None),
                &pool
            )
            .is_some(),
            "punctuation-only differences must still match"
        );
        // A series history row never borrows a movie's artwork.
        let mut series_row = history_item("Anchor Film (2021)", "movie", None, None, None, None);
        series_row.kind_label = "episode".to_string();
        series_row.kind = MediaKind::Episode;
        assert!(hero_match(&series_row, &pool).is_none());
        // No pool match -> monogram fallback (no borrowed artwork).
        assert!(hero_match(
            &history_item("Unrelated", "movie", None, None, None, None),
            &pool
        )
        .is_none());
        // A blank title can never match (and normalize("") is empty).
        assert!(hero_match(&history_item("   ", "movie", None, None, None, None), &pool).is_none());
    }

    #[test]
    fn progress_fraction_is_only_known_when_both_numbers_are() {
        assert_eq!(progress_fraction(None, Some(600)), None);
        assert_eq!(progress_fraction(Some(300), None), None);
        assert_eq!(progress_fraction(Some(300), Some(0)), None);
        assert_eq!(progress_fraction(Some(300), Some(600)), Some(0.5));
        assert_eq!(progress_fraction(Some(900), Some(600)), Some(1.0));
        // A position past the end never produces negative/over-fill.
        assert_eq!(progress_fraction(Some(0), Some(600)), Some(0.0));
    }

    #[test]
    fn is_in_progress_excludes_completed_even_with_a_resume_point() {
        assert!(!is_in_progress(&history_item(
            "Title",
            "movie",
            None,
            Some(60),
            None,
            Some(true)
        )));
        assert!(!is_in_progress(&history_item(
            "Title",
            "episode",
            None,
            Some(60),
            None,
            Some(true)
        )));
    }

    #[test]
    fn is_in_progress_keeps_started_rows_and_unknown_completion() {
        assert!(is_in_progress(&history_item(
            "Title",
            "movie",
            None,
            Some(60),
            None,
            None
        )));
        assert!(is_in_progress(&history_item(
            "Title",
            "movie",
            None,
            Some(60),
            None,
            Some(false)
        )));
        // Episodes are tracked per episode, so an episode row is
        // resumable even before the player reports a position.
        assert!(is_in_progress(&history_item(
            "Title", "episode", None, None, None, None
        )));
        // An untouched, never-started movie is not in progress.
        assert!(!is_in_progress(&history_item(
            "Title", "movie", None, None, None, None
        )));
    }

    #[test]
    fn ctx_record_and_list_round_trip_named_profile_under_temp_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = super::super::StateHomeGuard::set(dir.path());
        let alice = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let default_ctx = ProfileContext::from_validated_slug(None);

        record_play_with_facts(
            &alice,
            "Sintel",
            None,
            436,
            None,
            &[],
            None,
            PlayFacts::default(),
        );
        assert!(
            dir.path()
                .join("playr")
                .join("profiles")
                .join("alice")
                .join("history.json")
                .exists(),
            "named-profile history file written under the temp state home"
        );

        let alice_items = list_recent(&alice);
        assert_eq!(alice_items.len(), 1, "one history row: {alice_items:?}");
        assert_eq!(alice_items[0].title, "Sintel");
        assert_eq!(
            resume_position_secs(&alice, "Sintel", None),
            Some(436),
            "named ctx resumes its own row"
        );
        assert!(
            list_recent(&default_ctx).is_empty(),
            "default ctx must not see the named profile's row"
        );
        assert_eq!(
            resume_position_secs(&default_ctx, "Sintel", None),
            None,
            "default ctx must not resume the named profile's row"
        );
    }

    #[test]
    fn played_entry_with_pref_carries_pref_and_derived_coords() {
        use crate::history::{HistoryKind, SubtitlePref};
        use crate::vistora::services::history_service::{play_entry_with_facts, PlayFacts};
        // Explicit language pref on an episode play: pref lands on
        // the episode entry with the played media's metadata.
        let entry = play_entry_with_facts(
            "Dark",
            Some("S01E02"),
            1200,
            Some("1399"),
            &["Drama".to_string()],
            Some(SubtitlePref::Lang("en".to_string())),
            PlayFacts::default(),
        );
        assert_eq!(entry.kind, HistoryKind::Episode);
        assert_eq!((entry.season, entry.episode), (Some(1), Some(2)));
        assert_eq!(entry.position_secs, Some(1200));
        assert_eq!(entry.tmdb_id.as_deref(), Some("1399"));
        assert_eq!(entry.genres, ["Drama"]);
        assert_eq!(
            entry.subtitle_pref,
            Some(SubtitlePref::Lang("en".to_string()))
        );
        // Explicit-off pref, and the no-pref plain path unchanged.
        let off = play_entry_with_facts(
            "Sintel",
            None,
            42,
            None,
            &[],
            Some(SubtitlePref::None),
            PlayFacts::default(),
        );
        assert_eq!(off.kind, HistoryKind::Movie);
        assert_eq!(off.subtitle_pref, Some(SubtitlePref::None));
        let plain =
            play_entry_with_facts("Sintel", None, 42, None, &[], None, PlayFacts::default());
        assert_eq!(plain.subtitle_pref, None);
    }
}
