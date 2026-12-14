//! Environment diagnostics over the `playr` backend probes.
//!
//! [`collect_with`] (and [`collect`], its defaults-only wrapper)
//! spawns subprocesses (`--version` probes and `PATH` lookups), reads
//! the interface list, and resolves filesystem paths, so they are
//! blocking work: call them from a background executor, never from
//! `render`. [`Diagnostics::headline`] is a pure rendering of an
//! already-collected snapshot and is safe anywhere.

use crate::embedded;
use crate::history;
use crate::player::Player;
use crate::tools;
use crate::util;

/// Snapshot of the external tools and paths playback depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostics {
    /// Player executable checked for: the configured player passed to
    /// [`collect_with`], trimmed, or `"vlc"` when it is blank (the
    /// [`collect`] default).
    pub player_bin: String,
    /// Whether `player_bin` resolved the way playback resolves it
    /// (`Player::parse` + `Player::ensure_installed`).
    pub player_present: bool,
    /// Whether `mpv` is available as an alternative player.
    pub mpv_present: bool,
    /// `yt-dlp` executable to run: the configured bin passed to
    /// [`collect_with`] (or bare `"yt-dlp"` when blank), after
    /// `tools::resolve_ytdlp_bin` (may be a provisioned copy's path
    /// instead of bare `"yt-dlp"`). The bare name alone does not imply
    /// presence; check `ytdlp_version`.
    pub ytdlp_bin: String,
    /// First `--version` line of `ytdlp_bin`, or `None` when it is
    /// missing, unspawnable, or exits unsuccessfully.
    pub ytdlp_version: Option<String>,
    /// First `--version` line of `ffmpeg`, or `None` when unavailable
    /// (same failure mapping as `ytdlp_version`).
    pub ffmpeg_version: Option<String>,
    /// Network interface names seen by `embedded::list_interfaces`:
    /// up interfaces on Linux and Windows, empty where enumeration
    /// is unsupported. Surfaced verbatim so users can copy an exact
    /// desktop-VPN adapter name into Settings.
    pub vpn_interfaces: Vec<String>,
    /// Whether any interface in `vpn_interfaces` counts as a VPN under
    /// the configured name (`embedded::vpn_present(ifaces, wanted)`):
    /// exact adapter-name match when `vpn_interface` is set, else the
    /// `tun*`/`wg*` defaults plus known desktop-VPN adapter names
    /// (Surfshark, NordLynx, Mullvad, …) when Up.
    pub vpn_connected: bool,
    /// The exact VPN interface name that was evaluated, when configured.
    pub vpn_interface: Option<String>,
    /// Display path of the shared history file
    /// (`history::default_history_path`); may be the relative
    /// `playr/history.json` when no state home resolves.
    pub history_file: String,
    /// Library folders in priority order, as display paths
    /// (`library_service::directories_with` over the configured dirs
    /// passed to [`collect_with`]); empty when none exist or resolve.
    pub library_dirs: Vec<String>,
    /// Adult-content blocking status line (see
    /// [`adult_blocking_status`]); shown in Settings diagnostics so
    /// the machine admin can see the effective moderation state.
    pub moderation_status: String,
}

/// Adult-content blocking status line for display.
///
/// Adult blocking is always on for normal users (STRICT mode); only
/// the machine admin can override it via the moderation env. This is
/// the single place the Settings UI reads the status from; it
/// delegates to `crate::moderation::status_summary` (Track B), so
/// the locked Settings row plus the diagnostics row stay in sync
/// with the backend counts/admin-override state.
#[must_use]
pub fn adult_blocking_status() -> String {
    crate::moderation::status_summary()
}

impl Diagnostics {
    /// One-line ASCII summary, e.g.
    /// `vlc ok | mpv ok | yt-dlp 2026.12.06 | ffmpeg 7.1 | VPN: tun0`.
    ///
    /// Each tool renders as `ok`, `missing`, or its probed version;
    /// the VPN segment names the first tunnel-like interface when
    /// `vpn_connected` is set, else reports `missing`. Pure: reads
    /// only this snapshot, spawns nothing.
    #[must_use]
    pub fn headline(&self) -> String {
        let player_state = if self.player_present { "ok" } else { "missing" };
        let mpv_state = if self.mpv_present { "ok" } else { "missing" };
        let ytdlp = version_segment("yt-dlp", self.ytdlp_version.as_ref());
        let ffmpeg = version_segment("ffmpeg", self.ffmpeg_version.as_ref());
        let vpn = if !self.vpn_connected {
            "VPN: missing".to_string()
        } else if let Some(iface) = self.vpn_interfaces.iter().find(|iface| {
            embedded::vpn_present(std::slice::from_ref(*iface), self.vpn_interface.as_deref())
        }) {
            format!("VPN: {iface}")
        } else {
            // A snapshot can claim a VPN with no tunnel name in the
            // list (e.g. hand-built DTOs); report presence honestly.
            "VPN: ok".to_string()
        };
        format!(
            "{} {player_state} | mpv {mpv_state} | {ytdlp} | {ffmpeg} | {vpn}",
            self.player_bin
        )
    }
}

