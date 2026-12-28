use super::super::common::{
    ARCHIVE_BLOCKED_ONLY, ARCHIVE_BLOCKED_THEN_CLEAN, YTS_DEAD, YTS_SINTEL,
    archive_fallback_server, fake_search_server, logging_player, playr,
};
use predicates::prelude::*;
use std::fs;

#[test]
fn find_lists_yts_matches_best_first() {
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
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Sintel (2010) [1080p · YTS · 120 seeds]",
        ))
        .stdout(predicate::str::contains(
            "2. Sintel (2010) [720p · YTS · 39 seeds]",
        ));
}

#[test]
fn a_dead_torrent_copy_falls_through_to_the_next_match() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_search_server(dir.path(), YTS_DEAD);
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
        .arg("--allow-no-vpn")
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success()
        .stderr(predicate::str::contains("trying the next match"));
}

#[test]
fn when_every_torrent_copy_is_dead_the_archive_copy_plays() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_search_server(dir.path(), YTS_DEAD);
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
        .arg("--allow-no-vpn")
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success();

    let logged = fs::read_to_string(log).expect("player log");
    assert!(
        logged.contains("https://archive.org/download/sintel/sintel-1080.mp4"),
        "expected the Archive copy after all torrent copies failed, got: {logged}"
    );
}

#[test]
fn blocked_archive_fallback_hit_falls_through_to_clean_archive_hit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = archive_fallback_server(dir.path(), ARCHIVE_BLOCKED_THEN_CLEAN);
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
        .arg("--allow-no-vpn")
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success()
        .stderr(predicate::str::contains("blocked by adult-content filter"));

    let logged = fs::read_to_string(log).expect("player log");
    assert!(
        logged.contains("https://archive.org/download/clean/sintel-1080.mp4"),
        "expected the clean Archive copy after the blocked one, got: {logged}"
    );
}

#[test]
fn only_blocked_archive_fallback_hit_surfaces_moderation_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = archive_fallback_server(dir.path(), ARCHIVE_BLOCKED_ONLY);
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
        .arg("--allow-no-vpn")
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("blocked by adult-content filter"));
    assert!(
        !log.exists(),
        "blocked archive hit must not launch a player"
    );
}

#[test]
fn find_respects_the_quality_cap_on_torrent_matches() {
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
        .args(["-q", "720", "find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[720p · YTS · 39 seeds]"))
        .stdout(predicate::str::contains("1080p").not());
}
