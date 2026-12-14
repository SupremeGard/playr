//! End-to-end tests against the compiled binary.
//!
//! yt-dlp and the player are replaced by tiny shell scripts, so these tests
//! exercise the real process plumbing (exit codes, stdout, stderr, env
//! overrides) without touching the network.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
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

/// Serve fixture responses on a loopback port: `(needle, body)` pairs
/// matched against the request path, first match wins; anything else is
/// a 404. Returns the base URL (e.g. `http://127.0.0.1:12345`). The
/// thread runs until the test process exits.
fn fixture_server(routes: Vec<(&'static str, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
    let base = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("fixture addr").port()
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut head: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        head.extend_from_slice(&buf[..n]);
                        if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() >= 16384 {
                            break;
                        }
                    }
                }
            }
            let text = String::from_utf8_lossy(&head);
            let path = text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("");
            let (status, body) = routes
                .iter()
                .find(|(needle, _)| path.contains(needle))
                .map_or(("404 Not Found", String::new()), |(_, body)| {
                    ("200 OK", body.clone())
                });
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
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

/// A fixture server answering catalog searches and metadata lookups.
/// Returns its base URL; tests point the engines at it via PLAYR_* env vars.
fn fake_catalog(_dir: &Path, search_json: &str, metadata_json: &str) -> String {
    fixture_server(vec![
        ("advancedsearch.php", search_json.to_string()),
        ("/metadata/", metadata_json.to_string()),
    ])
}

