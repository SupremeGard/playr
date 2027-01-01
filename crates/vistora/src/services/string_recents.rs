use std::path::Path;

#[cfg(test)]
use std::path::PathBuf;

use serde_json::Value;

use super::ProfileContext;
use super::error::Result;
use super::{decode_string_array, guarded_profile_path, load_json_from, save_json_array_to};

#[cfg(test)]
use super::profile_scoped_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DedupPolicy {
    CaseInsensitive,
    Exact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RecentsPolicy {
    pub(crate) max: usize,
    pub(crate) dedup: DedupPolicy,
}

#[must_use]
#[cfg(test)]
pub(crate) fn path_for_profile(
    state_home: Option<&Path>,
    file_name: &str,
    profile: Option<&str>,
) -> PathBuf {
    profile_scoped_path(state_home, file_name, profile)
}

#[must_use]
pub(crate) fn list(ctx: &ProfileContext, file_name: &str, policy: RecentsPolicy) -> Vec<String> {
    let Ok(path) = guarded_profile_path(ctx, file_name) else {
        return Vec::new();
    };
    list_from(&path, policy)
}

pub(crate) fn list_from(path: &Path, policy: RecentsPolicy) -> Vec<String> {
    load_json_from(path, |value| {
        decode_string_array(value).map(|raw| sanitize(&raw, policy))
    })
    .unwrap_or_default()
}

pub(crate) fn record(recents: &mut Vec<String>, value: &str, policy: RecentsPolicy) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    let before = recents.clone();
    recents.retain(|existing| !matches_policy(policy.dedup, existing, trimmed));
    recents.insert(0, trimmed.to_string());
    recents.truncate(policy.max);
    *recents != before
}

pub(crate) fn clear(recents: &mut Vec<String>) -> bool {
    if recents.is_empty() {
        return false;
    }
    recents.clear();
    true
}

pub(crate) fn sanitize(raw: &[String], policy: RecentsPolicy) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in raw {
        let trimmed = entry.trim();
        if trimmed.is_empty()
            || out
                .iter()
                .any(|kept| matches_policy(policy.dedup, kept, trimmed))
        {
            continue;
        }
        out.push(trimmed.to_string());
        if out.len() >= policy.max {
            break;
        }
    }
    out
}

fn matches_policy(policy: DedupPolicy, left: &str, right: &str) -> bool {
    match policy {
        DedupPolicy::CaseInsensitive => left.trim().to_lowercase() == right.trim().to_lowercase(),
        DedupPolicy::Exact => left.trim() == right.trim(),
    }
}

pub(crate) fn save(
    ctx: &ProfileContext,
    file_name: &str,
    recents: &[String],
    policy: RecentsPolicy,
) -> Result<()> {
    save_to(&ctx.path(file_name), recents, policy)
}

