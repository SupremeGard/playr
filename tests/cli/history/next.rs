use super::super::common::{TVMAZE_SHOW, fixture_server, knaben_server, playr};
use predicates::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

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
