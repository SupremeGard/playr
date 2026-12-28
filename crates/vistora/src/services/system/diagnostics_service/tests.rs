use std::fs;

use super::*;

fn missing() -> Diagnostics {
    Diagnostics {
        player_bin: "vlc".to_string(),
        player_present: false,
        mpv_present: false,
        ytdlp_bin: "yt-dlp".to_string(),
        ytdlp_version: None,
        ffmpeg_version: None,
        vpn_interfaces: Vec::new(),
        vpn_connected: false,
        vpn_interface: None,
        vpn_interface_up: false,
        vpn_route_interface: None,
        vpn_egress_interfaces: Vec::new(),
        vpn_failure: None,
        vpn_probe_failed: false,
        history_file: "playr/history.json".to_string(),
        library_dirs: Vec::new(),
        moderation_status: adult_blocking_status(),
        artwork_cache_bytes: None,
        webview_status: webview_status_line(&WebViewBuildOutcome::NotAttempted, "linux"),
        torrent_compiled_in: false,
        torrent_status: torrent_status_line(false, None),
        tvmaze_cache_bytes: None,
        tvmaze_cache_files: None,
        tools_cache_bytes: None,
        verdict_cache_entries: 0,
        watchlist_file: "playr/vistora-watchlist.json".to_string(),
    }
}

#[test]
fn webview_status_line_reports_outcome_and_platform() {
    assert_eq!(
        webview_status_line(&WebViewBuildOutcome::NotAttempted, "macos"),
        "Not built yet this session · macos"
    );
    assert_eq!(
        webview_status_line(&WebViewBuildOutcome::BuiltOk, "windows"),
        "Built OK · windows"
    );
    assert_eq!(
        webview_status_line(
            &WebViewBuildOutcome::Failed("WebView on Linux requires an X11 window".into()),
            "macos"
        ),
        "Build failed: WebView on Linux requires an X11 window · macos"
    );
    let linux = webview_status_line(&WebViewBuildOutcome::BuiltOk, "linux");
    assert!(
        linux.starts_with("Built OK · Linux: WebView needs an X11 window"),
        "{linux}"
    );
    assert!(linux.contains("PLAYR_VISTORA_WAYLAND=1"), "{linux}");
    assert!(linux.contains("PLAYR_VISTORA_NATIVE_PLAYER"), "{linux}");
    assert!(
        linux.contains("uses the platform default (Wayland when available)"),
        "{linux}"
    );
    assert!(
        !linux.contains("integrated player is unavailable"),
        "{linux}"
    );
    let long = webview_status_line(
        &WebViewBuildOutcome::Failed("boom\n\t".to_string() + &"x".repeat(200)),
        "macos",
    );
    assert!(long.starts_with("Build failed: boom "), "{long}");
    assert!(long.ends_with("… · macos"), "{long}");
    assert!(long.matches('x').count() <= 80, "{long}");
}

#[test]
fn torrent_status_lines_are_honest_about_engine_and_session() {
    assert_eq!(
        torrent_status_line(false, Some("42%")),
        "Engine not compiled in (embedded-torrent feature off)"
    );
    assert_eq!(
        torrent_status_line(true, None),
        "Engine compiled in · no active session"
    );
    assert_eq!(
        torrent_status_line(true, Some("42% (1.0 GiB) · 3 live peers")),
        "Engine compiled in · session active (42% (1.0 GiB) · 3 live peers)"
    );
    assert_eq!(
        torrent_live_summary(512, 1024, Some(3), false),
        "50% (512 B) · 3 live peers"
    );
    assert_eq!(
        torrent_live_summary(1024, 1024, Some(0), true),
        "complete · 100% (1.0 KiB) · 0 live peers"
    );
    assert_eq!(
        torrent_live_summary(0, 0, None, false),
        "progress unknown · peer count unknown"
    );
}

#[test]
fn dir_total_bytes_sums_nested_regular_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a.jpg"), [0_u8; 100]).expect("write a");
    let nested = dir.path().join("sub");
    fs::create_dir(&nested).expect("mkdir");
    fs::write(nested.join("b.jpg"), [0_u8; 23]).expect("write b");
    assert_eq!(dir_total_bytes(dir.path()), Some(123));
}

