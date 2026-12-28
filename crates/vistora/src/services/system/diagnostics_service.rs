use std::path::Path;

use super::super::ProfileContext;
use playr::backend::embedded;
use playr::backend::player::Player;
use playr::backend::tools;
use playr::backend::util;

#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent snapshot flags (player/mpv presence, VPN connected and interface up, torrent compiled-in)"
)]
pub(crate) struct Diagnostics {
    pub player_bin: String,
    pub player_present: bool,
    pub mpv_present: bool,
    pub ytdlp_bin: String,
    pub ytdlp_version: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub vpn_interfaces: Vec<String>,
    pub vpn_connected: bool,
    pub vpn_interface: Option<String>,
    pub vpn_interface_up: bool,
    pub vpn_route_interface: Option<String>,
    pub vpn_egress_interfaces: Vec<String>,
    pub vpn_failure: Option<String>,
    pub vpn_probe_failed: bool,
    pub history_file: String,
    pub library_dirs: Vec<String>,
    pub moderation_status: String,
    pub artwork_cache_bytes: Option<u64>,
    pub webview_status: String,
    pub torrent_compiled_in: bool,
    pub torrent_status: String,
    pub tvmaze_cache_bytes: Option<u64>,
    pub tvmaze_cache_files: Option<u64>,
    pub tools_cache_bytes: Option<u64>,
    pub verdict_cache_entries: usize,
    pub watchlist_file: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WebViewBuildOutcome {
    NotAttempted,
    BuiltOk,
    Failed(String),
}

#[must_use]
pub(crate) fn webview_status_line(outcome: &WebViewBuildOutcome, os: &str) -> String {
    let base = match outcome {
        WebViewBuildOutcome::NotAttempted => "Not built yet this session".to_string(),
        WebViewBuildOutcome::BuiltOk => "Built OK".to_string(),
        WebViewBuildOutcome::Failed(error) => {
            let flat: String = error.split_whitespace().collect::<Vec<_>>().join(" ");
            let short: String = flat.chars().take(80).collect();
            if flat.chars().count() > 80 {
                format!("Build failed: {short}…")
            } else {
                format!("Build failed: {short}")
            }
        }
    };
    if os == "linux" {
        format!(
            "{base} · Linux: WebView needs an X11 window (XWayland counts; PLAYR_VISTORA_WAYLAND=1 opts into native Wayland); a Linux native-player build uses the platform default (Wayland when available) when PLAYR_VISTORA_NATIVE_PLAYER selects the native player"
        )
    } else {
        format!("{base} · {os}")
    }
}

#[must_use]
pub(crate) fn torrent_status_line(compiled_in: bool, live_summary: Option<&str>) -> String {
    if !compiled_in {
        return "Engine not compiled in (embedded-torrent feature off)".to_string();
    }
    live_summary.map_or_else(
        || "Engine compiled in · no active session".to_string(),
        |summary| format!("Engine compiled in · session active ({summary})"),
    )
}

#[must_use]
pub(crate) fn torrent_live_summary(
    progress_bytes: u64,
    total_bytes: u64,
    live_peers: Option<usize>,
    finished: bool,
) -> String {
    let progress = progress_bytes
        .saturating_mul(100)
        .checked_div(total_bytes)
        .map_or_else(
            || "progress unknown".to_string(),
            |pct| {
                format!(
                    "{pct}% ({})",
                    super::super::storage_service::format_bytes(progress_bytes)
                )
            },
        );
    let peers = live_peers.map_or_else(
        || "peer count unknown".to_string(),
        |peers| format!("{peers} live peers"),
    );
    if finished {
        format!("complete · {progress} · {peers}")
    } else {
        format!("{progress} · {peers}")
    }
}

fn dir_total_bytes(dir: &Path) -> Option<u64> {
    super::super::storage_service::dir_stats(dir).map(|(bytes, _files)| bytes)
}

#[must_use]
pub(crate) fn adult_blocking_status() -> String {
    playr::backend::moderation::status_summary()
}

impl Diagnostics {
    #[must_use]
    pub fn headline(&self) -> String {
        let player_state = if self.player_present { "ok" } else { "missing" };
        let mpv_state = if self.mpv_present { "ok" } else { "missing" };
        let ytdlp = version_segment("yt-dlp", self.ytdlp_version.as_ref());
        let ffmpeg = version_segment("ffmpeg", self.ffmpeg_version.as_ref());
        let vpn = if !self.vpn_connected {
            if self.vpn_probe_failed {
                "VPN: route check failed".to_string()
            } else if self.vpn_interface_up {
                "VPN: not routed".to_string()
            } else {
                "VPN: missing".to_string()
            }
        } else if let Some(iface) = self.vpn_route_interface.as_deref() {
            format!("VPN: {iface}")
        } else if let Some(iface) = self
            .vpn_egress_interfaces
            .first()
            .or(self.vpn_interface.as_ref())
        {
            format!("VPN: {iface}")
        } else {
            "VPN: ok".to_string()
        };
        format!(
            "{} {player_state} | mpv {mpv_state} | {ytdlp} | {ffmpeg} | {vpn}",
            self.player_bin
        )
    }
}

fn version_segment(name: &str, version: Option<&String>) -> String {
    match version.map(|version| version.trim()) {
        Some(version) if !version.is_empty() => format!("{name} {version}"),
        _ => format!("{name} missing"),
    }
}

fn effective_player(player: &str) -> String {
    if player.trim().is_empty() {
        "vlc".to_string()
    } else {
        player.trim().to_string()
    }
}

fn effective_ytdlp_bin(ytdlp_bin: &str) -> &str {
    if ytdlp_bin.trim().is_empty() {
        "yt-dlp"
    } else {
        ytdlp_bin
    }
}

pub(crate) struct DiagnosticsProbeInputs<'a> {
    pub(crate) ctx: &'a ProfileContext,
    pub(crate) player: &'a str,
    pub(crate) ytdlp_bin: &'a str,
    pub(crate) library_dirs: &'a [String],
    pub(crate) vpn_iface: Option<&'a str>,
    pub(crate) webview_outcome: &'a WebViewBuildOutcome,
    pub(crate) torrent_summary: Option<&'a str>,
}

