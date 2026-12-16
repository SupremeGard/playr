//! Environment diagnostics over the `playr` backend probes.
//!
//! [`collect_with`] (and [`collect`], its defaults-only wrapper)
//! spawns subprocesses (`--version` probes and `PATH` lookups), reads
//! the interface list, and resolves filesystem paths, so they are
//! blocking work: call them from a background executor, never from
//! `render`. [`Diagnostics::headline`] is a pure rendering of an
//! already-collected snapshot and is safe anywhere.

use std::path::Path;

use super::super::ProfileContext;
use crate::embedded;
use crate::player::Player;
use crate::tools;
use crate::util;

/// Snapshot of the external tools and paths playback depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent snapshot flags (player/mpv presence, VPN connected, torrent compiled-in)"
)]
pub(crate) struct Diagnostics {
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
    /// Display path of the threaded profile's history file
    /// (`ProfileContext::history_path` for the `ctx` passed to
    /// [`collect_with`]); may be the relative `playr/history.json`
    /// when no state home resolves.
    pub history_file: String,
    /// Library folders in priority order, as display paths
    /// (`library_service::directories_with` over the configured dirs
    /// passed to [`collect_with`]); empty when none exist or resolve.
    pub library_dirs: Vec<String>,
    /// Adult-content blocking status line (see
    /// [`adult_blocking_status`]); shown in Settings diagnostics so
    /// the machine admin can see the effective moderation state.
    pub moderation_status: String,
    /// Total bytes of regular files in the artwork cache (issue #70),
    /// computed by the same background walk as the rest of this
    /// snapshot. `None` when the cache root itself is missing or
    /// unreadable; individual unreadable entries are skipped so one
    /// bad entry never blanks the total.
    pub artwork_cache_bytes: Option<u64>,
    /// Integrated-player WebView status line (issue #68), built by
    /// [`webview_status_line`] from the app-tracked last build
    /// outcome and the platform. No probe WebView is ever built for
    /// diagnostics — "Not built yet this session" is the honest
    /// pre-first-play state.
    pub webview_status: String,
    /// Whether the embedded torrent engine is compiled into this
    /// build (`embedded-torrent` feature; issue #68).
    pub torrent_compiled_in: bool,
    /// Torrent engine/session line (issue #68), built by
    /// [`torrent_status_line`]: compiled-in state plus, when the
    /// app holds a live served session, its real librqbit stats
    /// summary ([`torrent_live_summary`]).
    pub torrent_status: String,
    /// Total bytes of TVMaze episode-cache files
    /// (`tvmaze-episodes-<id>.json`) in the resolved TVMaze cache
    /// dir (issue #68). Pattern-scoped: the default dir is the
    /// shared state dir, so history/settings bytes never count.
    /// `None` when that root is missing/unreadable/a symlink.
    pub tvmaze_cache_bytes: Option<u64>,
    /// File count behind [`Self::tvmaze_cache_bytes`]; `None` under
    /// the same root conditions.
    pub tvmaze_cache_files: Option<u64>,
    /// Total bytes of the provisioned-tools directory (issue #68),
    /// same walk/`None` semantics as `artwork_cache_bytes`.
    pub tools_cache_bytes: Option<u64>,
    /// Entries in the in-memory moderation verdict cache (issue
    /// #68): a diagnostics count only; the cache dies with the
    /// process and there is nothing to clear.
    pub verdict_cache_entries: usize,
    /// Display path of the threaded profile's watchlist file
    /// (`watchlist_service::watchlist_path_for_profile` for the `ctx`
    /// passed to [`collect_with`]); sibling of `history_file` in the
    /// usual layout.
    pub watchlist_file: String,
}

/// Last integrated-player WebView build outcome, tracked by the app
/// (issue #68): set in `open_embedded_player_url` on every fresh
/// WebView build attempt (success or failure) and passed into
/// [`collect_with`]. Reuse (`load_url`) does not change it — it is
/// the outcome of the last *build*, honestly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WebViewBuildOutcome {
    /// No WebView build attempted yet this session.
    NotAttempted,
    /// The last build succeeded.
    BuiltOk,
    /// The last build failed; carries the (possibly long) error
    /// text, shortened by [`webview_status_line`].
    Failed(String),
}

/// WebView status line from the tracked outcome and the platform
/// (issue #68). Pure. Linux gets the windowing constraint named:
/// the Vistora shell forces X11 windowing there so the WebView can
/// be created inside the window (XWayland counts), unless
/// `PLAYR_VISTORA_WAYLAND=1` opts into native Wayland (where the
/// integrated player is unavailable). Failure text is flattened to
/// one line and capped so a verbose backend error cannot blow up
/// the row.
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
            "{base} · Linux: WebView needs an X11 window (XWayland counts; PLAYR_VISTORA_WAYLAND=1 opts into native Wayland, where the integrated player is unavailable)"
        )
    } else {
        format!("{base} · {os}")
    }
}

