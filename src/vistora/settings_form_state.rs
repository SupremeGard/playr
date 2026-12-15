//! Settings form state (issue #84 slices 7/17/25/30: extracted
//! from `VistoraView`; entity read/write + save stays on the
//! shell in app.rs).

use gpui_kit::component::input::InputState;
use gpui_kit::Entity;

use super::pages::settings::StorageConfirm;
use super::services::catalog_service::{upsert_filter_preset, CatalogFilters};
use super::services::settings_service::{self, UserSettings};

/// Settings-form state (issue #84 slice 7: extracted
/// verbatim from VistoraView; GPUI-spawning settings
/// save/storage methods stay on the shell for now).
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 7)"
)]
pub(crate) struct SettingsFormState {
    pub(crate) settings: UserSettings,
    pub(crate) settings_player: Entity<InputState>,
    pub(crate) settings_subtitle: Entity<InputState>,
    pub(crate) settings_library: Entity<InputState>,
    pub(crate) settings_ytdlp: Entity<InputState>,
    pub(crate) settings_tmdb: Entity<InputState>,
    pub(crate) settings_vpn: Entity<InputState>,
    /// Artwork-cache cap (MiB) field (issue #68), saved with the
    /// settings form.
    pub(crate) settings_artwork_cap: Entity<InputState>,
    /// Backup destination/source path field (issue #68), prefilled
    /// beside the state files; blank resolves to the default.
    pub(crate) settings_backup_path: Entity<InputState>,
    /// Pending Storage confirmation (issue #68).
    pub(crate) storage_confirm: Option<StorageConfirm>,
    /// Last storage-operation result line (issue #68).
    pub(crate) storage_message: Option<String>,
}

