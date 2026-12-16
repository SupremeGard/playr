//! Direct-play tests: player argv, yt-dlp argument forwarding,
//! find-initiated plays (`find_plays_*`), and pipe-to-mpv
//! capture. Tests whose main assertion is a listing or recorded
//! history live in `find`/`history` instead.

use super::common::{
    SINTEL_FILES, TWO_MATCHES, X1337_DETAIL, X1337_LISTING, YTS_EMPTY, YTS_SINTEL, fake_catalog,
    fake_search_server, logging_player, playr, script,
};
use predicates::prelude::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;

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
    assert!(
        fs::read_to_string(log)
            .expect("player log")
            .contains("movie.mp4")
    );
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
    assert!(
        fs::read_to_string(log)
            .expect("player log")
            .contains("stream/5")
    );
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
