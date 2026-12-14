//! Recent search queries (VISTORA-only state, never read by the CLI).
//!
//! One small JSON file next to the watch history
//! (`<state-home>/playr/vistora-search-recents.json`): a JSON array of
//! query strings, most recently submitted first, bounded to
//! [`MAX_RECENTS`]. Written atomically via a sibling temp file + rename,
//! mirroring `watchlist_service::save`.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::history;

/// Maximum number of recorded queries kept (most recent survive).
pub const MAX_RECENTS: usize = 20;

/// The recents file for this process, next to the watch history.
///
/// Profile-aware through [`crate::history::default_history_path`]: a
/// named `$PLAYR_PROFILE` profile keeps its recents under
/// `profiles/<slug>/`; the default profile keeps the exact canonical
/// sibling path (issue #32).
#[must_use]
pub fn recents_path() -> PathBuf {
    crate::history::default_history_path().parent().map_or_else(
        || PathBuf::from("vistora-search-recents.json"),
        |dir| dir.join("vistora-search-recents.json"),
    )
}

/// The recents file for `profile`: the canonical sibling path for the
/// default profile (`None`, empty, or invalid) and
/// `profiles/<slug>/vistora-search-recents.json` for a valid named
/// profile.
#[must_use]
pub fn recents_path_for_profile(profile: Option<&str>) -> PathBuf {
    crate::history::parse_profile_value(profile).map_or_else(
        || {
            crate::history::canonical_history_path()
                .parent()
                .map_or_else(
                    || PathBuf::from("vistora-search-recents.json"),
                    |dir| dir.join("vistora-search-recents.json"),
                )
        },
        |slug| {
            crate::history::state_dir_for_profile(Some(&slug)).join("vistora-search-recents.json")
        },
    )
}

/// Load the recorded queries, most recent first; a missing/corrupt file
/// loads as empty.
#[must_use]
pub fn list() -> Vec<String> {
    // Issue #51 front-door guards (see `watchlist_service::list`).
    if history::env_profile_is_explicitly_invalid() {
        return Vec::new();
    }
    let path = recents_path();
    if history::validate_profile_containment(&path).is_err() {
        return Vec::new();
    }
    list_from(&path)
}

