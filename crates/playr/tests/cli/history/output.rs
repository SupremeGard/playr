use super::super::common::{
    SEEDED_HISTORY, SINTEL_FILES, TWO_MATCHES, fake_catalog, playr, script, seed_history, stdout_of,
};
use predicates::prelude::*;
use std::fs;
use std::path::Path;

#[test]
fn history_json_emits_entries_most_recent_first() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    seed_history(&state, SEEDED_HISTORY);

    let stdout = stdout_of(
        playr()
            .env("XDG_STATE_HOME", &state)
            .args(["history", "--json"]),
    );
    let value: serde_json::Value =
        serde_json::from_str(&stdout).expect("history --json emits valid JSON");
    let entries = value["entries"].as_array().expect("entries array");

    let titles: Vec<&str> = entries
        .iter()
        .map(|entry| entry["title"].as_str().expect("title"))
        .collect();
    assert_eq!(titles, ["Dark", "Tie Show", "Other Film", "Sintel"]);

    let dark = &entries[0];
    assert_eq!(dark["kind"], "episode");
    assert_eq!(dark["season"], 1);
    assert_eq!(dark["episode"], 2);
    assert_eq!(dark["played_at"], 300);
    assert_eq!(dark["position_secs"], 3723);

    let sintel = &entries[3];
    assert_eq!(sintel["kind"], "movie");
    assert!(sintel["season"].is_null());
    assert!(sintel["episode"].is_null());
    assert!(sintel["position_secs"].is_null());
}

#[test]
fn history_without_a_file_is_empty_json_and_text_not_an_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");

    let json = stdout_of(
        playr()
            .env("XDG_STATE_HOME", &state)
            .args(["history", "--json"]),
    );
    assert_eq!(json.trim(), "{\"entries\":[]}");

    let text = stdout_of(playr().env("XDG_STATE_HOME", &state).arg("history"));
    assert_eq!(text.trim(), "no watch history");
}

#[test]
fn history_text_lists_entries_most_recent_first() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    seed_history(&state, SEEDED_HISTORY);

    playr()
        .env("XDG_STATE_HOME", &state)
        .arg("history")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Dark S01E02 · resume 1:02:03 · played 300",
        ))
        .stdout(predicate::str::contains(
            "2. Tie Show S02E01 · resume none · played 200",
        ))
        .stdout(predicate::str::contains(
            "3. Other Film · resume 0:01:00 · played 200",
        ))
        .stdout(predicate::str::contains(
            "4. Sintel · resume none · played 100",
        ));
}

#[test]
fn continue_resumes_the_latest_movie_at_its_saved_position() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let history_dir = state.join("playr");
    fs::create_dir_all(&history_dir).expect("state dir");
    fs::write(
        history_dir.join("history.json"),
        r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100,"position_secs":3723}]}"#,
    )
    .expect("seed history");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    playr()
        .env("XDG_STATE_HOME", &state)
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .arg("--dry-run")
        .arg("--continue")
        .assert()
        .success()
        .stderr(predicate::str::contains("resuming"))
        .stdout(predicate::str::contains("--start-time=3723"))
        .stdout(predicate::str::contains("sintel-1080.mp4"));
}

#[test]
fn continue_with_pipe_resumes_at_the_saved_position_in_dry_run() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let history_dir = state.join("playr");
    fs::create_dir_all(&history_dir).expect("state dir");
    fs::write(
        history_dir.join("history.json"),
        r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100,"position_secs":3723}]}"#,
    )
    .expect("seed history");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let ytdlp = script(dir.path(), "fake-ytdlp", "printf 'media-bytes\\n'\nexit 0");

    playr()
        .env("XDG_STATE_HOME", &state)
        .env("PLAYR_KNABEN_URL", format!("{server_base}/v2/search"))
        .env(
            "PLAYR_YTS_URL",
            format!("{server_base}/api/v2/list_movies.json"),
        )
        .env(
            "PLAYR_ARCHIVE_API",
            format!("{server_base}/advancedsearch.php"),
        )
        .env("PLAYR_ARCHIVE_METADATA", format!("{server_base}/metadata"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--dry-run")
        .arg("--pipe")
        .arg("--continue")
        .assert()
        .success()
        .stderr(predicate::str::contains("resuming"))
        .stdout(predicate::str::contains(" | "))
        .stdout(predicate::str::contains("--start-time=3723"))
        .stdout(predicate::str::contains("vlc"))
        .stdout(predicate::str::contains("fake-ytdlp"));
}

#[test]
fn backup_export_refuses_when_state_lock_is_busy() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let playr_dir = state.join("playr");
    fs::create_dir_all(&playr_dir).expect("state dir");
    let destination = dir.path().join("backup.json");
    let lock_path = playr_dir.join("playr-state.lock");
    let held = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .expect("open lock file");
    held.try_lock()
        .expect("hold raw OS lock simulating another process");

    playr()
        .env("XDG_STATE_HOME", &state)
        .arg("backup")
        .arg("export")
        .arg(&destination)
        .assert()
        .code(1)
        .stderr(predicate::str::contains(
            "another playr process is using this state directory",
        ));
    assert!(
        !destination.exists(),
        "busy backup must not write the destination"
    );

    drop(held);
    playr()
        .env("XDG_STATE_HOME", &state)
        .arg("backup")
        .arg("export")
        .arg(&destination)
        .assert()
        .success();
    assert!(
        destination.is_file(),
        "backup succeeds after the state lock is released"
    );
}