/// Torrent engine line (issue #68): honest compiled-in state plus
/// the live-session summary when one exists. Pure.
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

/// Live served-session summary from real librqbit stats (issue
/// #68): progress percent + byte totals + live peer count when the
/// engine reported one. Pure; `total_bytes == 0` (metadata known
/// but length not yet reported) renders honestly instead of a
/// fake percentage.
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

/// Total size in bytes of the regular files under `dir`, walked
/// iteratively (subdirectories included; symlinks are not followed,
/// so a linked tree can neither inflate the total nor loop).
/// `None` only when the root itself cannot be read. Delegates to
/// the shared storage walker (issue #68), which additionally
/// refuses a symlinked root.
fn dir_total_bytes(dir: &Path) -> Option<u64> {
    super::super::storage_service::dir_stats(dir).map(|(bytes, _files)| bytes)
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
pub(crate) fn adult_blocking_status() -> String {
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

/// Inputs for [`collect_with`], bundled so the diagnostics probe stays
/// within the argument budget: profile context, configured binaries and
/// folders, VPN interface, and app-tracked session summaries.
pub(crate) struct DiagnosticsProbeInputs<'a> {
    /// Active profile context (or fallback while boot-blocked).
    pub(crate) ctx: &'a ProfileContext,
    /// Configured player executable (blank falls back to vlc).
    pub(crate) player: &'a str,
    /// Configured yt-dlp binary (blank falls back to yt-dlp).
    pub(crate) ytdlp_bin: &'a str,
    /// Configured library folders.
    pub(crate) library_dirs: &'a [String],
    /// Configured VPN interface, when any.
    pub(crate) vpn_iface: Option<&'a str>,
    /// App-tracked last WebView build outcome.
    pub(crate) webview_outcome: &'a WebViewBuildOutcome,
    /// App-tracked live served-session summary, when any.
    pub(crate) torrent_summary: Option<&'a str>,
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

    let vpn_interfaces = embedded::list_interfaces();
    let vpn_connected = embedded::vpn_present(&vpn_interfaces, vpn_iface);

    let tvmaze_stats = super::super::storage_service::matching_files_stats(
        &crate::tvmaze::cache_dir(),
        crate::tvmaze::is_episode_cache_file_name,
    );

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
        history_file: ctx.history_path().display().to_string(),
        library_dirs: super::super::library_service::directories_with(library_dirs)
            .iter()
            .map(|path| path.display().to_string())
            .collect(),
        moderation_status: adult_blocking_status(),
        artwork_cache_bytes: dir_total_bytes(&super::super::artwork_service::cache_dir()),
        webview_status: webview_status_line(webview_outcome, std::env::consts::OS),
        torrent_compiled_in: cfg!(feature = "embedded-torrent"),
        torrent_status: torrent_status_line(cfg!(feature = "embedded-torrent"), torrent_summary),
        tvmaze_cache_bytes: tvmaze_stats.map(|(bytes, _files)| bytes),
        tvmaze_cache_files: tvmaze_stats.map(|(_bytes, files)| files),
        tools_cache_bytes: dir_total_bytes(&crate::tools::default_tools_dir()),
        verdict_cache_entries: crate::moderation::verdict_cache_len(),
        watchlist_file: super::super::watchlist_service::watchlist_path_for_profile(
            ctx.state_root(),
            ctx.slug(),
        )
        .display()
        .to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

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
        // Linux names the windowing constraint instead of a bare OS.
        let linux = webview_status_line(&WebViewBuildOutcome::BuiltOk, "linux");
        assert!(
            linux.starts_with("Built OK · Linux: WebView needs an X11 window"),
            "{linux}"
        );
        assert!(linux.contains("PLAYR_VISTORA_WAYLAND=1"), "{linux}");
        // Whitespace flattens and very long errors cap at 80 chars.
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
        // Unknown total/peers stay honest — no fake percentage.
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
        // Issue #70: one odd entry (here: links, whose targets are
        // never followed) must not turn the whole total into None.
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("real.jpg"), [0_u8; 10]).expect("write real");
        let outside = tempfile::tempdir().expect("tempdir");
        fs::write(outside.path().join("big.jpg"), [0_u8; 100]).expect("write outside");
        std::os::unix::fs::symlink(outside.path(), dir.path().join("linked-dir"))
            .expect("link dir");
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
