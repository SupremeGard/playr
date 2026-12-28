use super::common::{
    SINTEL_FILES, TWO_MATCHES, YTS_EMPTY, YTS_SINTEL, fake_catalog, fake_search_server,
    fixture_server, logging_player, playr, playr_temp_dirs, script, script_file,
};
use predicates::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

const MERGE_FETCH_SUCCESS: &str = "prev=\"\"\n\
for a in \"$@\"; do if [ \"$prev\" = \"-o\" ]; then tmpl=\"$a\"; fi; prev=\"$a\"; done\n\
out=$(printf %s \"$tmpl\" | sed 's/%(ext)s/mkv/')\n\
printf x > \"$out\"\n\
printf %s \"$out\"";

fn merge_probe_script(dir: &Path, fetch_body: &str) -> PathBuf {
    script(
        dir,
        "fake-ytdlp",
        &format!(
            "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo https://cdn.example.com/v.mp4; echo https://cdn.example.com/a.m4a; exit 0; fi; done\n{fetch_body}"
        ),
    )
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
        .arg("-n")
        .args(["find", "Sintel"])
        .assert()
        .success()
        .stdout(predicate::str::contains("embedded torrent (librqbit)"))
        .stdout(predicate::str::contains("Sintel (2010)"))
        .stdout(predicate::str::contains("http://127.0.0.1:0/"));
}

#[test]
fn find_plays_a_knaben_hash_only_match_through_the_embedded_engine() {
    const KNABEN_SINTEL: &str = r#"{"hits":[{"title":"Sintel 2010 1080p BluRay x264","hash":"CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC","seeders":1234}]}"#;
    let server_base = fixture_server(vec![
        ("v2/search", KNABEN_SINTEL.to_string()),
        ("list_movies", YTS_EMPTY.to_string()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
    ]);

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
        .stdout(predicate::str::contains("[1080p · Knaben · 1234 seeds]"));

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
    let player = script(dir.path(), "fake-mpv", "exit 0");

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

    let player = script_file(
        dir.path(),
        "fake-mpv",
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
    );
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
fn download_dry_run_does_not_create_to_dir_or_run_ytdlp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("ytdlp-called");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!("touch '{}'\nexit 1", marker.display()),
    );
    let out = dir.path().join("nested").join("out");

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--download")
        .arg("--dry-run")
        .arg("--to")
        .arg(&out)
        .arg("https://example.com/watch/1")
        .assert()
        .success()
        .stdout(predicate::str::contains("fake-ytdlp"));

    assert!(
        !out.exists(),
        "download dry-run must not create --to directory: {}",
        out.display()
    );
    assert!(!marker.exists(), "download dry-run must not execute yt-dlp");
}

#[test]
fn merge_dry_run_prints_plan_without_fetching_or_creating_temp_dirs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let tmp = dir.path().join("tmp");
    fs::create_dir_all(&tmp).expect("create temp root");
    let fetched = dir.path().join("fetch-called");
    let ytdlp = merge_probe_script(
        dir.path(),
        &format!("touch '{}'\nexit 0", fetched.display()),
    );

    playr()
        .env("TMPDIR", &tmp)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg("definitely-not-a-player")
        .arg("--dry-run")
        .arg("https://example.com/watch/1")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "play merged download of https://example.com/watch/1 (would fetch to a temp file and play it)",
        ));

    assert!(!fetched.exists(), "merge dry-run must not run yt-dlp fetch");
    let leftovers = playr_temp_dirs(&tmp);
    assert!(
        leftovers.is_empty(),
        "merge dry-run must not create playr temp dirs: {leftovers:?}"
    );
}

#[test]
fn merge_pipe_dry_run_prints_producer_and_consumer_without_fetching() {
    let dir = tempfile::tempdir().expect("tempdir");
    let tmp = dir.path().join("tmp");
    fs::create_dir_all(&tmp).expect("create temp root");
    let fetched = dir.path().join("fetch-called");
    let ytdlp = merge_probe_script(
        dir.path(),
        &format!("touch '{}'\nexit 0", fetched.display()),
    );
    let player = script(dir.path(), "fake-player", "exit 0");

    playr()
        .env("TMPDIR", &tmp)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("--dry-run")
        .arg("--pipe")
        .arg("https://example.com/watch/1")
        .assert()
        .success()
        .stdout(predicate::str::contains(" | "))
        .stdout(predicate::str::contains("fake-ytdlp"))
        .stdout(predicate::str::contains("fake-player"));

    assert!(!fetched.exists(), "pipe dry-run must not run yt-dlp fetch");
    let leftovers = playr_temp_dirs(&tmp);
    assert!(
        leftovers.is_empty(),
        "pipe dry-run must not create playr temp dirs: {leftovers:?}"
    );
}

#[test]
fn merge_fetch_failure_cleans_up_temp_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let tmp = dir.path().join("tmp");
    fs::create_dir_all(&tmp).expect("create temp root");
    let fetched = dir.path().join("fetch-called");
    let ytdlp = merge_probe_script(
        dir.path(),
        &format!(
            "touch '{}'\necho 'ERROR: merge fetch failed' >&2\nexit 1",
            fetched.display()
        ),
    );
    let player = logging_player(dir.path());

    playr()
        .env("TMPDIR", &tmp)
        .env("PLAYR_TEST_LOG", dir.path().join("player.log"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("https://example.com/watch/1")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("yt-dlp failed"));

    assert!(fetched.exists(), "merge fetch must have been attempted");
    let leftovers = playr_temp_dirs(&tmp);
    assert!(
        leftovers.is_empty(),
        "failed merge fetch must clean up playr temp dirs: {leftovers:?}"
    );
}

#[test]
fn merge_play_cleans_temp_dir_on_success_unless_kept() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ytdlp = merge_probe_script(dir.path(), MERGE_FETCH_SUCCESS);
    let player = script(dir.path(), "fake-player", "exit 0");
    let clean_tmp = dir.path().join("tmp-clean");
    fs::create_dir_all(&clean_tmp).expect("create clean temp root");

    playr()
        .env("TMPDIR", &clean_tmp)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("https://example.com/watch/1")
        .assert()
        .success();
    let leftovers = playr_temp_dirs(&clean_tmp);
    assert!(
        leftovers.is_empty(),
        "successful merge play must clean up playr temp dirs: {leftovers:?}"
    );

    let keep_tmp = dir.path().join("tmp-keep");
    fs::create_dir_all(&keep_tmp).expect("create keep temp root");
    playr()
        .env("TMPDIR", &keep_tmp)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("--keep")
        .arg("https://example.com/watch/1")
        .assert()
        .success();
    let kept = playr_temp_dirs(&keep_tmp);
    assert_eq!(kept.len(), 1, "one kept merged temp dir: {kept:?}");
    let kept_dir = keep_tmp.join(&kept[0]);
    assert!(
        kept_dir.join("media.mkv").is_file(),
        "kept merged media remains: {}",
        kept_dir.display()
    );
    fs::remove_dir_all(&kept_dir).expect("remove kept merged temp dir");
}
