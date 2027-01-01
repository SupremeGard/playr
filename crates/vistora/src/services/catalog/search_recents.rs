#[cfg(test)]
use std::path::{Path, PathBuf};

use super::super::ProfileContext;
use super::super::error::Result;
use super::super::string_recents::{self, DedupPolicy, RecentsPolicy};

pub(crate) const MAX_RECENTS: usize = 20;

const FILE_NAME: &str = "vistora-search-recents.json";

const POLICY: RecentsPolicy = RecentsPolicy {
    max: MAX_RECENTS,
    dedup: DedupPolicy::CaseInsensitive,
};

#[must_use]
#[cfg(test)]
pub(crate) fn recents_path_for_profile(
    state_home: Option<&Path>,
    profile: Option<&str>,
) -> PathBuf {
    string_recents::path_for_profile(state_home, FILE_NAME, profile)
}

#[must_use]
pub(crate) fn list(ctx: &ProfileContext) -> Vec<String> {
    string_recents::list(ctx, FILE_NAME, POLICY)
}

pub(crate) fn record(recents: &mut Vec<String>, query: &str) -> bool {
    string_recents::record(recents, query, POLICY)
}

pub(crate) fn record_explicit(recents: &mut Vec<String>, query: &str, explicit: bool) -> bool {
    explicit && record(recents, query)
}

pub(crate) fn clear(recents: &mut Vec<String>) -> bool {
    string_recents::clear(recents)
}

#[cfg(test)]
fn list_from(path: &Path) -> Vec<String> {
    string_recents::list_from(path, POLICY)
}

#[cfg(test)]
fn sanitize(raw: &[String]) -> Vec<String> {
    string_recents::sanitize(raw, POLICY)
}

pub(crate) fn save(ctx: &ProfileContext, recents: &[String]) -> Result<()> {
    string_recents::save(ctx, FILE_NAME, recents, POLICY)
}

#[cfg(test)]
fn save_to(path: &Path, recents: &[String]) -> Result<()> {
    string_recents::save_to(path, recents, POLICY)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::super::{StateHomeGuard, corrupt_backups};
    use super::*;

    #[test]
    fn record_explicit_only_records_explicit_submits() {
        let mut recents = vec!["Sintel".to_string()];
        assert!(!record_explicit(&mut recents, "sin", false));
        assert!(!record_explicit(&mut recents, "sint", false));
        assert_eq!(recents, ["Sintel"]);
        assert!(record_explicit(&mut recents, "Dune", true));
        assert_eq!(recents, ["Dune", "Sintel"]);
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
    fn ctx_save_then_list_round_trips_named_profile_under_temp_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        save(&ctx, &[" Dune ".to_string(), "Sintel".to_string()]).expect("save ctx");
        assert_eq!(
            ctx.path(FILE_NAME),
            dir.path()
                .join("playr")
                .join("profiles")
                .join("alice")
                .join(FILE_NAME)
        );
        assert_eq!(list(&ctx), ["Dune", "Sintel"]);
    }

    #[test]
    fn recents_path_for_profile_keeps_default_canonical_and_nests_named() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = Some(dir.path());
        let canonical_dir = dir.path().join("playr");
        assert_eq!(
            recents_path_for_profile(root, None),
            canonical_dir.join("vistora-search-recents.json")
        );
        assert_eq!(
            recents_path_for_profile(root, Some("../x")),
            recents_path_for_profile(root, None)
        );
        assert_eq!(
            recents_path_for_profile(root, Some("kid-zone")),
            canonical_dir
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
