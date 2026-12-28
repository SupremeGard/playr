use super::super::common::{
    SINTEL_FILES, TWO_MATCHES, YTS_SINTEL, assert_cli_snapshot, fake_catalog, fake_search_server,
    logging_player, playr, stdout_of,
};
use predicates::prelude::*;
use std::fs;

#[test]
fn find_lists_matches_best_first() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    playr()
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
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1. Sintel (2010)"))
        .stdout(predicate::str::contains("2. Sintel Trailer"));
}

#[test]
fn find_json_emits_structured_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    playr()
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
        .args(["find", "Sintel", "--list", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"query\":\"Sintel\""))
        .stdout(predicate::str::contains("\"index\":1"))
        .stdout(predicate::str::contains("\"source\":\"archive\""))
        .stdout(predicate::str::contains("\"engine\":\"Archive\""))
        .stdout(predicate::str::contains("\"identifier\":\"sintel\""))
        .stdout(predicate::str::contains(
            "\"identifier\":\"sintel-trailer\"",
        ))
        .stdout(predicate::str::contains("\"season\":null"))
        .stdout(predicate::str::contains("\"episode\":null"))
        .stdout(predicate::str::contains("\"magnet\":null"))
        .stdout(predicate::str::contains("\"page_url\":null"))
        .stdout(predicate::str::contains("\"episode_title\":null"))
        .stdout(predicate::str::ends_with("\n"))
        .stdout(predicate::str::contains("\n").count(1))
        .stdout(predicate::str::contains("(library)").not())
        .stdout(predicate::str::contains(" 1. Sintel").not());
}

#[test]
fn find_json_without_list_behaves_as_list() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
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
        .args(["find", "Sintel", "--json"])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"source\":\"archive\""))
        .stdout(predicate::str::contains("\"identifier\":\"sintel\""));

    assert!(
        !log.exists(),
        "--json without --list must list, not play; player log: {}",
        fs::read_to_string(&log).unwrap_or_default()
    );
}

#[test]
fn find_respects_the_quality_cap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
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
        .args(["--quality", "720", "find", "Sintel"])
        .assert()
        .success();

    let logged = fs::read_to_string(log).expect("player log");
    assert!(
        logged.contains("sintel-240.mp4"),
        "expected the file under the cap, got: {logged}"
    );
}

#[test]
fn find_without_matches_exits_3() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(
        dir.path(),
        r#"{"response":{"numFound":0,"docs":[]}}"#,
        SINTEL_FILES,
    );

    playr()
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
        .args(["find", "nothing at all"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("no playable match"));
}

#[test]
fn out_of_range_pick_is_a_usage_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    playr()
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
        .args(["find", "Sintel", "--pick", "9"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("only 2 match"));
}

#[test]
fn no_torrent_searches_only_the_archive() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_search_server(dir.path(), YTS_SINTEL);

    playr()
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
        .arg("--no-torrent")
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1. Sintel (2010)"))
        .stdout(predicate::str::contains("2. Sintel Trailer"))
        .stdout(predicate::str::contains("YTS").not());
}

#[test]
fn snapshot_find_list_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    let stdout = stdout_of(
        playr()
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
            .args(["find", "Sintel", "--list"]),
    );
    assert_cli_snapshot("cli__find_list_output", &stdout);
}
