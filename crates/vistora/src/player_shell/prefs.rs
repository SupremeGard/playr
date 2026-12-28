use super::super::state::player_ui_state::{
    AudioChannelLayout, AudioEffects, AudioOutputDeviceSelection, AudioPassthrough,
    AudioPreferences, ReplayGainMode, SubtitleStyle, TrackId, TrackKind, VideoAdjustments,
    next_audio_channel_layout, next_audio_delay, next_audio_passthrough, next_audio_track,
    next_replay_gain_mode, next_subtitle_offset, next_subtitle_size, next_volume_ceiling,
};
use super::PlayerShellState;

pub(crate) fn seeded_audio_track(preferred: Option<usize>, count: i32) -> Option<usize> {
    let preferred = preferred?;
    let count = usize::try_from(count).ok()?;
    (preferred < count).then_some(preferred)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AudioSeed {
    Pending,
    Applied(usize),
    Cleared,
}

impl PlayerShellState {
    pub(crate) const fn prefs_apply_pending(&self) -> bool {
        self.player_prefs_apply_stage == 1
    }

    pub(crate) const fn mark_prefs_applied(&mut self) {
        self.player_prefs_apply_stage = 2;
    }

    pub(crate) const fn clear_prefs_stage_after_snapshot(&mut self, prefs_just_applied: bool) {
        if self.player_prefs_apply_stage == 2 && !prefs_just_applied {
            self.player_prefs_apply_stage = 0;
        }
    }

    pub(crate) fn consume_audio_seed(
        &mut self,
        count: Option<i32>,
        configured: Option<usize>,
    ) -> AudioSeed {
        if !self.player_audio_track_seed_pending {
            return AudioSeed::Pending;
        }
        let Some(count) = count.filter(|c| *c > 0) else {
            return AudioSeed::Pending;
        };
        self.player_audio_track_seed_pending = false;
        seeded_audio_track(configured, count).map_or(AudioSeed::Cleared, AudioSeed::Applied)
    }

    pub(crate) const fn toggle_subtitles(&mut self) -> bool {
        let enabled = !self.ui.subtitles_enabled;
        self.ui.subtitles_enabled = enabled;
        self.player_subtitle_explicit = true;
        enabled
    }

    pub(crate) fn adjust_subtitle_offset(&mut self, delta: f64) -> f64 {
        let next = next_subtitle_offset(self.ui.subtitle_offset_secs, delta);
        let next = self.ui.set_session_subtitle_offset(next);
        self.player_subtitle_explicit = true;
        next
    }

    pub(crate) fn cycle_subtitle_size(&mut self) -> u32 {
        let mut style = self.ui.effective_subtitle_style();
        style.size_percent = next_subtitle_size(style.size_percent);
        let style = self.ui.set_session_subtitle_style(style);
        self.player_subtitle_explicit = true;
        style.size_percent
    }

    pub(crate) fn mutate_subtitle_style(
        &mut self,
        mutate: impl FnOnce(&mut SubtitleStyle),
    ) -> SubtitleStyle {
        let mut style = self.ui.effective_subtitle_style();
        mutate(&mut style);
        let style = self.ui.set_session_subtitle_style(style);
        self.player_subtitle_explicit = true;
        style
    }

    pub(crate) fn reset_subtitle_style(&mut self) -> SubtitleStyle {
        let style = self.ui.reset_session_subtitle_style();
        self.player_subtitle_explicit = true;
        style
    }

    pub(crate) fn mutate_video_adjustments(
        &mut self,
        mutate: impl FnOnce(&mut VideoAdjustments),
    ) -> VideoAdjustments {
        let mut adjustments = self.ui.effective_video_adjustments();
        mutate(&mut adjustments);
        let adjustments = self.ui.set_session_video_adjustments(adjustments);
        self.ui.video_note = None;
        adjustments
    }

    pub(crate) fn set_video_custom_filters(&mut self, filters: String) -> VideoAdjustments {
        let mut adjustments = self.ui.effective_video_adjustments();
        adjustments.custom_filters = filters;
        let adjustments = self.ui.set_session_video_adjustments(adjustments);
        self.ui
            .video_filter_draft
            .clone_from(&adjustments.custom_filters);
        self.ui.video_note = None;
        adjustments
    }

    pub(crate) fn reset_video_adjustments(&mut self) -> VideoAdjustments {
        self.ui.video_filter_draft.clear();
        self.ui.video_note = None;
        self.ui.reset_session_video_adjustments()
    }

    pub(crate) fn mutate_audio_effects(
        &mut self,
        mutate: impl FnOnce(&mut AudioEffects),
    ) -> AudioEffects {
        let mut effects = self.ui.effective_audio_effects();
        mutate(&mut effects);
        let effects = self.ui.set_session_audio_effects(effects);
        self.ui.audio_effects_note = None;
        effects
    }

    pub(crate) fn reset_audio_effects(&mut self) -> AudioEffects {
        self.ui.audio_effects_note = None;
        self.ui.audio_filter_draft.clear();
        self.ui.audio_preset_name_draft.clear();
        self.ui.reset_session_audio_effects()
    }

    pub(crate) const fn select_secondary_subtitle_track(
        &mut self,
        track_id: Option<TrackId>,
    ) -> bool {
        self.ui.secondary_subtitle_track = track_id;
        self.ui.session_overrides.secondary_subtitle_track = track_id;
        let enabled = track_id.is_some();
        if enabled {
            self.ui.subtitles_enabled = true;
            self.player_subtitle_explicit = true;
        }
        enabled
    }

    pub(crate) fn cycle_speed(&mut self) -> f32 {
        let range = self.backend.capabilities().speed_range();
        let next = super::super::state::player_ui_state::next_speed_in_range(self.ui.speed, range);
        self.ui.speed = next;
        self.player_rate = next;
        next
    }

    pub(crate) fn toggle_repeat_file(&mut self) -> bool {
        self.ui.toggle_session_repeat_file()
    }

    pub(crate) fn cycle_audio_track(&mut self) -> Option<usize> {
        let index = next_audio_track(self.ui.audio_track_count, self.ui.audio_active)?;
        self.ui.audio_active = Some(index);
        self.player_audio_track_seed_pending = false;
        Some(index)
    }

    pub(crate) fn select_audio_track(&mut self, index: usize) -> bool {
        let count = self
            .ui
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Audio)
            .count();
        if index >= count {
            return false;
        }
        self.ui.audio_active = Some(index);
        for (track_index, track) in self
            .ui
            .tracks
            .iter_mut()
            .filter(|track| track.kind == TrackKind::Audio)
            .enumerate()
        {
            track.selected = track_index == index;
        }
        self.player_audio_track_seed_pending = false;
        self.ui.audio_note = None;
        true
    }

    pub(crate) fn adjust_audio_delay(&mut self, delta: f64) -> f64 {
        let next = next_audio_delay(self.ui.audio_delay_secs, delta);
        self.ui.audio_delay_secs = next;
        self.ui.audio_note = None;
        next
    }

    fn mutate_audio_preferences(
        &mut self,
        mutate: impl FnOnce(&mut AudioPreferences),
    ) -> AudioPreferences {
        let mut prefs = self.ui.effective_audio_preferences().sanitized();
        mutate(&mut prefs);
        let prefs = prefs.sanitized();
        self.ui.preferences.audio = prefs.clone();
        self.ui.audio_note = None;
        prefs
    }

    pub(crate) fn cycle_volume_ceiling(&mut self) -> u32 {
        let next =
            next_volume_ceiling(self.ui.effective_audio_preferences().volume_ceiling_percent);
        self.mutate_audio_preferences(|prefs| prefs.volume_ceiling_percent = next)
            .volume_ceiling_percent
    }

    pub(crate) fn cycle_replay_gain(&mut self) -> ReplayGainMode {
        let next = next_replay_gain_mode(self.ui.effective_audio_preferences().replay_gain);
        self.mutate_audio_preferences(|prefs| prefs.replay_gain = next)
            .replay_gain
    }

    pub(crate) fn cycle_audio_channels(&mut self) -> AudioChannelLayout {
        let next = next_audio_channel_layout(self.ui.effective_audio_preferences().channel_layout);
        self.mutate_audio_preferences(|prefs| prefs.channel_layout = next)
            .channel_layout
    }

    pub(crate) fn cycle_audio_passthrough(&mut self) -> AudioPassthrough {
        let next = next_audio_passthrough(self.ui.effective_audio_preferences().passthrough);
        self.mutate_audio_preferences(|prefs| prefs.passthrough = next)
            .passthrough
    }

    pub(crate) fn set_audio_output_device(
        &mut self,
        selection: AudioOutputDeviceSelection,
    ) -> AudioOutputDeviceSelection {
        self.mutate_audio_preferences(|prefs| prefs.output_device = selection)
            .output_device
    }

    pub(crate) fn select_subtitle_track(&mut self, track_id: Option<TrackId>) -> bool {
        let enabled = track_id.is_some();
        self.ui.subtitles_enabled = enabled;
        self.ui.selected_subtitle_track = track_id;
        let mut selected_language = None;
        for track in &mut self.ui.tracks {
            if track.kind != TrackKind::Subtitle {
                continue;
            }
            let selected = track_id == Some(track.id);
            track.selected = selected;
            if selected {
                selected_language.clone_from(&track.language);
            }
        }
        if let Some(language) = selected_language {
            self.player_subtitle_lang = Some(language);
        }
        self.player_subtitle_explicit = true;
        enabled
    }

    pub(crate) fn ensure_subtitle_track_selected(&mut self) -> Option<TrackId> {
        if self.ui.selected_subtitle_track.is_some() {
            return None;
        }
        let track = self
            .ui
            .tracks
            .iter()
            .find(|track| track.kind == TrackKind::Subtitle)?;
        let track_id = track.id;
        let language = track.language.clone();
        for candidate in &mut self.ui.tracks {
            if candidate.kind == TrackKind::Subtitle {
                candidate.selected = candidate.id == track_id;
            }
        }
        self.ui.selected_subtitle_track = Some(track_id);
        if language.is_some() {
            self.player_subtitle_lang = language;
        }
        Some(track_id)
    }
}

