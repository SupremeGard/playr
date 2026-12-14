//! Settings page: editable playback preferences (persisted via
//! `settings_service`) plus the live environment diagnostics snapshot,
//! grouped under section headings (§14): Playback, Subtitles, Library,
//! Discovery, Network, Security, Storage, Diagnostics. Nothing here
//! pretends a preference exists when it does not: values map 1:1 onto
//! `playr` CLI flags at playback/search time, and there is deliberately
//! no General section — no persisted theme/appearance/startup/
//! language/notification setting exists to put in one (sidebar collapse
//! is view state, not a setting). Storage is read-only display of the
//! artwork cache location and size; cleanup stays automatic in
//! `artwork_service` (no manual clear control is offered).

use std::path::Path;
use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{div, App, Entity, IntoElement, ParentElement as _, Styled as _, Window};

use crate::vistora::pages::player::format_subtitle_offset;
use crate::vistora::services::artwork_service;
use crate::vistora::services::diagnostics_service::{adult_blocking_status, Diagnostics};
use crate::vistora::services::profile_service::{Avatar, PinStatus, Profile};
use crate::vistora::services::settings_service::{
    sanitize_autoplay_countdown_secs, sanitize_subtitle_size, UserSettings,
};
use crate::vistora::services::storage_service;
use crate::vistora::theme::avatar_color;

/// §14 section headings, in render order. No General heading: no
/// persisted general preference (theme/appearance/startup/language/
/// notifications) exists in `settings_service` to group under it.
const SECTION_TITLES: [&str; 9] = [
    "Profiles",
    "Playback",
    "Subtitles",
    "Library",
    "Discovery",
    "Network",
    "Security",
    "Storage",
    "Diagnostics",
];

/// Per-section help, split out of the former single help paragraph;
/// every factual claim from it is preserved under its owning section.
const PLAYBACK_HELP: &str = "Player may embed arguments (e.g. “mpv --fs”; split on whitespace, so quoted paths with spaces will break). Quality cycles Auto → 720p → 1080p → 2160p. Playback cycles Integrated only → Integrated + VLC fallback → Always external: the integrated player plays first, VLC is only offered when the integrated player can’t play the stream, and Always external is the compatibility mode that always launches the external player. On Linux, PLAYR_VISTORA_WAYLAND=1 opts into a native Wayland window, where the integrated player is unavailable and playback falls back to the external offer.";
/// Torrent-only scope and the override of per-title remembered choices.
const SUBTITLES_HELP: &str =
    "Subtitle language applies to torrent plays only, and when set it overrides any per-title remembered choice.";
/// Separator and `PLAYR_LIBRARY` precedence (the configured folders win
/// while set).
const LIBRARY_HELP: &str =
    "Library folders are separated by “;” and override PLAYR_LIBRARY while set.";
/// Includes the plaintext-storage disclosure for the saved key.
const DISCOVERY_HELP: &str = "The TMDB API key (free at themoviedb.org) enables trending rows, ratings, cast and poster enrichment; it is stored in plaintext in vistora-settings.json — the TMDB_API_KEY environment variable works too, and a saved key here wins over it.";
/// yt-dlp fallback behaviour plus VPN-interface auto-detection.
const NETWORK_HELP: &str = "A custom yt-dlp binary disables the managed-copy fallback. VPN interface: exact adapter name as listed in the diagnostics below; blank auto-detects tun*/wg* and known desktop VPN adapters (Surfshark/Nord/Mullvad/…) while they are Up.";
/// Locked adult blocking: scope, machine-admin override, blocked-source
/// list location/ownership, and the details-page reporting path.
const SECURITY_HELP: &str = "Adult blocking is always on and cannot be turned off here: adult/porn content is blocked in search, library, history and playback, even when a search asks for it. Only the machine admin can override it via the PLAYR_MODERATION_ADMIN=1 environment variable (for support use); the blocked-source list lives in blocked-sources.txt next to the settings file and is admin-edited. Suspicious titles can be flagged for admin review with “Report adult content” on the details page.";
/// Automatic cache sweep only — no manual cleanup control is offered,
/// so none is rendered.
const STORAGE_HELP: &str = "Poster and backdrop artwork is cached in this directory and swept automatically, oldest first and never touching files modified within the last 24 hours, when the total grows past 512 MiB. Cleanup is automatic — there is no manual clear control.";
/// Probe caveats that used to trail the whole page.
const DIAGNOSTICS_HELP: &str = "Player detection probes via `sh` on Windows, so “not detected” there can be a false negative; magnet playback stays behind the embedded engine's VPN gate. `playr doctor` prints the same diagnostics in the terminal.";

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

