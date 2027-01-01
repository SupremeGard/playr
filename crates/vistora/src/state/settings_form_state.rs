use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, FocusHandle, Global};

use super::super::services::catalog_service::{CatalogFilters, upsert_filter_preset};
use super::super::services::playback::capture::ScreenshotFormat;
use super::super::services::playback::player_keymap::{KeyChord, ShortcutAction};
use super::super::services::playback::player_preferences::{
    AudioChannelLayout, AudioEffects, AudioOutputDeviceSelection, AudioPassthrough, RepeatMode,
    ReplayGainMode, SubtitleStyle, sanitize_seek_step_secs, sanitize_volume_ceiling,
};
use super::super::services::settings_service::{self, UserSettings};
use super::player_shortcuts::ShortcutEditingState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StorageConfirm {
    ClearArtwork,
    ClearTvmaze,
    CleanTemps,
    ImportBackup,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum SettingsTab {
    General,
    Playback,
    Subtitles,
    NetworkSafety,
    Profiles,
    Storage,
    Shortcuts,
    Diagnostics,
}

impl SettingsTab {
    pub(crate) const ALL: [Self; 8] = [
        Self::General,
        Self::Playback,
        Self::Subtitles,
        Self::NetworkSafety,
        Self::Profiles,
        Self::Storage,
        Self::Shortcuts,
        Self::Diagnostics,
    ];

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Playback => "Playback",
            Self::Subtitles => "Subtitles",
            Self::NetworkSafety => "Network & Safety",
            Self::Profiles => "Profiles",
            Self::Storage => "Storage",
            Self::Shortcuts => "Shortcuts",
            Self::Diagnostics => "Diagnostics",
        }
    }

    #[must_use]
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::General => 0,
            Self::Playback => 1,
            Self::Subtitles => 2,
            Self::NetworkSafety => 3,
            Self::Profiles => 4,
            Self::Storage => 5,
            Self::Shortcuts => 6,
            Self::Diagnostics => 7,
        }
    }
}

#[derive(Default)]
pub(crate) struct SettingsNavigationState {
    active_tab: Option<SettingsTab>,
    pending_tab: Option<SettingsTab>,
    focus_profiles_on_arrive: bool,
    profile_switch_focus: Option<FocusHandle>,
    tab_scroll: gpui_kit::ScrollHandle,
    expanded_help: Vec<&'static str>,
}

impl Global for SettingsNavigationState {}

impl SettingsNavigationState {
    #[must_use]
    pub(crate) fn help_expanded(cx: &App, title: &'static str) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|state| state.expanded_help.contains(&title))
    }

    pub(crate) fn toggle_help(cx: &mut App, title: &'static str) {
        let state = cx.default_global::<Self>();
        if let Some(index) = state.expanded_help.iter().position(|open| *open == title) {
            state.expanded_help.remove(index);
        } else {
            state.expanded_help.push(title);
        }
    }

    #[must_use]
    pub(crate) fn tab_scroll(cx: &App) -> gpui_kit::ScrollHandle {
        cx.try_global::<Self>()
            .map_or_else(gpui_kit::ScrollHandle::new, |state| {
                state.tab_scroll.clone()
            })
    }

    pub(crate) fn reveal_tab(cx: &mut App, tab: SettingsTab) {
        let state = cx.default_global::<Self>();
        state.tab_scroll.scroll_to_item(tab.index());
    }
    pub(crate) fn request_tab(cx: &mut App, tab: SettingsTab) {
        let state = cx.default_global::<Self>();
        state.pending_tab = Some(tab);
        state.focus_profiles_on_arrive = false;
    }

    pub(crate) fn request_profiles_with_focus(cx: &mut App) {
        let state = cx.default_global::<Self>();
        state.pending_tab = Some(SettingsTab::Profiles);
        state.focus_profiles_on_arrive = true;
    }

    pub(crate) fn take_pending(cx: &mut App) -> Option<(SettingsTab, bool)> {
        let has_pending = cx
            .try_global::<Self>()
            .is_some_and(|state| state.pending_tab.is_some());
        if !has_pending {
            return None;
        }
        let state = cx.default_global::<Self>();
        let tab = state.pending_tab.take()?;
        let focus_profiles = std::mem::take(&mut state.focus_profiles_on_arrive);
        Some((tab, focus_profiles))
    }

