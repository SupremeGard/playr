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
#[path = "cli/setup_doctor.rs"]
mod setup_doctor;

use common::{logging_player, playr, script};
use predicates::prelude::*;
use std::fs;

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