const TWO_MATCHES: &str = r#"{"response":{"numFound":2,"docs":[{"identifier":"sintel-trailer","title":"Sintel Trailer","downloads":900},{"identifier":"sintel","title":"Sintel","year":2010,"downloads":10}]}}"#;
const SINTEL_FILES: &str = r#"{"files":[{"name":"sintel-240.mp4","size":"100","height":"240"},{"name":"sintel-1080.mp4","size":"500","height":"1080"},{"name":"Sintel.en.srt","size":"1"}]}"#;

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
        .env("PLAYR_X1337_BASE", &server_base)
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
        .env("PLAYR_X1337_BASE", &server_base)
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
        .env("PLAYR_X1337_BASE", &server_base)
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
fn find_plays_the_best_quality_file() {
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
        .env("PLAYR_X1337_BASE", &server_base)
        .args(["find", "nothing at all"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("no playable match"));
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
        .env("PLAYR_X1337_BASE", &server_base)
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
fn torrent_file_hint_does_not_preempt_invalid_magnet_validation() {
    // The offline magnet parse still runs first: an invalid magnet
    // is InvalidMagnet, never TorrentFileNotFound.
    playr()
        .arg("--torrent-file")
        .arg("S01E03")
        .arg("magnet:?xt=urn:btih:deadbeef")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("invalid magnet link"));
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

#[test]
fn serve_magnet_dry_run_prints_the_serve_plan_and_exits() {
    // No VPN, no network, no player install (the fake player is never
    // launched): dry-run mirrors the play dry-run plan for serve mode.
    let dir = tempfile::tempdir().expect("tempdir");
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--player")
        .arg(&player)
        .arg("--serve")
        .arg("--dry-run")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .success()
        .stdout(predicate::str::contains("magnet \"Sintel\""))
        .stdout(predicate::str::contains("serve http://127.0.0.1:0/Sintel"))
        .stdout(predicate::str::contains("SIGTERM"));

    assert!(!log.exists(), "serve dry-run must not launch a player");
}

#[test]
fn serve_with_download_is_a_usage_error() {
    playr()
        .arg("--serve")
        .arg("--download")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("not supported for magnet links"));
}

#[test]
fn serve_direct_prints_url_and_pid_lines_and_exits_without_a_player() {
    // Direct media: nothing to serve, so the two protocol lines are
    // printed and the process exits immediately (no wait, no player).
    let dir = tempfile::tempdir().expect("tempdir");
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    let output = playr()
        .env("PLAYR_TEST_LOG", &log)
        .arg("--player")
        .arg(&player)
        .arg("--serve")
        .arg("https://cdn.example.com/movie.mp4")
        .output()
        .expect("run playr --serve on a direct URL");
    assert!(output.status.success(), "exit: {:?}", output.status);
    let stdout = String::from_utf8(output.stdout).expect("stdout is utf8");
    let mut lines = stdout.lines();
    assert_eq!(
        lines.next(),
        Some("https://cdn.example.com/movie.mp4"),
        "line 1 is the URL: {stdout:?}"
    );
    let pid_line = lines.next().expect("line 2 is the PID line");
    let pid: u32 = pid_line
        .strip_prefix("PID ")
        .and_then(|n| n.parse().ok())
        .unwrap_or_else(|| panic!("line 2 must be `PID <n>`: {stdout:?}"));
    assert!(pid > 0);
    assert_eq!(lines.next(), None, "exactly two lines: {stdout:?}");
    assert!(!log.exists(), "serve must not launch a player");
}

#[test]
fn serve_find_archive_hit_prints_url_and_pid_and_exits() {
    // The extension's pick flow against the archive fixture: the best
    // archive file is printed as line 1, `PID <n>` as line 2, and the
    // process exits (nothing to serve) without touching the player.
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_catalog(dir.path(), TWO_MATCHES, SINTEL_FILES);
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");

    let output = playr()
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
        .args(["find", "Sintel", "--serve-find", "--pick", "1"])
        .output()
        .expect("run playr find --serve-find");
    assert!(output.status.success(), "exit: {:?}", output.status);
    let stdout = String::from_utf8(output.stdout).expect("stdout is utf8");
    let mut lines = stdout.lines();
    assert_eq!(
        lines.next(),
        Some("https://archive.org/download/sintel/sintel-1080.mp4"),
        "line 1 is the archive URL: {stdout:?}"
    );
    let pid_line = lines.next().expect("line 2 is the PID line");
    assert!(
        pid_line
            .strip_prefix("PID ")
            .is_some_and(|n| n.parse::<u32>().is_ok_and(|pid| pid > 0)),
        "line 2 must be `PID <n>`: {stdout:?}"
    );
    assert_eq!(lines.next(), None, "exactly two lines: {stdout:?}");
    assert!(!log.exists(), "serve-find must not launch a player");
}

#[test]
fn serve_find_with_download_is_a_usage_error() {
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
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--download")
        .args(["find", "Sintel", "--serve-find", "--pick", "1"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("not supported for magnet links"));
}

#[test]
fn serve_merged_web_hit_prints_path_and_pid_then_cleans_up_on_sigterm() {
    use std::io::BufRead as _;
    use std::process::{Command as StdCommand, Stdio};

    let dir = tempfile::tempdir().expect("tempdir");
    // Fake yt-dlp: probe (-g) reports two URLs (merge needed); the
    // fetch invocation materialises the -o template and prints it.
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo https://cdn.example.com/v.mp4; echo https://cdn.example.com/a.m4a; exit 0; fi; done\nprev=\"\"\nfor a in \"$@\"; do if [ \"$prev\" = \"-o\" ]; then tmpl=\"$a\"; fi; prev=\"$a\"; done\nout=$(printf %s \"$tmpl\" | sed 's/%(ext)s/mkv/')\nprintf x > \"$out\"\nprintf %s \"$out\"",
    );
    let player = logging_player(dir.path());
    let log = dir.path().join("player.log");
    let bin = assert_cmd::cargo::cargo_bin("playr");

    let mut child = StdCommand::new(bin)
        .env("PLAYR_TEST_LOG", &log)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("--serve")
        .arg("https://example.com/watch/1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn playr --serve");
    let pid = child.id();
    let mut lines = std::io::BufReader::new(child.stdout.take().expect("piped stdout")).lines();
    let path_line = lines
        .next()
        .expect("path line")
        .expect("path line readable");
    let pid_line = lines.next().expect("pid line").expect("pid line readable");
    assert_eq!(pid_line, format!("PID {pid}"));
    let media = PathBuf::from(&path_line);
    assert!(
        media.is_file(),
        "merged file exists while serving: {media:?}"
    );
    let temp_dir = media.parent().expect("media parent").to_path_buf();

    StdCommand::new("kill")
        .arg("-TERM")
        .arg(pid.to_string())
        .status()
        .expect("send SIGTERM");

    let mut status = None;
    for _ in 0..500 {
        if let Some(done) = child.try_wait().expect("poll child") {
            status = Some(done);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let status = status.unwrap_or_else(|| {
        let _ = child.kill();
        panic!("serve process did not exit on SIGTERM");
    });
    assert!(status.success(), "clean exit after SIGTERM: {status}");
    assert!(
        !temp_dir.exists(),
        "temp dir purged on SIGTERM cleanup: {temp_dir:?}"
    );
    assert!(!log.exists(), "serve must not launch a player");
}

#[test]
fn serve_find_dry_run_archive_hit_prints_the_would_be_url() {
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
        .env("PLAYR_X1337_BASE", &server_base)
        .arg("--dry-run")
        .args(["find", "Sintel", "--serve-find", "--pick", "1"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "https://archive.org/download/sintel/sintel-1080.mp4",
        ));
}

/// A fixture server answering every search engine: Knaben, YTS by API,
/// 1337x by category-search listing plus detail page, and the archive
/// catalog. Returns its base URL.
fn fake_search_server(
    _dir: &Path,
    yts_json: &str,
    x1337_listing: &str,
    x1337_detail: &str,
) -> String {
    fixture_server(vec![
        ("/torrent/", x1337_detail.to_string()),
        ("category-search", x1337_listing.to_string()),
        ("list_movies", yts_json.to_string()),
        ("v2/search", "{}".to_string()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
    ])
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
    let server_base = fake_search_server(dir.path(), YTS_SINTEL, "", "");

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
    let server_base = fake_search_server(dir.path(), YTS_SINTEL, "", "");

    // Dry-run: the best-ranked (1080p) YTS variant's magnet is handed
    // to the embedded engine, which would serve it over localhost.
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
    let server_base = fake_search_server(dir.path(), YTS_DEAD, "", "");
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
    let server_base = fake_search_server(dir.path(), YTS_DEAD, "", "");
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
    let server_base = fake_search_server(dir.path(), YTS_SINTEL, "", "");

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
    let server_base = fake_search_server(dir.path(), YTS_EMPTY, X1337_LISTING, X1337_DETAIL);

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
        .args(["find", "Sintel", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[1080p · 1337x · 1234 seeds]"));

    // Dry-run proves the detail-page magnet (entities decoded, dn
    // "Sintel 2010") reached the embedded engine.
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
        .arg("-n")
        .args(["find", "Sintel"])
        .assert()
        .success()
        .stdout(predicate::str::contains("embedded torrent (librqbit)"))
        .stdout(predicate::str::contains("Sintel 2010"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

const KNABEN_BREAKING_BAD: &str = r#"{"hits":[{"title":"Breaking Bad S01E02 1080p WEBRip","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","magnetUrl":"magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Breaking+Bad","seeders":42,"date":"2013-11-02T10:00:00+00:00"},{"title":"Breaking Bad S01E03 720p","hash":"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB","magnetUrl":null,"seeders":7}]}"#;

/// A fixture server where Knaben answers and YTS/1337x have nothing.
const TVMAZE_SHOW: &str =
    r#"[{"score":0.9,"show":{"id":1396,"name":"Breaking Bad","premiered":"2008-01-20"}}]"#;
const TVMAZE_EPISODES: &str = r#"[{"id":1,"name":"Pilot","season":1,"number":1},{"id":2,"name":"Cat's in the Bag…","season":1,"number":2},{"id":3,"name":"…And the Bag's in the River","season":1,"number":3}]"#;

fn knaben_server(_dir: &Path) -> String {
    fixture_server(vec![
        ("v2/search", KNABEN_BREAKING_BAD.to_string()),
        ("list_movies", YTS_EMPTY.to_string()),
        ("category-search", String::new()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
        ("/search/shows", TVMAZE_SHOW.to_string()),
        ("/episodes", TVMAZE_EPISODES.to_string()),
    ])
}

#[test]
fn season_episode_flags_prefer_the_requested_episode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = knaben_server(dir.path());

    // Without the flags the 1080p E02 ranks first; --episode 3 must move
    // the E03 hit ahead of it, and playing uses its (hash-built) magnet.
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
            "1. Breaking Bad S01E03 720p [720p · Knaben · 7 seeds] — \"…And the Bag's in the River\"",
        ));

    // Dry-run shows the chosen E03 hit's display name reaching the
    // embedded engine.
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

/// Pack-dominated Knaben response for the episode-token query: the
/// wrong-season 2160p pack out-seeds everything, the S01 pack is
/// second, and the S01E02 episode file is last.
const KNABEN_SERIES_PACKS: &str = r#"{"hits":[{"title":"Breaking Bad S05 2160p WEBRip","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","magnetUrl":"magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Breaking+Bad+S05","seeders":999},{"title":"Breaking Bad S01 1080p WEBRip","hash":"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB","magnetUrl":"magnet:?xt=urn:btih:BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB&dn=Breaking+Bad+S01","seeders":500},{"title":"Breaking Bad S01E02 720p WEBRip","hash":"CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC","magnetUrl":"magnet:?xt=urn:btih:CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC&dn=Breaking+Bad+S01E02","seeders":10}]}"#;

#[test]
fn episode_token_query_surfaces_the_episode_hit_over_packs() {
    let dir = tempfile::tempdir().expect("tempdir");
    // The token-specific route is listed first and matches only when
    // the s01e02 token reaches Knaben's query string; a tokenless
    // query falls through to the empty v2/search answer.
    let server_base = fixture_server(vec![
        ("s01e02", KNABEN_SERIES_PACKS.to_string()),
        ("v2/search", "{}".to_string()),
        ("list_movies", YTS_EMPTY.to_string()),
        ("category-search", String::new()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
        ("/search/shows", TVMAZE_SHOW.to_string()),
        ("/episodes", TVMAZE_EPISODES.to_string()),
    ]);

    let output = playr()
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
        .args(["find", "breaking bad s01e02", "--list"])
        .output()
        .expect("run playr find with an episode token");
    assert!(output.status.success(), "exit: {:?}", output.status);
    let stdout = String::from_utf8(output.stdout).expect("stdout is utf8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines[0].contains("1. Breaking Bad S01E02 720p"),
        "first line is the S01E02 hit: {stdout:?}"
    );
    let pos = |needle: &str| {
        lines
            .iter()
            .position(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} in listing: {stdout:?}"))
    };
    assert!(
        pos("Breaking Bad S01 1080p") < pos("Breaking Bad S05 2160p"),
        "S01 pack ranks above the S05 pack: {stdout:?}"
    );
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
        .args(["find", "Breaking Bad", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "1. Breaking Bad S01E02 1080p WEBRip [1080p · Knaben · 42 seeds] — \"Cat's in the Bag…\"",
        ))
        .stdout(predicate::str::contains(
            "2. Breaking Bad S01E03 720p [720p · Knaben · 7 seeds] — \"…And the Bag's in the River\"",
        ));

    // Dry-run: the Knaben magnetUrl (dn "Breaking Bad") reached the
    // embedded engine.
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
        .arg("-n")
        .args(["find", "Breaking Bad"])
        .assert()
        .success()
        .stdout(predicate::str::contains("embedded torrent (librqbit)"))
        .stdout(predicate::str::contains("Breaking Bad"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

#[test]
fn find_list_shows_tvmaze_episode_titles() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = knaben_server(dir.path());

    // Episode hits get their TVMaze title appended (exact fixture
    // spelling, ellipsis included); the fixture server also serves
    // the TVMaze routes, so this never touches the real API.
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
        .args(["find", "Breaking Bad", "--list"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Breaking Bad S01E02 1080p WEBRip [1080p · Knaben · 42 seeds] — \"Cat's in the Bag…\"",
        ));
}

#[test]
fn no_torrent_searches_only_the_archive() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = fake_search_server(dir.path(), YTS_SINTEL, X1337_LISTING, X1337_DETAIL);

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

/// Seed `$XDG_STATE_HOME/playr/history.json` under `state` and return it.
fn seed_history(state: &Path, body: &str) -> PathBuf {
    let history_dir = state.join("playr");
    fs::create_dir_all(&history_dir).expect("state dir");
    let path = history_dir.join("history.json");
    fs::write(&path, body).expect("seed history");
    path
}

const SEEDED_HISTORY: &str = r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100},{"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":300,"position_secs":3723},{"title":"Other Film","kind":"movie","played_at":200,"position_secs":60},{"title":"Tie Show","kind":"episode","season":2,"episode":1,"played_at":200}]}"#;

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

/// A yt-dlp double answering `--version` (and nothing else needed here).
fn fake_ytdlp_with_version(dir: &Path, version: &str) -> PathBuf {
    script(
        dir,
        "fake-ytdlp",
        &format!("if [ \"$1\" = \"--version\" ]; then echo '{version}'; exit 0; fi\nexit 1"),
    )
}

#[test]
fn doctor_reports_fake_player_and_ytdlp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = fake_ytdlp_with_version(dir.path(), "2026.01.01");
    let player = logging_player(dir.path());
    let state = dir.path().join("state");

    playr()
        .env("XDG_STATE_HOME", &state)
        .arg("--player")
        .arg(&player)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("doctor")
        .assert()
        .success()
        .stdout(predicate::str::contains("player:"))
        .stdout(predicate::str::contains("fake-player"))
        .stdout(predicate::str::contains("(found)"))
        .stdout(predicate::str::contains("yt-dlp:"))
        .stdout(predicate::str::contains("2026.01.01"))
        .stdout(predicate::str::contains("ffmpeg:"))
        .stdout(predicate::str::contains("vpn interface:"))
        .stdout(predicate::str::contains("history:"))
        .stdout(predicate::str::contains(
            state.join("playr/history.json").display().to_string(),
        ));
}

#[test]
fn doctor_json_emits_the_structured_report() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = fake_ytdlp_with_version(dir.path(), "2026.01.01");
    let player = logging_player(dir.path());
    let state = dir.path().join("state");

    let output = playr()
        .env("XDG_STATE_HOME", &state)
        .arg("--player")
        .arg(&player)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .args(["doctor", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let value: serde_json::Value =
        serde_json::from_slice(&output).expect("doctor --json prints one JSON object");
    assert_eq!(value["player"]["found"], true, "{value}");
    assert_eq!(
        value["player"]["version"],
        serde_json::Value::Null,
        "{value}"
    );
    assert_eq!(value["ytdlp"]["version"], "2026.01.01", "{value}");
    assert_eq!(value["ytdlp"]["kind"], "configured", "{value}");
    assert_eq!(value["features"]["embedded_torrent"], true, "{value}");
    assert!(
        value["vpn"]["present"].is_boolean(),
        "vpn.present is a bool: {value}"
    );
    assert_eq!(
        value["history"]["path"],
        state.join("playr/history.json").display().to_string(),
        "{value}"
    );
}

#[test]
fn doctor_reports_missing_ytdlp_with_setup_hint() {
    let dir = tempfile::tempdir().expect("tempdir");
    let player = logging_player(dir.path());

    playr()
        .arg("--player")
        .arg(&player)
        .arg("--ytdlp-bin")
        .arg("/definitely/not/a/yt-dlp")
        .arg("doctor")
        .assert()
        .success()
        .stdout(predicate::str::contains("yt-dlp: MISSING"))
        .stdout(predicate::str::contains("playr setup"));
}

/// Seed a managed yt-dlp double at `$XDG_DATA_HOME/playr/tools/yt-dlp`
/// (the layout `tools::default_tools_dir` resolves) under `data_home`.
fn seed_managed_ytdlp(data_home: &Path, version: &str) -> PathBuf {
    let tools = data_home.join("playr/tools");
    fs::create_dir_all(&tools).expect("create tools dir");
    script(&tools, "yt-dlp", &format!("echo '{version}'"))
}

/// Seed a managed ffmpeg double at `$XDG_DATA_HOME/playr/tools/ffmpeg`.
fn seed_managed_ffmpeg(data_home: &Path, version: &str) -> PathBuf {
    let tools = data_home.join("playr/tools");
    fs::create_dir_all(&tools).expect("create tools dir");
    script(&tools, "ffmpeg", &format!("echo '{version}'"))
}

/// Locate a real executable by name on this test process's PATH.
fn find_on_path(name: &str) -> PathBuf {
    std::env::var_os("PATH")
        .expect("PATH set")
        .to_string_lossy()
        .split(':')
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("{name} not found on PATH"))
}

/// A PATH dir holding only `sh`, `tar` (and `xz`, which GNU tar shells
/// out to for `-J`) symlinks: no `ffmpeg`, whatever the host has
/// installed, while `command_exists` (via `sh`) and `tar` still work.
fn path_without_ffmpeg(dir: &Path) -> PathBuf {
    let bin = dir.join("bin-no-ffmpeg");
    fs::create_dir_all(&bin).expect("create bin dir");
    for name in ["sh", "tar", "xz"] {
        let target = if name == "sh" && Path::new("/bin/sh").exists() {
            PathBuf::from("/bin/sh")
        } else {
            find_on_path(name)
        };
        std::os::unix::fs::symlink(&target, bin.join(name)).expect("symlink tool");
    }
    bin
}

/// Serve fixed bytes for every request on a loopback port. The shared
/// `fixture_server` routes carry `String` bodies, which cannot hold a
/// binary `.tar.xz` (UTF-8 lossy conversion would corrupt it), so the
/// ffmpeg archive e2e uses this dedicated binary-serving loop instead
/// of refactoring every fixture route to `Vec<u8>`.
fn binary_server(bytes: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind binary server");
    let base = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("binary server addr").port()
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut head: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        head.extend_from_slice(&buf[..n]);
                        if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() >= 16384 {
                            break;
                        }
                    }
                }
            }
            let mut response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .into_bytes();
            response.extend_from_slice(&bytes);
            let _ = stream.write_all(&response);
        }
    });
    base
}

/// Build a real ffmpeg `.tar.xz` fixture in-test with the system
/// `tar` (`ffmpeg-test/bin/ffmpeg` fake script) and return its bytes
/// plus hex SHA-256 (via `sha256sum`, present on the test hosts).
fn make_ffmpeg_archive(dir: &Path) -> (Vec<u8>, String) {
    let staging = dir.join("archive-src");
    let bin = staging.join("ffmpeg-test/bin");
    fs::create_dir_all(&bin).expect("create archive tree");
    let fake = bin.join("ffmpeg");
    fs::write(&fake, "#!/bin/sh\necho 'ffmpeg version 9.9-test'\n").expect("write fake ffmpeg");
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).expect("chmod fake ffmpeg");
    let archive = dir.join("ffmpeg.tar.xz");
    let status = std::process::Command::new("tar")
        .arg("-cJf")
        .arg(&archive)
        .args(["-C", staging.to_str().expect("utf8 staging")])
        .arg("ffmpeg-test")
        .status()
        .expect("run tar to build e2e archive");
    assert!(status.success(), "tar e2e fixture build failed");
    let bytes = fs::read(&archive).expect("read e2e archive");
    let output = std::process::Command::new("sha256sum")
        .arg(&archive)
        .output()
        .expect("run sha256sum");
    assert!(output.status.success(), "sha256sum failed");
    let text = String::from_utf8_lossy(&output.stdout);
    let sha256 = text
        .split_whitespace()
        .next()
        .expect("sha256 token")
        .to_string();
    (bytes, sha256)
}