impl SettingsFormState {
    /// Build the settings to persist from the form field strings
    /// (issue #84 slice 17).
    ///
    /// Moved verbatim from `VistoraView::save_settings`: the string
    /// parameters replace the entity reads (the shell reads and trims
    /// each input, then passes the trimmed text here), every
    /// in-memory field the form does not edit is preserved from
    /// `self.settings`, and the result is `normalized()`. The cap
    /// parameter arrives already trimmed by the shell and is parsed
    /// as-is. Returns the normalized settings together with whether
    /// the cap failed to parse (an unparseable cap keeps the current
    /// value and is reported in the saved-status line, never silent).
    #[allow(
        clippy::too_many_arguments,
        reason = "one parameter per retained settings-form field, mirroring the shell's entity reads (issue #84 slice 17)"
    )]
    pub(crate) fn collect_form(
        &self,
        player: &str,
        subtitle: &str,
        library_raw: &str,
        ytdlp: &str,
        tmdb: &str,
        vpn: &str,
        artwork_cap_raw: &str,
    ) -> (UserSettings, bool) {
        // Issue #68: an unparseable cap keeps the current value and
        // is reported in the saved-status line below (never silent).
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
            vpn_iface: if vpn.is_empty() {
                None
            } else {
                Some(vpn.to_string())
            },
            playback_mode: self.settings.playback_mode,
            embedded_player: self.settings.embedded_player,
            // Legacy/ignored field (see settings_service): blocking is
            // always on, so saves always write `true`.
            safe_filter: true,
            // Issue #55: toggled on the settings page above (the
            // handler flips this same field); the form save writes it.
            autoplay_next_episode: self.settings.autoplay_next_episode,
            autoplay_countdown_secs: self.settings.autoplay_countdown_secs,
            // No profile switcher UI this slice: preserve the active
            // profile so a form save stays in the profile's own file.
            profile: self.settings.profile.clone(),
            // Playback prefs (issues #36/#55): speed/volume/muted are
            // changed only in the player, audio/subtitle defaults in
            // the player or the settings rows above — preserve the
            // in-memory values so a form save never silently resets
            // any of them (normalized() sanitizes on the way out).
            playback_speed: self.settings.playback_speed,
            player_volume: self.settings.player_volume,
            player_muted: self.settings.player_muted,
            audio_track: self.settings.audio_track,
            subtitle_size: self.settings.subtitle_size,
            subtitle_delay_secs: self.settings.subtitle_delay_secs,
            // Issue #61: preserve the in-memory filter set/presets so
            // a form save never silently resets them (normalized()
            // sanitizes on the way out).
            catalog_filters: self.settings.catalog_filters.clone(),
            filter_presets: self.settings.filter_presets.clone(),
            // Issue #62: preserve the in-memory hashing opt-in (the
            // Duplicates-view toggle persists it immediately; the
            // Settings row flips this same field for the next save).
            hash_duplicates: self.settings.hash_duplicates,
            // Issue #68: the cap is a form field like the others; an
            // unparseable entry keeps the current value (sanitized
            // on the way out) rather than failing the whole save.
            artwork_cache_cap_mib: cap_parsed.map_or(
                self.settings.artwork_cache_cap_mib,
                settings_service::sanitize_artwork_cache_cap_mib,
            ),
        }
        .normalized();
        (settings, cap_invalid)
    }

    /// The `(input, value)` pairs that seed the retained settings
    /// form fields from `self.settings` (issue #84 slice 17).
    ///
    /// Moved verbatim from `VistoraView::seed_settings_inputs`: the
    /// shell applies each pair with `set_value`, in this order.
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
                self.settings_vpn.clone(),
                self.settings.vpn_iface.clone().unwrap_or_default(),
            ),
            (
                self.settings_artwork_cap.clone(),
                self.settings.artwork_cache_cap_mib.to_string(),
            ),
        ]
    }

    /// Begin a pending storage confirmation and clear any stale
    /// result message (issue #84 slice 25).
    ///
    /// Moved verbatim from the `Begin*` arms of
    /// `VistoraView::handle_storage_action`.
    pub(crate) fn begin_confirm(&mut self, confirm: StorageConfirm) {
        self.storage_confirm = Some(confirm);
        self.storage_message = None;
    }

    /// Cancel any pending storage confirmation, leaving the last
    /// result message untouched (issue #84 slice 25).
    ///
    /// Moved verbatim from the `CancelConfirm` arm of
    /// `VistoraView::handle_storage_action`.
    pub(crate) const fn cancel_confirm(&mut self) {
        self.storage_confirm = None;
    }

    /// Mark a storage operation as running: clear the pending
    /// confirmation and post the working message (issue #84 slice 25).
    ///
    /// Moved verbatim from the head of
    /// `VistoraView::spawn_storage_op`.
    pub(crate) fn begin_storage_op(&mut self) {
        self.storage_confirm = None;
        self.storage_message = Some("Working…".to_string());
    }

    /// Apply a finished storage operation's result to the message
    /// and return whether it succeeded (issue #84 slice 25).
    ///
    /// Moved verbatim from the completion closure of
    /// `VistoraView::spawn_storage_op`: an `Ok` posts its message,
    /// an `Err` posts the failure line.
    pub(crate) fn apply_storage_result(
        &mut self,
        result: &super::services::error::Result<String>,
    ) -> bool {
        self.storage_message = Some(match result {
            Ok(message) => message.clone(),
            Err(error) => format!("Storage operation failed: {error}"),
        });
        result.is_ok()
    }

    /// Apply a session's volume/muted to settings (#84 slice 30),
    /// sanitizing the volume exactly as the shell's
    /// `persist_player_volume_muted` did.
    pub(crate) const fn apply_volume_muted(&mut self, volume: f32, muted: bool) {
        self.settings.player_volume = settings_service::sanitize_player_volume(volume);
        self.settings.player_muted = muted;
    }

    /// Apply a newly cycled playback speed to settings (#84 slice 30),
    /// sanitizing it exactly as `persist_playback_speed` did.
    pub(crate) const fn apply_playback_speed(&mut self, speed: f32) {
        self.settings.playback_speed = settings_service::sanitize_playback_speed(speed);
    }

    /// Store an explicit subtitle-size choice (#84 slice 30) via
    /// [`store_subtitle_size_pref`].
    pub(crate) const fn apply_subtitle_size_pref(&mut self, size: u32) {
        store_subtitle_size_pref(&mut self.settings, size);
    }

    /// Store an explicit subtitle-delay choice (#84 slice 30) via
    /// [`store_subtitle_delay_pref`].
    pub(crate) fn apply_subtitle_delay_pref(&mut self, delay: f64) {
        store_subtitle_delay_pref(&mut self.settings, delay);
    }

    /// Store an explicit audio-track choice (#84 slice 30) via
    /// [`store_audio_track_pref`].
    pub(crate) const fn apply_audio_track_pref(&mut self, index: usize) {
        store_audio_track_pref(&mut self.settings, index);
    }

    /// Store the active catalog filters (#84 slice 30), normalized
    /// exactly as `persist_catalog_filters` did.
    pub(crate) fn apply_catalog_filters(&mut self, filters: &CatalogFilters) {
        self.settings.catalog_filters = filters.normalized();
    }

    /// Save `filters` as a named preset (#84 slice 30), returning
    /// whether the preset list changed — exactly the
    /// [`upsert_filter_preset`] result the shell's
    /// `persist_filter_preset` gated its quiet save on.
    pub(crate) fn apply_filter_preset(&mut self, name: &str, filters: CatalogFilters) -> bool {
        upsert_filter_preset(&mut self.settings.filter_presets, name, filters)
    }
}

/// Store an explicit audio-cycle choice into `settings` (issue #55);
/// the caller persists immediately, mirroring `persist_playback_speed`.
pub(crate) const fn store_audio_track_pref(settings: &mut UserSettings, index: usize) {
    settings.audio_track = Some(index);
}

/// Store an explicit subtitle-size choice, sanitized (issue #55).
pub(crate) const fn store_subtitle_size_pref(settings: &mut UserSettings, size: u32) {
    settings.subtitle_size = settings_service::sanitize_subtitle_size(size);
}

/// Store an explicit subtitle-delay choice, sanitized (issue #55).
pub(crate) fn store_subtitle_delay_pref(settings: &mut UserSettings, delay: f64) {
    settings.subtitle_delay_secs = settings_service::sanitize_subtitle_delay_secs(delay);
}