#[test]
fn dir_total_bytes_missing_or_empty_root() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(dir_total_bytes(&dir.path().join("never-created")), None);
    assert_eq!(dir_total_bytes(dir.path()), Some(0));
}

#[cfg(unix)]
#[test]
fn dir_total_bytes_skips_symlinks_without_blanking_the_total() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("real.jpg"), [0_u8; 10]).expect("write real");
    let outside = tempfile::tempdir().expect("tempdir");
    fs::write(outside.path().join("big.jpg"), [0_u8; 100]).expect("write outside");
    std::os::unix::fs::symlink(outside.path(), dir.path().join("linked-dir")).expect("link dir");
    std::os::unix::fs::symlink(dir.path().join("nope"), dir.path().join("broken-link"))
        .expect("link broken");
    assert_eq!(dir_total_bytes(dir.path()), Some(10));
}

#[test]
fn headline_reports_every_tool_present() {
    let mut diag = missing();
    diag.player_present = true;
    diag.mpv_present = true;
    diag.ytdlp_version = Some("2026.12.06".to_string());
    diag.ffmpeg_version = Some("7.1".to_string());
    diag.vpn_interfaces = vec!["eth0".to_string(), "tun0".to_string()];
    diag.vpn_connected = true;
    diag.vpn_interface_up = true;
    diag.vpn_route_interface = Some("tun0".to_string());
    assert_eq!(
        diag.headline(),
        "vlc ok | mpv ok | yt-dlp 2026.12.06 | ffmpeg 7.1 | VPN: tun0"
    );
}

#[test]
fn headline_reports_every_tool_missing() {
    assert_eq!(
        missing().headline(),
        "vlc missing | mpv missing | yt-dlp missing | ffmpeg missing | VPN: missing"
    );
}

#[test]
fn headline_reports_a_vpn_interface_up_but_not_routed() {
    let mut diag = missing();
    diag.vpn_interfaces = vec!["eth0".to_string(), "tailscale0".to_string()];
    diag.vpn_connected = false;
    diag.vpn_interface_up = true;
    diag.vpn_egress_interfaces = vec!["eth0".to_string()];
    diag.vpn_failure = Some("IPv4 route for 1.1.1.1 uses eth0".to_string());
    assert_eq!(
        diag.headline(),
        "vlc missing | mpv missing | yt-dlp missing | ffmpeg missing | VPN: not routed"
    );
}

#[test]
fn headline_reports_a_vpn_probe_failure_instead_of_missing() {
    let mut diag = missing();
    diag.vpn_probe_failed = true;
    diag.vpn_failure = Some("could not read /proc/net/route".to_string());
    assert_eq!(
        diag.headline(),
        "vlc missing | mpv missing | yt-dlp missing | ffmpeg missing | VPN: route check failed"
    );
}

#[test]
fn headline_falls_back_to_vpn_ok_without_a_tunnel_name() {
    let mut diag = missing();
    diag.vpn_interfaces = vec!["eth0".to_string()];
    diag.vpn_connected = true;
    diag.ytdlp_version = Some("  ".to_string());
    assert_eq!(
        diag.headline(),
        "vlc missing | mpv missing | yt-dlp missing | ffmpeg missing | VPN: ok"
    );
}

#[test]
fn effective_player_blank_falls_back_and_custom_passes_through() {
    assert_eq!(effective_player(""), "vlc");
    assert_eq!(effective_player("  \t "), "vlc");
    assert_eq!(effective_player("mpv"), "mpv");
    assert_eq!(effective_player("  mpv  "), "mpv");
    assert_eq!(effective_player("/usr/bin/vlc"), "/usr/bin/vlc");
}

#[test]
fn effective_ytdlp_bin_blank_falls_back_and_custom_passes_through() {
    assert_eq!(effective_ytdlp_bin(""), "yt-dlp");
    assert_eq!(effective_ytdlp_bin("  \t "), "yt-dlp");
    assert_eq!(effective_ytdlp_bin("yt-dlp"), "yt-dlp");
    assert_eq!(effective_ytdlp_bin("yt-dlp-custom"), "yt-dlp-custom");
    assert_eq!(
        effective_ytdlp_bin("/opt/custom/yt-dlp"),
        "/opt/custom/yt-dlp"
    );
}
