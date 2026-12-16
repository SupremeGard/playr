//! Persistent watchlist (VISTORA-only state, never read by the CLI).
//!
//! One small JSON file next to the watch history
//! (`<state-home>/playr/vistora-watchlist.json`), written atomically via a
//! sibling temp file + rename, mirroring `history::save`.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::super::MediaRef;
use super::super::ProfileContext;
use super::super::error::Result;
use super::super::{MediaKind, kind_label_for};
use super::super::{guarded_profile_path, load_json_from, profile_scoped_path, save_json_array_to};

/// Watchlist file name, beside the history/ratings files.
const FILE_NAME: &str = "vistora-watchlist.json";

/// One saved title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WatchlistItem {
    /// Stable id (path, magnet, or normalized title key).
    pub id: String,
    /// Display title.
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
    /// `MediaRef`/`CollectionMember` structured kind; loaded from the
    /// legacy `kind_label` via [`MediaKind::from_legacy_label`],
    /// [`MediaKind::Generic`] when unrecognised/empty (lossy on
    /// reload: `LocalVideo`/`ExternalRef` → `Movie`,
    /// `Season`/`Episode` → `Series`). This is the runtime kind;
    /// `kind_label` above is only its persisted spelling mirror.
    pub kind: MediaKind,
    /// Release year, when known.
    pub year: Option<i64>,
    /// Playback target to hand the playback service, when confirmed.
    pub play_target: Option<String>,
    /// When the title was saved, in Unix seconds (issue #80 B7d: the
    /// Watchlist "Recently added" tab sorts by it). Entries persisted
    /// before this field existed load as `0` and sort last.
    pub added_at: u64,
}

/// Current Unix time in seconds (`0` before the epoch / on clock
/// failure — the same u64 boundary the app shell uses for stats).
fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

impl From<&MediaRef> for WatchlistItem {
    fn from(media: &MediaRef) -> Self {
        Self {
            id: media.id.clone(),
            title: media.title.clone(),
            kind_label: kind_label_for(media.kind).to_string(),
            kind: media.kind,
            year: media.year,
            play_target: media.play_target.clone(),
            added_at: unix_now_secs(),
        }
    }
}

/// The watchlist file for `profile`: the canonical sibling path for the
/// default profile (`None`, empty, or invalid) and
/// `profiles/<slug>/vistora-watchlist.json` for a valid named profile.
#[must_use]
pub(crate) fn watchlist_path_for_profile(
    state_home: Option<&Path>,
    profile: Option<&str>,
) -> PathBuf {
    profile_scoped_path(state_home, FILE_NAME, profile)
}

/// Load the watchlist for `ctx`'s profile; a missing/corrupt file
/// loads as empty.
///
/// Issue #51 front-door guard (in the shared store loader): a
/// symlinked profile dir loads nothing (never the default profile's
/// watchlist through the tolerant path helpers); `save` surfaces
/// the matching error. A file that exists but is unparseable
/// (invalid UTF-8/JSON or a non-array top level) is quarantined
/// once before the empty list is returned, so the next save cannot
/// destroy the only copy; a missing or otherwise unreadable file
/// quarantines nothing.
#[must_use]
pub(crate) fn list(ctx: &ProfileContext) -> Vec<WatchlistItem> {
    let Ok(path) = guarded_profile_path(ctx, FILE_NAME) else {
        return Vec::new();
    };
    list_from(&path)
}

/// Load the watchlist at `path`; see [`list`] for the fallback rules.
fn list_from(path: &Path) -> Vec<WatchlistItem> {
    load_json_from(path, decode_loaded).unwrap_or_default()
}

/// The accepted shape for [`load_json_from`]: a JSON array whose
/// well-formed rows decode via [`from_json`] (bad rows are skipped
/// without quarantining the file).
fn decode_loaded(value: &Value) -> Option<Vec<WatchlistItem>> {
    let rows = value.as_array()?;
    Some(rows.iter().filter_map(from_json).collect())
}

fn from_json(value: &Value) -> Option<WatchlistItem> {
    let object = value.as_object()?;
    let string = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    let kind_label = string("kind_label").unwrap_or_default();
    Some(WatchlistItem {
        id: string("id")?,
        title: string("title")?,
        kind: MediaKind::from_legacy_label(&kind_label).unwrap_or(MediaKind::Generic),
        kind_label,
        year: object.get("year").and_then(Value::as_i64),
        play_target: string("play_target"),
        // Pre-B7d files carry no timestamp: `0` (sorts last in
        // "Recently added"), never a fabricated date.
        added_at: object.get("added_at").and_then(Value::as_u64).unwrap_or(0),
    })
}

