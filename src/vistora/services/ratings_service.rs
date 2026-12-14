//! Per-profile like/dislike ratings (issue #65): one small JSON file
//! beside the watchlist (`vistora-ratings.json`, or
//! `profiles/<slug>/vistora-ratings.json` for a named profile — the
//! exact profile-path rules `watchlist_service` uses).
//!
//! The file is a JSON array of [`RatingItem`]s: one rating per title,
//! keyed like the watchlist (stable `id`, with TMDB id and normalized
//! title as fallback match keys — see [`rating_for`]). Each item also
//! snapshots the fields the recommender needs at rating time (TMDB id,
//! genres, episode label), so a liked/disliked title keeps its taste
//! evidence even when no loaded pool ref matches it later; Home may
//! still enrich an empty genre list from a pool ref.
//!
//! Persistence mirrors `watchlist_service` (issue #51): atomic writes
//! via `util::atomic_write_unique`, corrupt-file quarantine via
//! `history::quarantine_corrupt`, profile-symlink containment on
//! every save, fail-closed refusal to save under an invalid
//! `$PLAYR_PROFILE`, and the bounds below (at most [`MAX_RATINGS`]
//! ratings, ids capped at [`MAX_RATING_ID_CHARS`] chars, genres
//! deduped/capped at [`MAX_RATING_GENRES`]).

use std::path::{Path, PathBuf};

use super::MediaRef;

/// Ratings file name, beside the history/watchlist files.
pub const RATINGS_FILE: &str = "vistora-ratings.json";
/// Maximum ratings kept per profile.
pub const MAX_RATINGS: usize = 1000;
/// Sanity bound for a rating id.
pub const MAX_RATING_ID_CHARS: usize = 4096;
/// Maximum genres stored per rating.
pub const MAX_RATING_GENRES: usize = 32;

/// One explicit rating value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RatingValue {
    /// Explicit positive rating ("like").
    Like,
    /// Explicit negative rating ("dislike" / don't recommend).
    Dislike,
}

impl RatingValue {
    /// On-disk label (`"like"` / `"dislike"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Like => "like",
            Self::Dislike => "dislike",
        }
    }

    /// Parse an on-disk label; `None` for anything else (unknown
    /// values drop the whole entry on load).
    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "like" => Some(Self::Like),
            "dislike" => Some(Self::Dislike),
            _ => None,
        }
    }
}

/// One rated title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatingItem {
    /// Stable id (path, magnet, `tmdb-{movie|tv}-{id}`, …).
    pub id: String,
    /// Display title captured when the rating was made.
    pub title: String,
    /// `movie` or `series`, as the source labelled it.
    pub kind_label: String,
    /// Release year, when known.
    pub year: Option<i64>,
    /// Playback target to hand the playback service, when confirmed.
    pub play_target: Option<String>,
    /// Bare TMDB id, when the rated media knew one.
    pub tmdb_id: Option<String>,
    /// Genre names captured when the rating was made (the dislike /
    /// like evidence the recommender scores with; may be empty).
    pub genres: Vec<String>,
    /// `SxxExx` for a rated episode, when known.
    pub episode_label: Option<String>,
    /// Like or dislike.
    pub value: RatingValue,
}

impl RatingItem {
    /// Snapshot `media` as a rating item with the given value:
    /// title falls back to the id when blank, genres are
    /// trimmed/deduped/capped, and the TMDB id comes from the
    /// structured ids or a legacy `tmdb-{kind}-{id}` media id.
    #[must_use]
    pub fn new(media: &MediaRef, value: RatingValue) -> Self {
        let id = media.id.trim().to_string();
        let title = if media.title.trim().is_empty() {
            id.clone()
        } else {
            media.title.trim().to_string()
        };
        Self {
            id,
            title,
            kind_label: media.kind_label.clone(),
            year: media.year,
            play_target: media
                .play_target
                .clone()
                .filter(|target| !target.trim().is_empty()),
            tmdb_id: tmdb_id_for(media),
            genres: sanitize_genres(&media.genres),
            episode_label: media
                .episode_label
                .clone()
                .filter(|label| !label.trim().is_empty()),
            value,
        }
    }
}

