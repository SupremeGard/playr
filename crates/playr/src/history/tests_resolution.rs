#[cfg(unix)]
use std::fs;
use std::path::PathBuf;

use super::tests_support::{episode, movie};
use super::*;

#[test]
fn latest_picks_max_stamp() {
    let mut history = History::default();
    assert!(history.latest().is_none());
    history.record(movie("Sintel", 100));
    history.record(episode("Dark", 1, 1, 300));
    history.record(movie("Other", 200));
    assert_eq!(history.latest().expect("latest").title, "Dark");
}

#[test]
fn malformed_inputs_load_as_empty_history() {
    let cases = [
        "",
        "not json",
        "{",
        "[]",
        "{}",
        "null",
        "42",
        "\"text\"",
        "{\"entries\": []}",
        "{\"version\": 1}",
        "{\"version\": 1, \"entries\": {}}",
        "{\"version\": \"1\", \"entries\": []}",
        "{\"version\": 1.0, \"entries\": []}",
    ];
    for text in cases {
        assert_eq!(
            History::from_json_str(text),
            History::default(),
            "input: {text}"
        );
    }
}

#[test]
fn unknown_future_version_loads_as_empty() {
    let text = "{\"version\": 99, \"entries\": [{\"title\": \"Sintel\", \
                \"kind\": \"movie\", \"played_at\": 1}]}";
    assert_eq!(History::from_json_str(text), History::default());
}

#[test]
fn unknown_fields_are_ignored_and_bad_entries_skipped() {
    let text = r#"{
        "version": 1,
        "future_field": {"anything": true},
        "entries": [
            {"title": "Sintel", "kind": "movie", "played_at": 10, "rating": 5},
            {"title": "Broken", "kind": "special", "played_at": 20},
            {"kind": "movie", "played_at": 30},
            {"title": "Dark", "kind": "EPISODE", "season": null,
             "episode": 2, "played_at": 40},
            {"title": "Negative", "kind": "movie", "played_at": -1},
            {"title": "Overflow", "kind": "episode", "season": 4294967296,
             "episode": 1, "played_at": 50}
        ]
    }"#;
    let history = History::from_json_str(text);
    assert_eq!(
        history.entries,
        vec![
            movie("Sintel", 10),
            HistoryEntry::episode("Dark", None, Some(2), 40),
        ]
    );
}

#[test]
fn history_path_joins_state_home() {
    assert_eq!(
        history_path(Some(PathBuf::from("/state"))),
        PathBuf::from("/state/playr/history.json")
    );
    assert_eq!(
        history_path(None),
        PathBuf::from("playr").join("history.json")
    );
}

#[test]
fn profile_slug_validation_table() {
    for slug in ["a", "alice", "a1", "1a", "a-b", "a--b", "kid-zone-2"] {
        assert!(valid_profile_slug(slug), "valid: {slug:?}");
    }
    assert!(valid_profile_slug(&"a".repeat(32)), "32 chars ok");
    for slug in [
        "",
        "../x",
        "..",
        ".",
        "a/b",
        "a\\b",
        "/abs",
        "Alice",
        "ALICE",
        "aB",
        "caf\u{e9}",
        "\u{65e5}\u{672c}",
        "a_b",
        "a.b",
        ".hidden",
        "-alice",
        "alice-",
        "-",
        "a b",
        " alice",
        "alice ",
    ] {
        assert!(!valid_profile_slug(slug), "invalid: {slug:?}");
    }
    assert!(!valid_profile_slug(&"a".repeat(33)), "33 chars rejected");
}

#[test]
fn default_profile_resolves_to_exact_legacy_history_path() {
    let legacy = PathBuf::from("/state/playr/history.json");
    for profile in [None, Some(""), Some("../x"), Some("Alice")] {
        assert_eq!(
            history_path_for_profile(Some(PathBuf::from("/state")), profile),
            legacy,
            "profile {profile:?} must keep the legacy path"
        );
    }
    assert_eq!(
        history_path_for_profile(None, None),
        PathBuf::from("playr").join("history.json")
    );
}