/// One cycle/toggle row: label + small button showing the current
/// value, invoking `on_click` (issue #55 rows reuse the existing
/// quality/playback cycle-button pattern).
fn cycle_row(
    id: &'static str,
    label: &str,
    value: String,
    on_click: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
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
            Button::new(id)
                .small()
                .label(value)
                .on_click(move |_, window, cx| on_click(window, cx)),
        )
}

/// Subtitle-delay stepper row (issue #55): "-" / value / "+"
/// buttons stepping the stored default in 0.5s steps.
fn subtitle_delay_row(
    value: String,
    on_down: SettingsHandler,
    on_up: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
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
                .child("Subtitle delay"),
        )
        .child(
            Button::new("settings-subtitle-delay-down")
                .small()
                .label("-")
                .on_click(move |_, window, cx| on_down(window, cx)),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(value),
        )
        .child(
            Button::new("settings-subtitle-delay-up")
                .small()
                .label("+")
                .on_click(move |_, window, cx| on_up(window, cx)),
        )
}

/// One §14 section heading with its short help text.
fn section_header(title: &str, help: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .pt_2()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(help.to_string()),
        )
}

/// Total size in bytes of the regular files under `dir`, walked
/// iteratively (subdirectories included; symlinks are not followed, so
/// a linked tree can neither inflate the total nor loop). `None` when
/// `dir` does not exist or cannot be read — the honest answer for a
/// cache directory nothing has been fetched into yet.
fn dir_total_bytes(dir: &Path) -> Option<u64> {
    let mut total: u64 = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = std::fs::read_dir(&current).ok()?;
        for entry in entries {
            let entry = entry.ok()?;
            let file_type = entry.file_type().ok()?;
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                total += entry.metadata().ok()?.len();
            }
        }
    }
    Some(total)
}

/// Human-readable byte size (`512 B`, `1.5 KiB`, `512.0 MiB`, …).
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut divisor: u64 = 1;
    let mut unit = 0;
    while unit < UNITS.len() - 1 && bytes >= divisor * 1024 {
        divisor *= 1024;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        // One decimal, truncated: display only, computed in integers.
        let whole = bytes / divisor;
        let tenth = (bytes % divisor) * 10 / divisor;
        format!("{whole}.{tenth} {}", UNITS[unit])
    }
}

