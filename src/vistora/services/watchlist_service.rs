//! Persistent watchlist (VISTORA-only state, never read by the CLI).
//!
//! One small JSON file next to the watch history
//! (`<state-home>/playr/vistora-watchlist.json`), written atomically via a
//! sibling temp file + rename, mirroring `history::save`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use super::error::{Result, ServiceError};
use super::MediaRef;
use crate::history;

/// One saved title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchlistItem {
    /// Stable id (path, magnet, or normalized title key).
    pub id: String,
    /// Display title.
    pub title: String,
    /// `movie` or `series`.
    pub kind_label: String,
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
            kind_label: media.kind_label.clone(),
            year: media.year,
            play_target: media.play_target.clone(),
            added_at: unix_now_secs(),
        }
    }
}

/// The watchlist file for this process.
///
/// Profile-aware through `history::default_history_path`: a named
/// `$PLAYR_PROFILE` profile keeps its watchlist under
/// `profiles/<slug>/`; the default profile keeps the exact canonical
/// sibling path (issue #32).
#[must_use]
pub fn watchlist_path() -> PathBuf {
    history::default_history_path().parent().map_or_else(
        || PathBuf::from("vistora-watchlist.json"),
        |dir| dir.join("vistora-watchlist.json"),
    )
}

/// The watchlist file for `profile`: the canonical sibling path for the
/// default profile (`None`, empty, or invalid) and
/// `profiles/<slug>/vistora-watchlist.json` for a valid named profile.
#[must_use]
pub fn watchlist_path_for_profile(profile: Option<&str>) -> PathBuf {
    history::parse_profile_value(profile).map_or_else(
        || {
            history::canonical_history_path().parent().map_or_else(
                || PathBuf::from("vistora-watchlist.json"),
                |dir| dir.join("vistora-watchlist.json"),
            )
        },
        |slug| history::state_dir_for_profile(Some(&slug)).join("vistora-watchlist.json"),
    )
}

/// Load the watchlist; a missing/corrupt file loads as empty.
///
/// A file that exists but is unparseable (invalid UTF-8/JSON or a
/// non-array top level) is quarantined once via
/// `history::quarantine_corrupt` before the empty list is returned, so
/// the next save cannot destroy the only copy; a missing or otherwise
/// unreadable file quarantines nothing.
#[must_use]
pub fn list() -> Vec<WatchlistItem> {
    // Issue #51 front-door guards: an explicitly invalid
    // `$PLAYR_PROFILE` or a symlinked profile dir loads nothing
    // (never the default profile's watchlist through the tolerant
    // path helpers); `save` surfaces the matching error.
    if history::env_profile_is_explicitly_invalid() {
        return Vec::new();
    }
    let path = watchlist_path();
    if history::validate_profile_containment(&path).is_err() {
        return Vec::new();
    }
    list_from(&path)
}

/// Load the watchlist at `path`; see [`list`] for the fallback rules.
fn list_from(path: &Path) -> Vec<WatchlistItem> {
    match fs::read_to_string(path) {
        Ok(text) => {
            if let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&text) {
                rows.iter().filter_map(from_json).collect()
            } else {
                history::quarantine_corrupt(path);
                Vec::new()
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            history::quarantine_corrupt(path);
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}

fn from_json(value: &Value) -> Option<WatchlistItem> {
    let object = value.as_object()?;
    let string = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    Some(WatchlistItem {
        id: string("id")?,
        title: string("title")?,
        kind_label: string("kind_label").unwrap_or_default(),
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

/// Whether `id` is watchlisted.
#[must_use]
pub fn contains(id: &str) -> bool {
    list().iter().any(|item| item.id == id)
}

/// Add `media` (no-op when already saved). Committed to disk immediately.
///
/// # Errors
/// `ServiceError::InvalidProfile` when `$PLAYR_PROFILE` is explicitly
/// invalid, `ServiceError::Containment` when profile containment
/// refuses the path, or `ServiceError::Io` / `ServiceError::Json`
/// when the file cannot be written.
pub fn add(media: &MediaRef) -> Result<()> {
    let mut items = list();
    if items.iter().any(|item| item.id == media.id) {
        return Ok(());
    }
    items.push(WatchlistItem::from(media));
    save(&items)
}

/// Remove the entry with `id`.
///
/// # Errors
/// `ServiceError::InvalidProfile` when `$PLAYR_PROFILE` is explicitly
/// invalid, `ServiceError::Containment` when profile containment
/// refuses the path, or `ServiceError::Io` / `ServiceError::Json`
/// when the file cannot be written.
pub fn remove(id: &str) -> Result<()> {
    let mut items = list();
    items.retain(|item| item.id != id);
    save(&items)
}

fn save(items: &[WatchlistItem]) -> Result<()> {
    if history::env_profile_is_explicitly_invalid() {
        return Err(ServiceError::InvalidProfile {
            env: history::PROFILE_ENV,
        });
    }
    save_to(&watchlist_path(), items)
}

/// Write `items` to `path` atomically (unique O_EXCL temp + rename,
/// issue #51); the seam [`save`] delegates to. A symlinked
/// `profiles/<slug>` ancestor of `path` is rejected before any
/// directory creation or write.
fn save_to(path: &Path, items: &[WatchlistItem]) -> Result<()> {
    history::ensure_profile_containment(path).map_err(ServiceError::Containment)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let value = Value::Array(items.iter().map(to_json).collect());
    let text = serde_json::to_string_pretty(&value)?;
    crate::util::atomic_write_unique(path, format!("{text}\n").as_bytes(), false)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// Sibling `.corrupt-*.bak` files for `file_name` inside `dir`, sorted.
    fn corrupt_backups(dir: &Path, file_name: &str) -> Vec<PathBuf> {
        let prefix = format!("{file_name}.corrupt-");
        let mut backups: Vec<PathBuf> = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with(&prefix)
                            && std::path::Path::new(name)
                                .extension()
                                .is_some_and(|ext| ext == "bak")
                    })
            })
            .collect();
        backups.sort();
        backups
    }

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
        // Default profile: exact sibling of the canonical history path.
        assert_eq!(
            watchlist_path_for_profile(None),
            history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("vistora-watchlist.json")
        );
        // Invalid/empty also default (no traversal out of the state dir).
        assert_eq!(
            watchlist_path_for_profile(Some("../x")),
            watchlist_path_for_profile(None)
        );
        assert_eq!(
            watchlist_path_for_profile(Some("")),
            watchlist_path_for_profile(None)
        );
        // Named profile nests under profiles/<slug>/.
        assert_eq!(
            watchlist_path_for_profile(Some("alice")),
            history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("profiles")
                .join("alice")
                .join("vistora-watchlist.json")
        );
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
            year: Some(2010),
            play_target: None,
            added_at: 1_700_000_000,
        };
        let loaded = from_json(&to_json(&item)).expect("round-trip parses");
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
}
