use super::info::TrackId;
use super::state::PlayerUiState;
use crate::services::settings_service::sanitize_subtitle_delay_secs;

pub(crate) use crate::services::playback::capture::{CapturePreferences, ScreenshotFormat};
pub(crate) use crate::services::playback::player_preferences::{
    AspectRatio, AudioEffects, CropPreset, DeinterlaceMode, Equalizer, FlipMode, PlaybackExtras,
    PlayerPreferences, RepeatMode, Rotation, SubtitleStyle, VideoAdjustments, ZoomMode,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PlayerSessionOverrides {
    pub(crate) video: Option<VideoAdjustments>,
    pub(crate) subtitle_style: Option<SubtitleStyle>,
    pub(crate) subtitle_offset_secs: Option<f64>,
    pub(crate) secondary_subtitle_track: Option<TrackId>,
    pub(crate) audio_effects: Option<AudioEffects>,
    pub(crate) playback: Option<PlaybackExtras>,
}

impl PlayerSessionOverrides {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            video: self.video.as_ref().map(VideoAdjustments::sanitized),
            subtitle_style: self.subtitle_style.as_ref().map(SubtitleStyle::sanitized),
            subtitle_offset_secs: self.subtitle_offset_secs.map(sanitize_subtitle_delay_secs),
            secondary_subtitle_track: self.secondary_subtitle_track,
            audio_effects: self.audio_effects.as_ref().map(AudioEffects::sanitized),
            playback: self.playback.as_ref().map(PlaybackExtras::sanitized),
        }
    }

    pub(crate) fn resolved(&self, defaults: &PlayerPreferences) -> PlayerPreferences {
        let defaults = defaults.sanitized();
        let overrides = self.sanitized();
        PlayerPreferences {
            video: overrides.video.unwrap_or(defaults.video),
            subtitle_style: overrides.subtitle_style.unwrap_or(defaults.subtitle_style),
            audio: defaults.audio,
            audio_effects: overrides.audio_effects.unwrap_or(defaults.audio_effects),
            playback: overrides.playback.unwrap_or(defaults.playback),
            capture: defaults.capture,
        }
    }
}

impl PlayerUiState {
    pub(crate) fn effective_subtitle_style(&self) -> SubtitleStyle {
        self.effective_preferences().subtitle_style
    }

    pub(crate) fn set_session_subtitle_style(&mut self, style: SubtitleStyle) -> SubtitleStyle {
        let style = style.sanitized();
        self.subtitle_size_percent = style.size_percent;
        self.session_overrides.subtitle_style = Some(style.clone());
        style
    }

    pub(crate) fn reset_session_subtitle_style(&mut self) -> SubtitleStyle {
        self.session_overrides.subtitle_style = None;
        let style = self.preferences.subtitle_style.sanitized();
        self.subtitle_size_percent = style.size_percent;
        style
    }

    pub(crate) fn set_session_subtitle_offset(&mut self, secs: f64) -> f64 {
        let next = sanitize_subtitle_delay_secs(secs);
        self.subtitle_offset_secs = next;
        self.session_overrides.subtitle_offset_secs = Some(next);
        next
    }

    pub(crate) fn effective_subtitle_offset_secs(&self) -> f64 {
        sanitize_subtitle_delay_secs(
            self.session_overrides
                .subtitle_offset_secs
                .unwrap_or(self.subtitle_offset_secs),
        )
    }

    pub(crate) fn effective_video_adjustments(&self) -> VideoAdjustments {
        self.effective_preferences().video
    }

    pub(crate) fn set_session_video_adjustments(
        &mut self,
        adjustments: VideoAdjustments,
    ) -> VideoAdjustments {
        let adjustments = adjustments.sanitized();
        self.session_overrides.video = Some(adjustments.clone());
        adjustments
    }

    pub(crate) fn reset_session_video_adjustments(&mut self) -> VideoAdjustments {
        let mut neutral = self.effective_video_adjustments();
        neutral.reset();
        self.session_overrides.video = Some(neutral.clone());
        neutral
    }

