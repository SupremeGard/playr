//! Retained Library, Discovery, Network, Security and Diagnostics
//! sections for the Settings page, in the code order `render`
//! places them around the Save button. There is no persisted
//! general preference to group here; the module name follows the
//! split plan for the remaining retained rows.

use gpui_kit::base::v_flex;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::{div, App, Entity, IntoElement, ParentElement as _, ScrollAnchor, Styled as _};

use crate::vistora::services::diagnostics_service::{adult_blocking_status, Diagnostics};
use crate::vistora::services::settings_service::UserSettings;

use super::playback::on_off_label;
use super::section;
use super::SettingsHandler;

/// Separator and `PLAYR_LIBRARY` precedence (the configured folders win
/// while set).
pub(super) const LIBRARY_HELP: &str =
    "Library folders are separated by “;” and override PLAYR_LIBRARY while set. Content hashing for duplicate candidates is off by default; when turned on, the Library duplicates view can hash same-size candidate files by SHA-256 in the background (never during playback) to verify exact duplicates. Hashing is grouping only \u{2014} no file is ever deleted, moved, or changed.";
/// Includes the plaintext-storage disclosure for the saved key.
pub(super) const DISCOVERY_HELP: &str = "The TMDB API key (free at themoviedb.org) enables trending rows, ratings, cast and poster enrichment; it is stored in plaintext in vistora-settings.json — the TMDB_API_KEY environment variable works too, and a saved key here wins over it.";
/// yt-dlp fallback behaviour plus VPN-interface auto-detection.
pub(super) const NETWORK_HELP: &str = "A custom yt-dlp binary disables the managed-copy fallback. VPN interface: exact adapter name as listed in the diagnostics below; blank auto-detects tun*/wg* and known desktop VPN adapters (Surfshark/Nord/Mullvad/…) while they are Up.";
/// Locked adult blocking: scope, machine-admin override, blocked-source
/// list location/ownership, and the details-page reporting path.
pub(super) const SECURITY_HELP: &str = "Adult blocking is always on and cannot be turned off here: adult/porn content is blocked in search, library, history and playback, even when a search asks for it. Only the machine admin can override it via the PLAYR_MODERATION_ADMIN=1 environment variable (for support use); the blocked-source list lives in blocked-sources.txt next to the settings file and is admin-edited. Suspicious titles can be flagged for admin review with “Report adult content” on the details page.";
/// Probe caveats that used to trail the whole page.
pub(super) const DIAGNOSTICS_HELP: &str = "Player detection probes via `sh` on Windows, so “not detected” there can be a false negative; magnet playback stays behind the embedded engine's VPN gate. The WebView row reports this session's last integrated-player build outcome (no probe build is attempted for diagnostics) and the torrent row shows live engine stats while a torrent is serving. `playr doctor` prints the same diagnostics in the terminal.";

/// VPN diagnostics line: detected state, or — when not connected —
/// the verbatim Up-adapter list so an exact name can be copied into
/// the VPN interface field above (desktop VPNs).
fn vpn_status(diag: &Diagnostics) -> String {
    if diag.vpn_connected {
        let ifaces = if diag.vpn_interfaces.is_empty() {
            "connected".to_string()
        } else {
            diag.vpn_interfaces.join(", ")
        };
        format!("Detected ({ifaces})")
    } else if diag.vpn_interfaces.is_empty() {
        if cfg!(any(target_os = "linux", target_os = "windows")) {
            "Not detected".to_string()
        } else {
            "Detection not implemented on this platform".to_string()
        }
    } else {
        format!(
            "Not detected (Up adapters: {})",
            diag.vpn_interfaces.join(", ")
        )
    }
}