/// An empty PATH dir: no system yt-dlp (or `sh`) is resolvable through
/// it, so the bare default name misses and only the managed copy can
/// answer — deterministically, whatever the host has installed.
fn empty_path_dir(dir: &Path) -> PathBuf {
    let bin = dir.join("empty-bin");
    fs::create_dir_all(&bin).expect("create empty bin dir");
    bin
}

#[test]
fn doctor_reports_a_preseeded_managed_ytdlp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_home = dir.path().join("data");
    let managed = seed_managed_ytdlp(&data_home, "2099.12.31");
    let player = logging_player(dir.path());

    playr()
        .env("XDG_DATA_HOME", &data_home)
        .env("PATH", empty_path_dir(dir.path()))
        .arg("--player")
        .arg(&player)
        .arg("doctor")
        .assert()
        .success()
        .stdout(predicate::str::contains("yt-dlp:"))
        .stdout(predicate::str::contains("(managed)"))
        .stdout(predicate::str::contains("2099.12.31"))
        .stdout(predicate::str::contains(managed.display().to_string()));
}

#[test]
fn setup_accepts_a_working_configured_ytdlp_without_downloading() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = fake_ytdlp_with_version(dir.path(), "2026.02.02");
    // Seed a managed ffmpeg so setup's ffmpeg step never downloads:
    // it reports the system ffmpeg when the host has one, else this.
    let data_home = dir.path().join("data");
    seed_managed_ffmpeg(&data_home, "ffmpeg version 9.9-test");

    playr()
        .env("XDG_DATA_HOME", &data_home)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("setup")
        .assert()
        .success()
        .stdout(predicate::str::contains("yt-dlp:"))
        .stdout(predicate::str::contains(ytdlp.display().to_string()))
        .stdout(predicate::str::contains("2026.02.02"))
        .stdout(predicate::str::contains("ffmpeg:"));
}