fn sanitize_genres(genres: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for genre in genres {
        let genre = genre.trim().to_string();
        if genre.is_empty() || out.iter().any(|kept| kept.eq_ignore_ascii_case(&genre)) {
            continue;
        }
        out.push(genre);
        if out.len() >= MAX_RATING_GENRES {
            break;
        }
    }
    out
}

fn tmdb_id_for(media: &MediaRef) -> Option<String> {
    if let Some(tmdb) = media
        .external_ids
        .tmdb
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        return Some(tmdb.to_string());
    }
    let rest = media
        .id
        .strip_prefix("tmdb-movie-")
        .or_else(|| media.id.strip_prefix("tmdb-tv-"))?;
    let rest = rest.trim();
    if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
        Some(rest.to_string())
    } else {
        None
    }
}

fn rating_matches(item: &RatingItem, id: &str, tmdb_id: Option<&str>, title: &str) -> bool {
    if item.id == id {
        return true;
    }
    match (
        item.tmdb_id.as_deref().map(str::trim),
        tmdb_id.map(str::trim),
    ) {
        (Some(saved), Some(candidate)) if !saved.is_empty() && !candidate.is_empty() => {
            saved == candidate
        }
        _ => crate::util::normalize(&item.title) == crate::util::normalize(title),
    }
}

/// The rating for `media`, when one matches by id, TMDB id, or title.
#[must_use]
pub fn rating_for(items: &[RatingItem], media: &MediaRef) -> Option<RatingValue> {
    let tmdb = tmdb_id_for(media);
    items
        .iter()
        .find(|item| rating_matches(item, &media.id, tmdb.as_deref(), &media.title))
        .map(|item| item.value)
}

/// The ratings file for this process (profile-aware through
/// `history::default_history_path`, like the watchlist path).
#[must_use]
pub fn ratings_path() -> PathBuf {
    crate::history::default_history_path()
        .parent()
        .map_or_else(|| PathBuf::from(RATINGS_FILE), |dir| dir.join(RATINGS_FILE))
}

/// The ratings file for `profile`: canonical sibling for the default
/// profile (`None`, empty, or invalid) and
/// `profiles/<slug>/vistora-ratings.json` for a valid named profile.
#[must_use]
pub fn ratings_path_for_profile(profile: Option<&str>) -> PathBuf {
    crate::history::parse_profile_value(profile).map_or_else(
        || {
            crate::history::canonical_history_path()
                .parent()
                .map_or_else(|| PathBuf::from(RATINGS_FILE), |dir| dir.join(RATINGS_FILE))
        },
        |slug| crate::history::state_dir_for_profile(Some(&slug)).join(RATINGS_FILE),
    )
}

/// Load this profile's ratings; a missing/corrupt file loads as empty
/// (issue #51 front-door guards, mirroring `watchlist_service::list`).
#[must_use]
pub fn list() -> Vec<RatingItem> {
    if crate::history::env_profile_is_explicitly_invalid() {
        return Vec::new();
    }
    let path = ratings_path();
    if crate::history::validate_profile_containment(&path).is_err() {
        return Vec::new();
    }
    list_from(&path)
}

