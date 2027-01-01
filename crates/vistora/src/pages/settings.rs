use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::input::InputState;
use gpui_kit::{
    App, Entity, IntoElement, ParentElement as _, ScrollAnchor, ScrollHandle, Styled as _, Window,
    rems,
};

use crate::components::page_chrome::heading_block;
use crate::components::sidebar::SelectHandler;
use crate::services::diagnostics_service::Diagnostics;
use crate::services::settings_service::{DiscoveryMode, UserSettings};
use crate::state::player_shortcuts::ShortcutEditingState;
use crate::state::settings_form_state::{SettingsNavigationState, SettingsTab};
use crate::theme::page_padding_rems;
mod accessibility;
mod confirmations;
mod general;
mod pin;
mod playback;
mod profiles;
mod section;
mod shortcuts;
mod storage;
mod tabs;

pub(crate) use accessibility::AccessibilitySettingsHandlers;
pub(crate) use general::{
    ALLOW_WITHOUT_VPN_BODY, ALLOW_WITHOUT_VPN_CONFIRM, ALLOW_WITHOUT_VPN_TITLE,
};
pub(crate) use pin::{PinGateInputs, PinGateSwitchHandler, render_pin_gate};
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
    pub(crate) allow_no_vpn_focus: &'a gpui_kit::FocusHandle,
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
    pub(crate) on_toggle_allow_no_vpn: SettingsHandler,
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
    pub(crate) viewport_width: f32,
}

pub(crate) fn render(inputs: &SettingsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let active_tab = SettingsNavigationState::active_tab(cx);
    let page_scroll = inputs.page_scroll.clone();
    let anchors = SettingsTabAnchors {
        subtitle: ScrollAnchor::for_handle(page_scroll.clone()),
        library: ScrollAnchor::for_handle(page_scroll.clone()),
        tmdb: ScrollAnchor::for_handle(page_scroll.clone()),
    };

    let header = h_flex()
        .items_end()
        .justify_between()
        .gap_4()
        .flex_wrap()
        .child(heading_block(
            "PREFERENCES",
            "Settings",
            "Tune playback, library, and appearance for your setup.",
            cx,
        ))
        .child(general::save_button(inputs.on_save.clone()));

    let tab_content = settings_tab_body(inputs, active_tab, anchors, &page_scroll, cx);
    let padding_rems = page_padding_rems(inputs.viewport_width);

    v_flex()
        .gap_4()
        .px(rems(padding_rems))
        .pt(rems(1.5))
        .pb(rems(1.5))
        .child(header)
        .child(tabs::render_tabs(
            active_tab,
            &page_scroll,
            inputs.on_shortcut_settings.cancel_capture.clone(),
            cx,
        ))
        .child(tab_content)
}

struct SettingsTabAnchors {
    subtitle: ScrollAnchor,
    library: ScrollAnchor,
    tmdb: ScrollAnchor,
}

fn settings_tab_body<'a>(
    inputs: &'a SettingsRenderInputs<'a>,
    active_tab: SettingsTab,
    anchors: SettingsTabAnchors,
    page_scroll: &ScrollHandle,
    cx: &mut App,
) -> gpui_kit::AnyElement {
    let SettingsTabAnchors {
        subtitle: subtitle_anchor,
        library: library_anchor,
        tmdb: tmdb_anchor,
    } = anchors;
    match active_tab {
        SettingsTab::General => v_flex()
            .gap_4()
            .child(section::overview_panels(
                section::FrameHeadingInputs {
                    settings: inputs.settings,
                    on_cycle_quality: inputs.on_cycle_quality.clone(),
                    subtitle_input: inputs.subtitle_input.clone(),
                    library_input: inputs.library_input.clone(),
                    tmdb_input: inputs.tmdb_input.clone(),
                    page_scroll: (*page_scroll).clone(),
                    on_select_page: inputs.on_select_page.clone(),
                },
                cx,
            ))
            .child(accessibility::render_accessibility(
                &inputs.settings.accessibility,
                &inputs.on_accessibility_settings,
                cx,
            ))
            .child(general::library_panel(
                inputs.settings,
                inputs.library_input,
                library_anchor,
                inputs.on_toggle_hash_duplicates.clone(),
                cx,
            ))
            .child(general::discovery_panel(inputs.tmdb_input, tmdb_anchor, cx))
            .into_any_element(),
        SettingsTab::Playback => {
            let playback_inputs = playback_inputs(inputs, subtitle_anchor);
            v_flex()
                .gap_4()
                .child(playback::playback_panel(&playback_inputs, cx))
                .child(playback::audio_panel(&playback_inputs, cx))
                .child(playback::capture_panel(&playback_inputs, cx))
                .into_any_element()
        }
        SettingsTab::Subtitles => {
            let playback_inputs = playback_inputs(inputs, subtitle_anchor);
            v_flex()
                .gap_4()
                .child(playback::subtitles_panel(&playback_inputs, cx))
                .into_any_element()
        }
        SettingsTab::NetworkSafety => v_flex()
            .gap_4()
            .child(general::network_panel(
                general::NetworkPanelInputs {
                    effective_torrent_discovery: inputs.effective_torrent_discovery,
                    settings: inputs.settings,
                    ytdlp_input: inputs.ytdlp_input,
                    vpn_input: inputs.vpn_input,
                    allow_no_vpn_focus: inputs.allow_no_vpn_focus,
                    on_toggle_torrent_discovery: inputs.on_toggle_torrent_discovery.clone(),
                    on_toggle_allow_no_vpn: inputs.on_toggle_allow_no_vpn.clone(),
                    transfer: &inputs.on_transfer_settings,
                },
                cx,
            ))
            .child(general::security_panel(inputs.diagnostics, cx))
            .into_any_element(),
        SettingsTab::Profiles => profiles::render_profiles(inputs.profiles, cx).into_any_element(),
        SettingsTab::Storage => {
            storage::render_storage_section(inputs.storage, inputs.diagnostics, cx)
                .into_any_element()
        }
        SettingsTab::Shortcuts => shortcuts::render_shortcuts(
            &inputs.settings.shortcuts,
            inputs.shortcut_editing,
            &inputs.on_shortcut_settings,
            cx,
        ),
        SettingsTab::Diagnostics => {
            general::diagnostics_panel(inputs.diagnostics, cx).into_any_element()
        }
    }
}