#[must_use]
pub(crate) fn collect_with(inputs: &DiagnosticsProbeInputs<'_>) -> Diagnostics {
    let ctx = inputs.ctx;
    let player = inputs.player;
    let ytdlp_bin = inputs.ytdlp_bin;
    let library_dirs = inputs.library_dirs;
    let vpn_iface = inputs.vpn_iface;
    let webview_outcome = inputs.webview_outcome;
    let torrent_summary = inputs.torrent_summary;
    let player_bin = effective_player(player);
    let player_present =
        Player::parse(&player_bin).is_ok_and(|player| player.ensure_installed().is_ok());
    let mpv_present = util::command_exists("mpv");

    let ytdlp_bin = tools::resolve_ytdlp_bin(effective_ytdlp_bin(ytdlp_bin));
    let ytdlp_version = tools::probe_version(&ytdlp_bin);
    let ffmpeg_version = tools::probe_version("ffmpeg");

    let vpn_status = embedded::vpn_gate_status(vpn_iface);
    let vpn_interfaces = embedded::list_interfaces();
    let vpn_connected = vpn_status.connected;
    let vpn_interface_up = vpn_status.interface_up;
    let vpn_route_interface = vpn_status.matched_interface;
    let vpn_egress_interfaces = vpn_status.egress_interfaces;
    let vpn_failure = vpn_status.failure;
    let vpn_probe_failed = vpn_status.probe_failed;

    let tvmaze_stats = super::super::storage_service::matching_files_stats(
        &playr::backend::tvmaze::cache_dir(),
        playr::backend::tvmaze::is_episode_cache_file_name,
    );
    let torrent_compiled_in = playr::backend::embedded::torrent_compiled_in();

    Diagnostics {
        player_bin,
        player_present,
        mpv_present,
        ytdlp_bin,
        ytdlp_version,
        ffmpeg_version,
        vpn_interfaces,
        vpn_connected,
        vpn_interface: vpn_iface.map(ToString::to_string),
        vpn_interface_up,
        vpn_route_interface,
        vpn_egress_interfaces,
        vpn_failure,
        vpn_probe_failed,
        history_file: ctx.history_path().display().to_string(),
        library_dirs: super::super::library_service::directories_with(library_dirs)
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
        moderation_status: adult_blocking_status(),
        artwork_cache_bytes: dir_total_bytes(&super::super::artwork_service::cache_dir()),
        webview_status: webview_status_line(webview_outcome, std::env::consts::OS),
        torrent_compiled_in,
        torrent_status: torrent_status_line(torrent_compiled_in, torrent_summary),
        tvmaze_cache_bytes: tvmaze_stats.map(|(bytes, _files)| bytes),
        tvmaze_cache_files: tvmaze_stats.map(|(_bytes, files)| files),
        tools_cache_bytes: dir_total_bytes(&playr::backend::tools::default_tools_dir()),
        verdict_cache_entries: playr::backend::moderation::verdict_cache_len(),
        watchlist_file: super::super::watchlist_service::watchlist_path_for_profile(
            ctx.state_root(),
            ctx.slug(),
        )
        .display()
        .to_string(),
    }
}

#[cfg(test)]
mod tests;
