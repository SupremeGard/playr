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
//! Persistence mirrors `watchlist_service` (issue #51) via the shared
//! store helpers (`services::store`): atomic writes, corrupt-file
//! quarantine, profile-symlink containment on
//! every save, and the bounds below (at most [`MAX_RATINGS`]
//! ratings, ids capped at [`MAX_RATING_ID_CHARS`] chars, genres
//! deduped/capped at [`MAX_RATING_GENRES`]).

use std::path::Path;

#[cfg(test)]
use std::path::PathBuf;

use super::super::MediaRef;
use super::super::ProfileContext;
use super::super::error::{Result, ServiceError};
use super::super::{MediaKind, kind_label_for};
use super::super::{decode_string_array, guarded_profile_path, load_json_from, save_json_array_to};

#[cfg(test)]
use super::super::profile_scoped_path;

/// Ratings file name, beside the history/watchlist files.
pub(crate) const RATINGS_FILE: &str = "vistora-ratings.json";
/// Maximum ratings kept per profile.
pub(crate) const MAX_RATINGS: usize = 1000;
/// Sanity bound for a rating id.
pub(crate) const MAX_RATING_ID_CHARS: usize = 4096;
/// Maximum genres stored per rating.
pub(crate) const MAX_RATING_GENRES: usize = 32;

