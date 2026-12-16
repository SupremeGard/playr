//! Settings page: editable playback preferences (persisted via//! `settings_service`) plus the live environment diagnostics snapshot,
//! grouped under section headings (§14): Profiles, Playback, Subtitles,
//! Library, Discovery, Network, Security, Storage, Diagnostics. Since
//! issue #80 B7f the frame summary panels (PLAYBACK/LIBRARY) and the
//! heading block lead the page, with every retained code section
//! below them in panels — presentation order only; handlers, inputs
//! and state are unchanged. The
//! Profiles section (issue #57) lists local profiles, creates/renames/
//! deletes their metadata and switches profiles (choice persisted, then
//! the shell restarts). Nothing here
//! pretends a preference exists when it does not: values map 1:1 onto
//! `playr` CLI flags at playback/search time, and there is deliberately
//! no General section — no persisted theme/appearance/startup/
//! language/notification setting exists to put in one (sidebar collapse
//! is view state, not a setting). Storage (issue #68) shows cache
//! sizes from the diagnostics snapshot and offers confirmed manual
//! clears (artwork/TVMaze caches — pattern-scoped, never state
//! files), an age-gated expired-temp cleanup, the configurable
//! artwork cap, and GUI backup/restore over the core `backup`
//! writer; the shell owns every filesystem effect.

use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, App, Entity, IntoElement, ParentElement as _, ScrollAnchor, ScrollHandle, Styled as _,
    Window,
};

use crate::vistora::components::sidebar::SelectHandler;
use crate::vistora::pages::player::format_subtitle_offset;
use crate::vistora::services::diagnostics_service::{adult_blocking_status, Diagnostics};
use crate::vistora::services::settings_service::{
    sanitize_autoplay_countdown_secs, sanitize_subtitle_size, UserSettings,
};

mod confirmations;
mod pin;
mod profiles;
mod section;
mod storage;

pub use pin::{pin_status_label, render_pin_gate};
pub use profiles::{ProfileAction, ProfileActionHandler, ProfilesSection};
pub use storage::{StorageAction, StorageActionHandler, StorageConfirm, StorageSection};

/// Per-section help, split out of the former single help paragraph;
/// every factual claim from it is preserved under its owning section.
const PLAYBACK_HELP: &str = "Player may embed arguments (e.g. “mpv --fs”; split on whitespace, so quoted paths with spaces will break). Quality cycles Auto → 720p → 1080p → 2160p. Playback cycles Integrated only → Integrated + VLC fallback → Always external: the integrated player plays first, VLC is only offered when the integrated player can’t play the stream, and Always external is the compatibility mode that always launches the external player. Autoplay next episode applies to integrated playback only and plays the verified next episode when playback ends. On Linux, PLAYR_VISTORA_WAYLAND=1 opts into a native Wayland window, where the integrated player is unavailable and playback falls back to the external offer.";
/// Torrent-only scope and the override of per-title remembered choices.
const SUBTITLES_HELP: &str =
    "Subtitle language applies to torrent plays only, and when set it overrides any per-title remembered choice. Subtitle size cycles 100% → 125% → 150% and subtitle delay steps within ±10s in 0.5s steps; both are starting defaults for each player session and can also be changed during playback.";
/// Separator and `PLAYR_LIBRARY` precedence (the configured folders win
/// while set).
const LIBRARY_HELP: &str =
    "Library folders are separated by “;” and override PLAYR_LIBRARY while set. Content hashing for duplicate candidates is off by default; when turned on, the Library duplicates view can hash same-size candidate files by SHA-256 in the background (never during playback) to verify exact duplicates. Hashing is grouping only \u{2014} no file is ever deleted, moved, or changed.";
/// Includes the plaintext-storage disclosure for the saved key.
const DISCOVERY_HELP: &str = "The TMDB API key (free at themoviedb.org) enables trending rows, ratings, cast and poster enrichment; it is stored in plaintext in vistora-settings.json — the TMDB_API_KEY environment variable works too, and a saved key here wins over it.";
/// yt-dlp fallback behaviour plus VPN-interface auto-detection.
const NETWORK_HELP: &str = "A custom yt-dlp binary disables the managed-copy fallback. VPN interface: exact adapter name as listed in the diagnostics below; blank auto-detects tun*/wg* and known desktop VPN adapters (Surfshark/Nord/Mullvad/…) while they are Up.";
/// Locked adult blocking: scope, machine-admin override, blocked-source
/// list location/ownership, and the details-page reporting path.
const SECURITY_HELP: &str = "Adult blocking is always on and cannot be turned off here: adult/porn content is blocked in search, library, history and playback, even when a search asks for it. Only the machine admin can override it via the PLAYR_MODERATION_ADMIN=1 environment variable (for support use); the blocked-source list lives in blocked-sources.txt next to the settings file and is admin-edited. Suspicious titles can be flagged for admin review with “Report adult content” on the details page.";
/// Probe caveats that used to trail the whole page.
const DIAGNOSTICS_HELP: &str = "Player detection probes via `sh` on Windows, so “not detected” there can be a false negative; magnet playback stays behind the embedded engine's VPN gate. The WebView row reports this session's last integrated-player build outcome (no probe build is attempted for diagnostics) and the torrent row shows live engine stats while a torrent is serving. `playr doctor` prints the same diagnostics in the terminal.";