    #[must_use]
    pub(crate) fn active_tab(cx: &App) -> SettingsTab {
        Self::raw_active_tab(cx).unwrap_or(SettingsTab::NetworkSafety)
    }

    #[must_use]
    pub(crate) fn raw_active_tab(cx: &App) -> Option<SettingsTab> {
        cx.try_global::<Self>().and_then(|state| state.active_tab)
    }

    pub(crate) fn set_active_tab(cx: &mut App, tab: SettingsTab) {
        cx.default_global::<Self>().active_tab = Some(tab);
    }

    #[must_use]
    pub(crate) fn profile_switch_focus(cx: &App) -> Option<FocusHandle> {
        cx.try_global::<Self>()
            .and_then(|state| state.profile_switch_focus.clone())
    }

    pub(crate) fn ensure_profile_switch_focus(cx: &mut App) -> FocusHandle {
        if let Some(handle) = Self::profile_switch_focus(cx) {
            return handle;
        }
        let handle = cx.focus_handle().tab_stop(true);
        cx.default_global::<Self>().profile_switch_focus = Some(handle.clone());
        handle
    }
}

#[derive(Debug)]
pub(crate) struct SettingsFormState {
    pub(crate) settings: UserSettings,
    pub(crate) settings_player: Entity<InputState>,
    pub(crate) settings_subtitle: Entity<InputState>,
    pub(crate) settings_library: Entity<InputState>,
    pub(crate) settings_ytdlp: Entity<InputState>,
    pub(crate) settings_tmdb: Entity<InputState>,
    pub(crate) settings_opensubtitles: Entity<InputState>,
    pub(crate) settings_vpn: Entity<InputState>,
    pub(crate) settings_artwork_cap: Entity<InputState>,
    pub(crate) settings_backup_path: Entity<InputState>,
    pub(crate) settings_capture_screenshots: Entity<InputState>,
    pub(crate) settings_capture_recordings: Entity<InputState>,
    pub(crate) storage_confirm: Option<StorageConfirm>,
    pub(crate) storage_message: Option<String>,
    pub(crate) shortcuts_editing: ShortcutEditingState,
    pub(crate) page_scroll: gpui_kit::ScrollHandle,
}

pub(crate) struct SettingsFormFields<'a> {
    pub(crate) player: &'a str,
    pub(crate) subtitle: &'a str,
    pub(crate) library_raw: &'a str,
    pub(crate) ytdlp: &'a str,
    pub(crate) tmdb: &'a str,
    pub(crate) opensubtitles: &'a str,
    pub(crate) vpn: &'a str,
    pub(crate) artwork_cap_raw: &'a str,
    pub(crate) screenshots_folder: &'a str,
    pub(crate) recordings_folder: &'a str,
}

impl SettingsFormState {
    #[must_use]
    pub(crate) fn has_tmdb_key_snapshot(&self) -> bool {
        use super::super::services::metadata_service;
        metadata_service::has_api_key_in_settings(self.settings.tmdb_api_key.as_deref())
    }

    #[must_use]
    pub(crate) const fn torrent_vpn_policy(
        &self,
        intent: settings_service::TorrentStartIntent,
    ) -> settings_service::VpnPolicy {
        settings_service::torrent_vpn_policy(self.settings.allow_torrents_without_vpn, intent)
    }