#[test]
fn named_profile_resolves_under_profiles_slug_dir() {
    assert_eq!(
        history_path_for_profile(Some(PathBuf::from("/state")), Some("alice")),
        PathBuf::from("/state/playr/profiles/alice/history.json")
    );
    assert_eq!(
        history_path_for_profile(None, Some("kid-zone")),
        PathBuf::from("playr/profiles/kid-zone/history.json")
    );
}

#[test]
fn cli_history_path_none_matches_default_and_some_resolves() {
    assert_eq!(cli_history_path(None), default_history_path());
    assert!(
        cli_history_path(Some("alice"))
            .ends_with(PathBuf::from("profiles").join("alice").join("history.json")),
        "named profile must nest under profiles/alice: {:?}",
        cli_history_path(Some("alice"))
    );
    let default_path = cli_history_path(Some(""));
    assert!(
        default_path.ends_with("history.json"),
        "empty profile must end in history.json: {default_path:?}"
    );
    assert!(
        !default_path
            .components()
            .any(|c| c.as_os_str() == "profiles"),
        "empty profile must not nest under profiles: {default_path:?}"
    );
}

#[test]
fn parse_profile_value_trims_validates_and_defaults() {
    assert_eq!(parse_profile_value(None), None);
    assert_eq!(parse_profile_value(Some("")), None);
    assert_eq!(parse_profile_value(Some("   ")), None);
    assert_eq!(
        parse_profile_value(Some("alice")),
        Some("alice".to_string())
    );
    assert_eq!(
        parse_profile_value(Some(" alice ")),
        Some("alice".to_string())
    );
    for bad in ["../x", "a/b", "Alice", "-x", "x-", "a_b"] {
        assert_eq!(parse_profile_value(Some(bad)), None, "input {bad:?}");
    }
}

#[test]
fn resolve_profile_strict_distinguishes_blank_valid_and_invalid() {
    assert_eq!(resolve_profile_strict(None), Ok(None));
    assert_eq!(resolve_profile_strict(Some("")), Ok(None));
    assert_eq!(resolve_profile_strict(Some("   ")), Ok(None));
    assert_eq!(
        resolve_profile_strict(Some(" alice ")),
        Ok(Some("alice".to_string()))
    );
    for bad in ["../x", "a/b", "Alice", "-x", "x-", "a_b", "a.b"] {
        assert_eq!(
            resolve_profile_strict(Some(bad)),
            Err(bad.to_string()),
            "input {bad:?}"
        );
    }
}

#[test]
fn profile_dir_containment_allows_real_dirs_and_creates_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("profiles");
    assert_eq!(
        check_profile_dir(&root, "alice").expect("check"),
        root.join("alice")
    );
    let created = ensure_profile_dir(&root, "alice").expect("ensure");
    assert!(created.is_dir());
    validate_profile_containment(&dir.path().join("playr/history.json"))
        .expect("default path is a no-op");
    ensure_profile_containment(&dir.path().join("playr/profiles/alice/history.json"))
        .expect("real profile dir validates");
    assert!(check_profile_dir(&root, "../x").is_err());
}

#[cfg(unix)]
#[test]
fn profile_dir_containment_rejects_symlinked_root_and_slug() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside tempdir");
    let root = dir.path().join("profiles");
    fs::create_dir_all(&root).expect("mkdir");
    std::os::unix::fs::symlink(outside.path(), root.join("alice")).expect("symlink slug");
    let error = check_profile_dir(&root, "alice").expect_err("symlink slug rejected");
    assert!(error.contains("symlink"), "{error}");
    assert!(validate_profile_containment(&root.join("alice").join("history.json")).is_err());
    assert!(ensure_profile_containment(&root.join("alice").join("history.json")).is_err());

    let dir2 = tempfile::tempdir().expect("tempdir");
    std::os::unix::fs::symlink(outside.path(), dir2.path().join("profiles")).expect("symlink root");
    let root2 = dir2.path().join("profiles");
    assert!(check_profile_dir(&root2, "alice").is_err());
    assert!(ensure_profile_dir(&root2, "alice").is_err());
    assert!(
        !outside.path().join("alice").exists(),
        "ensure must not create through a symlinked root"
    );
}