/// One explicit rating value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RatingValue {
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
pub(crate) struct RatingItem {
    /// Stable id (path, magnet, `tmdb-{movie|tv}-{id}`, …).
    pub id: String,
    /// Display title captured when the rating was made.
    pub title: String,
    /// Serialization mirror only (boundary-owned, issue #90): the
    /// exact `kind_label` spelling written to disk by `to_json` and
    /// restored by `from_json`; producers derive it from `kind` via
    /// `kind_label_for`. Runtime code must never read this field —
    /// match on `kind` instead. It is retained rather than derived
    /// solely from `kind` on save because [`MediaKind`] cannot
    /// losslessly represent every spelling found in existing files
    /// (`"episode"` in this store, unknown labels such as
    /// `"podcast"`): deriving on save would rewrite those spellings
    /// and, after reload, their structured kind.
    pub kind_label: String,
    /// Structured kind (issue #90): producers set it from the
    /// `MediaRef::kind` structured kind; loaded from the legacy
    /// `kind_label` via [`MediaKind::from_legacy_label`],
    /// [`MediaKind::Generic`] when unrecognised/empty (lossy on
    /// reload: `LocalVideo`/`ExternalRef` → `Movie`,
    /// `Season`/`Episode` → `Series`). This is the runtime kind;
    /// `kind_label` above is only its persisted spelling mirror.
    pub kind: MediaKind,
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
            kind_label: kind_label_for(media.kind).to_string(),
            kind: media.kind,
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
pub(crate) fn rating_for(items: &[RatingItem], media: &MediaRef) -> Option<RatingValue> {
    let tmdb = tmdb_id_for(media);
    items
        .iter()
        .find(|item| rating_matches(item, &media.id, tmdb.as_deref(), &media.title))
        .map(|item| item.value)
}

/// The ratings file for `profile`: canonical sibling for the default
/// profile (`None`, empty, or invalid) and
/// `profiles/<slug>/vistora-ratings.json` for a valid named profile.
#[must_use]
#[cfg(test)]
pub(crate) fn ratings_path_for_profile(
    state_home: Option<&Path>,
    profile: Option<&str>,
) -> PathBuf {
    profile_scoped_path(state_home, RATINGS_FILE, profile)
}

/// Load `ctx`'s ratings; a missing/corrupt file loads as empty
/// (issue #51 front-door guard, mirroring `watchlist_service::list`).
#[must_use]
pub(crate) fn list(ctx: &ProfileContext) -> Vec<RatingItem> {
    let Ok(path) = guarded_profile_path(ctx, RATINGS_FILE) else {
        return Vec::new();
    };
    list_from(&path)
}

/// Load the ratings at `path`; see [`list`] for the fallback rules.
///
/// A file that exists but is unparseable (invalid UTF-8/JSON or a
/// non-array top level) is quarantined once via the shared store
/// loader; individually bad entries are skipped/sanitized by
/// [`sanitize_loaded`] without quarantining.
fn list_from(path: &Path) -> Vec<RatingItem> {
    load_json_from(path, decode_loaded).unwrap_or_default()
}

/// The accepted shape for the shared store loader: a JSON array
/// whose well-formed rows decode via [`from_json`] and are then
/// bounded by [`sanitize_loaded`].
fn decode_loaded(value: &serde_json::Value) -> Option<Vec<RatingItem>> {
    let rows = value.as_array()?;
    Some(sanitize_loaded(rows.iter().filter_map(from_json).collect()))
}

fn from_json(value: &serde_json::Value) -> Option<RatingItem> {
    let object = value.as_object()?;
    let string = |key: &str| object.get(key).and_then(serde_json::Value::as_str);
    let kind_label = string("kind_label").unwrap_or_default().to_string();
    Some(RatingItem {
        id: string("id")?.to_string(),
        title: string("title").unwrap_or_default().to_string(),
        kind: MediaKind::from_legacy_label(&kind_label).unwrap_or(MediaKind::Generic),
        kind_label,
        year: object.get("year").and_then(serde_json::Value::as_i64),
        play_target: string("play_target").map(ToString::to_string),
        tmdb_id: string("tmdb_id").map(ToString::to_string),
        genres: object
            .get("genres")
            .and_then(decode_string_array)
            .unwrap_or_default(),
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
            kind: item.kind,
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
/// `ServiceError::Validation` for blank or overlong ids (a title with no
/// stable identity can never be rated — it would collide with every
/// other such row).
fn validate_rating_id(raw: &str) -> Result<String> {
    let id = raw.trim();
    if id.is_empty() {
        return Err(ServiceError::Validation(
            "This title has no stable id to rate".to_string(),
        ));
    }
    if id.chars().count() > MAX_RATING_ID_CHARS {
        return Err(ServiceError::Validation(format!(
            "This title's id is too long to rate (max {MAX_RATING_ID_CHARS} characters)"
        )));
    }
    Ok(id.to_string())
}

/// Write `items` to `path` atomically (unique O_EXCL temp + rename,
/// issue #51); a symlinked `profiles/<slug>` ancestor of `path` is
/// rejected before any directory creation or write.
fn save_to(path: &Path, items: &[RatingItem]) -> Result<()> {
    save_json_array_to(path, items.iter().map(to_json))
}

/// The fail-closed mutation gate (issue #51, mirroring the collections
/// save refusal): a failed containment check refuses before any
/// load-modify-write.
fn with_mutation_path<T>(ctx: &ProfileContext, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let path = guarded_profile_path(ctx, RATINGS_FILE)?;
    f(&path)
}

/// One queued rating mutation (issue #112): captured on the UI thread
/// and applied to the full persisted list in the background.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RatingChange {
    /// Set/replace the rating for `media` with `value`.
    Set {
        /// Rated title.
        media: MediaRef,
        /// Requested like/dislike value.
        value: RatingValue,
    },
    /// Clear any rating matching `media`.
    Clear {
        /// Title whose rating is removed.
        media: MediaRef,
    },
}

fn validated_rating_item(media: &MediaRef, value: RatingValue) -> Result<RatingItem> {
    let mut item = RatingItem::new(media, value);
    item.id = validate_rating_id(&item.id)?;
    Ok(item)
}

fn remove_matching_item(items: &mut Vec<RatingItem>, item: &RatingItem) {
    // One rating per title: any existing entry matching by id, TMDB
    // id, or normalized title is replaced (like -> dislike switches
    // and re-rates under a different local id collapse to one row).
    items.retain(|existing| {
        !rating_matches(existing, &item.id, item.tmdb_id.as_deref(), &item.title)
    });
}

fn remove_matching_media(items: &mut Vec<RatingItem>, media: &MediaRef) {
    let tmdb = tmdb_id_for(media);
    let id = media.id.trim();
    items.retain(|existing| !rating_matches(existing, id, tmdb.as_deref(), &media.title));
}

/// Apply a set mutation to an in-memory rating list using the
/// service's id validation and match rules (issue #112: the shell's
/// optimistic update reuses the exact persistence semantics).
///
/// # Errors
/// `ServiceError::Validation` for a blank/overlong id or the
/// [`MAX_RATINGS`] limit.
pub(crate) fn apply_set_in_memory(
    items: &mut Vec<RatingItem>,
    media: &MediaRef,
    value: RatingValue,
) -> Result<RatingItem> {
    let item = validated_rating_item(media, value)?;
    remove_matching_item(items, &item);
    if items.len() >= MAX_RATINGS {
        return Err(ServiceError::Validation(format!(
            "You can rate at most {MAX_RATINGS} titles"
        )));
    }
    items.push(item.clone());
    Ok(item)
}

/// Apply a clear mutation to an in-memory rating list using the
/// service's id/TMDB/title match rules (issue #112).
pub(crate) fn apply_clear_in_memory(items: &mut Vec<RatingItem>, media: &MediaRef) {
    remove_matching_media(items, media);
}

#[cfg(test)]
fn set_in(path: &Path, media: &MediaRef, value: RatingValue) -> Result<RatingItem> {
    let mut items = list_from(path);
    let item = apply_set_in_memory(&mut items, media, value)?;
    save_to(path, &items)?;
    Ok(item)
}

#[cfg(test)]
fn clear_in(path: &Path, media: &MediaRef) -> Result<()> {
    let mut items = list_from(path);
    apply_clear_in_memory(&mut items, media);
    save_to(path, &items)
}

/// Apply a batch of queued rating mutations in order with one atomic
/// load/save (issue #112).
///
/// # Errors
/// Those of [`with_mutation_path`], `apply_set_in_memory`'s
/// validation, or [`save_to`].
pub(crate) fn apply_changes(ctx: &ProfileContext, changes: &[RatingChange]) -> Result<()> {
    with_mutation_path(ctx, |path| {
        let mut items = list_from(path);
        for change in changes {
            match change {
                RatingChange::Set { media, value } => {
                    apply_set_in_memory(&mut items, media, *value)?;
                }
                RatingChange::Clear { media } => apply_clear_in_memory(&mut items, media),
            }
        }
        save_to(path, &items)
    })
}

/// Rate `media` like/dislike for this profile and persist immediately.
///
/// Replaces any existing rating matching the title by id, TMDB id, or
/// normalized title, so there is always at most one rating per title.
///
/// # Errors
/// `ServiceError::Validation` for a blank/overlong id or the
/// [`MAX_RATINGS`] limit, `ServiceError::Containment` when profile
/// containment refuses the path, or `ServiceError::Io` /
/// `ServiceError::Json` when the file cannot be written.
#[cfg(test)]
pub(crate) fn set(
    ctx: &ProfileContext,
    media: &MediaRef,
    value: RatingValue,
) -> Result<RatingItem> {
    with_mutation_path(ctx, |path| set_in(path, media, value))
}

/// Remove any rating matching `media` (by id, TMDB id, or normalized
/// title) and persist. Clearing an unrated title is a persisted no-op.
///
/// # Errors
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
#[cfg(test)]
pub(crate) fn clear(ctx: &ProfileContext, media: &MediaRef) -> Result<()> {
    with_mutation_path(ctx, |path| clear_in(path, media))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::super::{StateHomeGuard, corrupt_backups};
    use super::*;
    use crate::vistora::services::ExternalIds;

    fn media(id: &str, title: &str, tmdb: Option<&str>, genres: &[&str]) -> MediaRef {
        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            kind: MediaKind::Movie,
            external_ids: ExternalIds {
                tmdb: tmdb.map(ToString::to_string),
                ..ExternalIds::default()
            },
            genres: genres.iter().map(ToString::to_string).collect(),
            play_target: Some(format!("{title} target")),
            ..MediaRef::default()
        }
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
    fn apply_changes_coalesces_batch_and_ends_at_latest_rating() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let other = media("other", "Other Film", None, &[]);
        let fav = media("fav", "Fav Film", Some("42"), &["Drama"]);
        set(&ctx, &other, RatingValue::Dislike).expect("seed other");

        apply_changes(
            &ctx,
            &[
                RatingChange::Set {
                    media: fav.clone(),
                    value: RatingValue::Like,
                },
                RatingChange::Set {
                    media: fav.clone(),
                    value: RatingValue::Dislike,
                },
                RatingChange::Clear {
                    media: other.clone(),
                },
            ],
        )
        .expect("apply batch");

        let loaded = list(&ctx);
        assert_eq!(loaded.len(), 1, "batch ends at latest state: {loaded:?}");
        assert_eq!(loaded[0].id, "fav");
        assert_eq!(loaded[0].value, RatingValue::Dislike);
    }

    #[test]
    fn apply_changes_preserves_unrelated_and_named_profile_isolation() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let alice = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let bob = ProfileContext::from_validated_slug(Some("bob".to_string()));
        let keep = media("keep", "Keep Film", None, &[]);
        let shared = media("shared", "Shared Film", None, &[]);
        set(&alice, &keep, RatingValue::Like).expect("seed alice");
        save_to(&bob.path(RATINGS_FILE), &[]).expect("seed bob empty");

        apply_changes(
            &alice,
            &[RatingChange::Set {
                media: shared.clone(),
                value: RatingValue::Dislike,
            }],
        )
        .expect("alice batch");
        let loaded = list(&alice);
        assert_eq!(loaded.len(), 2);
        assert_eq!(rating_for(&loaded, &keep), Some(RatingValue::Like));
        assert!(list(&bob).is_empty(), "bob's file stays isolated");
    }

    #[test]
    fn in_memory_helpers_match_persistence_rules() {
        let fav = media("fav", "Fav Film", Some("42"), &["Drama"]);
        let renamed = media("copy", "Fav Film", Some("42"), &[]);
        let mut items = Vec::new();
        let saved = apply_set_in_memory(&mut items, &fav, RatingValue::Like).expect("set");
        assert_eq!(items, vec![saved.clone()]);
        apply_set_in_memory(&mut items, &renamed, RatingValue::Dislike).expect("replace");
        assert_eq!(items.len(), 1, "same TMDB id replaces the row");
        assert_eq!(items[0].id, "copy");
        apply_clear_in_memory(&mut items, &fav);
        assert!(items.is_empty(), "clear matches by TMDB id");
        let blank = media("   ", "No Id", None, &[]);
        assert!(apply_set_in_memory(&mut items, &blank, RatingValue::Like).is_err());
        assert!(items.is_empty(), "invalid id changes nothing");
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
        assert_eq!(loaded[0].kind, MediaKind::Movie);
        assert!(path.exists(), "partially valid file stays");
        assert_eq!(corrupt_backups(dir.path(), RATINGS_FILE).len(), 0);
    }

    #[test]
    fn legacy_json_loads_structured_kind_from_kind_label() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(RATINGS_FILE);
        let text = r#"[
            {"id":"series-1","title":"Series One","kind_label":"series","value":"like"},
            {"id":"episode-1","title":"Episode One","kind_label":"episode","value":"like"},
            {"id":"podcast-1","title":"Podcast One","kind_label":"podcast","value":"dislike"},
            {"id":"missing-1","title":"Missing Label","value":"like"}
        ]"#;
        fs::write(&path, text).expect("write");
        let loaded = list_from(&path);
        assert_eq!(loaded.len(), 4, "{loaded:?}");
        assert_eq!(loaded[0].kind, MediaKind::Series);
        assert_eq!(loaded[0].kind_label, "series");
        assert_eq!(loaded[1].kind, MediaKind::Episode);
        assert_eq!(loaded[1].kind_label, "episode");
        assert_eq!(loaded[2].kind, MediaKind::Generic);
        assert_eq!(loaded[2].kind_label, "podcast");
        assert_eq!(loaded[3].kind, MediaKind::Generic);
        assert_eq!(loaded[3].kind_label, "");
        // Byte-for-byte: every loaded spelling is re-emitted
        // unchanged on save, including ones MediaKind cannot
        // reproduce ("episode", "podcast").
        for (item, expected_spelling) in loaded.iter().zip(["series", "episode", "podcast", ""]) {
            let json = to_json(item);
            assert!(
                json.get("kind").is_none(),
                "to_json must not persist structured kind: {json}"
            );
            assert_eq!(
                json.get("kind_label").and_then(serde_json::Value::as_str),
                Some(expected_spelling),
                "item {} spelling preserved byte-for-byte",
                item.id
            );
            // Save -> load round-trip preserves the structured kind.
            assert_eq!(
                from_json(&json).expect("round-trip parses").kind,
                item.kind,
                "item {} kind round-trips",
                item.id
            );
        }
    }

    #[test]
    fn new_sets_structured_kind_mirroring_media_kind() {
        let episode_media = MediaRef {
            id: "episode-1".to_string(),
            title: "Episode One".to_string(),
            kind: MediaKind::Episode,
            episode_label: Some("S01E02".to_string()),
            ..MediaRef::default()
        };
        let episode = RatingItem::new(&episode_media, RatingValue::Like);
        assert_eq!(episode.kind, MediaKind::Episode);
        assert_eq!(episode.kind_label, "series");
        assert_eq!(episode.episode_label.as_deref(), Some("S01E02"));

        let movie_media = MediaRef {
            id: "movie-1".to_string(),
            title: "Movie One".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        };
        let movie = RatingItem::new(&movie_media, RatingValue::Dislike);
        assert_eq!(movie.kind, MediaKind::Movie);
        assert_eq!(movie.kind_label, "movie");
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
                kind: MediaKind::Movie,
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
        assert!(
            matches!(&error, ServiceError::Validation(text) if text.contains("at most")),
            "{error:?}"
        );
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
        // Explicit carried root (issue #85): exact joins, no env lock needed.
        let dir = tempfile::tempdir().expect("tempdir");
        let root = Some(dir.path());
        let canonical_dir = dir.path().join("playr");
        assert_eq!(
            ratings_path_for_profile(root, None),
            canonical_dir.join(RATINGS_FILE)
        );
        assert_eq!(
            ratings_path_for_profile(root, Some("../x")),
            ratings_path_for_profile(root, None)
        );
        assert_eq!(
            ratings_path_for_profile(root, Some("alice")),
            canonical_dir
                .join("profiles")
                .join("alice")
                .join(RATINGS_FILE)
        );
    }

    #[test]
    fn ctx_set_list_clear_round_trips_named_profile_under_temp_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        assert_eq!(
            ctx.path(RATINGS_FILE),
            dir.path()
                .join("playr")
                .join("profiles")
                .join("alice")
                .join(RATINGS_FILE)
        );
        let fav = media("cand-fav", "Fav Film", Some("42"), &["Drama"]);

        let saved = set(&ctx, &fav, RatingValue::Like).expect("set ctx");
        assert_eq!(list(&ctx), vec![saved]);
        assert_eq!(rating_for(&list(&ctx), &fav), Some(RatingValue::Like));

        clear(&ctx, &fav).expect("clear ctx");
        assert_eq!(list(&ctx), [] as [RatingItem; 0]);
        assert_eq!(rating_for(&list(&ctx), &fav), None);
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
        let result = save_to(&path, &[]);
        assert!(result.is_err(), "symlinked profile dir must be rejected");
        assert!(
            matches!(result, Err(ServiceError::Containment(_))),
            "symlinked profile dir must fail with Containment: {result:?}"
        );
        assert!(!outside.path().join(RATINGS_FILE).exists());
    }
}