fn to_json(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id,
        "title": item.title,
        "kind_label": item.kind_label,
        "year": item.year,
        "play_target": item.play_target,
        "added_at": item.added_at,
    })
}

/// Whether `id` is watchlisted in `ctx`'s profile.
#[must_use]
#[cfg(test)]
pub(crate) fn contains(ctx: &ProfileContext, id: &str) -> bool {
    list(ctx).iter().any(|item| item.id == id)
}

/// One queued watchlist mutation (issue #112): `Add` carries the
/// snapshot captured on the UI thread; `Remove` names the id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WatchlistChange {
    Add(WatchlistItem),
    Remove(String),
}

fn apply_changes_to_items(items: &mut Vec<WatchlistItem>, changes: &[WatchlistChange]) {
    for change in changes {
        match change {
            WatchlistChange::Add(item) => {
                if !items.iter().any(|existing| existing.id == item.id) {
                    items.push(item.clone());
                }
            }
            WatchlistChange::Remove(id) => {
                items.retain(|existing| existing.id != id.as_str());
            }
        }
    }
}

/// Apply a batch of queued watchlist mutations in order with one
/// atomic load/save (issue #112). The full persisted list — including
/// rows hidden from display by moderation — is preserved: each change
/// only touches its own id.
///
/// # Errors
/// Those of [`list`]'s containment guard and [`save_to`].
pub(crate) fn apply_changes(ctx: &ProfileContext, changes: &[WatchlistChange]) -> Result<()> {
    let path = guarded_profile_path(ctx, FILE_NAME)?;
    let mut items = list_from(&path);
    apply_changes_to_items(&mut items, changes);
    save_to(&path, &items)
}

/// Add `media` (no-op when already saved). Committed to disk immediately.
///
/// # Errors
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
#[cfg(test)]
pub(crate) fn add(ctx: &ProfileContext, media: &MediaRef) -> Result<()> {
    apply_changes(ctx, &[WatchlistChange::Add(WatchlistItem::from(media))])
}

/// Remove the entry with `id`.
///
/// # Errors
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
#[cfg(test)]
pub(crate) fn remove(ctx: &ProfileContext, id: &str) -> Result<()> {
    apply_changes(ctx, &[WatchlistChange::Remove(id.to_string())])
}