/// Save / cycle-quality callback (shell owns the settings state).
pub type SettingsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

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
                .tooltip("Subtitles earlier (0.5s)")
                .accessibility_label("Subtitles earlier (0.5s)")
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
                .tooltip("Subtitles later (0.5s)")
                .accessibility_label("Subtitles later (0.5s)")
                .on_click(move |_, window, cx| on_up(window, cx)),
        )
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

/// Generic On/Off toggle label (issues #55/#62).
#[must_use]
pub const fn on_off_label(enabled: bool) -> &'static str {
    if enabled {
        "On"
    } else {
        "Off"
    }
}

/// Autoplay-next toggle label (issue #55).
#[must_use]
pub const fn autoplay_next_label(enabled: bool) -> &'static str {
    on_off_label(enabled)
}

/// Autoplay-next countdown label (issue #67): sanitized seconds,
/// with `0` named honestly as the immediate legacy behaviour.
#[must_use]
pub fn autoplay_countdown_label(secs: u32) -> String {
    let secs = sanitize_autoplay_countdown_secs(secs);
    if secs == 0 {
        "Immediate (0s)".to_string()
    } else {
        format!("{secs}s")
    }
}

/// Subtitle-size default label (issue #55), sanitized to `50..=300%`.
#[must_use]
pub fn subtitle_size_label(size: u32) -> String {
    format!("{}%", sanitize_subtitle_size(size))
}

/// Subtitle-delay default label (issue #55): snapped/clamped like
/// the player UI (`0.0s`, `+0.5s`, `-1.0s`).
#[must_use]
pub fn subtitle_delay_label(secs: f64) -> String {
    format_subtitle_offset(secs)
}