#[test]
fn setup_accepts_a_preseeded_managed_ytdlp_without_downloading() {
    // The managed copy already answers --version, so setup reports it
    // and exits 0 without any network download.
    let dir = tempfile::tempdir().expect("tempdir");
    let data_home = dir.path().join("data");
    let managed = seed_managed_ytdlp(&data_home, "2099.12.31");
    // PATH is empty (no system ffmpeg): this seeded managed copy is
    // what setup's ffmpeg step must report, without downloading.
    let managed_ffmpeg = seed_managed_ffmpeg(&data_home, "ffmpeg version 9.9-test");

    playr()
        .env("XDG_DATA_HOME", &data_home)
        .env("PATH", empty_path_dir(dir.path()))
        .arg("setup")
        .assert()
        .success()
        .stdout(predicate::str::contains("(managed)"))
        .stdout(predicate::str::contains("2099.12.31"))
        .stdout(predicate::str::contains(managed.display().to_string()))
        .stdout(predicate::str::contains("ffmpeg:"))
        .stdout(predicate::str::contains(
            managed_ffmpeg.display().to_string(),
        ));
}

#[test]
fn setup_provisions_ffmpeg_from_the_archive_url_override() {
    // No system ffmpeg (PATH holds only sh/tar/xz symlinks), a seeded
    // managed yt-dlp, and PLAYR_FFMPEG_* pointing at a loopback server
    // handing out a real tar.xz built in-test.
    let dir = tempfile::tempdir().expect("tempdir");
    let data_home = dir.path().join("data");
    seed_managed_ytdlp(&data_home, "2099.12.31");
    let (bytes, sha256) = make_ffmpeg_archive(dir.path());
    let server = binary_server(bytes);
    let installed = data_home.join("playr/tools/ffmpeg");

    playr()
        .env("XDG_DATA_HOME", &data_home)
        .env("PATH", path_without_ffmpeg(dir.path()))
        .env(
            "PLAYR_FFMPEG_ARCHIVE_URL",
            format!("{server}/ffmpeg.tar.xz"),
        )
        .env("PLAYR_FFMPEG_SHA256", &sha256)
        .arg("setup")
        .assert()
        .success()
        .stdout(predicate::str::contains("ffmpeg:"))
        .stdout(predicate::str::contains("(managed)"))
        .stdout(predicate::str::contains("ffmpeg version 9.9-test"))
        .stdout(predicate::str::contains(installed.display().to_string()));

    assert!(installed.is_file(), "ffmpeg was installed from the archive");
    let mode = fs::metadata(&installed)
        .expect("metadata")
        .permissions()
        .mode();
    assert_ne!(mode & 0o111, 0, "installed ffmpeg is executable");
    // The extract temp dir does not linger next to the installed tool.
    assert!(!data_home.join("playr/tools/ffmpeg-extract.tmp").exists());
}

