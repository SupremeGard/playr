//! End-to-end tests against the compiled binary.
//!
//! yt-dlp and the player are replaced by tiny shell scripts, so these tests
//! exercise the real process plumbing (exit codes, stdout, stderr, env
//! overrides) without touching the network.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::prelude::*;

fn playr() -> Command {
    Command::cargo_bin("playr").expect("playr binary is built for tests")
}

/// Write an executable shell script into `dir`.
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod script");
    path
}

/// A player that appends its arguments to the file named by `PLAYR_TEST_LOG`.
fn logging_player(dir: &Path) -> PathBuf {
    script(
        dir,
        "fake-player",
        "printf '%s\\n' \"$@\" >> \"$PLAYR_TEST_LOG\"\nexit 0",
    )
}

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
fn unsupported_target_exits_3() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "echo 'ERROR: Unsupported URL: https://example.com/x' >&2\nexit 1",
    );
    let player = logging_player(dir.path());

    playr()
        .env("PLAYR_TEST_LOG", dir.path().join("player.log"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("https://example.com/watch/1")
        .assert()
        .code(3)
        .stderr(predicate::str::contains("could not resolve a stream"))
        .stderr(predicate::str::contains("Unsupported URL"));
}

#[test]
fn single_url_is_handed_to_the_player() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "echo 'https://cdn.example.com/a.mp4'\nexit 0",
    );
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("https://example.com/watch/1")
        .assert()
        .success();

    let logged = fs::read_to_string(log).expect("player log");
    assert!(
        logged.contains("https://cdn.example.com/a.mp4"),
        "player did not receive the resolved URL: {logged}"
    );
}

#[test]
fn direct_media_never_calls_ytdlp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("ytdlp-called");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!("touch '{}'\nexit 1", marker.display()),
    );
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("https://cdn.example.com/movie.mp4?token=abc")
        .assert()
        .success();

    assert!(!marker.exists(), "yt-dlp should not run for direct media");
    assert!(fs::read_to_string(log)
        .expect("player log")
        .contains("movie.mp4"));
}

#[test]
fn dry_run_prints_the_player_command() {
    let dir = tempfile::tempdir().expect("tempdir");
    let player = logging_player(dir.path());

    playr()
        .env("PLAYR_TEST_LOG", dir.path().join("player.log"))
        .arg("--player")
        .arg(&player)
        .arg("--no-ytdlp")
        .arg("--dry-run")
        .arg("https://cdn.example.com/live.m3u8")
        .assert()
        .success()
        .stdout(predicate::str::contains("fake-player"))
        .stdout(predicate::str::contains("live.m3u8"));
}

#[test]
fn missing_player_is_reported() {
    playr()
        .arg("--player")
        .arg("definitely-not-a-player")
        .arg("--no-ytdlp")
        .arg("https://cdn.example.com/a.mp4")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("player not found"));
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
fn dry_run_does_not_require_an_installed_player() {
    playr()
        .arg("--player")
        .arg("definitely-not-a-player")
        .arg("-n")
        .arg("--no-ytdlp")
        .arg("https://cdn.example.com/a.mp4")
        .assert()
        .success()
        .stdout(predicate::str::contains("definitely-not-a-player"));
}

#[test]
fn extra_ytdlp_args_reach_the_subprocess() {
    let dir = tempfile::tempdir().expect("tempdir");
    let seen = dir.path().join("ytdlp-args.log");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "printf '%s\\n' \"$@\" > \"$PLAYR_TEST_YTDLP_LOG\"\necho 'https://cdn.example.com/a.mp4'\nexit 0",
    );
    let player = logging_player(dir.path());

    playr()
        .env("PLAYR_TEST_LOG", dir.path().join("player.log"))
        .env("PLAYR_TEST_YTDLP_LOG", &seen)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--ytdlp-arg=--cookies-from-browser")
        .arg("--ytdlp-arg=chrome")
        .arg("--player")
        .arg(&player)
        .arg("https://example.com/watch/1")
        .assert()
        .success();

    let logged = fs::read_to_string(seen).expect("yt-dlp args log");
    assert!(logged.contains("--cookies-from-browser"));
    assert!(logged.contains("chrome"));
}

#[test]
fn local_stream_server_is_played_without_ytdlp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("ytdlp-called");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!("touch '{}'\nexit 1", marker.display()),
    );
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("http://127.0.0.1:3347/api/v1/torrent/abc/stream/5")
        .assert()
        .success();

    assert!(!marker.exists(), "yt-dlp should not run for a local server");
    assert!(fs::read_to_string(log)
        .expect("player log")
        .contains("stream/5"));
}