fn seed_backup_state(dir: &Path) {
    fs::create_dir_all(dir).expect("source state dir");
    let files = [
        (
            "history.json",
            r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100}]}"#,
        ),
        (
            "vistora-watchlist.json",
            r#"[{"id":"a","title":"Sintel","kind_label":"movie"}]"#,
        ),
        (
            "vistora-settings.json",
            r#"{"theme":"dark","tmdb_api_key":"SUPER-SECRET","pin_phc":"FAKEPHC"}"#,
        ),
        ("vistora-search-recents.json", r#"["sintel"]"#),
        (
            "vistora-collections.json",
            r#"[{"id":"c1","name":"Faves","member_ids":["a"]},{"id":"c2","name":"Later","member_ids":[]}]"#,
        ),
        (
            "vistora-ratings.json",
            r#"[{"id":"a","title":"Sintel","kind_label":"movie","value":"like"}]"#,
        ),
        ("vistora-command-recents.json", r#"["go-home"]"#),
        (
            "profile.json",
            r#"{"display_name":"Alice","avatar":"orbit","created_at":1,"pin_phc":"FAKEPHC"}"#,
        ),
    ];
    for (name, text) in files {
        fs::write(dir.join(name), text).expect("seed state file");
    }
}

#[test]
fn backup_export_and_import_roundtrip_new_sections_and_report_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source_state = dir.path().join("source-state");
    seed_backup_state(&source_state.join("playr"));

    let destination = dir.path().join("backup.json");
    playr()
        .env("XDG_STATE_HOME", &source_state)
        .arg("backup")
        .arg("export")
        .arg(&destination)
        .assert()
        .success()
        .stdout(predicate::str::contains("history: 1 entries"))
        .stdout(predicate::str::contains("watchlist: 1 items"))
        .stdout(predicate::str::contains(
            "settings: 1 fields (api keys stripped)",
        ))
        .stdout(predicate::str::contains("search_recents: 1 recents"))
        .stdout(predicate::str::contains("collections: 2 collections"))
        .stdout(predicate::str::contains("ratings: 1 ratings"))
        .stdout(predicate::str::contains("command_recents: 1 recents"))
        .stdout(predicate::str::contains("profile: 3 fields"));

    let exported = fs::read_to_string(&destination).expect("read backup");
    assert!(!exported.contains("SUPER-SECRET"), "{exported}");
    assert!(!exported.contains("FAKEPHC"), "{exported}");
    assert!(!exported.contains("pin_phc"), "{exported}");
    let envelope: serde_json::Value = serde_json::from_str(&exported).expect("backup is JSON");
    assert_eq!(envelope["version"], serde_json::json!(2));
    assert_eq!(
        envelope["profile"],
        serde_json::json!({"display_name":"Alice","avatar":"orbit","created_at":1})
    );

    let target_state = dir.path().join("target-state");
    playr()
        .env("XDG_STATE_HOME", &target_state)
        .arg("backup")
        .arg("import")
        .arg(&destination)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "restored history.json (1 entries)",
        ))
        .stdout(predicate::str::contains(
            "restored vistora-watchlist.json (1 items)",
        ))
        .stdout(predicate::str::contains(
            "restored vistora-settings.json (1 fields)",
        ))
        .stdout(predicate::str::contains(
            "restored vistora-search-recents.json (1 recents)",
        ))
        .stdout(predicate::str::contains(
            "restored vistora-collections.json (2 collections)",
        ))
        .stdout(predicate::str::contains(
            "restored vistora-ratings.json (1 ratings)",
        ))
        .stdout(predicate::str::contains(
            "restored vistora-command-recents.json (1 recents)",
        ))
        .stdout(predicate::str::contains("restored profile.json (3 fields)"));

    let target_dir = target_state.join("playr");
    let restored_settings =
        fs::read_to_string(target_dir.join("vistora-settings.json")).expect("settings");
    assert!(
        !restored_settings.contains("SUPER-SECRET"),
        "{restored_settings}"
    );
    assert!(
        !restored_settings.contains("tmdb_api_key"),
        "{restored_settings}"
    );
    let restored_profile = fs::read_to_string(target_dir.join("profile.json")).expect("profile");
    assert!(!restored_profile.contains("FAKEPHC"), "{restored_profile}");
    assert!(!restored_profile.contains("pin_phc"), "{restored_profile}");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&restored_profile).expect("profile JSON"),
        serde_json::json!({"display_name":"Alice","avatar":"orbit","created_at":1})
    );
}

#[test]
fn continue_without_history_is_a_usage_error() {
    let dir = tempfile::tempdir().expect("tempdir");

    playr()
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .arg("--continue")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("no watched episode"));
}