#[test]
fn doctor_reports_a_managed_ffmpeg_when_no_system_ffmpeg() {
    let dir = tempfile::tempdir().expect("tempdir");
    let data_home = dir.path().join("data");
    let managed_ffmpeg = seed_managed_ffmpeg(&data_home, "ffmpeg version 9.9-test");
    let player = logging_player(dir.path());

    playr()
        .env("XDG_DATA_HOME", &data_home)
        .env("PATH", path_without_ffmpeg(dir.path()))
        .arg("--player")
        .arg(&player)
        .arg("doctor")
        .assert()
        .success()
        .stdout(predicate::str::contains("ffmpeg:"))
        .stdout(predicate::str::contains("(managed)"))
        .stdout(predicate::str::contains("ffmpeg version 9.9-test"))
        .stdout(predicate::str::contains(
            managed_ffmpeg.display().to_string(),
        ));
}

#[test]
fn ytdlp_args_include_ffmpeg_location_for_a_managed_ffmpeg() {
    // No system ffmpeg, but a managed one exists: yt-dlp must receive
    // --ffmpeg-location <tools dir> so it can merge with it.
    let dir = tempfile::tempdir().expect("tempdir");
    let data_home = dir.path().join("data");
    seed_managed_ffmpeg(&data_home, "ffmpeg version 9.9-test");
    let seen = dir.path().join("ytdlp-args.log");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "printf '%s\\n' \"$@\" > \"$PLAYR_TEST_YTDLP_LOG\"\necho 'https://cdn.example.com/a.mp4'\nexit 0",
    );
    let player = logging_player(dir.path());

    playr()
        .env("XDG_DATA_HOME", &data_home)
        .env("PATH", path_without_ffmpeg(dir.path()))
        .env("PLAYR_TEST_LOG", dir.path().join("player.log"))
        .env("PLAYR_TEST_YTDLP_LOG", &seen)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("https://example.com/watch/1")
        .assert()
        .success();

    let logged = fs::read_to_string(seen).expect("yt-dlp args log");
    assert!(logged.contains("--ffmpeg-location"), "{logged}");
    assert!(
        logged.contains(&data_home.join("playr/tools").display().to_string()),
        "ffmpeg-location must be the tools dir: {logged}"
    );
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
fn continue_with_pipe_and_mpv_prints_the_ipc_server_arg_in_dry_run() {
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
    // Named *mpv so the bin-suffix sniff treats it as mpv.
    let player = script(dir.path(), "fake-mpv", "exit 0");

    // Dry-run never starts the watcher, but the printed consumer
    // still shows --start=3723 and --input-ipc-server=<socket> so the
    // command a real run would execute is fully visible.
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
        .arg("--player")
        .arg(&player)
        .arg("--dry-run")
        .arg("--pipe")
        .arg("--continue")
        .assert()
        .success()
        .stderr(predicate::str::contains("resuming"))
        .stdout(predicate::str::contains(" | "))
        .stdout(predicate::str::contains("--start=3723"))
        .stdout(predicate::str::contains("--input-ipc-server="))
        .stdout(predicate::str::contains("fake-mpv"));
}