#[test]
fn cookies_flag_reaches_ytdlp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let seen = dir.path().join("ytdlp-args.log");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "printf '%s\\n' \"$@\" > \"$PLAYR_TEST_YTDLP_LOG\"\necho 'https://cdn.example.com/a.mp4'\nexit 0",
    );
    let player = logging_player(dir.path());

    playr()
        .env("PLAYR_TEST_LOG", dir.path().join("player.log"))
        .env("PLAYR_TEST_YTDLP_LOG", &seen)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--cookies")
        .arg("chrome")
        .arg("--player")
        .arg(&player)
        .arg("https://example.com/watch/1")
        .assert()
        .success();

    let logged = fs::read_to_string(seen).expect("yt-dlp args log");
    assert!(logged.contains("--cookies-from-browser"));
    assert!(logged.contains("chrome"));
}

/// A curl double that answers catalog searches and metadata lookups.
fn fake_catalog(dir: &Path, search_json: &str, metadata_json: &str) -> PathBuf {
    let body = format!(
        "case \"$*\" in\n  *advancedsearch*) printf '%s' '{search_json}' ;;\n  *metadata/*) printf '%s' '{metadata_json}' ;;\n  *) echo \"fake curl: unexpected: $*\" >&2; exit 1 ;;\nesac"
    );
    script(dir, "fake-curl", &body)
}

const TWO_MATCHES: &str = r#"{"response":{"numFound":2,"docs":[{"identifier":"sintel-trailer","title":"Sintel Trailer","downloads":900},{"identifier":"sintel","title":"Sintel","year":2010,"downloads":10}]}}"#;
const SINTEL_FILES: &str = r#"{"files":[{"name":"sintel-240.mp4","size":"100","height":"240"},{"name":"sintel-1080.mp4","size":"500","height":"1080"},{"name":"Sintel.en.srt","size":"1"}]}"#;

#[test]
fn find_lists_matches_best_first() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1. Sintel (2010)"))
        .stdout(predicate::str::contains("2. Sintel Trailer"));
}

#[test]
fn find_plays_the_best_quality_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--curl-bin")
        .arg(&curl)
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success();

    let logged = fs::read_to_string(log).expect("player log");
    assert!(
        logged.contains("sintel-1080.mp4"),
        "expected the tallest file, got: {logged}"
    );
    assert!(logged.contains("https://archive.org/download/sintel/"));
}

#[test]
fn find_respects_the_quality_cap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--curl-bin")
        .arg(&curl)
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
    let curl = fake_catalog(
        dir.path(),
        r#"{"response":{"numFound":0,"docs":[]}}"#,
        SINTEL_FILES,
    );

    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .args(["find", "nothing at all"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("no playable match"));
}

#[test]
fn a_bare_title_is_searched_and_played() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--curl-bin")
        .arg(&curl)
        .arg("--no-library")
        .arg("--player")
        .arg(&player)
        .arg("Sintel")
        .assert()
        .success();

    assert!(fs::read_to_string(log)
        .expect("player log")
        .contains("sintel-1080.mp4"));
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

    assert!(fs::read_to_string(log)
        .expect("player log")
        .contains("Sintel"));
}

#[test]
fn out_of_range_pick_is_a_usage_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .args(["find", "Sintel", "--pick", "9"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("only 2 match"));
}

