use super::info::TrackId;
use crate::services::settings_service::sanitize_subtitle_delay_secs;

pub(crate) use crate::services::playback::player_preferences::{
    AudioEffects, PlaybackExtras, PlayerPreferences, SubtitleStyle, VideoAdjustments,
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
            audio_effects: overrides.audio_effects.unwrap_or(defaults.audio_effects),
            playback: overrides.playback.unwrap_or(defaults.playback),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