/// `name version` for a probed version, else `name missing`; a blank
/// version (impossible from `tools::probe_version`) counts as missing.
fn version_segment(name: &str, version: Option<&String>) -> String {
    match version.map(|version| version.trim()) {
        Some(version) if !version.is_empty() => format!("{name} {version}"),
        _ => format!("{name} missing"),
    }
}

/// Configured player to probe: `player` trimmed, or `"vlc"` when it
/// is blank. Pure.
fn effective_player(player: &str) -> String {
    if player.trim().is_empty() {
        "vlc".to_string()
    } else {
        player.trim().to_string()
    }
}

/// Configured `yt-dlp` bin to resolve: `ytdlp_bin` as-is, or the bare
/// `"yt-dlp"` when it is blank. Pure.
fn effective_ytdlp_bin(ytdlp_bin: &str) -> &str {
    if ytdlp_bin.trim().is_empty() {
        "yt-dlp"
    } else {
        ytdlp_bin
    }
}

/// Probe the environment once and snapshot it as [`Diagnostics`],
/// using the CLI defaults: player `"vlc"`, `yt-dlp` bin `"yt-dlp"`,
/// and no configured library dirs. Equivalent to
/// `collect_with("vlc", "yt-dlp", &[])`; see [`collect_with`] for the
/// blocking and platform caveats.
#[must_use]
pub fn collect() -> Diagnostics {
    collect_with("vlc", "yt-dlp", &[], None)
}

/// Probe the environment once, settings-aware, and snapshot it as
/// [`Diagnostics`].
///
/// `player` and `ytdlp_bin` are the configured executables (blank
/// values fall back to `"vlc"` and `"yt-dlp"` respectively; see the
/// pure helpers above); `library_dirs` are the configured library
/// folders. `webview_outcome` is the app-tracked last WebView build
/// outcome (issue #68; no probe build is ever attempted here) and
/// `torrent_summary` is the app's live served-session summary
/// (real librqbit stats when a session is active, else `None`).
///
/// Blocking: runs `yt-dlp --version` and `ffmpeg --version`
/// subprocesses plus `PATH` lookups, so callers must dispatch this to
/// a background executor.
///
/// Never panics and never fails: every probe is stored exactly once,
/// and a missing, unspawnable, or failing tool maps to `false`,
/// `None`, or an empty list.
///
/// Platform caveats the UI must surface:
///
/// - Presence (`player_present`, `mpv_present`) goes through
///   `util::command_exists`, which shells out to `sh -c "command -v"`;
///   without `sh` on `PATH` (typical on Windows) presence can read
///   `false` even for an installed tool, while the direct
///   `probe_version` launches for `yt-dlp`/`ffmpeg` still succeed.
/// - VPN enumeration varies by platform: Linux reads
///   `/sys/class/net`; Windows lists only adapters in `Up` status via
///   PowerShell (so a disconnected desktop-VPN adapter reads as
///   absent); other platforms enumerate nothing and
///   `vpn_connected` stays `false` meaning "not detected", not
///   necessarily "no VPN". `vpn_interfaces` always carries exactly
///   what was enumerated, for display/copying into Settings.
/// - `library_dirs` resolves via
///   `library_service::directories_with(library_dirs)`: non-blank
///   configured folders win (filtered to existing directories);
///   otherwise it falls back to `$HOME/{Videos,Movies,Downloads}`
///   that exist; with `HOME` unset (common on Windows) the list is
///   empty unless `PLAYR_LIBRARY` is set.
#[must_use]
pub fn collect_with(
    player: &str,
    ytdlp_bin: &str,
    library_dirs: &[String],
    vpn_iface: Option<&str>,
) -> Diagnostics {
    let player_bin = effective_player(player);
    let player_present =
        Player::parse(&player_bin).is_ok_and(|player| player.ensure_installed().is_ok());
    let mpv_present = util::command_exists("mpv");

    let ytdlp_bin = tools::resolve_ytdlp_bin(effective_ytdlp_bin(ytdlp_bin));
    let ytdlp_version = tools::probe_version(&ytdlp_bin);
    let ffmpeg_version = tools::probe_version("ffmpeg");

    let vpn_interfaces = embedded::list_interfaces();
    let vpn_connected = embedded::vpn_present(&vpn_interfaces, vpn_iface);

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
        history_file: history::default_history_path().display().to_string(),
        library_dirs: super::library_service::directories_with(library_dirs)
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
        moderation_status: adult_blocking_status(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An all-missing snapshot; tests mutate the fields they exercise.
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
            history_file: "playr/history.json".to_string(),
            library_dirs: Vec::new(),
            moderation_status: adult_blocking_status(),
        }
    }

    #[test]
    fn headline_reports_every_tool_present() {
        let mut diag = missing();
        diag.player_present = true;
        diag.mpv_present = true;
        diag.ytdlp_version = Some("2026.12.06".to_string());
        diag.ffmpeg_version = Some("7.1".to_string());
        // A non-tunnel interface first: the headline must name the
        // tunnel interface, not just any interface.
        diag.vpn_interfaces = vec!["eth0".to_string(), "tun0".to_string()];
        diag.vpn_connected = true;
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
}