    pub(crate) fn collect_form(&self, fields: &SettingsFormFields<'_>) -> (UserSettings, bool) {
        let player = fields.player;
        let subtitle = fields.subtitle;
        let library_raw = fields.library_raw;
        let ytdlp = fields.ytdlp;
        let tmdb = fields.tmdb;
        let opensubtitles = fields.opensubtitles;
        let vpn = fields.vpn;
        let artwork_cap_raw = fields.artwork_cap_raw;
        let screenshots_folder = fields.screenshots_folder;
        let recordings_folder = fields.recordings_folder;
        let cap_parsed = artwork_cap_raw.parse::<u32>();
        let cap_invalid = cap_parsed.is_err();
        let settings = UserSettings {
            player: player.to_string(),
            quality_cap: self.settings.quality_cap,
            subtitle_lang: if subtitle.is_empty() {
                None
            } else {
                Some(subtitle.to_string())
            },
            library_dirs: library_raw
                .split(';')
                .map(|dir| dir.trim().to_string())
                .filter(|dir| !dir.is_empty())
                .collect(),
            ytdlp_bin: if ytdlp.is_empty() {
                None
            } else {
                Some(ytdlp.to_string())
            },
            tmdb_api_key: if tmdb.is_empty() {
                None
            } else {
                Some(tmdb.to_string())
            },
            opensubtitles_api_key: if opensubtitles.is_empty() {
                None
            } else {
                Some(opensubtitles.to_string())
            },
            vpn_iface: if vpn.is_empty() {
                None
            } else {
                Some(vpn.to_string())
            },
            allow_torrents_without_vpn: self.settings.allow_torrents_without_vpn,
            playback_mode: self.settings.playback_mode,
            embedded_player: self.settings.embedded_player,
            safe_filter: true,
            autoplay_next_episode: self.settings.autoplay_next_episode,
            autoplay_countdown_secs: self.settings.autoplay_countdown_secs,
            profile: self.settings.profile.clone(),
            playback_speed: self.settings.playback_speed,
            player_volume: self.settings.player_volume,
            player_muted: self.settings.player_muted,
            audio_track: self.settings.audio_track,
            subtitle_size: self.settings.subtitle_size,
            subtitle_delay_secs: self.settings.subtitle_delay_secs,
            player_preferences: {
                let mut preferences = self.settings.player_preferences.clone();
                preferences.subtitle_style.size_percent =
                    settings_service::sanitize_subtitle_size(self.settings.subtitle_size);
                preferences.capture.screenshots_folder =
                    settings_service::sanitize_capture_folder(screenshots_folder);
                preferences.capture.recordings_folder =
                    settings_service::sanitize_capture_folder(recordings_folder);
                preferences
            },
            catalog_filters: self.settings.catalog_filters.clone(),
            filter_presets: self.settings.filter_presets.clone(),
            hash_duplicates: self.settings.hash_duplicates,
            sleep_timer_action: self.settings.sleep_timer_action,
            bookmarks: self.settings.bookmarks.clone(),
            artwork_cache_cap_mib: cap_parsed.map_or(
                self.settings.artwork_cache_cap_mib,
                settings_service::sanitize_artwork_cache_cap_mib,
            ),
            shortcuts: self.settings.shortcuts.clone(),
            accessibility: self.settings.accessibility.clone(),
            torrent_discovery: self.settings.torrent_discovery,
            seeding_policy: self.settings.seeding_policy,
            download_limit_bps: self.settings.download_limit_bps,
            upload_limit_bps: self.settings.upload_limit_bps,
        }
        .normalized();
        (settings, cap_invalid)
    }

    pub(crate) fn seed_pairs(&self) -> Vec<(Entity<InputState>, String)> {
        vec![
            (self.settings_player.clone(), self.settings.player.clone()),
            (
                self.settings_subtitle.clone(),
                self.settings.subtitle_lang.clone().unwrap_or_default(),
            ),
            (
                self.settings_library.clone(),
                self.settings.library_dirs.join("; "),
            ),
            (
                self.settings_ytdlp.clone(),
                self.settings.ytdlp_bin.clone().unwrap_or_default(),
            ),
            (
                self.settings_tmdb.clone(),
                self.settings.tmdb_api_key.clone().unwrap_or_default(),
            ),
            (
                self.settings_opensubtitles.clone(),
                self.settings
                    .opensubtitles_api_key
                    .clone()
                    .unwrap_or_default(),
            ),
            (
                self.settings_vpn.clone(),
                self.settings.vpn_iface.clone().unwrap_or_default(),
            ),
            (
                self.settings_artwork_cap.clone(),
                self.settings.artwork_cache_cap_mib.to_string(),
            ),
            (
                self.settings_capture_screenshots.clone(),
                self.settings
                    .player_preferences
                    .capture
                    .screenshots_folder
                    .clone()
                    .unwrap_or_default(),
            ),
            (
                self.settings_capture_recordings.clone(),
                self.settings
                    .player_preferences
                    .capture
                    .recordings_folder
                    .clone()
                    .unwrap_or_default(),
            ),
        ]
    }