/// Retained Playback + Subtitles panel (issue #80 B7f): every code
/// row in code order with handlers unchanged; the quality row lives
/// in the frame panel instead (no duplicate here).
#[allow(
    clippy::too_many_arguments,
    reason = "one row per settings handler; grouping would hide the wiring"
)]
fn retained_playback_panel(
    settings: &UserSettings,
    player_input: &Entity<InputState>,
    subtitle_input: &Entity<InputState>,
    subtitle_anchor: ScrollAnchor,
    on_cycle_playback: SettingsHandler,
    on_toggle_autoplay: SettingsHandler,
    on_cycle_autoplay_countdown: SettingsHandler,
    on_cycle_subtitle_size: SettingsHandler,
    on_subtitle_delay_down: SettingsHandler,
    on_subtitle_delay_up: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    section::retained_panel(cx)
        .child(section::section_header(
            section::SECTION_TITLES[1],
            PLAYBACK_HELP,
            cx,
        ))
        .child(section::edit_row("Default player", player_input, cx))
        .child(section::cycle_row(
            "settings-playback",
            "Playback",
            settings.playback_mode.label().to_string(),
            on_cycle_playback,
            cx,
        ))
        .child(section::cycle_row(
            "settings-autoplay-next",
            "Autoplay next episode",
            autoplay_next_label(settings.autoplay_next_episode).to_string(),
            on_toggle_autoplay,
            cx,
        ))
        .child(section::cycle_row(
            "settings-autoplay-countdown",
            "Autoplay countdown",
            autoplay_countdown_label(settings.autoplay_countdown_secs),
            on_cycle_autoplay_countdown,
            cx,
        ))
        .child(section::section_header(
            section::SECTION_TITLES[2],
            SUBTITLES_HELP,
            cx,
        ))
        .child(section::anchored_row(
            "settings-row-subtitle-language",
            subtitle_anchor,
            section::edit_row("Subtitle language", subtitle_input, cx),
        ))
        .child(section::cycle_row(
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
}

/// Render Settings with editable preferences and diagnostics.
#[allow(
    clippy::too_many_arguments,
    reason = "Settings page wiring in one signature: UserSettings, six retained edit inputs (player/subtitle/library/yt-dlp/TMDB/VPN), diagnostics/profiles/storage sections, the save/cycle/toggle SettingsHandlers for its rows, page_scroll, and select handler"
)]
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
    page_scroll: ScrollHandle,
    on_select_page: SelectHandler,
    cx: &mut App,
) -> impl IntoElement {
    // Frame quality display (issue #80 B7f): `AUTO` iff the stored
    // cap is the best-available variant (`quality_cap: None`, the
    // old "Best available" label); a cap renders caps-transformed.
    let quality_label = settings.quality_cap.map_or_else(
        || "AUTO".to_string(),
        |cap| format!("{cap}p cap").to_uppercase(),
    );
    // Derived Subtitles pill (B6 A4): the retained subtitle-language
    // field's current value, caps-transformed; blank reads `OFF`.
    let subtitle_value = subtitle_input.read(cx).value().trim().to_string();
    let subtitle_pill_label = if subtitle_value.is_empty() {
        "OFF".to_string()
    } else {
        subtitle_value.to_uppercase()
    };
    // Scroll targets for the frame pills: one anchor per retained
    // edit row, all bound to the page scroll handle (crate
    // `ScrollAnchor::for_handle` in pinned gpui-pre
    // `elements/div.rs`; the anchor form reaches rows nested inside
    // the page, unlike child indexes).
    let subtitle_anchor = ScrollAnchor::for_handle(page_scroll.clone());
    let library_anchor = ScrollAnchor::for_handle(page_scroll.clone());
    let tmdb_anchor = ScrollAnchor::for_handle(page_scroll.clone());

    let mut page = v_flex().gap_4().p_6();
    page = page.child(section::frame_heading_and_panels(
        quality_label,
        on_cycle_quality,
        subtitle_pill_label,
        subtitle_anchor.clone(),
        subtitle_input.clone(),
        library_anchor.clone(),
        library_input.clone(),
        tmdb_anchor.clone(),
        tmdb_input.clone(),
        on_select_page,
        cx,
    ));

    // Profiles (issue #57): they decide whose history/settings the
    // rest of this page edits.
    page = page.child(profiles::render_profiles(profiles, cx));

    // Retained editable preferences (issue #80 B7f): every code row
    // survives below the frame panels, in code order, with handlers
    // and inputs unchanged — only the quality row moved up into the
    // frame PLAYBACK panel (no duplicate). Playback + Subtitles
    // share one retained panel; the frame pills' scroll targets
    // (subtitle language, library folders, TMDB key) carry anchors.
    page = page.child(retained_playback_panel(
        settings,
        player_input,
        subtitle_input,
        subtitle_anchor,
        on_cycle_playback,
        on_toggle_autoplay,
        on_cycle_autoplay_countdown,
        on_cycle_subtitle_size,
        on_subtitle_delay_down,
        on_subtitle_delay_up,
        cx,
    ));

    page = page.child(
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
            )),
    );

    page = page.child(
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
            )),
    );

    // Network, then Save immediately after it (code position kept).
    page = page
        .child(
            section::retained_panel(cx)
                .child(section::section_header(section::SECTION_TITLES[5], NETWORK_HELP, cx))
                .child(section::edit_row("yt-dlp binary", ytdlp_input, cx))
                .child(section::edit_row("VPN interface", vpn_input, cx)),
        )
        .child(
            div().child(
                Button::new("settings-save")
                    .primary()
                    .label("SAVE SETTINGS")
                    .on_click(move |_, window, cx| on_save(window, cx)),
            ),
        )
        .child(section::section_header(section::SECTION_TITLES[6], SECURITY_HELP, cx))
        // Locked indicator, not a toggle: normal users cannot disable
        // adult filtering (STRICT mode). Only the machine admin can
        // override, via the moderation env (see the Security help above).
        .child(section::row("Adult blocking", &adult_blocking_status(), cx));

    // Moderation diagnostics row, grouped under Security (moved out of
    // the diagnostics snapshot block).
    if let Some(diag) = diagnostics {
        page = page.child(section::row(
            "Adult-content blocking",
            &diag.moderation_status,
            cx,
        ));
    }

    page = page
        .child(
            section::retained_panel(cx).child(storage::render_storage_section(
                storage,
                diagnostics,
                cx,
            )),
        )
        .child(
            section::retained_panel(cx)
                .child(section::section_header(
                    section::SECTION_TITLES[8],
                    DIAGNOSTICS_HELP,
                    cx,
                ))
                .child(render_diagnostics(diagnostics, cx)),
        );

    page
}

#[cfg(test)]
mod tests {

    use super::profiles::PROFILES_HELP;
    use super::storage::STORAGE_HELP;
    use super::*;

    /// Every factual caveat from the former single help paragraph (plus
    /// the trailing diagnostics note) survives the split, under some
    /// section's help text.
    #[test]
    fn split_help_preserves_every_caveat() {
        let all = [
            PROFILES_HELP,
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
            "Switching saves the choice and restarts Vistora",
            "The default profile is this install's existing data and can never be deleted",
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
    fn storage_help_states_cap_clears_sweep_and_backup_scope() {
        // Issue #68: the help must not claim "no manual clear" any
        // more, and must name the containment/backup limits.
        assert!(!STORAGE_HELP.contains("no manual clear"), "{STORAGE_HELP}");
        for needle in [
            "default 512 MiB; 16–8192 MiB",
            "only this app's own cache files",
            "never history, settings, watchlist or media",
            "older than 24 hours",
            "also runs automatically at startup",
            "API keys and PIN material stripped",
            "active profile only",
        ] {
            assert!(STORAGE_HELP.contains(needle), "STORAGE_HELP lost: {needle}");
        }
        assert!(DIAGNOSTICS_HELP.contains("last integrated-player build outcome"));
        assert!(DIAGNOSTICS_HELP.contains("live engine stats"));
    }
}
