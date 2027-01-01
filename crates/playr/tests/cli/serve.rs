use super::common::{
    ARCHIVE_BLOCKED_THEN_CLEAN, SINTEL_FILES, TWO_MATCHES, archive_fallback_server, fake_catalog,
    logging_player, playr, playr_temp_dirs, script,
};
use predicates::prelude::*;
use std::fs;
use std::path::PathBuf;

#[test]
fn serve_magnet_dry_run_prints_the_serve_plan_and_exits() {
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
fn serve_find_blocked_archive_fallback_hit_falls_through_to_clean_url() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server_base = archive_fallback_server(dir.path(), ARCHIVE_BLOCKED_THEN_CLEAN);
    let player = logging_player(dir.path());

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
        .arg("--allow-no-vpn")
        .arg("--player")
        .arg(&player)
        .args(["find", "Sintel", "--serve-find", "--pick", "1"])
        .output()
        .expect("run playr find --serve-find");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "exit: {:?}, stderr: {stderr}",
        output.status
    );
    assert!(
        stderr.contains("blocked by adult-content filter"),
        "expected the blocked Archive copy to be skipped: {stderr}"
    );
    let stdout = String::from_utf8(output.stdout).expect("stdout is utf8");
    let mut lines = stdout.lines();
    assert_eq!(
        lines.next(),
        Some("https://archive.org/download/clean/sintel-1080.mp4"),
        "line 1 is the clean archive URL: {stdout:?}"
    );
    let pid_line = lines.next().expect("line 2 is the PID line");
    assert!(
        pid_line
            .strip_prefix("PID ")
            .is_some_and(|n| n.parse::<u32>().is_ok_and(|pid| pid > 0)),
        "line 2 must be `PID <n>`: {stdout:?}"
    );
    assert_eq!(lines.next(), None, "exactly two lines: {stdout:?}");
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
        .arg("--dry-run")
        .args(["find", "Sintel", "--serve-find", "--pick", "1"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "https://archive.org/download/sintel/sintel-1080.mp4",
        ));
}

#[test]
fn serve_merged_fetch_failure_cleans_up_temp_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let tmp = dir.path().join("tmp");
    fs::create_dir_all(&tmp).expect("create temp root");
    let fetched = dir.path().join("fetch-called");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!(
            "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo https://cdn.example.com/v.mp4; echo https://cdn.example.com/a.m4a; exit 0; fi; done\n\
             touch '{}'\necho 'ERROR: merge fetch failed' >&2\nexit 1",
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
        .arg("--serve")
        .arg("https://example.com/watch/1")
        .assert()
        .failure()
        .stderr(predicate::str::contains("yt-dlp failed"));

    assert!(fetched.exists(), "serve merge must attempt fetch");
    let leftovers = playr_temp_dirs(&tmp);
    assert!(
        leftovers.is_empty(),
        "failed serve fetch must clean up playr temp dirs: {leftovers:?}"
    );
}

#[test]
fn serve_merged_keep_preserves_temp_dir_after_sigterm() {
    use std::io::BufRead as _;
    use std::process::{Command as StdCommand, Stdio};

    let dir = tempfile::tempdir().expect("tempdir");
    let tmp = dir.path().join("tmp");
    fs::create_dir_all(&tmp).expect("create temp root");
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
        .env("TMPDIR", &tmp)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("--serve")
        .arg("--keep")
        .arg("https://example.com/watch/1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn playr --serve --keep");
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
    assert_eq!(temp_dir.parent(), Some(tmp.as_path()));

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
        media.is_file(),
        "kept merged media survives SIGTERM cleanup: {media:?}"
    );
    assert!(!log.exists(), "serve must not launch a player");
    fs::remove_dir_all(&temp_dir).expect("remove kept serve temp dir");
}
