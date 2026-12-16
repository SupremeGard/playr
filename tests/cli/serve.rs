//! `--serve` tests: printed URL/path and PID lines, dry-run
//! plans, mode-conflict errors, and SIGTERM cleanup.

use super::common::{fake_catalog, logging_player, playr, script, SINTEL_FILES, TWO_MATCHES};
use assert_cmd::Command;
use predicates::prelude::*;
use std::path::PathBuf;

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