fn playback_inputs<'a>(
    inputs: &'a SettingsRenderInputs<'a>,
    subtitle_anchor: ScrollAnchor,
) -> playback::RetainedPlaybackInputs<'a> {
    playback::RetainedPlaybackInputs {
        settings: inputs.settings,
        player_input: inputs.player_input,
        subtitle_input: inputs.subtitle_input,
        opensubtitles_input: inputs.opensubtitles_input,
        screenshots_folder_input: inputs.screenshots_folder_input,
        recordings_folder_input: inputs.recordings_folder_input,
        subtitle_anchor,
        on_cycle_playback: inputs.on_cycle_playback.clone(),
        on_toggle_autoplay: inputs.on_toggle_autoplay.clone(),
        on_cycle_autoplay_countdown: inputs.on_cycle_autoplay_countdown.clone(),
        on_playback_settings: inputs.on_playback_settings.clone(),
        on_cycle_subtitle_size: inputs.on_cycle_subtitle_size.clone(),
        on_subtitle_delay_down: inputs.on_subtitle_delay_down.clone(),
        on_subtitle_delay_up: inputs.on_subtitle_delay_up.clone(),
        on_subtitle_style: inputs.on_subtitle_style.clone(),
        on_audio_settings: inputs.on_audio_settings.clone(),
        on_capture_settings: inputs.on_capture_settings.clone(),
    }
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
            "Allow torrents without VPN defaults to Off",
            "split-tunnel VPNs may fail detection or leak non-probe traffic",
            "DNS resolver traffic is not checked and can leak even when route probes pass",
            "Automatic starts (auto-resume, auto-seeding, and next-episode/up-next autoplay) still require VPN even with this setting On",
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
        assert!(NETWORK_HELP.contains("Allow torrents without VPN defaults to Off"));
        assert!(NETWORK_HELP.contains("split-tunnel VPNs may fail detection"));
        assert!(NETWORK_HELP.contains("DNS resolver traffic is not checked"));
        assert!(NETWORK_HELP.contains("Automatic starts"));
        assert!(
            !NETWORK_HELP.contains("Protected") && !NETWORK_HELP.contains("protected"),
            "VPN help must not claim protection"
        );
        assert!(SECURITY_HELP.contains("PLAYR_MODERATION_ADMIN=1"));
        assert!(DIAGNOSTICS_HELP.contains("playr doctor"));
        assert!(DIAGNOSTICS_HELP.contains("interface presence alone"));
        assert!(DIAGNOSTICS_HELP.contains("split-tunnel VPNs may fail detection"));
        assert!(DIAGNOSTICS_HELP.contains("DNS resolver traffic is not checked"));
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

    #[test]
    fn settings_tab_order_and_labels_cover_every_group_once() {
        use crate::state::settings_form_state::SettingsTab;

        let tabs: Vec<_> = SettingsTab::ALL
            .into_iter()
            .map(|tab| (tab.index(), tab.label()))
            .collect();
        assert_eq!(
            tabs,
            [
                (0, "General"),
                (1, "Playback"),
                (2, "Subtitles"),
                (3, "Network & Safety"),
                (4, "Profiles"),
                (5, "Storage"),
                (6, "Shortcuts"),
                (7, "Diagnostics"),
            ]
        );
    }
}
