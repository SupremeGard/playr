//! CLI surface and target-classification tests: help/version,
//! usage errors, bare-title and `--no-search` handling, magnet
//! dry-run plans, and episode tokens detected in titles.

use super::common::{
    SINTEL_FILES, TWO_MATCHES, assert_cli_snapshot, fake_catalog, knaben_server, logging_player,
    playr, stdout_of,
};
use predicates::prelude::*;
use std::fs;

#[test]
fn help_documents_the_surface() {
    playr()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("URL_OR_FILE"))
        .stdout(predicate::str::contains("--player"))
        .stdout(predicate::str::contains("Only use this on content"));
}

#[test]
fn version_matches_package() {
    playr()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn out_of_range_quality_is_a_usage_error() {
    playr()
        .arg("--quality")
        .arg("99999")
        .arg("https://cdn.example.com/a.mp4")
        .assert()
        .code(2);
}

#[test]
fn verbose_flag_is_accepted() {
    // Also a regression test: dry-run must not require the (default vlc)
    // player to be installed, which CI runners do not have.
    playr()
        .arg("-v")
        .arg("-n")
        .arg("--no-ytdlp")
        .arg("https://cdn.example.com/a.mp4")
        .assert()
        .success();
}

#[test]
fn a_bare_title_is_searched_and_played() {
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
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--no-library")
        .arg("--player")
        .arg(&player)
        .arg("Sintel")
        .assert()
        .success();

    assert!(
        fs::read_to_string(log)
            .expect("player log")
            .contains("sintel-1080.mp4")
    );
}

#[test]
fn no_search_keeps_bare_words_as_file_targets() {
    let dir = tempfile::tempdir().expect("tempdir");
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--no-search")
        .arg("--player")
        .arg(&player)
        .arg("Sintel")
        .assert()
        .success();

    assert!(
        fs::read_to_string(log)
            .expect("player log")
            .contains("Sintel")
    );
}

#[test]
fn magnet_dry_run_prints_the_embedded_plan_without_a_vpn() {
    // Dry-run needs neither a VPN nor the network: it prints the
    // embedded-engine plan and the player command it would run.
    let dir = tempfile::tempdir().expect("tempdir");
    let player = logging_player(dir.path());

    playr()
        .arg("--player")
        .arg(&player)
        .arg("--vpn-iface")
        .arg("definitely-absent0")
        .arg("-n")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .success()
        .stdout(predicate::str::contains("embedded torrent (librqbit)"))
        .stdout(predicate::str::contains("Sintel"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/Sintel"))
        .stdout(predicate::str::contains("fake-player"));
}

#[test]
fn magnet_dry_run_mentions_the_torrent_file_hint() {
    // --torrent-file is threaded into the embedded plan printed by
    // dry-run; offline, with no VPN or network needed.
    let dir = tempfile::tempdir().expect("tempdir");
    let player = logging_player(dir.path());

    playr()
        .arg("--player")
        .arg(&player)
        .arg("--torrent-file")
        .arg("S01E03")
        .arg("-n")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .success()
        .stdout(predicate::str::contains("embedded torrent (librqbit)"))
        .stdout(predicate::str::contains(
            "magnet \"Sintel\" file matching \"S01E03\"",
        ));
}

#[test]
fn magnet_dry_run_mentions_the_sub_lang_flag_and_env() {
    // --sub-lang is threaded into the embedded dry-run plan; offline,
    // with no VPN or network needed.
    let dir = tempfile::tempdir().expect("tempdir");
    let player = logging_player(dir.path());

    playr()
        .arg("--player")
        .arg(&player)
        .arg("--sub-lang")
        .arg("pt-BR")
        .arg("-n")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "magnet \"Sintel\" subtitles: pt-BR",
        ));

    // The env form reaches the same plan line.
    playr()
        .env("PLAYR_SUB_LANG", "en")
        .arg("--player")
        .arg(&player)
        .arg("-n")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .success()
        .stdout(predicate::str::contains("magnet \"Sintel\" subtitles: en"));

    // Unset: no subtitles segment (existing dry-run lines unchanged).
    playr()
        .env_remove("PLAYR_SUB_LANG")
        .arg("--player")
        .arg(&player)
        .arg("-n")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .success()
        .stdout(predicate::str::contains("magnet \"Sintel\"\n"))
        .stdout(predicate::str::contains("subtitles:").not());
}

#[test]
fn magnet_dry_run_mentions_the_sub_pick_number_none_and_combination_with_sub_lang() {
    // --sub-pick is threaded into the embedded dry-run plan after the
    // --sub-lang segment; offline, with no VPN or network needed.
    let dir = tempfile::tempdir().expect("tempdir");
    let player = logging_player(dir.path());

    playr()
        .arg("--player")
        .arg(&player)
        .arg("--sub-pick")
        .arg("0")
        .arg("-n")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .success()
        .stdout(predicate::str::contains("magnet \"Sintel\" no subtitles"));

    playr()
        .arg("--player")
        .arg(&player)
        .arg("--sub-pick")
        .arg("2")
        .arg("-n")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .success()
        .stdout(predicate::str::contains("magnet \"Sintel\" subtitle #2"));

    // Both segments may appear: --sub-lang first, then the pick.
    playr()
        .arg("--player")
        .arg(&player)
        .arg("--sub-lang")
        .arg("en")
        .arg("--sub-pick")
        .arg("2")
        .arg("-n")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "magnet \"Sintel\" subtitles: en subtitle #2",
        ));
}

#[test]
fn magnet_with_print_url_is_a_usage_error() {
    playr()
        .arg("--print-url")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("not supported for magnet links"));
}

#[test]
fn episode_token_in_the_query_is_detected_and_stripped() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = knaben_server(dir.path());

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
        .env("PLAYR_X1337_BASE", &server_base)
        .env("PLAYR_TVMAZE_API", &server_base)
        .env("PLAYR_TVMAZE_CACHE_DIR", dir.path().join("tvmaze-cache"))
        .args(["find", "breaking bad s01e03", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Breaking Bad S01E03 720p [720p · Knaben · 7 seeds] — \"…And the Bag's in the River\"",
        ));
}

#[test]
fn episode_without_season_is_a_usage_error() {
    playr()
        .args(["--episode", "3", "find", "Breaking Bad"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--season"));
}

#[test]
fn snapshot_help_output() {
    let stdout = stdout_of(playr().arg("--help"));
    assert_cli_snapshot("cli__help_output", &stdout);
}