    pub(crate) fn begin_confirm(&mut self, confirm: StorageConfirm) {
        self.storage_confirm = Some(confirm);
        self.storage_message = None;
    }

    pub(crate) const fn cancel_confirm(&mut self) {
        self.storage_confirm = None;
    }

    pub(crate) fn begin_storage_op(&mut self) {
        self.storage_confirm = None;
        self.storage_message = Some("Working…".to_string());
    }

    pub(crate) fn apply_storage_result(
        &mut self,
        result: &super::super::services::error::Result<String>,
    ) -> bool {
        self.storage_message = Some(match result {
            Ok(message) => message.clone(),
            Err(error) => format!("Storage operation failed: {error}"),
        });
        result.is_ok()
    }

    pub(crate) const fn apply_volume_muted(&mut self, volume: f32, muted: bool) {
        self.settings.player_volume = settings_service::sanitize_player_volume(volume);
        self.settings.player_muted = muted;
    }

    pub(crate) const fn apply_playback_speed(&mut self, speed: f32) {
        self.settings.playback_speed = settings_service::sanitize_playback_speed(speed);
    }

    pub(crate) fn apply_subtitle_size_pref(&mut self, size: u32) {
        store_subtitle_size_pref(&mut self.settings, size);
    }

    pub(crate) fn apply_subtitle_style_pref(&mut self, style: SubtitleStyle) {
        store_subtitle_style_pref(&mut self.settings, style);
    }

    pub(crate) fn apply_subtitle_delay_pref(&mut self, delay: f64) {
        store_subtitle_delay_pref(&mut self.settings, delay);
    }

    pub(crate) const fn apply_audio_track_pref(&mut self, index: usize) {
        store_audio_track_pref(&mut self.settings, index);
    }

    pub(crate) const fn apply_volume_ceiling_pref(&mut self, percent: u32) {
        store_volume_ceiling_pref(&mut self.settings, percent);
    }

    pub(crate) const fn apply_replay_gain_pref(&mut self, mode: ReplayGainMode) {
        store_replay_gain_pref(&mut self.settings, mode);
    }

    pub(crate) const fn apply_audio_channel_layout_pref(&mut self, layout: AudioChannelLayout) {
        store_audio_channel_layout_pref(&mut self.settings, layout);
    }

    pub(crate) const fn apply_audio_passthrough_pref(&mut self, mode: AudioPassthrough) {
        store_audio_passthrough_pref(&mut self.settings, mode);
    }

    pub(crate) fn apply_audio_output_device_pref(
        &mut self,
        selection: &AudioOutputDeviceSelection,
    ) {
        store_audio_output_device_pref(&mut self.settings, selection);
    }

    pub(crate) fn apply_audio_effects_pref(&mut self, effects: AudioEffects) {
        store_audio_effects_pref(&mut self.settings, effects);
    }

    pub(crate) const fn apply_capture_format_pref(&mut self, format: ScreenshotFormat) {
        self.settings.player_preferences.capture.format = format;
    }

    pub(crate) const fn apply_capture_include_subtitles_pref(&mut self, include: bool) {
        self.settings.player_preferences.capture.include_subtitles = include;
    }

    pub(crate) const fn apply_capture_show_buttons_pref(&mut self, show: bool) {
        self.settings.player_preferences.capture.show_buttons = show;
    }

    pub(crate) const fn apply_repeat_default_pref(&mut self, repeat: RepeatMode) {
        self.settings.player_preferences.playback.repeat = repeat;
    }

    pub(crate) const fn apply_exact_seek_pref(&mut self, exact: bool) {
        self.settings.player_preferences.playback.exact_seek = exact;
    }

    pub(crate) fn apply_seek_step_pref(&mut self, secs: u32) {
        self.settings.player_preferences.playback.seek_step_secs = sanitize_seek_step_secs(secs);
    }