/// Write `items` to `path` atomically (unique O_EXCL temp + rename,
/// issue #51); the seam [`save`] delegates to. A symlinked
/// `profiles/<slug>` ancestor of `path` is rejected before any
/// directory creation or write.
fn save_to(path: &Path, items: &[WatchlistItem]) -> Result<()> {
    save_json_array_to(path, items.iter().map(to_json))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::super::error::ServiceError;
    use super::super::super::{StateHomeGuard, corrupt_backups};
    use super::*;

    #[test]
    fn list_from_quarantines_garbage_file_once_and_returns_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-watchlist.json");
        let garbage: &[u8] = b"\xff\xfe\x00 not json {";
        fs::write(&path, garbage).expect("write garbage file");

        assert_eq!(list_from(&path).len(), 0);
        assert!(!path.exists(), "corrupt original must be moved aside");

        let backups = corrupt_backups(dir.path(), "vistora-watchlist.json");
        assert_eq!(backups.len(), 1, "exactly one quarantine backup");
        assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);

        // Second load sees a missing file: no further quarantine.
        assert_eq!(list_from(&path).len(), 0);
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-watchlist.json").len(),
            1
        );
    }

    #[test]
    fn list_from_quarantines_non_array_json() {
        for text in ["{}", "\"nope\"", "42"] {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("vistora-watchlist.json");
            fs::write(&path, text).expect("write non-array file");

            assert!(list_from(&path).is_empty(), "input: {text}");
            assert!(!path.exists(), "non-array original quarantined: {text}");
            let backups = corrupt_backups(dir.path(), "vistora-watchlist.json");
            assert_eq!(backups.len(), 1, "input: {text}");
            assert_eq!(
                fs::read_to_string(&backups[0]).expect("read backup"),
                text,
                "input: {text}"
            );
        }
    }

    #[test]
    fn list_from_missing_file_does_not_quarantine_anything() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-watchlist.json");
        assert_eq!(list_from(&path).len(), 0);
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-watchlist.json").len(),
            0
        );
        assert_eq!(
            fs::read_dir(dir.path()).expect("read dir").count(),
            0,
            "missing-file load must not create files"
        );
    }

    #[test]
    fn watchlist_path_for_profile_keeps_default_canonical_and_nests_named() {
        // Explicit carried root (issue #85): exact joins, no env lock needed.
        let dir = tempfile::tempdir().expect("tempdir");
        let root = Some(dir.path());
        let canonical_dir = dir.path().join("playr");
        assert_eq!(
            watchlist_path_for_profile(root, None),
            canonical_dir.join("vistora-watchlist.json")
        );
        assert_eq!(
            watchlist_path_for_profile(root, Some("../x")),
            watchlist_path_for_profile(root, None)
        );
        assert_eq!(
            watchlist_path_for_profile(root, Some("")),
            watchlist_path_for_profile(root, None)
        );
        assert_eq!(
            watchlist_path_for_profile(root, Some("alice")),
            canonical_dir
                .join("profiles")
                .join("alice")
                .join("vistora-watchlist.json")
        );
    }

    #[test]
    fn ctx_add_list_contains_remove_round_trips_named_profile_under_temp_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        assert_eq!(
            ctx.path(FILE_NAME),
            dir.path()
                .join("playr")
                .join("profiles")
                .join("alice")
                .join(FILE_NAME)
        );
        let media = MediaRef {
            id: "sintel".to_string(),
            title: "Sintel".to_string(),
            kind: MediaKind::Movie,
            year: Some(2010),
            ..MediaRef::default()
        };

        add(&ctx, &media).expect("add ctx");
        assert!(contains(&ctx, "sintel"));
        let loaded = list(&ctx);
        assert_eq!(loaded.len(), 1, "one watchlist entry: {loaded:?}");
        assert_eq!(loaded[0].id, "sintel");
        assert_eq!(loaded[0].title, "Sintel");
        assert_eq!(loaded[0].kind, MediaKind::Movie);

        remove(&ctx, "sintel").expect("remove ctx");
        assert!(!contains(&ctx, "sintel"));
        assert_eq!(list(&ctx), [] as [WatchlistItem; 0]);
    }

    #[test]
    fn apply_changes_preserves_unrelated_rows_and_ends_at_latest_intent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let existing = WatchlistItem {
            id: "hidden".to_string(),
            title: "Hidden Existing".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: Some(2000),
            play_target: None,
            added_at: 1,
        };
        let alice = MediaRef {
            id: "alice".to_string(),
            title: "Alice".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        };
        let bob = MediaRef {
            id: "bob".to_string(),
            title: "Bob".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        };
        save_to(&ctx.path(FILE_NAME), std::slice::from_ref(&existing)).expect("seed");
        let bob_item = WatchlistItem::from(&bob);
        apply_changes(
            &ctx,
            &[
                WatchlistChange::Add(WatchlistItem::from(&alice)),
                WatchlistChange::Add(bob_item.clone()),
                WatchlistChange::Remove("alice".to_string()),
            ],
        )
        .expect("apply batch");
        let loaded = list(&ctx);
        assert_eq!(
            loaded,
            vec![existing, bob_item],
            "unrelated hidden row is preserved and add+remove ends at the latest intent"
        );
    }

    #[test]
    fn apply_changes_keeps_named_profiles_isolated() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let alice_ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let bob_ctx = ProfileContext::from_validated_slug(Some("bob".to_string()));
        let media = MediaRef {
            id: "shared-id".to_string(),
            title: "Shared".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        };
        apply_changes(
            &alice_ctx,
            &[WatchlistChange::Add(WatchlistItem::from(&media))],
        )
        .expect("alice add");
        assert!(contains(&alice_ctx, "shared-id"));
        assert!(!contains(&bob_ctx, "shared-id"));
        assert_eq!(list(&bob_ctx), [] as [WatchlistItem; 0]);
    }

    #[cfg(unix)]
    #[test]
    fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let profiles = dir.path().join("profiles");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("plant symlink");
        let path = profiles.join("alice").join("vistora-watchlist.json");

        let result = save_to(&path, &[]);
        assert!(result.is_err(), "symlinked profile dir must be rejected");
        assert!(
            matches!(result, Err(ServiceError::Containment(_))),
            "symlinked profile dir must fail with Containment: {result:?}"
        );
        assert!(
            !outside.path().join("vistora-watchlist.json").exists(),
            "no write may escape through the symlink"
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_to_does_not_follow_symlink_at_old_fixed_temp_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let victim = dir.path().join("victim.txt");
        fs::write(&victim, "victim").expect("write victim");
        let path = dir.path().join("vistora-watchlist.json");
        let old_temp = path.with_extension("json.tmp");
        std::os::unix::fs::symlink(&victim, &old_temp).expect("plant temp symlink");

        save_to(&path, &[]).expect("save_to");

        assert_eq!(
            fs::read_to_string(&victim).expect("read victim"),
            "victim",
            "pre-planted temp symlink must not be followed"
        );
        assert_eq!(list_from(&path), [] as [WatchlistItem; 0]);
        assert!(path.exists());
    }

    #[test]
    fn added_at_round_trips_and_defaults_to_zero_for_old_entries() {
        // New saves persist `added_at`; the Recently-added tab sorts
        // by it.
        let item = WatchlistItem {
            id: "a".to_string(),
            title: "Sintel".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: Some(2010),
            play_target: None,
            added_at: 1_700_000_000,
        };
        let saved = to_json(&item);
        assert!(
            saved.get("kind").is_none(),
            "structured kind not persisted: {saved}"
        );
        let loaded = from_json(&saved).expect("round-trip parses");
        assert_eq!(loaded, item);
        // Pre-B7d JSON without the field loads as 0 (sorts last),
        // never as a fabricated save date.
        let old = from_json(&json!({
            "id": "b", "title": "Old", "kind_label": "movie",
            "year": 2001, "play_target": null,
        }))
        .expect("old entry parses");
        assert_eq!(old.added_at, 0);
    }

    #[test]
    fn list_from_valid_array_with_one_bad_entry_does_not_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-watchlist.json");
        let text = r#"[
            {"id":"a","title":"Sintel","kind_label":"movie","year":2010,"play_target":null},
            {"title":"Broken"}
        ]"#;
        fs::write(&path, text).expect("write watchlist file");

        let loaded = list_from(&path);
        assert_eq!(
            loaded,
            vec![WatchlistItem {
                id: "a".to_string(),
                title: "Sintel".to_string(),
                kind_label: "movie".to_string(),
                kind: MediaKind::Movie,
                year: Some(2010),
                play_target: None,
                // The fixture JSON predates `added_at` (B7d): loads as 0.
                added_at: 0,
            }]
        );
        assert!(path.exists(), "partially valid file stays in place");
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-watchlist.json").len(),
            0
        );
    }

    #[test]
    fn legacy_json_loads_structured_kind_from_kind_label() {
        // Old JSON carries only the legacy label (no structured kind
        // key): the kind is recovered from the label, unknown labels
        // fall back to Generic with the label preserved as written.
        let series = from_json(&json!({
            "id": "a", "title": "Dark", "kind_label": "series",
            "year": 2017, "play_target": null, "added_at": 5,
        }))
        .expect("legacy series entry parses");
        assert_eq!(series.kind, MediaKind::Series);
        assert_eq!(series.kind_label, "series");

        let unknown = from_json(&json!({
            "id": "b", "title": "Show", "kind_label": "podcast",
            "year": null, "play_target": null,
        }))
        .expect("unknown-label entry parses");
        assert_eq!(unknown.kind, MediaKind::Generic);
        assert_eq!(unknown.kind_label, "podcast");

        // The "episode" spelling (never producer-emitted for this
        // store) loads as Episode structured kind.
        let episode = from_json(&json!({
            "id": "c", "title": "Episode One", "kind_label": "episode",
            "year": null, "play_target": null,
        }))
        .expect("episode-label entry parses");
        assert_eq!(episode.kind, MediaKind::Episode);

        let saved = to_json(&series);
        assert!(
            saved.get("kind").is_none(),
            "to_json still writes only kind_label: {saved}"
        );
        assert_eq!(saved["kind_label"], "series");
        // Byte-for-byte: spellings MediaKind cannot reproduce
        // ("podcast", "episode") survive a save unchanged — this is
        // why the serialization mirror field exists.
        assert_eq!(to_json(&unknown)["kind_label"], "podcast");
        assert_eq!(to_json(&episode)["kind_label"], "episode");
        // And each round-trips back to the same structured kind.
        assert_eq!(
            from_json(&to_json(&unknown))
                .expect("podcast round-trips")
                .kind,
            MediaKind::Generic
        );
        assert_eq!(
            from_json(&to_json(&episode))
                .expect("episode round-trips")
                .kind,
            MediaKind::Episode
        );
    }
}
