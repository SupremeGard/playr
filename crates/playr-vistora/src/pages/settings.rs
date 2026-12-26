use std::rc::Rc;

use gpui_kit::base::v_flex;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    App, Entity, IntoElement, ParentElement as _, ScrollAnchor, ScrollHandle, Styled as _, Window,
};

use crate::components::sidebar::SelectHandler;
use crate::services::diagnostics_service::Diagnostics;
use crate::services::settings_service::{DiscoveryMode, UserSettings};
use crate::state::player_shortcuts::ShortcutEditingState;
mod accessibility;
mod confirmations;
mod general;
mod pin;
mod playback;
mod profiles;
mod section;
mod shortcuts;
mod storage;

pub(crate) use accessibility::AccessibilitySettingsHandlers;
pub(crate) use pin::{PinGateInputs, render_pin_gate};
pub(crate) use playback::{
    AudioSettingsHandlers, CaptureSettingsHandlers, PlaybackSettingsHandlers, SubtitleStyleHandlers,
};
pub(crate) use profiles::{ProfileAction, ProfileActionHandler, ProfilesSection};
pub(crate) use shortcuts::{ShortcutActionHandler, ShortcutSettingsHandlers};
pub(crate) use storage::{StorageAction, StorageActionHandler, StorageSection};

#[derive(Clone)]
pub(crate) struct TransferSettingsHandlers {
    pub(crate) seeding_policy: SettingsHandler,
    pub(crate) download_down: SettingsHandler,
    pub(crate) download_up: SettingsHandler,
    pub(crate) upload_down: SettingsHandler,
    pub(crate) upload_up: SettingsHandler,
}

pub(crate) type SettingsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct SettingsRenderInputs<'a> {
    pub(crate) settings: &'a UserSettings,
    pub(crate) effective_torrent_discovery: DiscoveryMode,
    pub(crate) player_input: &'a Entity<InputState>,
    pub(crate) subtitle_input: &'a Entity<InputState>,
    pub(crate) library_input: &'a Entity<InputState>,
    pub(crate) ytdlp_input: &'a Entity<InputState>,
    pub(crate) tmdb_input: &'a Entity<InputState>,
    pub(crate) opensubtitles_input: &'a Entity<InputState>,
    pub(crate) screenshots_folder_input: &'a Entity<InputState>,
    pub(crate) recordings_folder_input: &'a Entity<InputState>,
    pub(crate) vpn_input: &'a Entity<InputState>,
    pub(crate) diagnostics: Option<&'a Diagnostics>,
    pub(crate) profiles: &'a ProfilesSection<'a>,
    pub(crate) storage: &'a StorageSection<'a>,
    pub(crate) on_save: SettingsHandler,
    pub(crate) on_cycle_quality: SettingsHandler,
    pub(crate) on_cycle_playback: SettingsHandler,
    pub(crate) on_toggle_autoplay: SettingsHandler,
    pub(crate) on_cycle_autoplay_countdown: SettingsHandler,
    pub(crate) on_playback_settings: PlaybackSettingsHandlers,
    pub(crate) on_toggle_hash_duplicates: SettingsHandler,
    pub(crate) on_toggle_torrent_discovery: SettingsHandler,
    pub(crate) on_cycle_subtitle_size: SettingsHandler,
    pub(crate) on_subtitle_delay_down: SettingsHandler,
    pub(crate) on_subtitle_delay_up: SettingsHandler,
    pub(crate) on_subtitle_style: SubtitleStyleHandlers,
    pub(crate) on_audio_settings: AudioSettingsHandlers,
    pub(crate) on_capture_settings: CaptureSettingsHandlers,
    pub(crate) on_transfer_settings: TransferSettingsHandlers,
    pub(crate) shortcut_editing: &'a ShortcutEditingState,
    pub(crate) on_accessibility_settings: AccessibilitySettingsHandlers,
    pub(crate) on_shortcut_settings: ShortcutSettingsHandlers,
    pub(crate) page_scroll: ScrollHandle,
    pub(crate) on_select_page: SelectHandler,
}