pub(crate) fn save_to(path: &Path, recents: &[String], policy: RecentsPolicy) -> Result<()> {
    save_json_array_to(
        path,
        sanitize(recents, policy).into_iter().map(Value::String),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;

    #[cfg(unix)]
    use super::super::StateHomeGuard;
    use super::super::corrupt_backups;
    use super::*;

    const SEARCH: RecentsPolicy = RecentsPolicy {
        max: 20,
        dedup: DedupPolicy::CaseInsensitive,
    };
    const COMMAND: RecentsPolicy = RecentsPolicy {
        max: 10,
        dedup: DedupPolicy::Exact,
    };
    const POLICIES: [RecentsPolicy; 2] = [SEARCH, COMMAND];

    #[test]
    fn record_trims_prepends_rejects_blanks_and_reports_changes_for_both_policies() {
        for policy in POLICIES {
            let mut recents = vec!["Sintel".to_string()];
            assert!(record(&mut recents, "  Dune  ", policy), "{policy:?}");
            assert_eq!(recents, ["Dune", "Sintel"], "{policy:?}");
            assert!(!record(&mut recents, "Dune", policy), "{policy:?}");
            assert_eq!(recents, ["Dune", "Sintel"], "{policy:?}");
            for blank in ["", "   ", "\t\n"] {
                assert!(
                    !record(&mut recents, blank, policy),
                    "{policy:?} input: {blank:?}"
                );
            }
            assert_eq!(recents, ["Dune", "Sintel"], "{policy:?}");
        }
    }

    #[test]
    fn case_insensitive_keeps_latest_casing_while_exact_distinguishes_case() {
        let mut insensitive = vec!["  Dune  ".to_string(), "Sintel".to_string()];
        assert!(record(&mut insensitive, "dune", SEARCH));
        assert_eq!(insensitive, ["dune", "Sintel"]);
        assert!(record(&mut insensitive, "DUNE", SEARCH));
        assert_eq!(insensitive, ["DUNE", "Sintel"]);

        let mut exact = vec![" Dune ".to_string(), "Sintel".to_string()];
        assert!(record(&mut exact, "dune", COMMAND));
        assert_eq!(exact, ["dune", " Dune ", "Sintel"]);
        assert!(record(&mut exact, "Dune", COMMAND));
        assert_eq!(exact, ["Dune", "dune", "Sintel"]);
    }

    #[test]
    fn sanitize_dedups_by_policy_preserving_first_casing_and_limits() {
        let raw: Vec<String> = [" Dune ", "", "dune", "Sintel", "  ", "SINTEL"]
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(sanitize(&raw, SEARCH), ["Dune", "Sintel"]);
        assert_eq!(
            sanitize(&raw, COMMAND),
            ["Dune", "dune", "Sintel", "SINTEL"]
        );

        let many: Vec<String> = (0..25).map(|i| format!("q{i}")).collect();
        let search = sanitize(&many, SEARCH);
        assert_eq!(search.len(), 20);
        assert_eq!(search.first().map(String::as_str), Some("q0"));
        assert_eq!(search.last().map(String::as_str), Some("q19"));
        let command = sanitize(&many, COMMAND);
        assert_eq!(command.len(), 10);
        assert_eq!(command.first().map(String::as_str), Some("q0"));
        assert_eq!(command.last().map(String::as_str), Some("q9"));
    }

    #[test]
    fn record_bounds_to_twenty_and_ten_for_both_policies() {
        for (policy, len, last) in [(SEARCH, 20, "q5"), (COMMAND, 10, "q15")] {
            let mut recents: Vec<String> = Vec::new();
            for i in 0..25 {
                assert!(record(&mut recents, &format!("q{i}"), policy), "{policy:?}");
            }
            assert_eq!(recents.len(), len, "{policy:?}");
            assert_eq!(recents.first().map(String::as_str), Some("q24"));
            assert_eq!(recents.last().map(String::as_str), Some(last));
        }
    }

    #[test]
    fn clear_drops_everything_and_reports_whether_it_changed() {
        let mut recents = vec!["Dune".to_string(), "Sintel".to_string()];
        assert!(clear(&mut recents));
        assert_eq!(recents, Vec::<String>::new());
        assert!(!clear(&mut recents));
    }

    #[test]
    fn save_to_then_list_from_round_trips_by_policy() {
        let raw: Vec<String> = [" Dune ", "", "dune", "Sintel", "  ", "SINTEL"]
            .iter()
            .map(ToString::to_string)
            .collect();
        let cases = [
            (SEARCH, vec!["Dune", "Sintel"]),
            (COMMAND, vec!["Dune", "dune", "Sintel", "SINTEL"]),
        ];
        for (policy, expected) in cases {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("nested").join("vistora-recents-test.json");
            save_to(&path, &raw, policy).expect("save_to");
            assert_eq!(list_from(&path, policy), expected, "{policy:?}");
            let text = fs::read_to_string(&path).expect("read back");
            let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
            let expected_value = serde_json::Value::Array(
                expected
                    .iter()
                    .map(|entry| serde_json::Value::String((*entry).to_string()))
                    .collect(),
            );
            assert_eq!(value, expected_value, "{policy:?}");
        }
    }

    #[test]
    fn list_from_quarantines_corrupt_and_non_array_json_and_keeps_partial_arrays_for_both_policies()
    {
        for policy in POLICIES {
            let corrupt_dir = tempfile::tempdir().expect("tempdir corrupt");
            let corrupt_path = corrupt_dir.path().join("vistora-recents-test.json");
            let garbage: &[u8] = b"\xff\xfe\x00 not json {";
            fs::write(&corrupt_path, garbage).expect("write garbage");
            assert!(list_from(&corrupt_path, policy).is_empty(), "{policy:?}");
            assert!(!corrupt_path.exists(), "{policy:?}");
            let backups = corrupt_backups(corrupt_dir.path(), "vistora-recents-test.json");
            assert_eq!(backups.len(), 1, "{policy:?}");
            assert_eq!(
                fs::read(&backups[0]).expect("read backup"),
                garbage,
                "{policy:?}"
            );
            assert!(list_from(&corrupt_path, policy).is_empty(), "{policy:?}");
            assert_eq!(
                corrupt_backups(corrupt_dir.path(), "vistora-recents-test.json").len(),
                1,
                "{policy:?}"
            );

            for text in ["{}", "\"nope\"", "42"] {
                let dir = tempfile::tempdir().expect("tempdir non-array");
                let path = dir.path().join("vistora-recents-test.json");
                fs::write(&path, text).expect("write non-array");
                assert!(
                    list_from(&path, policy).is_empty(),
                    "{policy:?} input: {text}"
                );
                assert!(!path.exists(), "{policy:?} input: {text}");
                assert_eq!(
                    corrupt_backups(dir.path(), "vistora-recents-test.json").len(),
                    1,
                    "{policy:?} input: {text}"
                );
            }

            let partial_dir = tempfile::tempdir().expect("tempdir partial");
            let partial_path = partial_dir.path().join("vistora-recents-test.json");
            fs::write(&partial_path, r#"[" Dune ", 42, null, "Sintel", "dune"]"#)
                .expect("write partial");
            let expected: &[&str] = match policy.dedup {
                DedupPolicy::CaseInsensitive => &["Dune", "Sintel"],
                DedupPolicy::Exact => &["Dune", "Sintel", "dune"],
            };
            assert_eq!(list_from(&partial_path, policy), expected, "{policy:?}");
            assert!(partial_path.exists(), "{policy:?}");
            assert_eq!(
                corrupt_backups(partial_dir.path(), "vistora-recents-test.json").len(),
                0,
                "{policy:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn save_and_list_refuse_symlinked_profile_dir_for_both_policies() {
        for policy in POLICIES {
            let dir = tempfile::tempdir().expect("state home tempdir");
            let outside = tempfile::tempdir().expect("outside tempdir");
            let profiles = dir.path().join("playr").join("profiles");
            fs::create_dir_all(&profiles).expect("mkdir profiles");
            std::os::unix::fs::symlink(outside.path(), profiles.join("alice"))
                .expect("plant symlink");
            let escaped = outside.path().join("vistora-recents-test.json");
            fs::write(&escaped, r#"["escaped"]"#).expect("write escaped file");
            let _guard = StateHomeGuard::set(dir.path());
            let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));

            let result = save(
                &ctx,
                "vistora-recents-test.json",
                &["Dune".to_string()],
                policy,
            );
            assert!(
                result.is_err(),
                "symlinked profile dir must fail save: {policy:?}"
            );
            assert_eq!(
                fs::read_to_string(&escaped).expect("read escaped"),
                r#"["escaped"]"#,
                "{policy:?}"
            );
            assert!(
                list(&ctx, "vistora-recents-test.json", policy).is_empty(),
                "{policy:?}"
            );
            assert_eq!(
                fs::read_to_string(&escaped).expect("read escaped"),
                r#"["escaped"]"#,
                "{policy:?}"
            );
        }
    }

    #[test]
    fn path_for_profile_defaults_to_canonical_and_nests_named_profiles() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = Some(dir.path());
        let canonical = dir.path().join("playr");
        assert_eq!(
            path_for_profile(root, "vistora-recents-test.json", None),
            canonical.join("vistora-recents-test.json")
        );
        assert_eq!(
            path_for_profile(root, "vistora-recents-test.json", Some("../x")),
            canonical.join("vistora-recents-test.json")
        );
        assert_eq!(
            path_for_profile(root, "vistora-recents-test.json", Some("kid-zone")),
            canonical
                .join("profiles")
                .join("kid-zone")
                .join("vistora-recents-test.json")
        );
    }
}
