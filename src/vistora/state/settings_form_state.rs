//! Settings form state (issue #84 slices 7/17/25/30: extracted
//! from `VistoraView`; entity read/write + save stays on the
//! shell in app.rs).

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::super::pages::settings::StorageConfirm;
use super::super::services::catalog_service::{CatalogFilters, upsert_filter_preset};
use super::super::services::settings_service::{self, UserSettings};

/// Settings-form state (issue #84 slice 7: extracted
/// verbatim from VistoraView; GPUI-spawning settings
/// save/storage methods stay on the shell for now).
#[derive(Debug)]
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
    /// Tracked scroll handle for the `page-scroll` container
    /// (issue #80 B7f; #84: moved from a standalone `VistoraView`
    /// field — the Settings page it anchors into is this form).
    pub(crate) page_scroll: gpui_kit::ScrollHandle,
}

/// Trimmed settings-form field strings, bundled so [`SettingsFormState::collect_form`]
/// stays within the argument budget.
pub(crate) struct SettingsFormFields<'a> {
    /// Player command line.
    pub(crate) player: &'a str,
    /// Subtitle language preference.
    pub(crate) subtitle: &'a str,
    /// Semicolon-separated library folders.
    pub(crate) library_raw: &'a str,
    /// yt-dlp binary override.
    pub(crate) ytdlp: &'a str,
    /// TMDB API key.
    pub(crate) tmdb: &'a str,
    /// VPN interface override.
    pub(crate) vpn: &'a str,
    /// Artwork-cache cap (MiB) field.
    pub(crate) artwork_cap_raw: &'a str,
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
    pub(crate) fn collect_form(&self, fields: &SettingsFormFields<'_>) -> (UserSettings, bool) {
        let player = fields.player;
        let subtitle = fields.subtitle;
        let library_raw = fields.library_raw;
        let ytdlp = fields.ytdlp;
        let tmdb = fields.tmdb;
        let vpn = fields.vpn;
        let artwork_cap_raw = fields.artwork_cap_raw;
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
        result: &super::super::services::error::Result<String>,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "vistora-tests")]
    use super::super::super::services::playback_decision::PlaybackMode;

    /// Build a `SettingsFormState` with dummy input entities in a
    /// headless GPUI window (the eight `Entity<InputState>` fields
    /// cannot be constructed without a context; same harness shape
    /// as `explore_state_fixture`). The eight entities are distinct
    /// so `seed_pairs` entity identity is observable by index.
    /// Gated on `vistora-tests`, which enables gpui-kit's
    /// `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn settings_form_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::SettingsFormState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some((
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                ));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (
            settings_player,
            settings_subtitle,
            settings_library,
            settings_ytdlp,
            settings_tmdb,
            settings_vpn,
            settings_artwork_cap,
            settings_backup_path,
        ) = created.expect("window builder ran");
        super::SettingsFormState {
            settings: super::UserSettings {
                player: "mpv".to_string(),
                subtitle_lang: None,
                library_dirs: vec!["/a".to_string(), "/b".to_string()],
                ytdlp_bin: Some("yt-dlp".to_string()),
                tmdb_api_key: None,
                vpn_iface: Some("wg0".to_string()),
                artwork_cache_cap_mib: 256,
                ..super::UserSettings::default()
            },
            settings_player,
            settings_subtitle,
            settings_library,
            settings_ytdlp,
            settings_tmdb,
            settings_vpn,
            settings_artwork_cap,
            settings_backup_path,
            storage_confirm: None,
            storage_message: None,
            page_scroll: gpui_kit::ScrollHandle::new(),
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_collect_form_maps_field_strings(cx: &mut gpui_kit::TestAppContext) {
        let state = settings_form_state_fixture(cx);

        let (settings, cap_invalid) = state.collect_form(&SettingsFormFields {
            player: "mpv --fs",
            subtitle: "en",
            library_raw: "a; ;b ;",
            ytdlp: "yt-dlp",
            tmdb: "",
            vpn: "wg0",
            artwork_cap_raw: "1024",
        });

        assert!(!cap_invalid, "a numeric cap parses cleanly");
        assert_eq!(settings.player, "mpv --fs", "player comes from the field");
        assert_eq!(
            settings.subtitle_lang.as_deref(),
            Some("en"),
            "a present subtitle language maps to Some"
        );
        assert_eq!(
            settings.library_dirs,
            vec!["a".to_string(), "b".to_string()],
            "blank library entries are dropped, order kept"
        );
        assert_eq!(
            settings.ytdlp_bin.as_deref(),
            Some("yt-dlp"),
            "a present yt-dlp override maps to Some"
        );
        assert_eq!(
            settings.tmdb_api_key, None,
            "an empty TMDB key maps to None"
        );
        assert_eq!(
            settings.vpn_iface.as_deref(),
            Some("wg0"),
            "a present VPN iface maps to Some"
        );
        assert_eq!(
            settings.artwork_cache_cap_mib, 1024,
            "a valid cap is taken from the field"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_collect_form_preserves_in_memory_fields(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);
        state.settings.quality_cap = Some(720);
        state.settings.playback_mode = PlaybackMode::AlwaysExternal;
        state.settings.profile = "kids".to_string();
        state.settings.playback_speed = 2.0;
        state.settings.player_volume = 0.5;
        state.settings.player_muted = true;
        state.settings.autoplay_next_episode = true;
        state.settings.autoplay_countdown_secs = 5;
        state.settings.audio_track = Some(2);
        state.settings.subtitle_size = 150;
        state.settings.subtitle_delay_secs = 1.5;
        state.settings.catalog_filters = super::CatalogFilters {
            genres: vec!["Drama".to_string()],
            min_rating: Some(7.0),
            ..super::CatalogFilters::default()
        };
        state.settings.hash_duplicates = true;
        let filters_before = state.settings.catalog_filters.clone();

        let (settings, cap_invalid) = state.collect_form(&SettingsFormFields {
            player: "mpv",
            subtitle: "",
            library_raw: "",
            ytdlp: "",
            tmdb: "",
            vpn: "",
            artwork_cap_raw: "256",
        });

        assert!(!cap_invalid, "a numeric cap parses cleanly");
        assert_eq!(
            settings.quality_cap,
            Some(720),
            "the cycled quality cap is preserved"
        );
        assert_eq!(
            settings.playback_mode,
            PlaybackMode::AlwaysExternal,
            "the playback mode is preserved"
        );
        assert!(
            !settings.embedded_player,
            "normalized derives embedded_player from the mode"
        );
        assert!(settings.safe_filter, "safe_filter always saves true");
        assert_eq!(settings.profile, "kids", "the active profile is preserved");
        assert_eq!(
            settings.playback_speed, 2.0,
            "the in-memory speed is preserved"
        );
        assert_eq!(
            settings.player_volume, 0.5,
            "the in-memory volume is preserved"
        );
        assert!(
            settings.player_muted,
            "the in-memory muted flag is preserved"
        );
        assert!(
            settings.autoplay_next_episode,
            "the autoplay-next toggle is preserved"
        );
        assert_eq!(
            settings.autoplay_countdown_secs, 5,
            "the autoplay countdown is preserved"
        );
        assert_eq!(
            settings.audio_track,
            Some(2),
            "the preferred audio track is preserved"
        );
        assert_eq!(
            settings.subtitle_size, 150,
            "the preferred subtitle size is preserved"
        );
        assert_eq!(
            settings.subtitle_delay_secs, 1.5,
            "the preferred subtitle delay is preserved"
        );
        assert_eq!(
            settings.catalog_filters, filters_before,
            "the in-memory filter set is preserved"
        );
        assert_eq!(
            settings.filter_presets, state.settings.filter_presets,
            "the in-memory filter presets are preserved"
        );
        assert!(settings.hash_duplicates, "the hashing opt-in is preserved");
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_collect_form_empty_optionals_invalid_cap_and_normalized(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);
        state.settings.playback_speed = 99.0;
        state.settings.subtitle_size = 10;

        let (settings, cap_invalid) = state.collect_form(&SettingsFormFields {
            player: "mpv",
            subtitle: "",
            library_raw: "",
            ytdlp: "",
            tmdb: "",
            vpn: "",
            artwork_cap_raw: "abc",
        });

        assert!(cap_invalid, "a non-numeric cap is reported invalid");
        assert_eq!(
            settings.artwork_cache_cap_mib, 256,
            "an unparseable cap keeps the current value"
        );
        assert_eq!(settings.subtitle_lang, None, "empty subtitle maps to None");
        assert_eq!(settings.ytdlp_bin, None, "empty yt-dlp maps to None");
        assert_eq!(settings.tmdb_api_key, None, "empty TMDB key maps to None");
        assert_eq!(settings.vpn_iface, None, "empty VPN iface maps to None");
        assert!(
            settings.library_dirs.is_empty(),
            "an empty library field yields no dirs"
        );
        assert_eq!(
            settings.playback_speed, 4.0,
            "normalized clamps the preserved speed to the bridge range"
        );
        assert_eq!(
            settings.subtitle_size, 50,
            "normalized clamps the preserved subtitle size to the bridge range"
        );

        let (settings, cap_invalid) = state.collect_form(&SettingsFormFields {
            player: "mpv",
            subtitle: "",
            library_raw: "",
            ytdlp: "",
            tmdb: "",
            vpn: "",
            artwork_cap_raw: "1",
        });
        assert!(!cap_invalid, "a numeric cap parses cleanly");
        assert_eq!(
            settings.artwork_cache_cap_mib, 16,
            "a valid cap is sanitized up to the minimum"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_seed_pairs_values_and_entities_in_order(cx: &mut gpui_kit::TestAppContext) {
        let state = settings_form_state_fixture(cx);

        let pairs = state.seed_pairs();

        assert_eq!(pairs.len(), 7, "seven form fields are seeded");
        assert_eq!(pairs[0].1, "mpv", "player seeds first");
        assert_eq!(pairs[1].1, "", "a missing subtitle language seeds empty");
        assert_eq!(pairs[2].1, "/a; /b", "library dirs join with '; '");
        assert_eq!(pairs[3].1, "yt-dlp", "the yt-dlp override seeds");
        assert_eq!(pairs[4].1, "", "a missing TMDB key seeds empty");
        assert_eq!(pairs[5].1, "wg0", "the VPN iface seeds");
        assert_eq!(pairs[6].1, "256", "the artwork cap seeds as its decimal");
        assert_eq!(pairs[0].0, state.settings_player, "pair 0 targets player");
        assert_eq!(
            pairs[1].0, state.settings_subtitle,
            "pair 1 targets subtitle"
        );
        assert_eq!(pairs[2].0, state.settings_library, "pair 2 targets library");
        assert_eq!(pairs[3].0, state.settings_ytdlp, "pair 3 targets yt-dlp");
        assert_eq!(pairs[4].0, state.settings_tmdb, "pair 4 targets TMDB");
        assert_eq!(pairs[5].0, state.settings_vpn, "pair 5 targets VPN");
        assert_eq!(
            pairs[6].0, state.settings_artwork_cap,
            "pair 6 targets the artwork cap"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_begin_confirm_sets_confirm_and_clears_message(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);
        state.storage_message = Some("stale".to_string());

        state.begin_confirm(StorageConfirm::ClearArtwork);

        assert_eq!(
            state.storage_confirm,
            Some(StorageConfirm::ClearArtwork),
            "begin_confirm records the pending confirmation"
        );
        assert!(
            state.storage_message.is_none(),
            "begin_confirm clears the stale message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_cancel_confirm_clears_confirm_and_keeps_message(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);
        state.storage_confirm = Some(StorageConfirm::ClearArtwork);
        state.storage_message = Some("keep".to_string());

        state.cancel_confirm();

        assert!(
            state.storage_confirm.is_none(),
            "cancel_confirm clears the pending confirmation"
        );
        assert_eq!(
            state.storage_message.as_deref(),
            Some("keep"),
            "cancel_confirm leaves the message untouched"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_begin_storage_op_clears_confirm_and_sets_working_message(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);
        state.storage_confirm = Some(StorageConfirm::ClearArtwork);
        state.storage_message = Some("stale".to_string());

        state.begin_storage_op();

        assert!(
            state.storage_confirm.is_none(),
            "begin_storage_op clears the pending confirmation"
        );
        assert_eq!(
            state.storage_message.as_deref(),
            Some("Working…"),
            "begin_storage_op posts the working message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_apply_storage_result_ok_sets_message_and_true(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);

        let succeeded = state.apply_storage_result(&Ok("done".to_string()));

        assert!(succeeded, "an Ok result reports success");
        assert_eq!(
            state.storage_message.as_deref(),
            Some("done"),
            "an Ok result posts its message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_storage_apply_storage_result_err_sets_failure_message_and_false(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = settings_form_state_fixture(cx);

        let succeeded = state.apply_storage_result(&Err(
            crate::vistora::services::error::ServiceError::External("boom".to_string()),
        ));

        assert!(!succeeded, "an Err result reports failure");
        assert_eq!(
            state.storage_message.as_deref(),
            Some("Storage operation failed: boom"),
            "an Err result posts the failure line"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_volume_muted_sanitizes_and_sets_muted(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);

        state.apply_volume_muted(2.0, true);
        assert_eq!(
            state.settings.player_volume, 1.0,
            "volume above 1.0 clamps to 1.0"
        );
        assert!(state.settings.player_muted, "muted is stored verbatim");

        state.apply_volume_muted(f32::NAN, false);
        assert_eq!(
            state.settings.player_volume, 1.0,
            "non-finite volume falls back to the 1.0 default"
        );
        assert!(!state.settings.player_muted, "unmuted is stored verbatim");

        state.apply_volume_muted(-1.0, false);
        assert_eq!(
            state.settings.player_volume, 0.0,
            "negative volume clamps to 0.0"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_playback_speed_sanitizes(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);

        state.apply_playback_speed(99.0);
        assert_eq!(
            state.settings.playback_speed, 4.0,
            "speed above the bridge range clamps to 4.0"
        );
        state.apply_playback_speed(0.0);
        assert_eq!(
            state.settings.playback_speed, 0.25,
            "speed below the bridge range clamps to 0.25"
        );
        state.apply_playback_speed(f32::NAN);
        assert_eq!(
            state.settings.playback_speed, 1.0,
            "non-finite speed falls back to the 1.0 default"
        );
        state.apply_playback_speed(1.5);
        assert_eq!(
            state.settings.playback_speed, 1.5,
            "an in-range speed is stored verbatim"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_subtitle_and_audio_prefs_store_sanitized(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);

        state.apply_subtitle_size_pref(999);
        assert_eq!(
            state.settings.subtitle_size, 300,
            "subtitle size clamps to the 300 ceiling"
        );
        state.apply_subtitle_size_pref(10);
        assert_eq!(
            state.settings.subtitle_size, 50,
            "subtitle size clamps to the 50 floor"
        );

        state.apply_subtitle_delay_pref(0.26);
        assert_eq!(
            state.settings.subtitle_delay_secs, 0.5,
            "subtitle delay snaps to the 0.5s grid"
        );
        state.apply_subtitle_delay_pref(-99.0);
        assert_eq!(
            state.settings.subtitle_delay_secs, -10.0,
            "subtitle delay clamps to -10.0"
        );

        state.apply_audio_track_pref(2);
        assert_eq!(
            state.settings.audio_track,
            Some(2),
            "the chosen audio track index is stored"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_catalog_filters_normalizes(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);
        let filters = super::CatalogFilters {
            genres: vec![
                " Drama ".to_string(),
                " ".to_string(),
                "drama".to_string(),
                "Comedy".to_string(),
            ],
            min_rating: Some(99.0),
            min_seeds: -5,
            query: " dark ".to_string(),
            ..super::CatalogFilters::default()
        };

        state.apply_catalog_filters(&filters);

        assert_eq!(
            state.settings.catalog_filters.genres,
            ["Drama".to_string(), "Comedy".to_string()],
            "genres are trimmed, blank-dropped, and case-insensitively deduped"
        );
        assert_eq!(
            state.settings.catalog_filters.min_rating,
            Some(10.0),
            "min_rating clamps to 10.0"
        );
        assert_eq!(
            state.settings.catalog_filters.min_seeds, 0,
            "a negative min_seeds floor raises to 0"
        );
        assert_eq!(
            state.settings.catalog_filters.query, " dark ",
            "the query is preserved verbatim by normalization"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn settings_apply_filter_preset_upserts_and_reports_change(cx: &mut gpui_kit::TestAppContext) {
        let mut state = settings_form_state_fixture(cx);
        let drama = super::CatalogFilters {
            genres: vec![" Drama ".to_string()],
            ..super::CatalogFilters::default()
        };

        assert!(
            state.apply_filter_preset("  Movie Night ", drama),
            "a new preset reports a change"
        );
        assert_eq!(
            state.settings.filter_presets.len(),
            1,
            "the new preset is stored"
        );
        assert_eq!(
            state.settings.filter_presets[0].name, "Movie Night",
            "the preset name is trimmed"
        );
        assert_eq!(
            state.settings.filter_presets[0].filters.genres,
            ["Drama".to_string()],
            "the preset filters are normalized on save"
        );

        let comedy = super::CatalogFilters {
            genres: vec!["Comedy".to_string()],
            ..super::CatalogFilters::default()
        };
        assert!(
            state.apply_filter_preset("movie night", comedy.clone()),
            "re-saving under a differently cased same name reports a change"
        );
        assert_eq!(
            state.settings.filter_presets.len(),
            1,
            "a case-insensitive duplicate replaces, latest casing wins"
        );
        assert_eq!(
            state.settings.filter_presets[0].name, "movie night",
            "the latest casing is kept"
        );

        assert!(
            !state.apply_filter_preset("movie night", comedy),
            "re-saving the identical preset reports no change"
        );
        assert!(
            !state.apply_filter_preset("   ", super::CatalogFilters::default()),
            "a blank name changes nothing"
        );
        assert_eq!(
            state.settings.filter_presets.len(),
            1,
            "blank and unchanged saves leave the list alone"
        );
    }

    #[test]
    fn player_change_store_helpers_sanitize_into_settings() {
        use crate::vistora::services::settings_service::UserSettings;
        let mut settings = UserSettings::default();
        store_audio_track_pref(&mut settings, 4);
        assert_eq!(settings.audio_track, Some(4));
        store_subtitle_size_pref(&mut settings, 0);
        assert_eq!(settings.subtitle_size, 50);
        store_subtitle_size_pref(&mut settings, 999);
        assert_eq!(settings.subtitle_size, 300);
        store_subtitle_delay_pref(&mut settings, 0.26);
        assert_eq!(settings.subtitle_delay_secs, 0.5);
        store_subtitle_delay_pref(&mut settings, f64::INFINITY);
        assert_eq!(settings.subtitle_delay_secs, 0.0);
        store_subtitle_delay_pref(&mut settings, -99.0);
        assert_eq!(settings.subtitle_delay_secs, -10.0);
    }
}
