//! Settings page: editable playback preferences (persisted via
//! `settings_service`) plus the live environment diagnostics snapshot.
//! Nothing here pretends a preference exists when it does not: values map
//! 1:1 onto `playr` CLI flags at playback/search time.

use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{div, App, Entity, IntoElement, ParentElement as _, Styled as _, Window};

use crate::vistora::services::diagnostics_service::{adult_blocking_status, Diagnostics};
use crate::vistora::services::settings_service::UserSettings;

/// Save / cycle-quality callback (shell owns the settings state).
pub type SettingsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// One read-only settings row: label + current effective value.
fn row(label: &str, value: &str, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(value.to_string()),
        )
}

/// One editable row: label + retained text input.
fn edit_row(label: &str, input: &Entity<InputState>, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(div().flex_1().min_w_0().child(Input::new(input)))
}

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

/// Diagnostics snapshot rows (or the probing placeholder).
fn render_diagnostics(diagnostics: Option<&Diagnostics>, cx: &mut App) -> impl IntoElement {
    let mut section = v_flex().gap_3();
    if let Some(diag) = diagnostics {
        let vpn = vpn_status(diag);
        let presence = |present: bool| if present { "Detected" } else { "Not detected" };
        section = section
            .child(row("Environment", &diag.headline(), cx))
            .child(row("Player (vlc)", presence(diag.player_present), cx))
            .child(row("Player (mpv)", presence(diag.mpv_present), cx))
            .child(row(
                "yt-dlp",
                diag.ytdlp_version.as_deref().unwrap_or("Not detected"),
                cx,
            ))
            .child(row(
                "ffmpeg",
                diag.ffmpeg_version.as_deref().unwrap_or("Not detected"),
                cx,
            ))
            .child(row("VPN", &vpn, cx))
            .child(row("Adult-content blocking", &diag.moderation_status, cx))
            .child(row("Watch history file", &diag.history_file, cx));
    } else {
        section = section.child(row("Environment", "Probing tools…", cx));
    }
    section
}

/// Render Settings with editable preferences and diagnostics.
#[allow(clippy::too_many_arguments)]
pub fn render(
    settings: &UserSettings,
    player_input: &Entity<InputState>,
    subtitle_input: &Entity<InputState>,
    library_input: &Entity<InputState>,
    ytdlp_input: &Entity<InputState>,
    tmdb_input: &Entity<InputState>,
    vpn_input: &Entity<InputState>,
    diagnostics: Option<&Diagnostics>,
    on_save: SettingsHandler,
    on_cycle_quality: SettingsHandler,
    on_cycle_playback: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    let quality_label = settings
        .quality_cap
        .map_or_else(|| "Best available".to_string(), |cap| format!("{cap}p cap"));
    let mut page = v_flex().gap_3().p_6();
    page = page.child(
        div()
            .text_xl()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Settings"),
    );

    // Editable preferences.
    page = page
        .child(edit_row("Default player", player_input, cx))
        .child(
            h_flex()
                .items_center()
                .gap_3()
                .p_3()
                .rounded_lg()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .w_56()
                        .flex_shrink_0()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Preferred quality"),
                )
                .child(
                    Button::new("settings-quality")
                        .small()
                        .label(quality_label)
                        .on_click(move |_, window, cx| on_cycle_quality(window, cx)),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .gap_3()
                .p_3()
                .rounded_lg()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .w_56()
                        .flex_shrink_0()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Playback"),
                )
                .child(
                    Button::new("settings-playback")
                        .small()
                        .label(settings.playback_mode.label())
                        .on_click(move |_, window, cx| on_cycle_playback(window, cx)),
                ),
        )
        // Locked indicator, not a toggle: normal users cannot disable
        // adult filtering (STRICT mode). Only the machine admin can
        // override, via the moderation env (see help text below).
        .child(row("Adult blocking", &adult_blocking_status(), cx))
        .child(edit_row("Subtitle language", subtitle_input, cx))
        .child(edit_row("Library folders", library_input, cx))
        .child(edit_row("yt-dlp binary", ytdlp_input, cx))
        .child(edit_row("TMDB API key", tmdb_input, cx))
        .child(edit_row("VPN interface", vpn_input, cx))
        .child(
            div().child(
                Button::new("settings-save")
                    .primary()
                    .label("Save settings")
                    .on_click(move |_, window, cx| on_save(window, cx)),
            ),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Player may embed arguments (e.g. “mpv --fs”; split on whitespace, so quoted paths with spaces will break). Subtitle language applies to torrent plays only, and when set it overrides any per-title remembered choice. A custom yt-dlp binary disables the managed-copy fallback. Library folders are separated by “;” and override PLAYR_LIBRARY while set. Quality cycles Auto → 720p → 1080p → 2160p. Playback cycles Integrated only → Integrated + VLC fallback → Always external: the integrated player plays first, VLC is only offered when the integrated player can’t play the stream, and Always external is the compatibility mode that always launches the external player. Adult blocking is always on and cannot be turned off here: adult/porn content is blocked in search, library, history and playback, even when a search asks for it. Only the machine admin can override it via the PLAYR_MODERATION_ADMIN=1 environment variable (for support use); the blocked-source list lives in blocked-sources.txt next to the settings file and is admin-edited. Suspicious titles can be flagged for admin review with “Report adult content” on the details page. The TMDB API key (free at themoviedb.org) enables trending rows, ratings, cast and poster enrichment; it is stored in plaintext in vistora-settings.json — the TMDB_API_KEY environment variable works too, and a saved key here wins over it. VPN interface: exact adapter name as listed in the diagnostics below; blank auto-detects tun*/wg* and known desktop VPN adapters (Surfshark/Nord/Mullvad/…) while they are Up."),
        );

    page = page.child(render_diagnostics(diagnostics, cx));

    page.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("Player detection probes via `sh` on Windows, so “not detected” there can be a false negative; magnet playback stays behind the embedded engine's VPN gate. `playr doctor` prints the same diagnostics in the terminal."),
    )
}