/// A real (non-dry-run) `--pipe --continue` run against a python
/// fake-mpv that speaks the IPC protocol: it receives
/// `--start=3723`, reports final `time-pos` 4000 over the socket,
/// and the run records 4000 (not the seeded 3723) in history.
#[test]
fn pipe_with_mpv_captures_the_final_position_into_history() {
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

    // Python fake-mpv: log argv, serve the IPC socket like mpv would
    // (read the observe_property request, emit time-pos events),
    // drain stdin, then exit 0.
    let player = dir.path().join("fake-mpv");
    fs::write(
        &player,
        r#"#!/usr/bin/env python3
import os, socket, sys, threading, time
with open(os.environ["PLAYR_TEST_LOG"], "a") as log:
    log.write("\n".join(sys.argv[1:]) + "\n")
sock_path = next(a.split("=", 1)[1] for a in sys.argv if a.startswith("--input-ipc-server="))
srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
srv.bind(sock_path)
srv.listen(1)
def serve():
    conn, _ = srv.accept()
    f = conn.makefile("rwb", buffering=0)
    f.readline()
    f.write(b'{"event":"property-change","name":"time-pos","data":3999.9}\n')
    f.write(b'{"event":"property-change","name":"time-pos","data":4000.5}\n')
threading.Thread(target=serve, daemon=True).start()
sys.stdin.buffer.read()
time.sleep(0.5)
"#,
    )
    .expect("write fake-mpv");
    fs::set_permissions(&player, fs::Permissions::from_mode(0o755)).expect("chmod fake-mpv");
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
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("--pipe")
        .arg("--continue")
        .assert()
        .success();

    let logged = fs::read_to_string(&log).expect("player log");
    assert!(logged.contains("--start=3723"), "resume arg: {logged}");
    assert!(logged.contains("--input-ipc-server="), "ipc arg: {logged}");
    let history = fs::read_to_string(state.join("playr/history.json")).expect("history file");
    assert!(
        history.contains("\"position_secs\": 4000"),
        "captured position recorded: {history}"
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

/// SHA-256 (hex) of a fixture file via `sha256sum` (as in
/// [`make_ffmpeg_archive`]).
fn sha256_of_file(path: &Path) -> String {
    let output = std::process::Command::new("sha256sum")
        .arg(path)
        .output()
        .expect("run sha256sum");
    assert!(output.status.success(), "sha256sum failed");
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .next()
        .expect("sha256 token")
        .to_string()
}

/// Outdated-classification e2e for `--download`/`--list-formats`: with an
/// explicit custom yt-dlp bin the heal never fires (`outdated_heal_allowed`
/// is false for custom bins), so the outdated detail must surface as the
/// error — deterministically offline. The full heal-and-retry is covered
/// separately below via the `PLAYR_YTDLP_*` override pointing
/// `provision_force` at a loopback-served fake binary.

#[test]
fn download_outdated_failure_surfaces_the_outdated_line() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "echo 'WARNING: You are using an outdated version of yt-dlp. Please update.' >&2\n\
         echo 'ERROR: Unable to extract page' >&2\nexit 1",
    );

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env_remove("PLAYR_NO_AUTO_DOWNLOAD")
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--download")
        .arg("--to")
        .arg(dir.path().join("out"))
        .arg("https://example.com/watch/1")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("outdated version"))
        .stderr(predicate::str::contains("download failed").not());
}

