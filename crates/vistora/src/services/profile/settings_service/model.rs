use super::super::super::catalog_service::{CatalogFilters, FilterPreset, sanitize_filter_presets};
use super::super::super::error::{Result, ServiceError};
use super::super::super::playback::bookmarks::BookmarkStore;
use super::super::super::playback::player_accessibility::AccessibilitySettings;
use super::super::super::playback::player_keymap::ShortcutSettings;
use super::super::super::playback::sleep_timer::SleepTimerAction;
use super::super::super::playback_decision::PlaybackMode;
use super::super::super::player_preferences::PlayerPreferences;
use super::sanitize::{
    DEFAULT_ARTWORK_CACHE_CAP_MIB, DEFAULT_AUTOPLAY_COUNTDOWN_SECS, normalized_optional,
    sanitize_artwork_cache_cap_mib, sanitize_autoplay_countdown_secs, sanitize_playback_speed,
    sanitize_player_volume, sanitize_subtitle_delay_secs, sanitize_subtitle_size,
    valid_quality_cap,
};
use playr::backend::download::{DiscoveryMode, SeedingPolicy};
use playr::backend::history;
use playr::backend::media::Height;

#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent persisted toggles (embedded mirror, legacy safe_filter, autoplay, muted, hash_duplicates)"
)]
pub(crate) struct UserSettings {
    pub player: String,
    pub quality_cap: Option<u32>,
    pub subtitle_lang: Option<String>,
    pub library_dirs: Vec<String>,
    pub ytdlp_bin: Option<String>,
    pub tmdb_api_key: Option<String>,
    pub opensubtitles_api_key: Option<String>,
    pub vpn_iface: Option<String>,
    pub allow_torrents_without_vpn: bool,
    pub playback_mode: PlaybackMode,
    pub embedded_player: bool,
    pub safe_filter: bool,
    pub autoplay_next_episode: bool,
    pub autoplay_countdown_secs: u32,
    pub profile: String,
    pub playback_speed: f32,
    pub player_volume: f32,
    pub player_muted: bool,
    pub audio_track: Option<usize>,
    pub subtitle_size: u32,
    pub subtitle_delay_secs: f64,
    pub player_preferences: PlayerPreferences,
    pub sleep_timer_action: SleepTimerAction,
    pub bookmarks: BookmarkStore,
    pub catalog_filters: CatalogFilters,
    pub filter_presets: Vec<FilterPreset>,
    pub hash_duplicates: bool,
    pub artwork_cache_cap_mib: u32,
    pub shortcuts: ShortcutSettings,
    pub accessibility: AccessibilitySettings,
    pub torrent_discovery: DiscoveryMode,
    pub seeding_policy: SeedingPolicy,
    pub download_limit_bps: u32,
    pub upload_limit_bps: u32,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            player: "vlc".to_string(),
            quality_cap: None,
            subtitle_lang: None,
            library_dirs: Vec::new(),
            ytdlp_bin: None,
            tmdb_api_key: None,
            opensubtitles_api_key: None,
            vpn_iface: None,
            allow_torrents_without_vpn: false,
            playback_mode: PlaybackMode::default(),
            embedded_player: true,
            safe_filter: true,
            autoplay_next_episode: false,
            autoplay_countdown_secs: DEFAULT_AUTOPLAY_COUNTDOWN_SECS,
            profile: String::new(),
            playback_speed: 1.0,
            player_volume: 1.0,
            player_muted: false,
            audio_track: None,
            subtitle_size: 100,
            subtitle_delay_secs: 0.0,
            player_preferences: PlayerPreferences::default(),
            sleep_timer_action: SleepTimerAction::Pause,
            bookmarks: BookmarkStore::default(),
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            hash_duplicates: false,
            artwork_cache_cap_mib: DEFAULT_ARTWORK_CACHE_CAP_MIB,
            shortcuts: ShortcutSettings::default(),
            accessibility: AccessibilitySettings::default(),
            torrent_discovery: DiscoveryMode::Public,
            seeding_policy: SeedingPolicy::Ask,
            download_limit_bps: 0,
            upload_limit_bps: 0,
        }
    }
}

impl UserSettings {
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self {
            player: self.player.trim().to_string(),
            quality_cap: self.quality_cap,
            subtitle_lang: normalized_optional(self.subtitle_lang.as_ref()),
            library_dirs: self
                .library_dirs
                .iter()
                .map(|dir| dir.trim())
                .filter(|dir| !dir.is_empty())
                .map(ToString::to_string)
                .collect(),
            ytdlp_bin: normalized_optional(self.ytdlp_bin.as_ref()),
            tmdb_api_key: normalized_optional(self.tmdb_api_key.as_ref()),
            opensubtitles_api_key: normalized_optional(self.opensubtitles_api_key.as_ref()),
            vpn_iface: normalized_optional(self.vpn_iface.as_ref()),
            allow_torrents_without_vpn: self.allow_torrents_without_vpn,
            playback_mode: self.playback_mode,
            embedded_player: self.playback_mode != PlaybackMode::AlwaysExternal,
            safe_filter: self.safe_filter,
            autoplay_next_episode: self.autoplay_next_episode,
            autoplay_countdown_secs: sanitize_autoplay_countdown_secs(self.autoplay_countdown_secs),
            profile: history::parse_profile_value(Some(&self.profile)).unwrap_or_default(),
            playback_speed: sanitize_playback_speed(self.playback_speed),
            player_volume: sanitize_player_volume(self.player_volume),
            player_muted: self.player_muted,
            audio_track: self.audio_track,
            subtitle_size: sanitize_subtitle_size(self.subtitle_size),
            subtitle_delay_secs: sanitize_subtitle_delay_secs(self.subtitle_delay_secs),
            player_preferences: self.player_preferences.sanitized(),
            sleep_timer_action: self.sleep_timer_action,
            bookmarks: self.bookmarks.sanitized(),
            catalog_filters: self.catalog_filters.normalized(),
            filter_presets: sanitize_filter_presets(&self.filter_presets),
            hash_duplicates: self.hash_duplicates,
            artwork_cache_cap_mib: sanitize_artwork_cache_cap_mib(self.artwork_cache_cap_mib),
            shortcuts: self.shortcuts.sanitized(),
            accessibility: self.accessibility.sanitized(),
            torrent_discovery: self.torrent_discovery,
            seeding_policy: self.seeding_policy,
            download_limit_bps: playr::backend::download::sanitize_rate_limit_bps(
                self.download_limit_bps,
            ),
            upload_limit_bps: playr::backend::download::sanitize_rate_limit_bps(
                self.upload_limit_bps,
            ),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.player.trim().is_empty() {
            return Err(ServiceError::Validation(
                "player must not be empty".to_string(),
            ));
        }
        if let Some(pixels) = self.quality_cap
            && valid_quality_cap(pixels).is_none()
        {
            return Err(ServiceError::Validation(format!(
                "quality_cap must be within {}..={} vertical pixels (got {pixels})",
                Height::MIN,
                Height::MAX
            )));
        }
        let profile = self.profile.trim();
        if !profile.is_empty() && !history::valid_profile_slug(profile) {
            return Err(ServiceError::Validation(format!(
                "profile must be empty or a valid slug (lowercase letters, digits, dashes; got {:?})",
                self.profile
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
