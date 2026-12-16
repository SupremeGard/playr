//! Watch-history tests: `history` output, `--next`,
//! `--continue`/resume positions, recording a find play, and
//! remembered subtitle prefs seeded from history (the
//! `find_dry_run_*` / `find_non_magnet_*` tests).

use super::common::{
    SEEDED_HISTORY, SINTEL_FILES, TVMAZE_SHOW, TWO_MATCHES, fake_catalog, fixture_server,
    knaben_server, logging_player, playr, script, seed_history, stdout_of,
};
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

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
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success();

    let history = fs::read_to_string(state.join("playr/history.json")).expect("history file");
    assert!(history.contains("Sintel"), "{history}");
    assert!(history.contains("\"movie\""), "{history}");
}

/// A dry-run `find "Breaking Bad"` against the Knaben fixture server,
/// with watch history under `state` (the first fixture hit's title is
/// "Breaking Bad S01E02 1080p `WEBRip`" and its magnet `dn` is
/// "Breaking Bad", so the plan line reads `magnet "Breaking Bad" ...`).
/// Inherited subtitle env vars are removed so they cannot leak in.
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
        .env("PLAYR_X1337_BASE", server_base)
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

    // A dry-run records nothing: the history file is untouched.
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
    // The archive fixture's chosen hit is the exact-title "Sintel"
    // (see `find_records_watch_history`); seed its pref under that title.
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
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success();

    // The play made no explicit subtitle choice, so the new entry must
    // carry the remembered pref forward (dedup replaces the seeded
    // entry, so the latest "Sintel" entry is the one just recorded).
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

#[test]
fn next_continues_the_most_recent_episode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let history_dir = state.join("playr");
    fs::create_dir_all(&history_dir).expect("state dir");
    fs::write(
        history_dir.join("history.json"),
        r#"{"version":1,"entries":[{"title":"Breaking Bad S01E02 1080p WEBRip","kind":"episode","season":1,"episode":2,"played_at":100}]}"#,
    )
    .expect("seed history");
    let server_base = knaben_server(dir.path());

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
        .env("PLAYR_X1337_BASE", &server_base)
        .env("PLAYR_TVMAZE_API", &server_base)
        .arg("--dry-run")
        .arg("--next")
        .assert()
        .success()
        .stderr(predicate::str::contains("continuing"))
        .stdout(predicate::str::contains("Breaking Bad S01E03 720p"));
}

#[test]
fn next_at_the_series_end_reports_finished() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let history_dir = state.join("playr");
    fs::create_dir_all(&history_dir).expect("state dir");
    // TVMaze fixture lists up to S01E03, so E03 is the finale here.
    fs::write(
        history_dir.join("history.json"),
        r#"{"version":1,"entries":[{"title":"Breaking Bad S01E03 720p","kind":"episode","season":1,"episode":3,"played_at":100}]}"#,
    )
    .expect("seed history");
    let server_base = knaben_server(dir.path());

    playr()
        .env("XDG_STATE_HOME", &state)
        .env("PLAYR_TVMAZE_API", &server_base)
        .arg("--next")
        .assert()
        .code(3)
        .stderr(predicate::str::contains("no next episode after"));
}

/// Seed watch history with one episode entry and return the state dir.
fn seed_next_history(dir: &Path, title: &str, season: u32, episode: u32) -> PathBuf {
    let state = dir.join("state");
    let history_dir = state.join("playr");
    fs::create_dir_all(&history_dir).expect("state dir");
    fs::write(
        history_dir.join("history.json"),
        format!(
            r#"{{"version":1,"entries":[{{"title":"{title} S{season:02}E{episode:02}","kind":"episode","season":{season},"episode":{episode},"played_at":100}}]}}"#
        ),
    )
    .expect("seed history");
    state
}

#[test]
fn next_with_unreachable_tvmaze_reports_no_verified_next_episode() {
    // Issue #52: a TVMaze failure must not invent episode+1. `--next`
    // fails with the typed no-verified-next error instead of playing
    // the unverified same-season successor.
    let dir = tempfile::tempdir().expect("tempdir");
    let state = seed_next_history(dir.path(), "Breaking Bad", 1, 2);

    playr()
        .env("XDG_STATE_HOME", &state)
        .env("PLAYR_TVMAZE_API", "http://127.0.0.1:1")
        .env("PLAYR_TVMAZE_CACHE_DIR", dir.path().join("tvmaze-cache"))
        .env("PLAYR_KNABEN_URL", "http://127.0.0.1:1/v2/search")
        .env(
            "PLAYR_YTS_URL",
            "http://127.0.0.1:1/api/v2/list_movies.json",
        )
        .env("PLAYR_ARCHIVE_API", "http://127.0.0.1:1/advancedsearch.php")
        .env("PLAYR_ARCHIVE_METADATA", "http://127.0.0.1:1/metadata")
        .env("PLAYR_X1337_BASE", "http://127.0.0.1:1")
        .arg("--next")
        .assert()
        .code(3)
        .stderr(predicate::str::contains(
            "no verified next episode for \"Breaking Bad\" after S01E02",
        ))
        .stderr(predicate::str::contains("continuing").not());
}