#[test]
fn download_generic_failure_keeps_generic_message_and_replays_stderr() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "echo 'ERROR: HTTP Error 403: Forbidden' >&2\nexit 1",
    );

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--download")
        .arg("--to")
        .arg(dir.path().join("out"))
        .arg("https://example.com/watch/1")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("download failed"))
        .stderr(predicate::str::contains("HTTP Error 403"));
}

/// Download progress is streamed live: the first progress line must
/// reach playr's stderr while the fake yt-dlp is still sleeping before
/// its second line, not buffered until the download finishes.
#[test]
fn download_stderr_progress_streams_live_before_exit() {
    use std::io::BufRead;
    use std::process::{Command as StdCommand, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    let dir = tempfile::tempdir().expect("tempdir");
    // The `-g` pre-probe gate runs before the download; answer it
    // instantly with a benign URL so the live-streaming timing below
    // still measures the download invocation, not the probe.
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'https://cdn.example.com/films/Sintel-probe.mp4'; exit 0; fi; done\n\
         echo '[download] early progress' >&2\n\
         sleep 2\n\
         echo '[download] late progress' >&2\n\
         echo 'some-file.mp4'\nexit 0",
    );

    let mut child = StdCommand::new(env!("CARGO_BIN_EXE_playr"))
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--download")
        .arg("--to")
        .arg(dir.path().join("out"))
        .arg("https://example.com/watch/1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn playr");

    let mut child_stderr = child.stderr.take().expect("stderr piped");
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(&mut child_stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.clone()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let first = rx
        .recv_timeout(Duration::from_secs(1))
        .expect("early progress must stream live, before the download ends");
    assert!(first.contains("early progress"), "first line: {first}");
    assert!(
        child.try_wait().expect("try_wait").is_none(),
        "playr exited before the fake yt-dlp finished sleeping"
    );

    let mut seen_late = false;
    while let Ok(line) = rx.recv_timeout(Duration::from_secs(5)) {
        if line.contains("late progress") {
            seen_late = true;
            break;
        }
    }
    assert!(seen_late, "late progress line never arrived");

    let status = child.wait().expect("wait playr");
    assert!(status.success(), "playr failed: {status}");
}

#[test]
fn download_success_replays_stderr_progress() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "echo '[download] 100% of 1.00MiB' >&2\necho 'some-file.mp4'\nexit 0",
    );

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--download")
        .arg("--to")
        .arg(dir.path().join("out"))
        .arg("https://example.com/watch/1")
        .assert()
        .success()
        .stdout(predicate::str::contains("some-file.mp4"))
        .stderr(predicate::str::contains("[download] 100%"));
}

#[test]
fn list_formats_prints_captured_output_on_success() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "echo '137 mp4 1920x1080'\necho 'WARNING: format note' >&2\nexit 0",
    );

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--list-formats")
        .arg("https://example.com/watch/1")
        .assert()
        .success()
        .stdout(predicate::str::contains("137 mp4 1920x1080"))
        .stderr(predicate::str::contains("WARNING: format note"));
}

#[test]
fn list_formats_outdated_failure_surfaces_the_outdated_line() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "echo 'WARNING: You are using an outdated version of yt-dlp' >&2\n\
         echo 'ERROR: Unable to extract page' >&2\nexit 1",
    );

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env_remove("PLAYR_NO_AUTO_DOWNLOAD")
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--list-formats")
        .arg("https://example.com/watch/1")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("outdated version"))
        .stderr(predicate::str::contains("format listing failed").not());
}

#[test]
fn list_formats_generic_failure_keeps_generic_message_and_replays_stderr() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "echo 'ERROR:boom-listing' >&2\nexit 1",
    );

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--list-formats")
        .arg("https://example.com/watch/1")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("format listing failed"))
        .stderr(predicate::str::contains("ERROR:boom-listing"));
}

/// Heal-and-retry setup: a PATH dir holding `sh` plus a bare `yt-dlp`
/// double that always fails outdated (it is never re-invoked after the
/// heal — the retry runs the managed copy instead), the healed fake
/// binary served on loopback, and the `PLAYR_YTDLP_*` override pinning
/// it. Returns `(bin_dir, data_home, download_url, sha256)`.
fn heal_setup(dir: &Path, healed_body: &str) -> (PathBuf, PathBuf, String, String) {
    let bin = dir.join("heal-bin");
    fs::create_dir_all(&bin).expect("create heal bin dir");
    let sh = if Path::new("/bin/sh").exists() {
        PathBuf::from("/bin/sh")
    } else {
        find_on_path("sh")
    };
    std::os::unix::fs::symlink(&sh, bin.join("sh")).expect("symlink sh");
    script(
        &bin,
        "yt-dlp",
        "echo 'WARNING: You are using an outdated version of yt-dlp' >&2\n\
         echo 'ERROR: extractor unavailable' >&2\nexit 1",
    );
    let healed = script(dir, "healed-ytdlp", healed_body);
    let sha256 = sha256_of_file(&healed);
    let server = binary_server(fs::read(&healed).expect("read healed fake"));
    (
        bin,
        dir.join("data"),
        format!("{server}/yt-dlp_linux"),
        sha256,
    )
}

