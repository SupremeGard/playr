use super::common::{logging_player, playr, script};
use predicates::prelude::*;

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
fn torrent_file_hint_does_not_preempt_invalid_magnet_validation() {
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
fn serve_magnet_without_a_vpn_interface_is_refused() {
    playr()
        .arg("--serve")
        .arg("--vpn-iface")
        .arg("definitely-absent0")
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("VPN is not connected"));
}

#[test]
fn allow_no_vpn_warns_once_before_play_preflight_failure() {
    let dir = tempfile::tempdir().expect("tempdir");
    let absent_player = dir.path().join("no-such-player");
    let output = playr()
        .arg("--allow-no-vpn")
        .arg("--player")
        .arg(&absent_player)
        .arg("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
        .output()
        .expect("run playr magnet");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "missing player must fail: {stderr}"
    );
    assert_eq!(
        stderr
            .matches("--allow-no-vpn given: starting torrent traffic without a VPN interface check")
            .count(),
        1,
        "expected one allow-no-vpn warning: {stderr}"
    );
    assert!(
        stderr.contains("player not found"),
        "expected player preflight failure: {stderr}"
    );
}

#[test]
fn invalid_magnet_is_rejected_offline_with_a_structured_error() {
    playr()
        .arg("magnet:?xt=urn:btih:deadbeef")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("invalid magnet link"));
}