/// Diagnostics snapshot rows (or the probing placeholder). The
/// moderation-status row lives under Security in `render`, not here.
fn render_diagnostics(diagnostics: Option<&Diagnostics>, cx: &mut App) -> impl IntoElement {
    let mut section = v_flex().gap_3();
    if let Some(diag) = diagnostics {
        let vpn = vpn_status(diag);
        let presence = |present: bool| if present { "Detected" } else { "Not detected" };
        section = section
            .child(section::row("Environment", &diag.headline(), cx))
            .child(section::row(
                "Player (vlc)",
                presence(diag.player_present),
                cx,
            ))
            .child(section::row("Player (mpv)", presence(diag.mpv_present), cx))
            .child(section::row(
                "yt-dlp",
                diag.ytdlp_version.as_deref().unwrap_or("Not detected"),
                cx,
            ))
            .child(section::row(
                "ffmpeg",
                diag.ffmpeg_version.as_deref().unwrap_or("Not detected"),
                cx,
            ))
            .child(section::row("VPN", &vpn, cx))
            .child(section::row("WebView", &diag.webview_status, cx))
            .child(section::row("Torrent engine", &diag.torrent_status, cx))
            .child(section::row(
                "Moderation verdict cache",
                &format!("{} entries (in memory only)", diag.verdict_cache_entries),
                cx,
            ))
            .child(section::row("Watch history file", &diag.history_file, cx))
            .child(section::row("Watchlist file", &diag.watchlist_file, cx));
    } else {
        section = section.child(section::row("Environment", "Probing tools…", cx));
    }
    section
}

/// Retained Library panel: folder field plus the hash toggle.
pub(super) fn library_panel(
    settings: &UserSettings,
    library_input: &Entity<InputState>,
    library_anchor: ScrollAnchor,
    on_toggle_hash_duplicates: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    section::retained_panel(cx)
        .child(section::section_header(
            section::SECTION_TITLES[3],
            LIBRARY_HELP,
            cx,
        ))
        .child(section::anchored_row(
            "settings-row-library-folders",
            library_anchor,
            section::edit_row("Library folders", library_input, cx),
        ))
        .child(section::cycle_row(
            "settings-hash-duplicates",
            "Hash duplicate candidates",
            on_off_label(settings.hash_duplicates).to_string(),
            on_toggle_hash_duplicates,
            cx,
        ))
}

/// Retained Discovery panel: the TMDB API key field.
pub(super) fn discovery_panel(
    tmdb_input: &Entity<InputState>,
    tmdb_anchor: ScrollAnchor,
    cx: &mut App,
) -> impl IntoElement {
    section::retained_panel(cx)
        .child(section::section_header(
            section::SECTION_TITLES[4],
            DISCOVERY_HELP,
            cx,
        ))
        .child(section::anchored_row(
            "settings-row-tmdb-key",
            tmdb_anchor,
            section::edit_row("TMDB API key", tmdb_input, cx),
        ))
}

/// Retained Network panel: yt-dlp binary and VPN interface fields.
pub(super) fn network_panel(
    ytdlp_input: &Entity<InputState>,
    vpn_input: &Entity<InputState>,
    cx: &mut App,
) -> impl IntoElement {
    section::retained_panel(cx)
        .child(section::section_header(
            section::SECTION_TITLES[5],
            NETWORK_HELP,
            cx,
        ))
        .child(section::edit_row("yt-dlp binary", ytdlp_input, cx))
        .child(section::edit_row("VPN interface", vpn_input, cx))
}

/// Save button shown immediately after the Network panel.
pub(super) fn save_button(on_save: SettingsHandler) -> impl IntoElement {
    div().child(
        Button::new("settings-save")
            .primary()
            .label("SAVE SETTINGS")
            .on_click(move |_, window, cx| on_save(window, cx)),
    )
}

/// Security section heading.
pub(super) fn security_header(cx: &mut App) -> impl IntoElement {
    section::section_header(section::SECTION_TITLES[6], SECURITY_HELP, cx)
}

/// Locked adult-blocking indicator row.
///
/// Locked indicator, not a toggle: normal users cannot disable
/// adult filtering (STRICT mode). Only the machine admin can
/// override, via the moderation env (see the Security help above).
pub(super) fn adult_blocking_row(cx: &mut App) -> impl IntoElement {
    section::row("Adult blocking", &adult_blocking_status(), cx)
}

/// Moderation diagnostics row, grouped under Security (moved out of
/// the diagnostics snapshot block).
pub(super) fn moderation_status_row(status: &str, cx: &mut App) -> impl IntoElement {
    section::row("Adult-content blocking", status, cx)
}

/// Diagnostics panel: heading plus the snapshot rows.
pub(super) fn diagnostics_panel(
    diagnostics: Option<&Diagnostics>,
    cx: &mut App,
) -> impl IntoElement {
    section::retained_panel(cx)
        .child(section::section_header(
            section::SECTION_TITLES[8],
            DIAGNOSTICS_HELP,
            cx,
        ))
        .child(render_diagnostics(diagnostics, cx))
}