#[expect(
    clippy::too_many_lines,
    reason = "settings page composes heading, profiles, playback, accessibility, shortcuts, library, storage, and diagnostics"
)]
pub(crate) fn render(inputs: &SettingsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let settings = inputs.settings;
    let player_input = inputs.player_input;
    let subtitle_input = inputs.subtitle_input;
    let library_input = inputs.library_input;
    let ytdlp_input = inputs.ytdlp_input;
    let tmdb_input = inputs.tmdb_input;
    let opensubtitles_input = inputs.opensubtitles_input;
    let screenshots_folder_input = inputs.screenshots_folder_input;
    let recordings_folder_input = inputs.recordings_folder_input;
    let vpn_input = inputs.vpn_input;
    let diagnostics = inputs.diagnostics;
    let profiles = inputs.profiles;
    let storage = inputs.storage;
    let on_save = inputs.on_save.clone();
    let on_cycle_quality = inputs.on_cycle_quality.clone();
    let on_cycle_playback = inputs.on_cycle_playback.clone();
    let on_toggle_autoplay = inputs.on_toggle_autoplay.clone();
    let on_cycle_autoplay_countdown = inputs.on_cycle_autoplay_countdown.clone();
    let on_playback_settings = inputs.on_playback_settings.clone();
    let on_toggle_hash_duplicates = inputs.on_toggle_hash_duplicates.clone();
    let on_toggle_torrent_discovery = inputs.on_toggle_torrent_discovery.clone();
    let on_cycle_subtitle_size = inputs.on_cycle_subtitle_size.clone();
    let on_subtitle_delay_down = inputs.on_subtitle_delay_down.clone();
    let on_subtitle_delay_up = inputs.on_subtitle_delay_up.clone();
    let on_subtitle_style = inputs.on_subtitle_style.clone();
    let on_audio_settings = inputs.on_audio_settings.clone();
    let on_capture_settings = inputs.on_capture_settings.clone();
    let on_transfer_settings = inputs.on_transfer_settings.clone();
    let shortcut_editing = inputs.shortcut_editing;
    let on_accessibility_settings = inputs.on_accessibility_settings.clone();
    let on_shortcut_settings = inputs.on_shortcut_settings.clone();
    let page_scroll = inputs.page_scroll.clone();
    let on_select_page = inputs.on_select_page.clone();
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
    page = page.child(profiles::render_profiles(profiles, cx));
    page = page.child(playback::retained_playback_panel(
        playback::RetainedPlaybackInputs {
            settings,
            player_input,
            subtitle_input,
            opensubtitles_input,
            screenshots_folder_input,
            recordings_folder_input,
            subtitle_anchor,
            on_cycle_playback,
            on_toggle_autoplay,
            on_cycle_autoplay_countdown,
            on_playback_settings,
            on_cycle_subtitle_size,
            on_subtitle_delay_down,
            on_subtitle_delay_up,
            on_subtitle_style,
            on_audio_settings,
            on_capture_settings,
        },
        cx,
    ));
    page = page
        .child(accessibility::render_accessibility(
            &settings.accessibility,
            &on_accessibility_settings,
            cx,
        ))
        .child(shortcuts::render_shortcuts(
            &settings.shortcuts,
            shortcut_editing,
            &on_shortcut_settings,
            cx,
        ));
    page = page
        .child(general::library_panel(
            settings,
            library_input,
            library_anchor,
            on_toggle_hash_duplicates,
            cx,
        ))
        .child(general::discovery_panel(tmdb_input, tmdb_anchor, cx))
        .child(general::network_panel(
            inputs.effective_torrent_discovery,
            settings,
            ytdlp_input,
            vpn_input,
            on_toggle_torrent_discovery,
            &on_transfer_settings,
            cx,
        ))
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

    use super::accessibility::ACCESSIBILITY_HELP;
    use super::general::{
        DIAGNOSTICS_HELP, DISCOVERY_HELP, LIBRARY_HELP, NETWORK_HELP, SECURITY_HELP,
    };
    use super::playback::{AUDIO_HELP, CAPTURE_HELP, PLAYBACK_HELP, SUBTITLES_HELP};
    use super::profiles::PROFILES_HELP;
    use super::shortcuts::SHORTCUTS_HELP;
    use super::storage::STORAGE_HELP;

    #[test]
    fn split_help_preserves_every_caveat() {
        let all = [
            PROFILES_HELP,
            PLAYBACK_HELP,
            SUBTITLES_HELP,
            AUDIO_HELP,
            CAPTURE_HELP,
            ACCESSIBILITY_HELP,
            SHORTCUTS_HELP,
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
            "WebView needs an X11 window",
            "PLAYR_VISTORA_NATIVE_PLAYER selects the native player",
            "Subtitle language applies to torrent plays and same-stem sidecar subtitles for local videos",
            "including direct and remuxed playback",
            "same-stem sidecar subtitles",
            "untagged sidecar",
            "no subtitles are attached when neither exists",
            "overrides any per-title remembered choice",
            "OpenSubtitles API key enables “Find subtitles online…”",
            "PLAYR_VISTORA_OPENSUBTITLES_KEY environment variable works too without being saved",
            "backups strip the key",
            "Library folders are separated by “;” and override PLAYR_LIBRARY while set",
            "stored in plaintext in vistora-settings.json",
            "TMDB_API_KEY environment variable works too, and a saved key here wins over it",
            "A custom yt-dlp binary disables the managed-copy fallback",
            "matched case-insensitively with spaces and punctuation ignored",
            "prefix/suffix of 3+ characters",
            "blank auto-detects tun*/wg* and known desktop VPN adapters",
            "active-route verification",
            "not your default route",
            "every active IPv4/IPv6 egress route uses one matching Up VPN interface",
            "Adult blocking is always on and cannot be turned off here",
            "blocked in search, library, history and playback, even when a search asks for it",
            "PLAYR_MODERATION_ADMIN=1 environment variable (for support use)",
            "blocked-sources.txt next to the settings file and is admin-edited",
            "“Report adult content” on the details page",
            "probes via `sh` on Windows, so “not detected” there can be a false negative",
            "magnet playback stays behind the embedded engine's VPN gate",
            "`playr doctor` prints the core tool and VPN-route checks in the terminal",
            "Switching saves the choice and restarts Vistora",
            "The default profile is this install's existing data and can never be deleted",
            "from 85% to 150% (default 100%)",
            "WCAG AA readability",
            "Reduce motion follows the system GPUI setting",
            "Vistora, mpv-inspired, or VLC-inspired preset",
            "Escape cancels capture",
            "saved with SAVE SETTINGS",
            "Press ? in the player to open the shortcuts overlay",
        ] {
            assert!(all.contains(needle), "help lost caveat: {needle}");
        }
    }

    #[test]
    fn caveats_live_under_their_owning_section() {
        assert!(PLAYBACK_HELP.contains("PLAYR_VISTORA_WAYLAND=1"));
        assert!(PLAYBACK_HELP.contains("WebView needs an X11 window"));
        assert!(PLAYBACK_HELP.contains("PLAYR_VISTORA_NATIVE_PLAYER"));
        assert!(!PLAYBACK_HELP.contains("integrated player is unavailable"));
        assert!(SUBTITLES_HELP.contains("PLAYR_VISTORA_OPENSUBTITLES_KEY"));
        assert!(AUDIO_HELP.contains("100% → 150% → 200%"));
        assert!(AUDIO_HELP.contains("per-video and resets on each new load"));
        assert!(AUDIO_HELP.contains("WebView fallback keeps the volume"));
        assert!(CAPTURE_HELP.contains("Pictures/Vistora"));
        assert!(CAPTURE_HELP.contains("Matroska (MKV)"));
        assert!(CAPTURE_HELP.contains("WebView fallback"));
        assert!(
            SUBTITLES_HELP
                .contains("torrent plays and same-stem sidecar subtitles for local videos")
        );
        assert!(SUBTITLES_HELP.contains("including direct and remuxed playback"));
        assert!(SUBTITLES_HELP.contains("PLAYR_VISTORA_OPENSUBTITLES_KEY"));
        assert!(SUBTITLES_HELP.contains("backups strip the key"));
        assert!(LIBRARY_HELP.contains("PLAYR_LIBRARY"));
        assert!(DISCOVERY_HELP.contains("plaintext"));
        assert!(NETWORK_HELP.contains("managed-copy fallback"));
        assert!(!NETWORK_HELP.contains("exact adapter name"));
        assert!(
            NETWORK_HELP.contains("matched case-insensitively with spaces and punctuation ignored")
        );
        assert!(NETWORK_HELP.contains("prefix/suffix of 3+ characters"));
        assert!(NETWORK_HELP.contains("active-route verification"));
        assert!(NETWORK_HELP.contains("not your default route"));
        assert!(SECURITY_HELP.contains("PLAYR_MODERATION_ADMIN=1"));
        assert!(DIAGNOSTICS_HELP.contains("playr doctor"));
        assert!(DIAGNOSTICS_HELP.contains("interface presence alone"));
    }

    #[test]
    fn storage_help_states_cap_clears_sweep_and_backup_scope() {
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