    pub(crate) fn apply_catalog_filters(&mut self, filters: &CatalogFilters) {
        self.settings.catalog_filters = filters.normalized();
    }

    pub(crate) fn apply_filter_preset(&mut self, name: &str, filters: CatalogFilters) -> bool {
        upsert_filter_preset(&mut self.settings.filter_presets, name, filters)
    }

    pub(crate) fn cycle_text_scale_pref(&mut self) {
        self.settings.accessibility.cycle_text_scale();
    }

    pub(crate) const fn toggle_high_contrast_pref(&mut self) {
        self.settings.accessibility.toggle_high_contrast();
    }

    pub(crate) const fn cycle_reduce_motion_pref(&mut self) {
        self.settings.accessibility.cycle_reduce_motion();
    }

    pub(crate) fn begin_shortcut_capture(&mut self, action: ShortcutAction) {
        self.shortcuts_editing.begin_capture(action);
    }

    pub(crate) fn cancel_shortcut_capture(&mut self) {
        self.shortcuts_editing.cancel_capture();
    }

    pub(crate) fn apply_shortcut_chord(&mut self, chord: KeyChord) {
        self.shortcuts_editing
            .apply_chord(&mut self.settings.shortcuts, chord);
    }

    pub(crate) fn unbind_shortcut(&mut self, action: ShortcutAction) {
        self.shortcuts_editing
            .unbind(&mut self.settings.shortcuts, action);
    }

    pub(crate) fn reset_shortcut(&mut self, action: ShortcutAction) {
        self.shortcuts_editing
            .reset_action(&mut self.settings.shortcuts, action);
    }

    pub(crate) fn cycle_shortcut_preset(&mut self) {
        self.shortcuts_editing
            .cycle_preset(&mut self.settings.shortcuts);
    }

    pub(crate) fn reset_all_shortcuts(&mut self) {
        self.shortcuts_editing
            .reset_all(&mut self.settings.shortcuts);
    }
}

pub(crate) const fn store_audio_track_pref(settings: &mut UserSettings, index: usize) {
    settings.audio_track = Some(index);
}

pub(crate) const fn store_volume_ceiling_pref(settings: &mut UserSettings, percent: u32) {
    settings.player_preferences.audio.volume_ceiling_percent = sanitize_volume_ceiling(percent);
}

pub(crate) const fn store_replay_gain_pref(settings: &mut UserSettings, mode: ReplayGainMode) {
    settings.player_preferences.audio.replay_gain = mode;
}

pub(crate) const fn store_audio_channel_layout_pref(
    settings: &mut UserSettings,
    layout: AudioChannelLayout,
) {
    settings.player_preferences.audio.channel_layout = layout;
}

pub(crate) const fn store_audio_passthrough_pref(
    settings: &mut UserSettings,
    mode: AudioPassthrough,
) {
    settings.player_preferences.audio.passthrough = mode;
}

pub(crate) fn store_audio_output_device_pref(
    settings: &mut UserSettings,
    selection: &AudioOutputDeviceSelection,
) {
    settings.player_preferences.audio.output_device = selection.sanitized();
}

pub(crate) fn store_audio_effects_pref(settings: &mut UserSettings, effects: AudioEffects) {
    settings.player_preferences.audio_effects = effects.sanitized();
}

pub(crate) fn store_subtitle_style_pref(settings: &mut UserSettings, style: SubtitleStyle) {
    let style = style.sanitized();
    settings.subtitle_size = style.size_percent;
    settings.player_preferences.subtitle_style = style;
}

pub(crate) fn store_subtitle_size_pref(settings: &mut UserSettings, size: u32) {
    let size = settings_service::sanitize_subtitle_size(size);
    let mut style = settings.player_preferences.subtitle_style.sanitized();
    style.size_percent = size;
    store_subtitle_style_pref(settings, style);
}

pub(crate) fn store_subtitle_delay_pref(settings: &mut UserSettings, delay: f64) {
    settings.subtitle_delay_secs = settings_service::sanitize_subtitle_delay_secs(delay);
}

#[cfg(test)]
mod tests;
