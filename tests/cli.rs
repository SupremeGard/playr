//! End-to-end tests against the compiled binary.
//!
//! yt-dlp and the player are replaced by tiny shell scripts, so these tests
//! exercise the real process plumbing (exit codes, stdout, stderr, env
//! overrides) without touching the network.
//!
//! Area modules: `classify` (surface, magnet and title
//! classification), `play` (direct play and pipe-to-mpv),
//! `find` (listing/ranking), `download` (`--download` and
//! `--list-formats`), `serve` (`--serve`), `history`
//! (`history`/`--next`/`--continue` and remembered prefs),
//! `setup_doctor` (`setup`/`doctor`), `moderation` (fail-closed
//! refusals), `library` (local-first matching), and `common`
//! (the shared fake-binary/loopback harness). All modules form
//! one integration-test binary, so test names keep their
//! `cli::<area>::<name>` shape and process-global env handling
//! is unchanged from the pre-split suite.

#[path = "cli/classify.rs"]
mod classify;
#[path = "cli/common.rs"]
mod common;
#[path = "cli/download.rs"]
mod download;
#[path = "cli/find.rs"]
mod find;
#[path = "cli/history.rs"]
mod history;
#[path = "cli/play.rs"]
mod play;
#[path = "cli/serve.rs"]
mod serve;

use assert_cmd::Command;
use common::{binary_server, find_on_path, logging_player, playr, script};
use predicates::prelude::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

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
fn invalid_magnet_is_rejected_offline_with_a_structured_error() {
    // Too-short infohash: rejected by the offline parse, before any
    // VPN check or network traffic.
    playr()
        .arg("magnet:?xt=urn:btih:deadbeef")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("invalid magnet link"));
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
