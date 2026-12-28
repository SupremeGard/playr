use super::super::observed::{
    TrackSummary, parse_audio_device_list, parse_chapters, parse_tracks, summarize_track_list,
};
use super::super::recording::RecordingCause;
use super::{NativeObservations, NativeSession};
use crate::state::player_ui_state::{
    AudioOutputDevice, AudioOutputDeviceSelection, ChapterUi, MediaInfo, PlayerTrack,
};

struct ObservedTracks {
    summary: TrackSummary,
    rich: Option<Vec<PlayerTrack>>,
    chapters: Option<Vec<ChapterUi>>,
    media_info: Option<MediaInfo>,
}

struct ObservedAudio {
    volume: Option<f64>,
    muted: Option<bool>,
    device: Option<AudioOutputDeviceSelection>,
    devices: Option<Vec<AudioOutputDevice>>,
    volume_max: Option<f64>,
    replaygain: Option<String>,
    channels: Option<String>,
    spdif: Option<String>,
    delay_secs: Option<f64>,
}

impl NativeSession {
    pub(super) fn observe_state(&mut self) -> NativeObservations {
        if self.file_loaded
            && self.properties.eof_reached == Some(true)
            && self.recording.is_active()
        {
            self.stop_active_recording(RecordingCause::StreamEnd, None);
        }
        let position = self.properties.time_pos.filter(|value| value.is_finite());
        let duration = self.properties.duration.filter(|value| value.is_finite());
        let paused = self.properties.pause;
        let paused_for_cache = self.properties.paused_for_cache.unwrap_or(false);
        let video_width = self.properties.width.filter(|value| value.is_finite());
        let observed_tracks = self.observe_tracks();
        let audio = self.observe_audio();
        let file_loaded = self.file_loaded;
        let subtitle_count = if file_loaded {
            observed_tracks.summary.subtitle_count
        } else {
            -1
        };
        let subtitle_active = if file_loaded {
            observed_tracks.summary.subtitle_active
        } else {
            None
        };
        let subtitle_visible = if file_loaded {
            self.properties.sub_visibility
        } else {
            None
        };
        let secondary_subtitle_id = if file_loaded {
            self.properties.secondary_sid
        } else {
            None
        };
        if file_loaded {
            if let Some(ended) = self.properties.eof_reached {
                self.ended = ended;
            }
        } else {
            self.ended = false;
        }
        let speed = self.properties.speed.filter(|value| value.is_finite());
        let error = self.fatal.get().or_else(|| self.load_error.clone());
        NativeObservations {
            source_token: self.source_token,
            file_loaded,
            position,
            duration,
            paused,
            paused_for_cache,
            video_width,
            video_tracks: observed_tracks.summary.video_count,
            audio_count: observed_tracks.summary.audio_count,
            audio_active: observed_tracks.summary.audio_active,
            subtitle_count,
            subtitle_active,
            secondary_subtitle_id,
            subtitle_visible,
            volume: audio.volume,
            volume_ceiling_percent: self.volume_ceiling_percent,
            muted: audio.muted,
            audio_device: audio.device,
            audio_devices: audio.devices,
            volume_max: audio.volume_max,
            replaygain: audio.replaygain,
            audio_channels: audio.channels,
            audio_spdif: audio.spdif,
            audio_delay_secs: audio.delay_secs,
            ended: self.ended,
            speed,
            error,
            tracks: observed_tracks.rich,
            chapters: observed_tracks.chapters,
            media_info: observed_tracks.media_info,
            recording: self.recording.snapshot(),
        }
    }

    fn observe_tracks(&self) -> ObservedTracks {
        let track_list = self.properties.track_list.as_ref();
        let aid = self.properties.aid;
        let sid = self.properties.sid;
        let summary = summarize_track_list(track_list, aid, sid);
        let rich = if self.file_loaded {
            self.properties
                .track_list
                .as_ref()
                .map(|node| parse_tracks(Some(node), self.properties.vid, aid, sid))
        } else {
            None
        };
        let chapters = if self.file_loaded {
            self.properties
                .chapter_list
                .as_ref()
                .map(|node| parse_chapters(Some(node)))
        } else {
            None
        };
        let media_info = if self.file_loaded {
            let observed_tracks = rich.as_deref().unwrap_or(&[]);
            Some(self.properties.media_info(observed_tracks))
        } else {
            None
        };
        ObservedTracks {
            summary,
            rich,
            chapters,
            media_info,
        }
    }

    fn observe_audio(&self) -> ObservedAudio {
        ObservedAudio {
            volume: self.properties.volume.filter(|value| value.is_finite()),
            muted: self.properties.mute,
            device: self.properties.audio_device.clone(),
            devices: parse_audio_device_list(self.properties.audio_device_list.as_ref()),
            volume_max: self.properties.volume_max.filter(|value| value.is_finite()),
            replaygain: self.properties.replaygain.clone(),
            channels: self.properties.audio_channels.clone(),
            spdif: self
                .properties
                .audio_spdif
                .clone()
                .filter(|value| !value.trim().is_empty()),
            delay_secs: self
                .properties
                .audio_delay
                .filter(|value| value.is_finite()),
        }
    }
}
