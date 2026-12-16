//! Settings page: editable playback preferences (persisted via
//! `settings_service`) plus the live environment diagnostics snapshot,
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

use gpui_kit::base::v_flex;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    App, Entity, IntoElement, ParentElement as _, ScrollAnchor, ScrollHandle, Styled as _, Window,
};

use crate::vistora::components::sidebar::SelectHandler;
use crate::vistora::services::diagnostics_service::Diagnostics;
use crate::vistora::services::settings_service::UserSettings;
mod confirmations;
mod general;
mod pin;
mod playback;
mod profiles;
mod section;
mod storage;

pub(crate) use pin::{PinGateInputs, render_pin_gate};
pub(crate) use profiles::{ProfileAction, ProfileActionHandler, ProfilesSection};
pub(crate) use storage::{StorageAction, StorageActionHandler, StorageConfirm, StorageSection};

/// Save / cycle-quality callback (shell owns the settings state).
pub(crate) type SettingsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Inputs for [`render`], bundled so the Settings page entry point
/// stays within the argument budget: the persisted settings, six
/// retained edit inputs, the diagnostics snapshot and section DTOs,
/// the save/cycle/toggle handlers, the page scroll handle, and the
/// sidebar page-selection handler.
pub(crate) struct SettingsRenderInputs<'a> {
    /// Current persisted settings.
    pub(crate) settings: &'a UserSettings,
    /// Retained player-path input.
    pub(crate) player_input: &'a Entity<InputState>,
    /// Retained subtitle-language input.
    pub(crate) subtitle_input: &'a Entity<InputState>,
    /// Retained library-folders input.
    pub(crate) library_input: &'a Entity<InputState>,
    /// Retained yt-dlp-path input.
    pub(crate) ytdlp_input: &'a Entity<InputState>,
    /// Retained TMDB-key input.
    pub(crate) tmdb_input: &'a Entity<InputState>,
    /// Retained VPN-interface input.
    pub(crate) vpn_input: &'a Entity<InputState>,
    /// Live diagnostics snapshot, when available.
    pub(crate) diagnostics: Option<&'a Diagnostics>,
    /// Profiles section inputs.
    pub(crate) profiles: &'a ProfilesSection<'a>,
    /// Storage section inputs.
    pub(crate) storage: &'a StorageSection<'a>,
    /// Save-settings handler.
    pub(crate) on_save: SettingsHandler,
    /// Cycle-quality handler.
    pub(crate) on_cycle_quality: SettingsHandler,
    /// Cycle-playback-handler.
    pub(crate) on_cycle_playback: SettingsHandler,
    /// Toggle-autoplay handler.
    pub(crate) on_toggle_autoplay: SettingsHandler,
    /// Cycle-autoplay-countdown handler.
    pub(crate) on_cycle_autoplay_countdown: SettingsHandler,
    /// Toggle-hash-duplicates handler.
    pub(crate) on_toggle_hash_duplicates: SettingsHandler,
    /// Cycle-subtitle-size handler.
    pub(crate) on_cycle_subtitle_size: SettingsHandler,
    /// Subtitle-delay-down handler.
    pub(crate) on_subtitle_delay_down: SettingsHandler,
    /// Subtitle-delay-up handler.
    pub(crate) on_subtitle_delay_up: SettingsHandler,
    /// Settings page scroll handle.
    pub(crate) page_scroll: ScrollHandle,
    /// Sidebar page-selection handler.
    pub(crate) on_select_page: SelectHandler,
}

/// Render Settings with editable preferences and diagnostics.
pub(crate) fn render(inputs: &SettingsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let settings = inputs.settings;
    let player_input = inputs.player_input;
    let subtitle_input = inputs.subtitle_input;
    let library_input = inputs.library_input;
    let ytdlp_input = inputs.ytdlp_input;
    let tmdb_input = inputs.tmdb_input;
    let vpn_input = inputs.vpn_input;
    let diagnostics = inputs.diagnostics;
    let profiles = inputs.profiles;
    let storage = inputs.storage;
    let on_save = inputs.on_save.clone();
    let on_cycle_quality = inputs.on_cycle_quality.clone();
    let on_cycle_playback = inputs.on_cycle_playback.clone();
    let on_toggle_autoplay = inputs.on_toggle_autoplay.clone();
    let on_cycle_autoplay_countdown = inputs.on_cycle_autoplay_countdown.clone();
    let on_toggle_hash_duplicates = inputs.on_toggle_hash_duplicates.clone();
    let on_cycle_subtitle_size = inputs.on_cycle_subtitle_size.clone();
    let on_subtitle_delay_down = inputs.on_subtitle_delay_down.clone();
    let on_subtitle_delay_up = inputs.on_subtitle_delay_up.clone();
    let page_scroll = inputs.page_scroll.clone();
    let on_select_page = inputs.on_select_page.clone();
    // One anchor per frame-pill target row, all bound to the page
    // scroll handle; the anchor form reaches nested rows directly.
    let subtitle_anchor = ScrollAnchor::for_handle(page_scroll.clone());
    let library_anchor = ScrollAnchor::for_handle(page_scroll.clone());
    let tmdb_anchor = ScrollAnchor::for_handle(page_scroll.clone());
    let mut page = v_flex().gap_4().p_6();
    page = page.child(section::frame_heading_and_panels(
        section::FrameHeadingInputs {
            settings,
            on_cycle_quality,
            subtitle_anchor: subtitle_anchor.clone(),
            subtitle_input: subtitle_input.clone(),
            library_anchor: library_anchor.clone(),
            library_input: library_input.clone(),
            tmdb_anchor: tmdb_anchor.clone(),
            tmdb_input: tmdb_input.clone(),
            on_select_page,
        },
        cx,
    ));
    // Profiles (issue #57) decide whose settings this page edits.
    page = page.child(profiles::render_profiles(profiles, cx));
    page = page.child(playback::retained_playback_panel(
        playback::RetainedPlaybackInputs {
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
        },
        cx,
    ));
    // Retained preferences in code order, Save after Network.
    page = page
        .child(general::library_panel(
            settings,
            library_input,
            library_anchor,
            on_toggle_hash_duplicates,
            cx,
        ))
        .child(general::discovery_panel(tmdb_input, tmdb_anchor, cx))
        .child(general::network_panel(ytdlp_input, vpn_input, cx))
        .child(general::save_button(on_save))
        .child(general::security_header(cx))
        .child(general::adult_blocking_row(cx));
    if let Some(diag) = diagnostics {
        page = page.child(general::moderation_status_row(&diag.moderation_status, cx));
    }
    page = page
        .child(storage::render_storage_section(storage, diagnostics, cx))
        .child(general::diagnostics_panel(diagnostics, cx));
    page
}

#[cfg(test)]
mod tests {

    use super::general::{
        DIAGNOSTICS_HELP, DISCOVERY_HELP, LIBRARY_HELP, NETWORK_HELP, SECURITY_HELP,
    };
    use super::playback::{PLAYBACK_HELP, SUBTITLES_HELP};
    use super::profiles::PROFILES_HELP;
    use super::storage::STORAGE_HELP;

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
