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
        .stderr(predicate::str::contains("VPN not detected"));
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
        .stderr(predicate::str::contains("VPN not detected"));
}

#[test]
fn allow_no_vpn_warns_once_before_play_preflight_failure() {
    let dir = tempfile::tempdir().expect("tempdir");
    let absent_player = dir.path().join("no-such-player");
    let output = playr()
        .arg("--allow-no-vpn")
        .arg("--vpn-iface")
        .arg("definitely-absent0")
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
            .matches(
                "playr: warning: --allow-no-vpn allows torrent traffic without a VPN detected. Other people in the torrent can see your IP address."
            )
            .count(),
        1,
        "expected one allow-no-vpn IP warning: {stderr}"
    );
    assert!(
        !stderr.contains("protected"),
        "allow-no-vpn warning must not say protected: {stderr}"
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

#[test]
fn probe_failure_blocks_play_before_fetching_or_launching_player() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fetched = dir.path().join("fetch-called");
    let player_log = dir.path().join("player.log");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!(
            "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'ERROR: probe failed' >&2; exit 1; fi; done\n\
             prev=\"\"\n\
             for a in \"$@\"; do if [ \"$prev\" = \"-o\" ]; then tmpl=\"$a\"; fi; prev=\"$a\"; done\n\
             out=$(printf %s \"$tmpl\" | sed 's/%(ext)s/mkv/')\n\
             printf x > \"$out\"\n\
             touch '{}'\n\
             printf %s \"$out\"",
            fetched.display()
        ),
    );
    let player = logging_player(dir.path());

    playr()
        .env("PLAYR_TEST_LOG", &player_log)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("https://example.com/watch/1")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("yt-dlp failed"))
        .stderr(predicate::str::contains("probe failed"));

    assert!(!fetched.exists(), "probe failure must block merge fetch");
    assert!(
        !player_log.exists(),
        "probe failure must not launch the player"
    );
}

#[test]
fn download_probe_failure_blocks_before_downloading() {
    let dir = tempfile::tempdir().expect("tempdir");
    let marker = dir.path().join("download-ran");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!(
            "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'ERROR: probe failed' >&2; exit 1; fi; done\n\
             touch '{}'\n\
             echo 'downloaded-file.mp4'\n\
             exit 0",
            marker.display()
        ),
    );
    let out = dir.path().join("out");

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--download")
        .arg("--to")
        .arg(&out)
        .arg("https://example.com/watch/1")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("yt-dlp failed"))
        .stderr(predicate::str::contains("probe failed"));

    assert!(!marker.exists(), "probe failure must block the download");
    assert!(
        !out.exists(),
        "probe failure must not create the download directory"
    );
}

#[test]
fn pipe_probe_failure_blocks_before_starting_player_or_producer() {
    let dir = tempfile::tempdir().expect("tempdir");
    let producer_marker = dir.path().join("producer-ran");
    let player_log = dir.path().join("player.log");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!(
            "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'ERROR: probe failed' >&2; exit 1; fi; done\n\
             touch '{}'\n\
             printf 'media-bytes\\n'\n\
             exit 0",
            producer_marker.display()
        ),
    );
    let player = script(
        dir.path(),
        "fake-player",
        "while read -r line; do printf '%s\\n' \"$line\" >> \"$PLAYR_TEST_LOG\"; done\nexit 0",
    );

    playr()
        .env("PLAYR_TEST_LOG", &player_log)
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--player")
        .arg(&player)
        .arg("--pipe")
        .arg("https://example.com/watch/1")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("yt-dlp failed"))
        .stderr(predicate::str::contains("probe failed"));

    assert!(
        !producer_marker.exists(),
        "probe failure must block the pipe producer"
    );
    assert!(
        !player_log.exists(),
        "probe failure must not launch the player"
    );
}

#[test]
fn list_formats_probe_blocks_adult_resolved_url_before_listing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let listed = dir.path().join("formats-listed");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!(
            "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'https://cdn.example.com/media/porn/clip.mp4'; exit 0; fi; done\n\
             touch '{}'\n\
             echo '137 mp4 1920x1080'\n\
             exit 0",
            listed.display()
        ),
    );

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--list-formats")
        .arg("https://example.com/watch/1")
        .assert()
        .code(3)
        .stderr(predicate::str::contains("blocked by adult-content filter"));

    assert!(
        !listed.exists(),
        "adult probe result must block before listing formats"
    );
}

#[test]
fn list_formats_probe_failure_blocks_before_listing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let listed = dir.path().join("formats-listed");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!(
            "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'ERROR: probe failed' >&2; exit 1; fi; done\n\
             touch '{}'\n\
             echo '137 mp4 1920x1080'\n\
             exit 0",
            listed.display()
        ),
    );

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--list-formats")
        .arg("https://example.com/watch/1")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("yt-dlp failed"))
        .stderr(predicate::str::contains("probe failed"));

    assert!(
        !listed.exists(),
        "probe failure must block before listing formats"
    );
}

#[test]
fn list_formats_skips_probe_for_local_direct_and_no_ytdlp_targets() {
    let dir = tempfile::tempdir().expect("tempdir");
    let local = dir.path().join("Sintel.mkv");
    std::fs::write(&local, b"fixture").expect("local fixture");
    let probe_marker = dir.path().join("probe-ran");
    let formats_marker = dir.path().join("formats-ran");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!(
            "for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then touch '{}'; echo 'https://cdn.example.com/media/porn/clip.mp4'; exit 0; fi; done\n\
             touch '{}'\n\
             echo '137 mp4 1920x1080'\n\
             exit 0",
            probe_marker.display(),
            formats_marker.display()
        ),
    );
    let local_text = local.to_string_lossy().into_owned();
    let cases: Vec<(&str, Vec<&str>)> = vec![
        ("local file", vec![local_text.as_str()]),
        ("direct media URL", vec!["https://cdn.example.com/clip.mp4"]),
        ("local host URL", vec!["http://127.0.0.1:8123/stream"]),
        (
            "--no-ytdlp",
            vec!["--no-ytdlp", "https://example.com/watch/1"],
        ),
    ];

    for (label, args) in cases {
        let _ = std::fs::remove_file(&formats_marker);
        let _ = std::fs::remove_file(&probe_marker);
        let mut command = playr();
        command
            .env("XDG_DATA_HOME", dir.path().join("data"))
            .arg("--ytdlp-bin")
            .arg(&ytdlp)
            .arg("--list-formats");
        for arg in args {
            command.arg(arg);
        }
        command
            .assert()
            .success()
            .stdout(predicate::str::contains("137 mp4 1920x1080"));
        assert!(
            formats_marker.exists(),
            "{label}: list-formats must still call yt-dlp -F"
        );
        assert!(
            !probe_marker.exists(),
            "{label}: list-formats must not call yt-dlp -g"
        );
    }
}

#[test]
fn list_formats_blocks_adult_named_skip_target_before_ytdlp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let invoked = dir.path().join("ytdlp-ran");
    let ytdlp = script(
        dir.path(),
        "fake-ytdlp",
        &format!(
            "touch '{}'\necho '137 mp4 1920x1080'\nexit 0",
            invoked.display()
        ),
    );

    playr()
        .env("XDG_DATA_HOME", dir.path().join("data"))
        .arg("--ytdlp-bin")
        .arg(&ytdlp)
        .arg("--list-formats")
        .arg("https://cdn.example.com/media/porn/clip.mp4")
        .assert()
        .code(3)
        .stderr(predicate::str::contains("blocked by adult-content filter"));

    assert!(
        !invoked.exists(),
        "blocked target must not invoke yt-dlp at all"
    );
}