/// Load the ratings at `path`; see [`list`] for the fallback rules.
///
/// A file that exists but is unparseable (invalid UTF-8/JSON or a
/// non-array top level) is quarantined once via
/// `history::quarantine_corrupt`; individually bad entries are
/// skipped/sanitized by [`sanitize_loaded`] without quarantining.
fn list_from(path: &Path) -> Vec<RatingItem> {
    use std::fs;
    match fs::read_to_string(path) {
        Ok(text) => {
            if let Ok(serde_json::Value::Array(rows)) =
                serde_json::from_str::<serde_json::Value>(&text)
            {
                sanitize_loaded(rows.iter().filter_map(from_json).collect())
            } else {
                crate::history::quarantine_corrupt(path);
                Vec::new()
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            crate::history::quarantine_corrupt(path);
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}

fn from_json(value: &serde_json::Value) -> Option<RatingItem> {
    let object = value.as_object()?;
    let string = |key: &str| object.get(key).and_then(serde_json::Value::as_str);
    Some(RatingItem {
        id: string("id")?.to_string(),
        title: string("title").unwrap_or_default().to_string(),
        kind_label: string("kind_label").unwrap_or_default().to_string(),
        year: object.get("year").and_then(serde_json::Value::as_i64),
        play_target: string("play_target").map(ToString::to_string),
        tmdb_id: string("tmdb_id").map(ToString::to_string),
        genres: object
            .get("genres")
            .and_then(serde_json::Value::as_array)
            .map_or_else(Vec::new, |rows| {
                rows.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            }),
        episode_label: string("episode_label").map(ToString::to_string),
        value: RatingValue::from_label(string("value")?)?,
    })
}

fn to_json(item: &RatingItem) -> serde_json::Value {
    serde_json::json!({
        "id": item.id,
        "title": item.title,
        "kind_label": item.kind_label,
        "year": item.year,
        "play_target": item.play_target,
        "tmdb_id": item.tmdb_id,
        "genres": item.genres,
        "episode_label": item.episode_label,
        "value": item.value.as_str(),
    })
}

/// Bound and sanitize freshly parsed ratings: blank/overlong ids drop,
/// titles fall back to the id, genres dedupe (case-insensitive, first
/// wins), play targets/episode labels blank-filter, TMDB ids trim —
/// and entries matching an already-kept rating by id/TMDB/title drop
/// (first wins; one rating per title), truncated at [`MAX_RATINGS`].
fn sanitize_loaded(items: Vec<RatingItem>) -> Vec<RatingItem> {
    let mut out: Vec<RatingItem> = Vec::new();
    for item in items {
        let id = item.id.trim().to_string();
        if id.is_empty() || id.chars().count() > MAX_RATING_ID_CHARS {
            continue;
        }
        let title = item.title.trim().to_string();
        let candidate = RatingItem {
            title: if title.is_empty() { id.clone() } else { title },
            id,
            kind_label: item.kind_label,
            year: item.year,
            play_target: item.play_target.filter(|target| !target.trim().is_empty()),
            tmdb_id: item
                .tmdb_id
                .as_deref()
                .map(str::trim)
                .filter(|tmdb| !tmdb.is_empty())
                .map(ToString::to_string),
            genres: sanitize_genres(&item.genres),
            episode_label: item.episode_label.filter(|label| !label.trim().is_empty()),
            value: item.value,
        };
        if out.iter().any(|kept| {
            rating_matches(
                kept,
                &candidate.id,
                candidate.tmdb_id.as_deref(),
                &candidate.title,
            )
        }) {
            continue;
        }
        out.push(candidate);
        if out.len() >= MAX_RATINGS {
            break;
        }
    }
    out
}

/// Validate a rating id for storage: trimmed, non-empty, bounded.
///
/// # Errors
/// Blank or overlong ids (a title with no stable identity can never be
/// rated — it would collide with every other such row).
fn validate_rating_id(raw: &str) -> Result<String, String> {
    let id = raw.trim();
    if id.is_empty() {
        return Err("This title has no stable id to rate".to_string());
    }
    if id.chars().count() > MAX_RATING_ID_CHARS {
        return Err(format!(
            "This title's id is too long to rate (max {MAX_RATING_ID_CHARS} characters)"
        ));
    }
    Ok(id.to_string())
}

/// Write `items` to `path` atomically (unique O_EXCL temp + rename,
/// issue #51); a symlinked `profiles/<slug>` ancestor of `path` is
/// rejected before any directory creation or write.
fn save_to(path: &Path, items: &[RatingItem]) -> Result<(), String> {
    use std::fs;
    crate::history::ensure_profile_containment(path)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let value = serde_json::Value::Array(items.iter().map(to_json).collect());
    let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    crate::util::atomic_write_unique(path, format!("{text}\n").as_bytes(), false)
        .map_err(|e| e.to_string())
}

/// The fail-closed mutation gate (issue #51, mirroring the collections
/// save refusal): an explicitly invalid `$PLAYR_PROFILE` or a failed
/// containment check refuses before any load-modify-write.
fn with_mutation_path<T>(f: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
    if crate::history::env_profile_is_explicitly_invalid() {
        return Err(format!(
            "invalid profile in ${} (expected a valid slug); refusing to save to the default profile",
            crate::history::PROFILE_ENV
        ));
    }
    let path = ratings_path();
    crate::history::validate_profile_containment(&path)?;
    f(&path)
}

fn set_in(path: &Path, media: &MediaRef, value: RatingValue) -> Result<RatingItem, String> {
    let mut item = RatingItem::new(media, value);
    item.id = validate_rating_id(&item.id)?;
    let mut items = list_from(path);
    // One rating per title: any existing entry matching by id, TMDB
    // id, or normalized title is replaced (like -> dislike switches
    // and re-rates under a different local id collapse to one row).
    items.retain(|existing| {
        !rating_matches(existing, &item.id, item.tmdb_id.as_deref(), &item.title)
    });
    if items.len() >= MAX_RATINGS {
        return Err(format!("You can rate at most {MAX_RATINGS} titles"));
    }
    items.push(item.clone());
    save_to(path, &items)?;
    Ok(item)
}

fn clear_in(path: &Path, media: &MediaRef) -> Result<(), String> {
    let tmdb = tmdb_id_for(media);
    let id = media.id.trim();
    let mut items = list_from(path);
    items.retain(|existing| !rating_matches(existing, id, tmdb.as_deref(), &media.title));
    save_to(path, &items)
}

/// Rate `media` like/dislike for this profile and persist immediately.
///
/// Replaces any existing rating matching the title by id, TMDB id, or
/// normalized title, so there is always at most one rating per title.
///
/// # Errors
/// Invalid profile/containment, a blank/overlong id, the
/// [`MAX_RATINGS`] limit, or a write failure.
pub fn set(media: &MediaRef, value: RatingValue) -> Result<RatingItem, String> {
    with_mutation_path(|path| set_in(path, media, value))
}

/// Remove any rating matching `media` (by id, TMDB id, or normalized
/// title) and persist. Clearing an unrated title is a persisted no-op.
///
/// # Errors
/// Invalid profile/containment or a write failure.
pub fn clear(media: &MediaRef) -> Result<(), String> {
    with_mutation_path(|path| clear_in(path, media))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::vistora::services::ExternalIds;

    fn media(id: &str, title: &str, tmdb: Option<&str>, genres: &[&str]) -> MediaRef {
        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            kind_label: "movie".to_string(),
            external_ids: ExternalIds {
                tmdb: tmdb.map(ToString::to_string),
                ..ExternalIds::default()
            },
            genres: genres.iter().map(ToString::to_string).collect(),
            play_target: Some(format!("{title} target")),
            ..MediaRef::default()
        }
    }

    fn corrupt_backups(dir: &Path, file_name: &str) -> Vec<PathBuf> {
        let prefix = format!("{file_name}.corrupt-");
        let mut backups: Vec<PathBuf> = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with(&prefix)
                            && Path::new(name).extension().is_some_and(|ext| ext == "bak")
                    })
            })
            .collect();
        backups.sort();
        backups
    }

    #[test]
    fn round_trip_set_switch_by_tmdb_and_clear() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(RATINGS_FILE);
        let fav = media(
            "cand-fav",
            "Fav Film",
            Some("42"),
            &["Drama", "drama", " Sci-Fi "],
        );

        let saved = set_in(&path, &fav, RatingValue::Like).expect("set like");
        assert_eq!(saved.value, RatingValue::Like);
        assert_eq!(saved.tmdb_id.as_deref(), Some("42"));
        assert_eq!(saved.genres, ["Drama", "Sci-Fi"]);

        let loaded = list_from(&path);
        assert_eq!(loaded, vec![saved]);
        assert_eq!(rating_for(&loaded, &fav), Some(RatingValue::Like));
        // Same TMDB id under a different local id/title still matches.
        let renamed = media("local-copy", "Fav Film (2020)", Some("42"), &[]);
        assert_eq!(rating_for(&loaded, &renamed), Some(RatingValue::Like));
        assert_eq!(
            rating_for(&loaded, &media("x", "fav film!", None, &[])),
            Some(RatingValue::Like)
        );

        // Switching like -> dislike replaces the one entry keyed by tmdb.
        set_in(&path, &renamed, RatingValue::Dislike).expect("set dislike");
        let loaded = list_from(&path);
        assert_eq!(loaded.len(), 1, "one rating per title: {loaded:?}");
        assert_eq!(loaded[0].value, RatingValue::Dislike);
        assert_eq!(loaded[0].id, "local-copy");

        clear_in(&path, &fav).expect("clear");
        assert_eq!(list_from(&path), [] as [RatingItem; 0]);
        assert_eq!(rating_for(&list_from(&path), &fav), None);
    }

    #[test]
    fn blank_id_rating_is_rejected() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(RATINGS_FILE);
        let blank = media("   ", "No Id", None, &[]);
        assert!(set_in(&path, &blank, RatingValue::Like).is_err());
        assert!(!path.exists(), "rejected rating writes nothing");
    }

    #[test]
    fn list_from_quarantines_garbage_once_and_returns_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(RATINGS_FILE);
        let garbage: &[u8] = b"\xff\xfe\x00 not json {";
        fs::write(&path, garbage).expect("write garbage");

        assert_eq!(list_from(&path), [] as [RatingItem; 0]);
        assert!(!path.exists(), "corrupt original moved aside");
        let backups = corrupt_backups(dir.path(), RATINGS_FILE);
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);
        assert_eq!(list_from(&path), [] as [RatingItem; 0]);
        assert_eq!(corrupt_backups(dir.path(), RATINGS_FILE).len(), 1);
    }

    #[test]
    fn list_from_quarantines_non_array_and_ignores_missing() {
        for text in ["{}", "\"nope\"", "42"] {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join(RATINGS_FILE);
            fs::write(&path, text).expect("write");
            assert!(list_from(&path).is_empty(), "input {text}");
            assert_eq!(corrupt_backups(dir.path(), RATINGS_FILE).len(), 1);
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(RATINGS_FILE);
        assert_eq!(list_from(&path), [] as [RatingItem; 0]);
        assert_eq!(
            fs::read_dir(dir.path()).expect("read dir").count(),
            0,
            "missing-file load must not create files"
        );
    }

    #[test]
    fn list_from_sanitizes_bad_entries_without_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(RATINGS_FILE);
        let overlong = "x".repeat(MAX_RATING_ID_CHARS + 1);
        let text = format!(
            r#"[
                {{"id":"a","title":"Fav","kind_label":"movie","year":2001,"play_target":"Fav","tmdb_id":"42","genres":["Drama","drama",""],"episode_label":null,"value":"like"}},
                {{"id":"a","title":"Duplicate Id","kind_label":"movie","year":null,"play_target":null,"tmdb_id":null,"genres":[],"episode_label":null,"value":"dislike"}},
                {{"id":"b","title":"Bad Value","kind_label":"movie","year":null,"play_target":null,"tmdb_id":null,"genres":[],"episode_label":null,"value":"meh"}},
                {{"id":"  ","title":"Blank Id","kind_label":"movie","year":null,"play_target":null,"tmdb_id":null,"genres":[],"episode_label":null,"value":"like"}},
                {{"id":"{overlong}","title":"Overlong","kind_label":"movie","year":null,"play_target":null,"tmdb_id":null,"genres":[],"episode_label":null,"value":"like"}},
                {{"title":"No Id Key","value":"like"}}
            ]"#
        );
        fs::write(&path, text).expect("write");
        let loaded = list_from(&path);
        assert_eq!(loaded.len(), 1, "{loaded:?}");
        assert_eq!(loaded[0].id, "a");
        assert_eq!(loaded[0].value, RatingValue::Like, "first entry wins");
        assert_eq!(loaded[0].genres, ["Drama"]);
        assert!(path.exists(), "partially valid file stays");
        assert_eq!(corrupt_backups(dir.path(), RATINGS_FILE).len(), 0);
    }

    #[test]
    fn set_in_enforces_max_ratings_but_allows_replacement_at_limit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(RATINGS_FILE);
        let seeded: Vec<RatingItem> = (0..MAX_RATINGS)
            .map(|index| RatingItem {
                id: format!("seed-{index}"),
                title: format!("Seed {index}"),
                kind_label: "movie".to_string(),
                year: None,
                play_target: None,
                tmdb_id: None,
                genres: Vec::new(),
                episode_label: None,
                value: RatingValue::Like,
            })
            .collect();
        save_to(&path, &seeded).expect("seed at limit");

        let error = set_in(
            &path,
            &media("overflow", "Overflow", None, &[]),
            RatingValue::Like,
        )
        .expect_err("over limit");
        assert!(error.contains("at most"), "{error}");
        assert_eq!(list_from(&path).len(), MAX_RATINGS);

        // Replacing an existing title at the limit still works.
        set_in(
            &path,
            &media("seed-0", "Seed 0", None, &[]),
            RatingValue::Dislike,
        )
        .expect("replace at limit");
        let loaded = list_from(&path);
        assert_eq!(loaded.len(), MAX_RATINGS);
        assert_eq!(
            loaded
                .iter()
                .filter(|i| i.value == RatingValue::Dislike)
                .count(),
            1
        );
    }

    #[test]
    fn per_profile_paths_are_isolated() {
        let dir = tempfile::tempdir().expect("tempdir");
        let alice = dir.path().join("profiles/alice").join(RATINGS_FILE);
        let bob = dir.path().join("profiles/bob").join(RATINGS_FILE);
        set_in(&alice, &media("a", "Alpha", None, &[]), RatingValue::Like).expect("alice");
        set_in(&bob, &media("a", "Alpha", None, &[]), RatingValue::Dislike).expect("bob");

        clear_in(&alice, &media("a", "Alpha", None, &[])).expect("clear alice");
        assert_eq!(list_from(&alice), [] as [RatingItem; 0]);
        assert_eq!(list_from(&bob)[0].value, RatingValue::Dislike);
    }

    #[test]
    fn ratings_path_for_profile_keeps_default_canonical_and_nests_named() {
        assert_eq!(
            ratings_path_for_profile(None),
            crate::history::canonical_history_path()
                .parent()
                .expect("parent")
                .join(RATINGS_FILE)
        );
        assert_eq!(
            ratings_path_for_profile(Some("../x")),
            ratings_path_for_profile(None)
        );
        assert_eq!(
            ratings_path_for_profile(Some("alice")),
            crate::history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("profiles")
                .join("alice")
                .join(RATINGS_FILE)
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside");
        let profiles = dir.path().join("profiles");
        fs::create_dir_all(&profiles).expect("mkdir");
        std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("symlink");
        let path = profiles.join("alice").join(RATINGS_FILE);
        assert!(save_to(&path, &[]).is_err());
        assert!(!outside.path().join(RATINGS_FILE).exists());
    }
}