#[test]
fn download_heals_outdated_and_retries_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (bin, data_home, url, sha256) = heal_setup(
        dir.path(),
        "echo '[download] healed progress' >&2\necho 'healed-file.mp4'\nexit 0",
    );

    playr()
        .env("XDG_DATA_HOME", &data_home)
        .env("PATH", &bin)
        .env("PLAYR_YTDLP_URL", &url)
        .env("PLAYR_YTDLP_SHA256", &sha256)
        .env_remove("PLAYR_NO_AUTO_DOWNLOAD")
        .arg("--download")
        .arg("--to")
        .arg(dir.path().join("out"))
        .arg("https://example.com/watch/1")
        .assert()
        .success()
        .stdout(predicate::str::contains("healed-file.mp4"))
        .stderr(predicate::str::contains("[download] healed progress"))
        .stderr(predicate::str::contains("outdated version").not());

    assert!(
        data_home.join("playr/tools/yt-dlp").is_file(),
        "heal must install the managed yt-dlp"
    );
}

#[test]
fn list_formats_heals_outdated_and_retries_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (bin, data_home, url, sha256) =
        heal_setup(dir.path(), "echo 'healed-format 137 mp4'\nexit 0");

    playr()
        .env("XDG_DATA_HOME", &data_home)
        .env("PATH", &bin)
        .env("PLAYR_YTDLP_URL", &url)
        .env("PLAYR_YTDLP_SHA256", &sha256)
        .env_remove("PLAYR_NO_AUTO_DOWNLOAD")
        .arg("--list-formats")
        .arg("https://example.com/watch/1")
        .assert()
        .success()
        .stdout(predicate::str::contains("healed-format 137 mp4"))
        .stderr(predicate::str::contains("outdated version").not());

    assert!(data_home.join("playr/tools/yt-dlp").is_file());
}

#[test]
fn pipe_heals_outdated_and_retries_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (bin, data_home, url, sha256) =
        heal_setup(dir.path(), "printf 'healed-media-bytes\\n'\nexit 0");
    // Draining consumer using only shell builtins (`cat` is not on the
    // restricted PATH): log each stdin line, exit 0 at EOF.
    let player = script(
        dir.path(),
        "fake-player",
        "while read -r line; do printf '%s\\n' \"$line\" >> \"$PLAYR_TEST_LOG\"; done\nexit 0",
    );
    let log = dir.path().join("player.log");

    playr()
        .env("XDG_DATA_HOME", &data_home)
        .env("PATH", &bin)
        .env("PLAYR_YTDLP_URL", &url)
        .env("PLAYR_YTDLP_SHA256", &sha256)
        .env("PLAYR_TEST_LOG", &log)
        .env_remove("PLAYR_NO_AUTO_DOWNLOAD")
        .arg("--player")
        .arg(&player)
        .arg("--pipe")
        .arg("https://example.com/watch/1")
        .assert()
        .success()
        .stderr(predicate::str::contains("outdated version").not());

    let logged = fs::read_to_string(&log).expect("player log");
    assert!(
        logged.contains("healed-media-bytes"),
        "retried pipe must deliver media to the player: {logged}"
    );
    assert!(data_home.join("playr/tools/yt-dlp").is_file());
}

/// Pipe-mode producer progress is streamed live: the first progress
/// line must reach playr's stderr while the fake yt-dlp is still
/// sleeping before printing its media line, not buffered until the
/// pipe attempt ends.
#[test]
fn pipe_stderr_progress_streams_live_before_exit() {
    use std::io::BufRead;
    use std::process::{Command as StdCommand, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    let dir = tempfile::tempdir().expect("tempdir");
    // The `-g` pre-probe gate runs before the producer; answer it
    // instantly with a benign URL so the live-streaming timing below
    // still measures the producer invocation, not the probe.
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'https://cdn.example.com/films/Sintel-probe.mp4'; exit 0; fi; done\n\
         echo '[download] early progress' >&2\nsleep 2\necho 'media-bytes'\nexit 0",
    );
    // Draining consumer using only shell builtins: log each stdin
    // line, exit 0 at EOF (the pattern from
    // `pipe_heals_outdated_and_retries_once`).
    let player = script(
        dir.path(),
        "fake-player",
        "while read -r line; do printf '%s\\n' \"$line\" >> \"$PLAYR_TEST_LOG\"; done\nexit 0",
    );
    let log = dir.path().join("player.log");

    let mut child = StdCommand::new(env!("CARGO_BIN_EXE_playr"))
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .env("PLAYR_TEST_LOG", &log)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("--pipe")
        .arg("https://example.com/watch/1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn playr");

    let mut child_stderr = child.stderr.take().expect("stderr piped");
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut reader = std::io::BufReader::new(&mut child_stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.clone()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    // On any early assertion failure, stop the child first so a
    // panicking test does not leave playr (and the sleeping fake
    // yt-dlp under it) running behind.
    let first = match rx.recv_timeout(Duration::from_secs(1)) {
        Ok(line) => line,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            panic!("early progress must stream live, before the pipe attempt ends: {error}");
        }
    };
    if !first.contains("early progress") {
        let _ = child.kill();
        let _ = child.wait();
        panic!("first stderr line must be the early progress, got: {first}");
    }
    if !matches!(child.try_wait(), Ok(None)) {
        let status = child.wait();
        panic!("playr exited before the fake yt-dlp finished sleeping: {status:?}");
    }

    let status = child.wait().expect("wait playr");
    assert!(status.success(), "playr failed: {status}");

    let logged = fs::read_to_string(&log).expect("player log");
    assert!(
        logged.contains("media-bytes"),
        "player must receive the media line: {logged}"
    );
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
            .env("PLAYR_X1337_BASE", &server_base)
            .args(["find", "Sintel", "--list"]),
    );
    insta::assert_snapshot!("find_list_output", stdout);
}
