//! Download-path tests: `--download` and `--list-formats`
//! yt-dlp stderr surfacing and live streaming, plus the
//! outdated heal-and-retry path shared with `--pipe`.

use super::common::{binary_server, find_on_path, playr, script};
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};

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