/// Storage size-row value for the artwork cache at `dir`: its total
/// size, or an honest "not created yet" / "unable to read" rather than
/// a made-up number.
fn cache_size_label(dir: &Path) -> String {
    match dir_total_bytes(dir) {
        Some(bytes) => format_bytes(bytes),
        None if !dir.exists() => "Not created yet".to_string(),
        None => "Unable to read cache directory".to_string(),
    }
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

/// Diagnostics snapshot rows (or the probing placeholder). The
/// moderation-status row lives under Security in `render`, not here.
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
    profiles: &ProfilesSection<'_>,
    storage: &StorageSection<'_>,
    on_save: SettingsHandler,
    on_cycle_quality: SettingsHandler,
    on_cycle_playback: SettingsHandler,
    on_toggle_autoplay: SettingsHandler,
    on_cycle_autoplay_countdown: SettingsHandler,
    on_toggle_hash_duplicates: SettingsHandler,
    on_cycle_subtitle_size: SettingsHandler,
    on_subtitle_delay_down: SettingsHandler,
    on_subtitle_delay_up: SettingsHandler,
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

    // Profiles (issue #57) are the first section: they decide whose
    // history/settings the rest of this page edits.
    page = page.child(render_profiles(profiles, cx));

    // Editable preferences, grouped under §14 section headings.
    page = page
        .child(section_header(SECTION_TITLES[1], PLAYBACK_HELP, cx))
        .child(edit_row("Default player", player_input, cx))
        .child(cycle_row(
            "settings-quality",
            "Preferred quality",
            quality_label,
            on_cycle_quality,
            cx,
        ))
        .child(cycle_row(
            "settings-playback",
            "Playback",
            settings.playback_mode.label().to_string(),
            on_cycle_playback,
            cx,
        ))
        .child(cycle_row(
            "settings-autoplay-next",
            "Autoplay next episode",
            autoplay_next_label(settings.autoplay_next_episode).to_string(),
            on_toggle_autoplay,
            cx,
        ))
        .child(cycle_row(
            "settings-autoplay-countdown",
            "Autoplay countdown",
            autoplay_countdown_label(settings.autoplay_countdown_secs),
            on_cycle_autoplay_countdown,
            cx,
        ))
        .child(section_header(SECTION_TITLES[2], SUBTITLES_HELP, cx))
        .child(edit_row("Subtitle language", subtitle_input, cx))
        .child(cycle_row(
            "settings-subtitle-size",
            "Subtitle size",
            subtitle_size_label(settings.subtitle_size),
            on_cycle_subtitle_size,
            cx,
        ))
        .child(subtitle_delay_row(
            subtitle_delay_label(settings.subtitle_delay_secs),
            on_subtitle_delay_down,
            on_subtitle_delay_up,
            cx,
        ))
        .child(section_header(SECTION_TITLES[3], LIBRARY_HELP, cx))
        .child(edit_row("Library folders", library_input, cx))
        .child(cycle_row(
            "settings-hash-duplicates",
            "Hash duplicate candidates",
            on_off_label(settings.hash_duplicates).to_string(),
            on_toggle_hash_duplicates,
            cx,
        ))
        .child(section_header(SECTION_TITLES[4], DISCOVERY_HELP, cx))
        .child(edit_row("TMDB API key", tmdb_input, cx))
        .child(section_header(SECTION_TITLES[5], NETWORK_HELP, cx))
        .child(edit_row("yt-dlp binary", ytdlp_input, cx))
        .child(edit_row("VPN interface", vpn_input, cx))
        .child(
            div().child(
                Button::new("settings-save")
                    .primary()
                    .label("Save settings")
                    .on_click(move |_, window, cx| on_save(window, cx)),
            ),
        )
        .child(section_header(SECTION_TITLES[5], SECURITY_HELP, cx))
        // Locked indicator, not a toggle: normal users cannot disable
        // adult filtering (STRICT mode). Only the machine admin can
        // override, via the moderation env (see the Security help above).
        .child(row("Adult blocking", &adult_blocking_status(), cx));

    // Moderation diagnostics row, grouped under Security (moved out of
    // the diagnostics snapshot block).
    if let Some(diag) = diagnostics {
        page = page.child(row("Adult-content blocking", &diag.moderation_status, cx));
    }

    page = page
        .child(section_header(SECTION_TITLES[6], STORAGE_HELP, cx))
        .child(row("Artwork cache directory", &cache_dir_label, cx))
        .child(row("Artwork cache size", &cache_size, cx))
        .child(section_header(SECTION_TITLES[7], DIAGNOSTICS_HELP, cx));

    page.child(render_diagnostics(diagnostics, cx))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn section_titles_are_in_s14_order_without_general() {
        assert_eq!(
            SECTION_TITLES,
            [
                "Playback",
                "Subtitles",
                "Library",
                "Discovery",
                "Network",
                "Security",
                "Storage",
                "Diagnostics",
            ]
        );
    }

    /// Every factual caveat from the former single help paragraph (plus
    /// the trailing diagnostics note) survives the split, under some
    /// section's help text.
    #[test]
    fn split_help_preserves_every_caveat() {
        let all = [
            PLAYBACK_HELP,
            SUBTITLES_HELP,
            LIBRARY_HELP,
            DISCOVERY_HELP,
            NETWORK_HELP,
            SECURITY_HELP,
            STORAGE_HELP,
            DIAGNOSTICS_HELP,
        ]
        .join("\n");
        for needle in [
            "split on whitespace, so quoted paths with spaces will break",
            "Quality cycles Auto → 720p → 1080p → 2160p",
            "Integrated only → Integrated + VLC fallback → Always external",
            "PLAYR_VISTORA_WAYLAND=1",
            "integrated player is unavailable",
            "Subtitle language applies to torrent plays only",
            "overrides any per-title remembered choice",
            "Library folders are separated by “;” and override PLAYR_LIBRARY while set",
            "stored in plaintext in vistora-settings.json",
            "TMDB_API_KEY environment variable works too, and a saved key here wins over it",
            "A custom yt-dlp binary disables the managed-copy fallback",
            "blank auto-detects tun*/wg* and known desktop VPN adapters",
            "Adult blocking is always on and cannot be turned off here",
            "blocked in search, library, history and playback, even when a search asks for it",
            "PLAYR_MODERATION_ADMIN=1 environment variable (for support use)",
            "blocked-sources.txt next to the settings file and is admin-edited",
            "“Report adult content” on the details page",
            "probes via `sh` on Windows, so “not detected” there can be a false negative",
            "magnet playback stays behind the embedded engine's VPN gate",
            "`playr doctor` prints the same diagnostics in the terminal",
        ] {
            assert!(all.contains(needle), "help lost caveat: {needle}");
        }
    }

    #[test]
    fn caveats_live_under_their_owning_section() {
        assert!(PLAYBACK_HELP.contains("PLAYR_VISTORA_WAYLAND=1"));
        assert!(SUBTITLES_HELP.contains("torrent plays only"));
        assert!(LIBRARY_HELP.contains("PLAYR_LIBRARY"));
        assert!(DISCOVERY_HELP.contains("plaintext"));
        assert!(NETWORK_HELP.contains("managed-copy fallback"));
        assert!(SECURITY_HELP.contains("PLAYR_MODERATION_ADMIN=1"));
        assert!(DIAGNOSTICS_HELP.contains("playr doctor"));
    }

    #[test]
    fn pin_status_labels_cover_every_state() {
        assert_eq!(pin_status_label(PinStatus::Unprotected), "No PIN");
        assert_eq!(pin_status_label(PinStatus::Protected), "PIN protected");
        assert_eq!(pin_status_label(PinStatus::Corrupt), "PIN damaged");
    }

    #[test]
    fn issue55_playback_row_labels_reflect_stored_values() {
        assert_eq!(autoplay_next_label(true), "On");
        assert_eq!(autoplay_next_label(false), "Off");
        assert_eq!(autoplay_countdown_label(0), "Immediate (0s)");
        assert_eq!(autoplay_countdown_label(10), "10s");
        assert_eq!(autoplay_countdown_label(999), "30s");
        assert_eq!(subtitle_size_label(100), "100%");
        assert_eq!(subtitle_size_label(0), "50%");
        assert_eq!(subtitle_size_label(999), "300%");
        assert_eq!(subtitle_delay_label(0.0), "0.0s");
        assert_eq!(subtitle_delay_label(-1.5), "-1.5s");
        assert_eq!(subtitle_delay_label(99.0), "+10.0s");
    }

    #[test]
    fn format_bytes_scales_by_unit() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(512 * 1024 * 1024), "512.0 MiB");
    }

    #[test]
    fn dir_total_bytes_sums_nested_regular_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("a.jpg"), [0_u8; 100]).expect("write a");
        let nested = dir.path().join("sub");
        fs::create_dir(&nested).expect("mkdir");
        fs::write(nested.join("b.jpg"), [0_u8; 23]).expect("write b");
        assert_eq!(dir_total_bytes(dir.path()), Some(123));
        assert_eq!(cache_size_label(dir.path()), "123 B");
    }

    #[test]
    fn dir_total_bytes_missing_dir_is_none_and_label_is_honest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("never-created");
        assert_eq!(dir_total_bytes(&missing), None);
        assert_eq!(cache_size_label(&missing), "Not created yet");
    }

    #[test]
    fn dir_total_bytes_empty_dir_is_zero() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(dir_total_bytes(dir.path()), Some(0));
        assert_eq!(cache_size_label(dir.path()), "0 B");
    }
}
