use super::super::common::{
    SINTEL_FILES, TWO_MATCHES, fake_catalog, knaben_server, logging_player, playr, seed_history,
};
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;

#[test]
fn find_records_watch_history() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("XDG_STATE_HOME", &state)
        .env("PLAYR_TEST_LOG", &log)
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
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success();

    let history = fs::read_to_string(state.join("playr/history.json")).expect("history file");
    assert!(history.contains("Sintel"), "{history}");
    assert!(history.contains("\"movie\""), "{history}");
}

fn knaben_find_dry_run(server_base: &str, state: &Path) -> Command {
    let mut cmd = playr();
    cmd.env("XDG_STATE_HOME", state)
        .env_remove("PLAYR_SUB_LANG")
        .env_remove("PLAYR_SUB_PICK")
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
        .arg("-n");
    cmd
}

#[test]
fn find_dry_run_applies_remembered_subtitle_lang() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let history_path = seed_history(
        &state,
        r#"{"version":1,"entries":[{"title":"Breaking Bad S01E02 1080p WEBRip","kind":"episode","season":1,"episode":2,"played_at":100,"subtitle_pref":"en"}]}"#,
    );
    let before = fs::read(&history_path).expect("seeded history");
    let server_base = knaben_server(dir.path());

    knaben_find_dry_run(&server_base, &state)
        .args(["find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "magnet \"Breaking Bad\" subtitles: en",
        ));

    assert_eq!(fs::read(&history_path).expect("history after"), before);
}

#[test]
fn find_dry_run_applies_remembered_no_subtitles() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    seed_history(
        &state,
        r#"{"version":1,"entries":[{"title":"Breaking Bad S01E02 1080p WEBRip","kind":"episode","season":1,"episode":2,"played_at":100,"subtitle_pref":"none"}]}"#,
    );
    let server_base = knaben_server(dir.path());

    knaben_find_dry_run(&server_base, &state)
        .args(["find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "magnet \"Breaking Bad\" no subtitles",
        ));
}

#[test]
fn find_dry_run_explicit_sub_lang_overrides_remembered_pref() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    seed_history(
        &state,
        r#"{"version":1,"entries":[{"title":"Breaking Bad S01E02 1080p WEBRip","kind":"episode","season":1,"episode":2,"played_at":100,"subtitle_pref":"en"}]}"#,
    );
    let server_base = knaben_server(dir.path());

    knaben_find_dry_run(&server_base, &state)
        .args(["--sub-lang", "fr", "find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains("subtitles: fr"))
        .stdout(predicate::str::contains("subtitles: en").not());
}

#[test]
fn find_dry_run_explicit_sub_pick_zero_overrides_remembered_pref() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    seed_history(
        &state,
        r#"{"version":1,"entries":[{"title":"Breaking Bad S01E02 1080p WEBRip","kind":"episode","season":1,"episode":2,"played_at":100,"subtitle_pref":"en"}]}"#,
    );
    let server_base = knaben_server(dir.path());

    knaben_find_dry_run(&server_base, &state)
        .args(["--sub-pick", "0", "find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains("no subtitles"))
        .stdout(predicate::str::contains("subtitles: en").not());
}

#[test]
fn find_dry_run_without_history_has_no_subtitle_suffix() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let server_base = knaben_server(dir.path());

    knaben_find_dry_run(&server_base, &state)
        .args(["find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains("magnet \"Breaking Bad\""))
        .stdout(predicate::str::contains("subtitles:").not())
        .stdout(predicate::str::contains("no subtitles").not());
}

#[test]
fn find_non_magnet_play_carries_remembered_subtitle_pref_forward() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    seed_history(
        &state,
        r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100,"subtitle_pref":"en"}]}"#,
    );
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("XDG_STATE_HOME", &state)
        .env_remove("PLAYR_SUB_LANG")
        .env_remove("PLAYR_SUB_PICK")
        .env("PLAYR_TEST_LOG", &log)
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
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success();

    let history = fs::read_to_string(state.join("playr/history.json")).expect("history file");
    let value: serde_json::Value = serde_json::from_str(&history).expect("history is valid JSON");
    let latest = value["entries"]
        .as_array()
        .expect("entries array")
        .iter()
        .filter(|entry| entry["title"] == "Sintel")
        .max_by_key(|entry| entry["played_at"].as_u64().unwrap_or(0))
        .expect("a Sintel history entry");
    assert!(
        latest["played_at"].as_u64().expect("played_at") > 100,
        "entry was recorded by this play: {history}"
    );
    assert_eq!(latest["subtitle_pref"], "en", "{history}");
}