    pub(crate) fn effective_audio_effects(&self) -> AudioEffects {
        self.effective_preferences().audio_effects
    }

    pub(crate) fn set_session_audio_effects(&mut self, effects: AudioEffects) -> AudioEffects {
        let effects = effects.sanitized();
        self.session_overrides.audio_effects = Some(effects.clone());
        effects
    }

    pub(crate) fn reset_session_audio_effects(&mut self) -> AudioEffects {
        let mut neutral = self.effective_audio_effects();
        neutral.reset();
        self.session_overrides.audio_effects = Some(neutral.clone());
        neutral
    }

    pub(crate) fn effective_playback_extras(&self) -> PlaybackExtras {
        self.effective_preferences().playback
    }

    pub(crate) fn seek_mode(&self) -> super::SeekMode {
        if self.effective_playback_extras().exact_seek {
            super::SeekMode::Exact
        } else {
            super::SeekMode::Keyframe
        }
    }

    pub(crate) fn seek_step_secs(&self) -> f64 {
        f64::from(self.effective_playback_extras().seek_step_secs)
    }

    pub(crate) fn repeat_file_enabled(&self) -> bool {
        self.effective_playback_extras().repeat == RepeatMode::File
    }

    pub(crate) fn set_session_repeat_file(&mut self, enabled: bool) -> bool {
        let mut extras = self.effective_playback_extras();
        extras.repeat = if enabled {
            RepeatMode::File
        } else {
            RepeatMode::Off
        };
        let extras = extras.sanitized();
        self.session_overrides.playback = Some(extras);
        enabled
    }

    pub(crate) fn toggle_session_repeat_file(&mut self) -> bool {
        let next = !self.repeat_file_enabled();
        self.set_session_repeat_file(next)
    }

    pub(crate) fn open_goto_time(&mut self) {
        self.goto_time_open = true;
        self.goto_time_draft.clear();
        self.goto_time_error = None;
    }

    pub(crate) fn close_goto_time(&mut self) {
        self.goto_time_open = false;
        self.goto_time_draft.clear();
        self.goto_time_error = None;
    }