#[test]
fn library_plays_a_local_file_before_searching() {
    let dir = tempfile::tempdir().expect("tempdir");
    let library = dir.path().join("Videos");
    fs::create_dir_all(&library).expect("create library");
    let film = library.join("DC League of Super-Pets (2022).mkv");
    fs::write(&film, b"x").expect("write film");

    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .env("PLAYR_LIBRARY", &library)
        .arg("--player")
        .arg(&player)
        .arg("DC League of Super-Pets")
        .assert()
        .success()
        .stderr(predicate::str::contains("(library)"));

    let logged = fs::read_to_string(log).expect("player log");
    assert!(
        logged.contains("DC League of Super-Pets (2022).mkv"),
        "expected the local file, got: {logged}"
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
fn magnet_without_a_vpn_interface_is_refused() {
    playr()
        .arg("--vpn-iface")
        .arg("definitely-absent0")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("VPN is not connected"));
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

/// A curl double answering every search engine: YTS by API, 1337x by
/// category-search listing plus detail page, and the archive catalog.
fn fake_search_curl(
    dir: &Path,
    yts_json: &str,
    x1337_listing: &str,
    x1337_detail: &str,
) -> PathBuf {
    let body = format!(
        "case \"$*\" in\n  \
         *api.knaben.org*) printf '%s' '{{}}' ;;\n  \
         *list_movies*) printf '%s' '{yts_json}' ;;\n  \
         *1337x.to/torrent/*) printf '%s' '{x1337_detail}' ;;\n  \
         *category-search*) printf '%s' '{x1337_listing}' ;;\n  \
         *advancedsearch*) printf '%s' '{TWO_MATCHES}' ;;\n  \
         *metadata/*) printf '%s' '{SINTEL_FILES}' ;;\n  \
         *) echo \"fake curl: unexpected: $*\" >&2; exit 1 ;;\n\
         esac"
    );
    script(dir, "fake-curl", &body)
}

const YTS_SINTEL: &str = r#"{"status":"ok","data":{"movie_count":1,"movies":[{"title":"Sintel","title_english":"Sintel","title_long":"Sintel (2010)","year":2010,"torrents":[{"hash":"A779FA758F2229586EEBC2E5960EB32FE5659596","quality":"720p","seeds":39,"peers":8},{"hash":"B779FA758F2229586EEBC2E5960EB32FE5659596","quality":"1080p","seeds":120,"peers":9}]}]}}"#;
/// YTS variants whose hashes are too short to be infohashes, so the
/// magnets built from them are invalid: the embedded engine rejects
/// them offline, which is how a dead copy surfaces without network.
const YTS_DEAD: &str = r#"{"status":"ok","data":{"movie_count":1,"movies":[{"title":"Sintel","title_english":"Sintel","title_long":"Sintel (2010)","year":2010,"torrents":[{"hash":"A779","quality":"720p","seeds":39,"peers":8},{"hash":"B779","quality":"1080p","seeds":120,"peers":9}]}]}}"#;
const YTS_EMPTY: &str = r#"{"status":"ok","data":{"movie_count":0}}"#;
const X1337_LISTING: &str = r#"<table><tbody><tr><td class="coll-1 name"><a href="/torrent/111/Sintel-2010-1080p/">Sintel 2010 1080p BluRay x264</a></td><td class="coll-2 time">2024</td><td class="coll-3 seeds">1234</td><td class="coll-4 leeches">5</td><td class="coll-5 size">1.4 GB</td></tr></tbody></table>"#;
const X1337_DETAIL: &str = r#"<div class="detail magnet"><a href="magnet:?xt=urn:btih:CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC&amp;dn=Sintel+2010">Magnet Download</a></div>"#;

#[test]
fn find_lists_yts_matches_best_first() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_search_curl(dir.path(), YTS_SINTEL, "", "");

    playr()
        .arg("--curl-bin")
        .arg(&curl)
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
fn find_plays_a_yts_match_through_the_embedded_engine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_search_curl(dir.path(), YTS_SINTEL, "", "");

    // Dry-run: the best-ranked (1080p) YTS variant's magnet is handed
    // to the embedded engine, which would serve it over localhost.
    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .arg("-n")
        .args(["find", "Sintel"])
        .assert()
        .success()
        .stdout(predicate::str::contains("embedded torrent (librqbit)"))
        .stdout(predicate::str::contains("Sintel (2010)"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

#[test]
fn a_dead_torrent_copy_falls_through_to_the_next_match() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Both YTS variants carry unusable hashes, so their magnets are
    // rejected offline — the same Err path a metadata timeout takes —
    // and `find` must move on instead of failing.
    let curl = fake_search_curl(dir.path(), YTS_DEAD, "", "");
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--curl-bin")
        .arg(&curl)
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
    let curl = fake_search_curl(dir.path(), YTS_DEAD, "", "");
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--curl-bin")
        .arg(&curl)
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
fn find_respects_the_quality_cap_on_torrent_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_search_curl(dir.path(), YTS_SINTEL, "", "");

    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .args(["-q", "720", "find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[720p · YTS · 39 seeds]"))
        .stdout(predicate::str::contains("1080p").not());
}

#[test]
fn find_plays_a_1337x_match_through_the_embedded_engine() {
    let dir = tempfile::tempdir().expect("tempdir");
    // YTS has nothing, so the 1337x Movies category search supplies the hit;
    // its magnet is read from the detail page once chosen.
    let curl = fake_search_curl(dir.path(), YTS_EMPTY, X1337_LISTING, X1337_DETAIL);

    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[1080p · 1337x · 1234 seeds]"));

    // Dry-run proves the detail-page magnet (entities decoded, dn
    // "Sintel 2010") reached the embedded engine.
    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .arg("-n")
        .args(["find", "Sintel"])
        .assert()
        .success()
        .stdout(predicate::str::contains("embedded torrent (librqbit)"))
        .stdout(predicate::str::contains("Sintel 2010"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

const KNABEN_BREAKING_BAD: &str = r#"{"hits":[{"title":"Breaking Bad S01E02 1080p WEBRip","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","magnetUrl":"magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Breaking+Bad","seeders":42,"date":"2013-11-02T10:00:00+00:00"},{"title":"Breaking Bad S01E03 720p","hash":"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB","magnetUrl":null,"seeders":7}]}"#;

/// A curl double where Knaben answers and YTS/1337x have nothing.
fn knaben_curl(dir: &Path) -> PathBuf {
    let body = format!(
        "case \"$*\" in\n  \
         *api.knaben.org*) printf '%s' '{KNABEN_BREAKING_BAD}' ;;\n  \
         *list_movies*) printf '%s' '{YTS_EMPTY}' ;;\n  \
         *category-search*) printf '%s' '' ;;\n  \
         *) echo \"fake curl: unexpected: $*\" >&2; exit 1 ;;\n\
         esac"
    );
    script(dir, "fake-curl", &body)
}

#[test]
fn season_episode_flags_prefer_the_requested_episode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = knaben_curl(dir.path());

    // Without the flags the 1080p E02 ranks first; --episode 3 must move
    // the E03 hit ahead of it, and playing uses its (hash-built) magnet.
    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .args([
            "--season",
            "1",
            "--episode",
            "3",
            "find",
            "Breaking Bad",
            "--list",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Breaking Bad S01E03 720p [720p · Knaben · 7 seeds]",
        ));

    // Dry-run shows the chosen E03 hit's display name reaching the
    // embedded engine.
    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .arg("-n")
        .args(["--season", "1", "--episode", "3", "find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Breaking Bad S01E03 720p"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

#[test]
fn episode_token_in_the_query_is_detected_and_stripped() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = knaben_curl(dir.path());

    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .args(["find", "breaking bad s01e03", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Breaking Bad S01E03 720p [720p · Knaben · 7 seeds]",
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
fn find_lists_and_plays_knaben_matches() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Knaben answers; YTS/1337x have nothing, so the Knaben hits are the
    // matches (the magnet for the second is built from its bare hash).
    let curl = knaben_curl(dir.path());

    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .args(["find", "Breaking Bad", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Breaking Bad S01E02 1080p WEBRip [1080p · Knaben · 42 seeds]",
        ))
        .stdout(predicate::str::contains(
            "2. Breaking Bad S01E03 720p [720p · Knaben · 7 seeds]",
        ));

    // Dry-run: the Knaben magnetUrl (dn "Breaking Bad") reached the
    // embedded engine.
    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .arg("-n")
        .args(["find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains("embedded torrent (librqbit)"))
        .stdout(predicate::str::contains("Breaking Bad"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

#[test]
fn no_torrent_searches_only_the_archive() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_search_curl(dir.path(), YTS_SINTEL, X1337_LISTING, X1337_DETAIL);

    playr()
        .arg("--curl-bin")
        .arg(&curl)
        .arg("--no-torrent")
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1. Sintel (2010)"))
        .stdout(predicate::str::contains("2. Sintel Trailer"))
        .stdout(predicate::str::contains("YTS").not());
}

#[test]
fn invalid_magnet_is_rejected_offline_with_a_structured_error() {
    // Too-short infohash: rejected by the offline parse, before any
    // VPN check or network traffic.
    playr()
        .arg("magnet:?xt=urn:btih:deadbeef")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("invalid magnet link"));
}

#[test]
fn find_records_watch_history() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    let curl = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("XDG_STATE_HOME", &state)
        .env("PLAYR_TEST_LOG", &log)
        .arg("--curl-bin")
        .arg(&curl)
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel"])
        .assert()
        .success();

    let history = fs::read_to_string(state.join("playr/history.json")).expect("history file");
    assert!(history.contains("Sintel"), "{history}");
    assert!(history.contains("\"movie\""), "{history}");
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
    let curl = knaben_curl(dir.path());

    playr()
        .env("XDG_STATE_HOME", &state)
        .arg("--curl-bin")
        .arg(&curl)
        .arg("--dry-run")
        .arg("--next")
        .assert()
        .success()
        .stderr(predicate::str::contains("continuing"))
        .stdout(predicate::str::contains("Breaking Bad S01E03 720p"));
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

/// Run `playr` and return its stdout as text (snapshot helper).
fn stdout_of(playr: &mut Command) -> String {
    let output = playr.assert().success().get_output().clone();
    String::from_utf8(output.stdout).expect("stdout is UTF-8")
}

#[test]
fn snapshot_help_output() {
    let stdout = stdout_of(playr().arg("--help"));
    insta::assert_snapshot!("help_output", stdout);
}

#[test]
fn snapshot_find_list_output() {
    let dir = tempfile::tempdir().expect("tempdir");
    let curl = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);

    let stdout = stdout_of(
        playr()
            .arg("--curl-bin")
            .arg(&curl)
            .args(["find", "Sintel", "--list"]),
    );
    insta::assert_snapshot!("find_list_output", stdout);
}