#[cfg(test)]
mod tests {
    use super::super::PlayerUiState;
    use super::super::player_shell_state_fixture;
    use super::*;
    #[test]
    fn player_ctl_toggle_subtitles_flips_and_marks_explicit() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            subtitles_enabled: true,
            ..PlayerUiState::default()
        };
        assert!(!ctl.toggle_subtitles());
        assert!(!ctl.ui.subtitles_enabled);
        assert!(ctl.player_subtitle_explicit);
        assert!(ctl.toggle_subtitles());
        assert!(ctl.ui.subtitles_enabled);
        assert!(ctl.player_subtitle_explicit);
    }

    #[test]
    fn player_ctl_video_mutations_use_session_overrides_and_reset_neutral() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            preferences: crate::state::player_ui_state::PlayerPreferences {
                video: VideoAdjustments {
                    brightness: 0.25,
                    ..VideoAdjustments::default()
                },
                ..Default::default()
            },
            video_note: Some("old note".to_string()),
            ..PlayerUiState::default()
        };
        let adjusted = ctl.mutate_video_adjustments(|video| {
            video.zoom = crate::state::player_ui_state::ZoomMode::Double;
            video.pan_x = 9.0;
        });
        assert_eq!(adjusted.brightness, 0.25, "persisted default survives");
        assert_eq!(
            adjusted.zoom,
            crate::state::player_ui_state::ZoomMode::Double
        );
        assert_eq!(adjusted.pan_x, 1.0, "mutations are sanitized");
        assert_eq!(ctl.ui.session_overrides.video, Some(adjusted.clone()));
        assert_eq!(ctl.ui.video_note, None);

        ctl.ui.video_filter_draft = "hflip".to_string();
        let filtered = ctl.set_video_custom_filters("hflip".to_string());
        assert_eq!(filtered.custom_filters, "hflip");
        assert_eq!(ctl.ui.video_filter_draft, "hflip");

        let reset = ctl.reset_video_adjustments();
        assert_eq!(reset, VideoAdjustments::default());
        assert_eq!(ctl.ui.effective_video_adjustments(), reset);
        assert_eq!(ctl.ui.video_filter_draft, "");
        assert_eq!(ctl.ui.video_note, None);
    }

    #[test]
    fn player_ctl_style_mutations_stay_in_session_overrides_and_reset() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            subtitle_size_percent: 125,
            preferences: crate::state::player_ui_state::PlayerPreferences {
                subtitle_style: crate::state::player_ui_state::SubtitleStyle {
                    size_percent: 125,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..PlayerUiState::default()
        };
        let style = ctl.mutate_subtitle_style(|style| {
            style.text_color = crate::state::player_ui_state::RgbaColor {
                r: 255,
                g: 230,
                b: 120,
                a: 255,
            };
            style.outline_px = 99.0;
        });
        assert_eq!(style.outline_px, 8.0, "mutated style is sanitized");
        assert_eq!(
            style.size_percent, 125,
            "size survives unrelated style changes"
        );
        assert_eq!(
            ctl.ui.session_overrides.subtitle_style.as_ref(),
            Some(&style)
        );
        assert!(ctl.player_subtitle_explicit);

        let reset = ctl.reset_subtitle_style();
        assert_eq!(reset, ctl.ui.preferences.subtitle_style);
        assert_eq!(ctl.ui.session_overrides.subtitle_style, None);
        assert_eq!(ctl.ui.subtitle_size_percent, 125);
    }

    #[test]
    fn player_ctl_select_secondary_subtitle_enables_subtitles_and_clears() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            subtitles_enabled: false,
            subtitle_available: true,
            ..PlayerUiState::default()
        };
        assert!(ctl.select_secondary_subtitle_track(Some(TrackId(7))));
        assert_eq!(ctl.ui.secondary_subtitle_track, Some(TrackId(7)));
        assert_eq!(
            ctl.ui.session_overrides.secondary_subtitle_track,
            Some(TrackId(7))
        );
        assert!(
            ctl.ui.subtitles_enabled,
            "selecting a second subtitle track turns subtitles on"
        );
        assert!(ctl.player_subtitle_explicit);

        assert!(!ctl.select_secondary_subtitle_track(None));
        assert_eq!(ctl.ui.secondary_subtitle_track, None);
        assert_eq!(ctl.ui.session_overrides.secondary_subtitle_track, None);
        assert!(
            ctl.ui.subtitles_enabled,
            "clearing the second track leaves primary subtitles visible"
        );
    }

    #[test]
    fn player_ctl_adjust_subtitle_offset_clamps_via_oracle_and_marks_explicit() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            subtitle_offset_secs: 9.5,
            ..PlayerUiState::default()
        };
        let expected = super::next_subtitle_offset(9.5, 5.0);
        assert_eq!(ctl.adjust_subtitle_offset(5.0), expected);
        assert_eq!(ctl.ui.subtitle_offset_secs, expected);
        assert_eq!(ctl.ui.subtitle_offset_secs, 10.0);
        assert!(ctl.player_subtitle_explicit);
    }

    #[test]
    fn player_ctl_cycle_subtitle_size_advances_and_marks_explicit() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            subtitle_size_percent: 100,
            ..PlayerUiState::default()
        };
        assert_eq!(ctl.cycle_subtitle_size(), 125);
        assert_eq!(ctl.ui.subtitle_size_percent, 125);
        assert!(ctl.player_subtitle_explicit);
    }

    #[test]
    fn player_ctl_cycle_speed_sets_ui_and_ctl_rate_equal() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            speed: 1.0,
            ..PlayerUiState::default()
        };
        let next = ctl.cycle_speed();
        assert_eq!(next, 1.25);
        assert_eq!(ctl.ui.speed, next);
        assert_eq!(ctl.player_rate, next);
    }

    #[test]
    fn player_ctl_select_subtitle_track_updates_active_state_and_language() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            subtitles_enabled: false,
            tracks: vec![
                crate::state::player_ui_state::PlayerTrack {
                    id: TrackId(4),
                    kind: TrackKind::Subtitle,
                    language: Some("eng".to_string()),
                    ..crate::state::player_ui_state::PlayerTrack::default()
                },
                crate::state::player_ui_state::PlayerTrack {
                    id: TrackId(7),
                    kind: TrackKind::Subtitle,
                    language: Some("fr".to_string()),
                    ..crate::state::player_ui_state::PlayerTrack::default()
                },
            ],
            ..PlayerUiState::default()
        };
        assert!(ctl.select_subtitle_track(Some(TrackId(7))));
        assert!(ctl.ui.subtitles_enabled);
        assert_eq!(ctl.ui.selected_subtitle_track, Some(TrackId(7)));
        assert_eq!(ctl.player_subtitle_lang.as_deref(), Some("fr"));
        assert!(ctl.player_subtitle_explicit);
        assert!(ctl.ui.tracks[1].selected);
        assert!(!ctl.ui.tracks[0].selected);

        assert!(!ctl.select_subtitle_track(None));
        assert!(!ctl.ui.subtitles_enabled);
        assert_eq!(ctl.ui.selected_subtitle_track, None);
        assert!(ctl.ui.tracks.iter().all(|track| !track.selected));
        assert_eq!(
            ctl.player_subtitle_lang.as_deref(),
            Some("fr"),
            "turning subtitles off keeps the remembered track language"
        );
    }

    #[test]
    fn ensure_subtitle_track_selected_picks_first_when_no_active_track() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            tracks: vec![
                crate::state::player_ui_state::PlayerTrack {
                    id: TrackId(4),
                    kind: TrackKind::Subtitle,
                    language: Some("eng".to_string()),
                    ..crate::state::player_ui_state::PlayerTrack::default()
                },
                crate::state::player_ui_state::PlayerTrack {
                    id: TrackId(7),
                    kind: TrackKind::Subtitle,
                    language: Some("fr".to_string()),
                    ..crate::state::player_ui_state::PlayerTrack::default()
                },
            ],
            ..PlayerUiState::default()
        };
        assert_eq!(ctl.ensure_subtitle_track_selected(), Some(TrackId(4)));
        assert_eq!(ctl.ui.selected_subtitle_track, Some(TrackId(4)));
        assert!(ctl.ui.tracks[0].selected);
        assert!(!ctl.ui.tracks[1].selected);
        assert_eq!(
            ctl.ensure_subtitle_track_selected(),
            None,
            "existing active track is kept"
        );

        ctl.ui.selected_subtitle_track = Some(TrackId(9));
        assert_eq!(
            ctl.ensure_subtitle_track_selected(),
            None,
            "an explicit active id is not replaced even when absent from tracks"
        );
    }

    #[test]
    fn player_ctl_cycle_audio_track_noop_without_tracks_and_advances_with_them() {
        let mut ctl = player_shell_state_fixture();
        ctl.player_audio_track_seed_pending = true;
        ctl.ui = PlayerUiState {
            audio_track_count: -1,
            audio_active: None,
            ..PlayerUiState::default()
        };
        assert_eq!(ctl.cycle_audio_track(), None);
        assert_eq!(ctl.ui.audio_active, None);
        assert!(ctl.player_audio_track_seed_pending);
        ctl.ui.audio_track_count = 0;
        assert_eq!(ctl.cycle_audio_track(), None);
        assert_eq!(ctl.ui.audio_active, None);
        assert!(ctl.player_audio_track_seed_pending);
        ctl.ui.audio_track_count = 3;
        ctl.ui.audio_active = Some(0);
        assert_eq!(ctl.cycle_audio_track(), Some(1));
        assert_eq!(ctl.ui.audio_active, Some(1));
        assert!(!ctl.player_audio_track_seed_pending);
    }

    #[test]
    fn player_shell_state_prefs_stage_helpers_follow_stage_transitions() {
        let mut state = player_shell_state_fixture();
        assert!(!state.prefs_apply_pending(), "stage 0: nothing pending");
        assert_eq!(state.player_prefs_apply_stage, 0);

        state.player_prefs_apply_stage = 1;
        assert!(state.prefs_apply_pending());

        state.mark_prefs_applied();
        assert_eq!(state.player_prefs_apply_stage, 2);
        assert!(!state.prefs_apply_pending());

        state.clear_prefs_stage_after_snapshot(true);
        assert_eq!(
            state.player_prefs_apply_stage, 2,
            "just-applied keeps stage"
        );

        state.clear_prefs_stage_after_snapshot(false);
        assert_eq!(
            state.player_prefs_apply_stage, 0,
            "next snapshot clears stage"
        );
    }

    #[test]
    fn player_shell_state_consume_audio_seed_pending_applied_and_cleared() {
        let mut state = player_shell_state_fixture();
        assert_eq!(
            state.consume_audio_seed(Some(3), Some(1)),
            super::AudioSeed::Pending
        );

        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(None, Some(1)),
            super::AudioSeed::Pending
        );
        assert!(state.player_audio_track_seed_pending);
        assert_eq!(
            state.consume_audio_seed(Some(-1), Some(1)),
            super::AudioSeed::Pending
        );
        assert!(
            state.player_audio_track_seed_pending,
            "unknown count keeps the seed pending"
        );

        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(Some(3), Some(1)),
            super::AudioSeed::Applied(1)
        );
        assert!(!state.player_audio_track_seed_pending);

        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(Some(3), Some(5)),
            super::AudioSeed::Cleared
        );
        assert!(!state.player_audio_track_seed_pending);

        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(Some(3), None),
            super::AudioSeed::Cleared
        );
        assert!(!state.player_audio_track_seed_pending);
    }

    #[test]
    fn player_ctl_audio_settings_cycle_sanitize_select_and_delay_resets() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            audio_track_count: 2,
            audio_active: Some(0),
            tracks: vec![
                crate::state::player_ui_state::PlayerTrack {
                    id: TrackId(1),
                    kind: TrackKind::Audio,
                    selected: true,
                    ..crate::state::player_ui_state::PlayerTrack::default()
                },
                crate::state::player_ui_state::PlayerTrack {
                    id: TrackId(2),
                    kind: TrackKind::Audio,
                    ..crate::state::player_ui_state::PlayerTrack::default()
                },
            ],
            ..PlayerUiState::default()
        };
        assert_eq!(ctl.cycle_volume_ceiling(), 150);
        assert_eq!(
            ctl.ui.preferences.audio.volume_ceiling_percent, 150,
            "player ceiling changes update persisted defaults"
        );
        assert_eq!(ctl.cycle_volume_ceiling(), 200);
        assert_eq!(ctl.cycle_volume_ceiling(), 100);
        assert_eq!(
            ctl.cycle_replay_gain(),
            crate::state::player_ui_state::ReplayGainMode::Track
        );
        assert_eq!(
            ctl.cycle_audio_channels(),
            crate::state::player_ui_state::AudioChannelLayout::Mono
        );
        assert_eq!(
            ctl.cycle_audio_passthrough(),
            crate::state::player_ui_state::AudioPassthrough::Ac3
        );
        assert_eq!(
            ctl.set_audio_output_device(AudioOutputDeviceSelection::Named("  auto ".to_string())),
            AudioOutputDeviceSelection::Auto
        );
        assert_eq!(
            ctl.set_audio_output_device(AudioOutputDeviceSelection::Named(" pulse ".to_string())),
            AudioOutputDeviceSelection::Named("pulse".to_string())
        );
        assert_eq!(
            ctl.ui.preferences.audio.output_device,
            AudioOutputDeviceSelection::Named("pulse".to_string())
        );

        assert_eq!(ctl.adjust_audio_delay(0.05), 0.05);
        assert_eq!(ctl.adjust_audio_delay(99.0), 10.0);
        assert_eq!(ctl.adjust_audio_delay(-99.0), -10.0);
        assert_eq!(ctl.ui.audio_delay_secs, -10.0);

        assert!(ctl.select_audio_track(1));
        assert_eq!(ctl.ui.audio_active, Some(1));
        assert!(!ctl.ui.tracks[0].selected);
        assert!(ctl.ui.tracks[1].selected);
        assert!(!ctl.select_audio_track(2));
        assert_eq!(ctl.ui.audio_active, Some(1));
        ctl.ui.tracks.clear();
        ctl.ui.audio_track_count = 3;
        assert!(
            !ctl.select_audio_track(0),
            "selection requires an actual audio track row"
        );
        assert_eq!(ctl.ui.audio_active, Some(1));

        ctl.ui.audio_delay_secs = 1.25;
        let _ = ctl.reset_session(1.0);
        assert_eq!(
            ctl.ui.audio_delay_secs, 0.0,
            "new sessions reset the per-video audio delay"
        );
        assert_eq!(
            ctl.ui.preferences.audio,
            crate::state::player_ui_state::AudioPreferences::default()
        );
    }

    #[test]
    fn seeded_audio_track_applies_only_when_reported_track_exists() {
        assert_eq!(seeded_audio_track(Some(1), 3), Some(1));
        assert_eq!(seeded_audio_track(Some(0), 1), Some(0));
        assert_eq!(seeded_audio_track(Some(5), 3), None);
        assert_eq!(seeded_audio_track(None, 3), None);
        assert_eq!(seeded_audio_track(Some(0), -1), None);
        assert_eq!(seeded_audio_track(Some(0), 0), None);
        assert_eq!(seeded_audio_track(Some(0), -2), None);
    }

    #[test]
    fn toggle_repeat_file_and_reset_clear_transport_runtime_state() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            preferences: crate::state::player_ui_state::PlayerPreferences {
                playback: crate::state::player_ui_state::PlaybackExtras {
                    repeat: crate::state::player_ui_state::RepeatMode::File,
                    exact_seek: true,
                    seek_step_secs: 15,
                },
                ..Default::default()
            },
            ..PlayerUiState::new("Reset")
        };
        assert!(ctl.ui.repeat_file_enabled());
        assert!(!ctl.toggle_repeat_file());
        assert_eq!(
            ctl.ui.effective_playback_extras().repeat,
            crate::state::player_ui_state::RepeatMode::Off
        );
        assert!(ctl.toggle_repeat_file());

        ctl.ui.set_feedback("Playback speed 2x");
        ctl.ui.open_goto_time();
        ctl.ui.goto_time_draft = "1:23".to_string();
        let partial = ctl.player_wheel.push(30.0, 10.0);
        assert_eq!((partial.seek_steps, partial.volume_steps), (0, 0));
        let generation = ctl.player_feedback_generation;

        let _ = ctl.reset_session(1.0);
        assert_eq!(ctl.ui.feedback, None);
        assert!(!ctl.ui.goto_time_open);
        assert_eq!(ctl.ui.goto_time_draft, "");
        assert!(ctl.player_feedback_generation > generation);
        let after_reset = ctl.player_wheel.push(18.0, 14.0);
        assert_eq!(
            (after_reset.seek_steps, after_reset.volume_steps),
            (0, 0),
            "wheel accumulator resets with the session"
        );
        let next = ctl.player_wheel.push(30.0, 10.0);
        assert_eq!((next.seek_steps, next.volume_steps), (1, 1));
    }
}