    pub(crate) fn submit_goto_time(&mut self) -> Result<f64, super::GoToTimeError> {
        match super::parse_go_to_time(&self.goto_time_draft, self.duration_secs) {
            Ok(target) => {
                self.close_goto_time();
                Ok(target)
            }
            Err(error) => {
                self.goto_time_error = Some(error.message().to_string());
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::player_ui_state::SubtitlePosition;

    #[test]
    fn video_session_overrides_resolve_sanitize_and_reset_to_neutral() {
        let defaults = PlayerPreferences {
            video: VideoAdjustments {
                aspect: AspectRatio::Wide21x9,
                brightness: 0.25,
                ..VideoAdjustments::default()
            },
            ..PlayerPreferences::default()
        };
        let mut state = PlayerUiState {
            preferences: defaults,
            ..PlayerUiState::default()
        };
        assert_eq!(
            state.effective_video_adjustments().aspect,
            AspectRatio::Wide21x9,
            "persisted defaults seed the effective video adjustments"
        );
        let changed = state.set_session_video_adjustments(VideoAdjustments {
            flip: FlipMode::Both,
            pan_x: 9.0,
            custom_filters: "  hflip\r\nvflip ".to_string(),
            ..VideoAdjustments::default()
        });
        assert_eq!(changed.pan_x, 1.0, "session adjustments are sanitized");
        assert_eq!(changed.custom_filters, "hflip vflip");
        assert_eq!(state.session_overrides.video, Some(changed.clone()));
        assert_eq!(state.effective_video_adjustments(), changed);

        let reset = state.reset_session_video_adjustments();
        assert_eq!(
            reset,
            VideoAdjustments::default(),
            "reset all returns neutral values"
        );
        assert_eq!(state.effective_video_adjustments(), reset);
        assert_eq!(state.session_overrides.video, Some(reset));
    }

    #[test]
    fn resolved_uses_defaults_until_session_overrides_are_set() {
        let defaults = PlayerPreferences {
            video: VideoAdjustments {
                brightness: 0.25,
                ..VideoAdjustments::default()
            },
            subtitle_style: SubtitleStyle {
                size_percent: 125,
                ..SubtitleStyle::default()
            },
            ..PlayerPreferences::default()
        };
        let mut overrides = PlayerSessionOverrides::default();
        let effective = overrides.resolved(&defaults);
        assert_eq!(effective.video.brightness, 0.25);
        assert_eq!(effective.subtitle_style.size_percent, 125);

        overrides.video = Some(VideoAdjustments {
            brightness: 0.75,
            ..VideoAdjustments::default()
        });
        overrides.subtitle_offset_secs = Some(99.0);
        overrides.secondary_subtitle_track = Some(TrackId(9));
        let effective = overrides.resolved(&defaults);
        assert_eq!(effective.video.brightness, 0.75);
        assert_eq!(effective.video.contrast, 1.0);
        assert_eq!(effective.subtitle_style.size_percent, 125);
        assert_eq!(overrides.secondary_subtitle_track, Some(TrackId(9)));
        assert_eq!(
            overrides.sanitized().subtitle_offset_secs,
            Some(10.0),
            "session offsets snap and clamp at the state boundary"
        );
    }

    #[test]
    fn session_subtitle_style_override_mirrors_size_and_resets_to_defaults() {
        let mut state = PlayerUiState {
            preferences: PlayerPreferences {
                subtitle_style: SubtitleStyle {
                    size_percent: 125,
                    position: SubtitlePosition::LowerThird,
                    ..SubtitleStyle::default()
                },
                ..PlayerPreferences::default()
            },
            subtitle_size_percent: 125,
            ..PlayerUiState::default()
        };
        assert_eq!(
            state.effective_subtitle_style().position,
            SubtitlePosition::LowerThird
        );
        let changed = state.set_session_subtitle_style(SubtitleStyle {
            size_percent: 250,
            outline_px: 99.0,
            position: SubtitlePosition::Top,
            ..SubtitleStyle::default()
        });
        assert_eq!(changed.size_percent, 250);
        assert_eq!(changed.outline_px, 8.0, "session style is sanitized");
        assert_eq!(
            state.subtitle_size_percent, 250,
            "legacy subtitle size mirrors the effective style"
        );
        assert_eq!(
            state.session_overrides.subtitle_style,
            Some(changed.clone())
        );
        assert_eq!(state.effective_subtitle_style(), changed);
        assert_eq!(state.effective_preferences().subtitle_style, changed);

        let reset = state.reset_session_subtitle_style();
        assert_eq!(
            reset,
            SubtitleStyle {
                size_percent: 125,
                position: SubtitlePosition::LowerThird,
                ..SubtitleStyle::default()
            },
            "reset returns to persisted defaults, not built-in defaults"
        );
        assert_eq!(state.subtitle_size_percent, 125);
        assert_eq!(state.session_overrides.subtitle_style, None);
        assert_eq!(state.effective_subtitle_style(), reset);
    }

    #[test]
    fn session_subtitle_offset_snaps_to_tenths_and_tracks_override() {
        let mut state = PlayerUiState {
            subtitle_offset_secs: 1.25,
            ..PlayerUiState::default()
        };
        assert_eq!(state.effective_subtitle_offset_secs(), 1.3);
        let next = state.set_session_subtitle_offset(0.26);
        assert_eq!(next, 0.3);
        assert_eq!(state.subtitle_offset_secs, 0.3);
        assert_eq!(state.session_overrides.subtitle_offset_secs, Some(0.3));
        assert_eq!(state.effective_subtitle_offset_secs(), 0.3);
        state.session_overrides.subtitle_offset_secs = Some(99.0);
        assert_eq!(
            state.effective_subtitle_offset_secs(),
            10.0,
            "session override is clamped on read"
        );
        state.session_overrides.subtitle_offset_secs = None;
        assert_eq!(state.effective_subtitle_offset_secs(), 0.3);
    }
}