#[test]
fn next_with_empty_tvmaze_episode_list_reports_no_verified_next_episode() {
    // Issue #52: an empty verified list is not a licence to guess.
    let dir = tempfile::tempdir().expect("tempdir");
    let state = seed_next_history(dir.path(), "Breaking Bad", 1, 2);
    let server_base = fixture_server(vec![
        ("/search/shows", TVMAZE_SHOW.to_string()),
        ("/episodes", "[]".to_string()),
    ]);

    playr()
        .env("XDG_STATE_HOME", &state)
        .env("PLAYR_TVMAZE_API", &server_base)
        .env("PLAYR_TVMAZE_CACHE_DIR", dir.path().join("tvmaze-cache"))
        .env("PLAYR_KNABEN_URL", "http://127.0.0.1:1/v2/search")
        .env(
            "PLAYR_YTS_URL",
            "http://127.0.0.1:1/api/v2/list_movies.json",
        )
        .env("PLAYR_ARCHIVE_API", "http://127.0.0.1:1/advancedsearch.php")
        .env("PLAYR_ARCHIVE_METADATA", "http://127.0.0.1:1/metadata")
        .env("PLAYR_X1337_BASE", "http://127.0.0.1:1")
        .arg("--next")
        .assert()
        .code(3)
        .stderr(predicate::str::contains(
            "no verified next episode for \"Breaking Bad\" after S01E02",
        ))
        .stderr(predicate::str::contains("continuing").not());
}

#[test]
fn next_with_unknown_tvmaze_show_reports_no_verified_next_episode() {
    // Issue #52: TVMaze not knowing the show is also unverified.
    let dir = tempfile::tempdir().expect("tempdir");
    let state = seed_next_history(dir.path(), "Breaking Bad", 1, 2);
    let server_base = fixture_server(vec![("/search/shows", "[]".to_string())]);

    playr()
        .env("XDG_STATE_HOME", &state)
        .env("PLAYR_TVMAZE_API", &server_base)
        .env("PLAYR_TVMAZE_CACHE_DIR", dir.path().join("tvmaze-cache"))
        .env("PLAYR_KNABEN_URL", "http://127.0.0.1:1/v2/search")
        .env(
            "PLAYR_YTS_URL",
            "http://127.0.0.1:1/api/v2/list_movies.json",
        )
        .env("PLAYR_ARCHIVE_API", "http://127.0.0.1:1/advancedsearch.php")
        .env("PLAYR_ARCHIVE_METADATA", "http://127.0.0.1:1/metadata")
        .env("PLAYR_X1337_BASE", "http://127.0.0.1:1")
        .arg("--next")
        .assert()
        .code(3)
        .stderr(predicate::str::contains(
            "no verified next episode for \"Breaking Bad\" after S01E02",
        ))
        .stderr(predicate::str::contains("continuing").not());
}

#[test]
fn next_without_history_is_a_usage_error() {
    let dir = tempfile::tempdir().expect("tempdir");

    playr()
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .arg("--next")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("no watched episode"));
}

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

    // played_at descending; the 200 tie puts the later on-disk
    // entry ("Tie Show") ahead of "Other Film".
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

    // Default player is vlc, so the resume argument is --start-time.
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
        .env("PLAYR_X1337_BASE", &server_base)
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
    // Only needs to exist for the dry-run yt-dlp check; the producer
    // command is printed, never run.
    let ytdlp = script(dir.path(), "fake-ytdlp", "printf 'media-bytes\\n'\nexit 0");

    // Default player is vlc: the consumer half of the printed
    // producer | consumer line carries --start-time=3723 and reads
    // the media from stdin (`-`).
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
        .env("PLAYR_X1337_BASE", &server_base)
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
fn continue_without_history_is_a_usage_error() {
    let dir = tempfile::tempdir().expect("tempdir");

    playr()
        .env("XDG_STATE_HOME", dir.path().join("state"))
        .arg("--continue")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("no watched episode"));
}