/// Load the recorded queries at `path`; see [`list`] for the fallback rules.
///
/// A file that exists but is unparseable (invalid UTF-8/JSON or a
/// non-array top level) is quarantined once via
/// [`history::quarantine_corrupt`] before the empty list is returned, so
/// the next [`save`] cannot destroy the only copy; a missing or otherwise
/// unreadable file quarantines nothing. Individually bad entries
/// (non-strings, blanks, case-insensitive duplicates past the first) are
/// skipped/deduplicated by [`sanitize`] without quarantining.
fn list_from(path: &Path) -> Vec<String> {
    match fs::read_to_string(path) {
        Ok(text) => {
            if let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&text) {
                let raw: Vec<String> = rows
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect();
                sanitize(&raw)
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

/// Record `query` at the front of `recents` (pure).
///
/// The query is trimmed; blank queries record nothing. Matching is
/// case-insensitive: an existing entry for the same query is removed and
/// the latest casing wins. The list is bounded to [`MAX_RECENTS`].
/// Returns whether the list changed.
pub fn record(recents: &mut Vec<String>, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return false;
    }
    let before = recents.clone();
    recents.retain(|existing| !same_query(existing, trimmed));
    recents.insert(0, trimmed.to_string());
    recents.truncate(MAX_RECENTS);
    *recents != before
}

/// Record `query` only when the submit was explicit (issue #64).
///
/// Debounced auto-searches as the user types must never enter recents:
/// callers pass `explicit = false` for the debounce path and `true`
/// for Enter / button / recent-click submits. Returns whether the
/// list changed (mirrors [`record`]).
pub fn record_explicit(recents: &mut Vec<String>, query: &str, explicit: bool) -> bool {
    explicit && record(recents, query)
}

/// Drop every recorded query (issue #64: the Search page's
/// clear-recents action). Returns whether anything was dropped.
pub fn clear(recents: &mut Vec<String>) -> bool {
    if recents.is_empty() {
        return false;
    }
    recents.clear();
    true
}

/// Trim, drop blanks, deduplicate case-insensitively (first occurrence —
/// the most recent — wins), and bound to [`MAX_RECENTS`] (pure).
fn sanitize(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in raw {
        let trimmed = entry.trim();
        if trimmed.is_empty() || out.iter().any(|kept| same_query(kept, trimmed)) {
            continue;
        }
        out.push(trimmed.to_string());
        if out.len() >= MAX_RECENTS {
            break;
        }
    }
    out
}

/// Whether two queries are the same for dedup purposes: equal after
/// trimming and case-folding.
fn same_query(left: &str, right: &str) -> bool {
    left.trim().to_lowercase() == right.trim().to_lowercase()
}

/// Persist `recents` atomically (sibling temp file + rename).
///
/// The sanitized form (see `sanitize`) is what gets written.
///
/// # Errors
/// `Err(message)` when the file cannot be written.
pub fn save(recents: &[String]) -> Result<(), String> {
    if crate::history::env_profile_is_explicitly_invalid() {
        return Err(format!(
            "invalid profile in ${} (expected a valid slug); refusing to save to the default profile",
            crate::history::PROFILE_ENV
        ));
    }
    save_to(&recents_path(), recents)
}

/// Write `recents` to `path` atomically; the seam [`save`] delegates to.
fn save_to(path: &Path, recents: &[String]) -> Result<(), String> {
    // Issue #51: reject a symlinked `profiles/<slug>` ancestor before
    // creating or writing anything under it (no-op for the default
    // profile); unique O_EXCL temp instead of the fixed `.json.tmp`.
    history::ensure_profile_containment(path)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let value = Value::Array(
        sanitize(recents)
            .into_iter()
            .map(Value::String)
            .collect::<Vec<_>>(),
    );
    let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    crate::util::atomic_write_unique(path, format!("{text}\n").as_bytes(), false)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn record_explicit_only_records_explicit_submits() {
        let mut recents = vec!["Sintel".to_string()];
        // Debounce fragments must not enter recents (issue #64).
        assert!(!record_explicit(&mut recents, "sin", false));
        assert!(!record_explicit(&mut recents, "sint", false));
        assert_eq!(recents, ["Sintel"]);
        // An explicit submit (Enter/button/recent click) records.
        assert!(record_explicit(&mut recents, "Dune", true));
        assert_eq!(recents, ["Dune", "Sintel"]);
        // Explicit but blank still records nothing.
        assert!(!record_explicit(&mut recents, "  ", true));
        assert_eq!(recents, ["Dune", "Sintel"]);
    }

    #[test]
    fn clear_drops_everything_and_reports_what_it_did() {
        let mut recents = vec!["Dune".to_string(), "Sintel".to_string()];
        assert!(clear(&mut recents));
        assert_eq!(recents, Vec::<String>::new());
        assert!(
            !clear(&mut recents),
            "clearing an empty list changes nothing"
        );
    }

    #[test]
    fn record_trims_and_prepends() {
        let mut recents = vec!["Sintel".to_string()];
        assert!(record(&mut recents, "  Dune  "));
        assert_eq!(recents, ["Dune", "Sintel"]);
    }

    #[test]
    fn record_skips_blank_queries() {
        let mut recents = vec!["Dune".to_string()];
        for blank in ["", "   ", "\t\n"] {
            assert!(!record(&mut recents, blank), "input: {blank:?}");
        }
        assert_eq!(recents, ["Dune"]);
    }

    #[test]
    fn record_dedups_case_insensitively_move_to_front_latest_casing_wins() {
        let mut recents = vec!["Dune".to_string(), "Sintel".to_string()];
        assert!(record(&mut recents, "sintel"));
        assert_eq!(recents, ["sintel", "Dune"]);
        assert!(record(&mut recents, "DUNE"));
        assert_eq!(recents, ["DUNE", "sintel"]);
    }

    #[test]
    fn record_at_front_with_same_casing_is_a_no_op() {
        let mut recents = vec!["Dune".to_string(), "Sintel".to_string()];
        assert!(!record(&mut recents, "Dune"));
        assert_eq!(recents, ["Dune", "Sintel"]);
    }

    #[test]
    fn record_bounds_to_twenty_most_recent() {
        let mut recents: Vec<String> = Vec::new();
        for i in 0..25 {
            assert!(record(&mut recents, &format!("q{i}")));
        }
        assert_eq!(recents.len(), MAX_RECENTS);
        assert_eq!(recents.first().map(String::as_str), Some("q24"));
        assert_eq!(recents.last().map(String::as_str), Some("q5"));
    }

    #[test]
    fn sanitize_trims_drops_blanks_dedups_case_insensitively_and_bounds() {
        let raw: Vec<String> = [" Dune ", "", "dune", "Sintel", "  ", "SINTEL"]
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(sanitize(&raw), ["Dune", "Sintel"]);

        let many: Vec<String> = (0..25).map(|i| format!("q{i}")).collect();
        let sanitized = sanitize(&many);
        assert_eq!(sanitized.len(), MAX_RECENTS);
        assert_eq!(sanitized.first().map(String::as_str), Some("q0"));
        assert_eq!(sanitized.last().map(String::as_str), Some("q19"));
    }

    #[test]
    fn save_to_then_list_from_round_trips_through_json_array() {
        let dir = tempfile::tempdir().expect("tempdir");
        // A nested path also exercises parent creation.
        let path = dir
            .path()
            .join("nested")
            .join("vistora-search-recents.json");
        save_to(
            &path,
            &[
                " Dune ".to_string(),
                String::new(),
                "dune".to_string(),
                "Sintel".to_string(),
            ],
        )
        .expect("save_to");

        assert_eq!(list_from(&path), ["Dune", "Sintel"]);

        let text = fs::read_to_string(&path).expect("read back");
        let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
        assert_eq!(value, serde_json::json!(["Dune", "Sintel"]));
    }

    #[test]
    fn list_from_missing_file_is_empty_and_creates_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-search-recents.json");
        assert_eq!(list_from(&path).len(), 0);
        assert_eq!(
            fs::read_dir(dir.path()).expect("read dir").count(),
            0,
            "missing-file load must not create files"
        );
    }

    /// Sibling `.corrupt-*.bak` files for `file_name` inside `dir`, sorted.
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
    fn list_from_quarantines_garbage_file_once_and_returns_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-search-recents.json");
        let garbage: &[u8] = b"\xff\xfe\x00 not json {";
        fs::write(&path, garbage).expect("write garbage file");

        assert_eq!(list_from(&path).len(), 0);
        assert!(!path.exists(), "corrupt original must be moved aside");

        let backups = corrupt_backups(dir.path(), "vistora-search-recents.json");
        assert_eq!(backups.len(), 1, "exactly one quarantine backup");
        assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);

        // Second load sees a missing file: no further quarantine.
        assert_eq!(list_from(&path).len(), 0);
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-search-recents.json").len(),
            1
        );
    }

    #[test]
    fn list_from_quarantines_non_array_json() {
        for text in ["{}", "\"nope\"", "42"] {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("vistora-search-recents.json");
            fs::write(&path, text).expect("write non-array file");

            assert!(list_from(&path).is_empty(), "input: {text}");
            assert!(!path.exists(), "non-array original quarantined: {text}");
            let backups = corrupt_backups(dir.path(), "vistora-search-recents.json");
            assert_eq!(backups.len(), 1, "input: {text}");
        }
    }

    #[test]
    fn recents_path_for_profile_keeps_default_canonical_and_nests_named() {
        assert_eq!(
            recents_path_for_profile(None),
            crate::history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("vistora-search-recents.json")
        );
        assert_eq!(
            recents_path_for_profile(Some("../x")),
            recents_path_for_profile(None)
        );
        assert_eq!(
            recents_path_for_profile(Some("kid-zone")),
            crate::history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("profiles")
                .join("kid-zone")
                .join("vistora-search-recents.json")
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
        let path = profiles.join("alice").join("vistora-search-recents.json");

        let result = save_to(&path, &["Dune".to_string()]);
        assert!(result.is_err(), "symlinked profile dir must be rejected");
        assert!(
            !outside.path().join("vistora-search-recents.json").exists(),
            "no write may escape through the symlink"
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_to_does_not_follow_symlink_at_old_fixed_temp_name() {
        // Issue #51: old temp name was `<file>.json.tmp` (predictable)
        // opened with truncate.
        let dir = tempfile::tempdir().expect("tempdir");
        let victim = dir.path().join("victim.txt");
        fs::write(&victim, "victim").expect("write victim");
        let path = dir.path().join("vistora-search-recents.json");
        let old_temp = path.with_extension("json.tmp");
        std::os::unix::fs::symlink(&victim, &old_temp).expect("plant temp symlink");

        save_to(&path, &["Dune".to_string()]).expect("save_to");

        assert_eq!(
            fs::read_to_string(&victim).expect("read victim"),
            "victim",
            "pre-planted temp symlink must not be followed"
        );
        assert_eq!(list_from(&path), ["Dune"]);
    }

    #[test]
    fn list_from_valid_array_skips_bad_entries_without_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-search-recents.json");
        let text = r#"[" Dune ", "", 42, null, "Sintel", "dune"]"#;
        fs::write(&path, text).expect("write recents file");

        assert_eq!(list_from(&path), ["Dune", "Sintel"]);
        assert!(path.exists(), "partially valid file stays in place");
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-search-recents.json").len(),
            0
        );
    }
}
