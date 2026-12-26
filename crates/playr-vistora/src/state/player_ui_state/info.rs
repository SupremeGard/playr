use serde::{Deserialize, Serialize};

const MAX_TRACK_TEXT_CHARS: usize = 512;
const MAX_SHORT_TEXT_CHARS: usize = 64;
const MAX_DIMENSION: u32 = 65_535;

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(transparent)]
pub(crate) struct TrackId(pub(crate) i64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TrackKind {
    Video,
    Audio,
    Subtitle,
    #[default]
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PlayerTrack {
    pub(crate) id: TrackId,
    pub(crate) kind: TrackKind,
    pub(crate) title: Option<String>,
    pub(crate) language: Option<String>,
    pub(crate) codec: Option<String>,
    pub(crate) external_path: Option<String>,
    pub(crate) rotation: Option<i32>,
    pub(crate) width: Option<u32>,
    pub(crate) height: Option<u32>,
    pub(crate) albumart: bool,
    pub(crate) selected: bool,
}

impl PlayerTrack {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            id: self.id,
            kind: self.kind,
            title: clean_optional_text(self.title.as_deref(), MAX_TRACK_TEXT_CHARS),
            language: clean_optional_text(self.language.as_deref(), MAX_SHORT_TEXT_CHARS),
            codec: clean_optional_text(self.codec.as_deref(), MAX_SHORT_TEXT_CHARS),
            external_path: clean_optional_text(self.external_path.as_deref(), MAX_TRACK_TEXT_CHARS),
            rotation: self
                .rotation
                .filter(|rotation| (-360..=360).contains(rotation)),
            width: clean_dimension(self.width),
            height: clean_dimension(self.height),
            albumart: self.albumart,
            selected: self.selected,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct MediaInfo {
    pub(crate) container: Option<String>,
    pub(crate) video_codec: Option<String>,
    pub(crate) video_width: Option<u32>,
    pub(crate) video_height: Option<u32>,
    pub(crate) video_fps: Option<f64>,
    pub(crate) video_bitrate_bps: Option<u64>,
    pub(crate) video_pixel_format: Option<String>,
    pub(crate) video_color_matrix: Option<String>,
    pub(crate) video_color_transfer: Option<String>,
    pub(crate) video_color_primaries: Option<String>,
    pub(crate) video_color_range: Option<String>,
    pub(crate) video_decoder: Option<String>,
    pub(crate) audio_codec: Option<String>,
    pub(crate) audio_channels: Option<u32>,
    pub(crate) audio_sample_rate: Option<u32>,
    pub(crate) audio_bitrate_bps: Option<u64>,
    pub(crate) dropped_frames: Option<u64>,
    pub(crate) decoder_dropped_frames: Option<u64>,
    pub(crate) buffered_secs: Option<f64>,
    pub(crate) av_sync_secs: Option<f64>,
}

impl MediaInfo {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            container: clean_optional_text(self.container.as_deref(), MAX_SHORT_TEXT_CHARS),
            video_codec: clean_optional_text(self.video_codec.as_deref(), MAX_SHORT_TEXT_CHARS),
            video_width: clean_dimension(self.video_width),
            video_height: clean_dimension(self.video_height),
            video_fps: positive_finite(self.video_fps),
            video_bitrate_bps: self.video_bitrate_bps,
            video_pixel_format: clean_optional_text(
                self.video_pixel_format.as_deref(),
                MAX_SHORT_TEXT_CHARS,
            ),
            video_color_matrix: clean_optional_text(
                self.video_color_matrix.as_deref(),
                MAX_SHORT_TEXT_CHARS,
            ),
            video_color_transfer: clean_optional_text(
                self.video_color_transfer.as_deref(),
                MAX_SHORT_TEXT_CHARS,
            ),
            video_color_primaries: clean_optional_text(
                self.video_color_primaries.as_deref(),
                MAX_SHORT_TEXT_CHARS,
            ),
            video_color_range: clean_optional_text(
                self.video_color_range.as_deref(),
                MAX_SHORT_TEXT_CHARS,
            ),
            video_decoder: clean_optional_text(self.video_decoder.as_deref(), MAX_SHORT_TEXT_CHARS),
            audio_codec: clean_optional_text(self.audio_codec.as_deref(), MAX_SHORT_TEXT_CHARS),
            audio_channels: self.audio_channels.filter(|channels| *channels > 0),
            audio_sample_rate: self.audio_sample_rate.filter(|rate| *rate > 0),
            audio_bitrate_bps: self.audio_bitrate_bps,
            dropped_frames: self.dropped_frames,
            decoder_dropped_frames: self.decoder_dropped_frames,
            buffered_secs: non_negative_finite(self.buffered_secs),
            av_sync_secs: self.av_sync_secs.filter(|value| value.is_finite()),
        }
    }
}

fn clean_dimension(value: Option<u32>) -> Option<u32> {
    value.filter(|dimension| *dimension > 0 && *dimension <= MAX_DIMENSION)
}

fn clean_optional_text(value: Option<&str>, max_chars: usize) -> Option<String> {
    let text = value?
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect::<String>();
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn positive_finite(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite() && *value > 0.0)
}

fn non_negative_finite(value: Option<f64>) -> Option<f64> {
    value.filter(|value| value.is_finite() && *value >= 0.0)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn track_sanitize_trims_text_and_bounds_dimensions() {
        let track = PlayerTrack {
            id: TrackId(4),
            kind: TrackKind::Audio,
            title: Some("  Commentary\n ".to_string()),
            language: Some(" eng ".to_string()),
            codec: Some("  ac3 ".to_string()),
            external_path: Some(" /tmp/commentary.ac3 ".to_string()),
            rotation: Some(999),
            width: Some(0),
            height: Some(70_000),
            albumart: false,
            selected: true,
        }
        .sanitized();
        assert_eq!(track.title.as_deref(), Some("Commentary"));
        assert_eq!(track.language.as_deref(), Some("eng"));
        assert_eq!(track.codec.as_deref(), Some("ac3"));
        assert_eq!(track.external_path.as_deref(), Some("/tmp/commentary.ac3"));
        assert_eq!(track.rotation, None);
        assert_eq!(track.width, None);
        assert_eq!(track.height, None);
        assert!(track.selected);
    }

    #[test]
    fn media_info_roundtrips_and_sanitizes_invalid_values() {
        let info = MediaInfo {
            container: Some(" matroska,webm ".to_string()),
            video_codec: Some(" h264 ".to_string()),
            video_width: Some(1920),
            video_height: Some(1080),
            video_fps: Some(23.976),
            video_bitrate_bps: Some(8_000_000),
            video_pixel_format: Some("yuv420p".to_string()),
            video_color_matrix: Some("bt709".to_string()),
            video_color_transfer: Some("bt709".to_string()),
            video_color_primaries: Some("bt709".to_string()),
            video_color_range: Some("tv".to_string()),
            video_decoder: Some("vaapi".to_string()),
            audio_codec: Some("aac".to_string()),
            audio_channels: Some(6),
            audio_sample_rate: Some(48_000),
            audio_bitrate_bps: Some(384_000),
            dropped_frames: Some(2),
            decoder_dropped_frames: Some(1),
            buffered_secs: Some(12.5),
            av_sync_secs: Some(-0.012),
        }
        .sanitized();
        let value = serde_json::to_value(&info).expect("serialize media info");
        assert_eq!(value["container"], "matroska,webm");
        let parsed: MediaInfo = serde_json::from_value(value.clone()).expect("parse media info");
        assert_eq!(parsed, info);

        let garbage = MediaInfo {
            container: Some("\n".to_string()),
            video_width: Some(0),
            video_fps: Some(f64::NAN),
            buffered_secs: Some(-1.0),
            av_sync_secs: Some(f64::INFINITY),
            audio_channels: Some(0),
            ..MediaInfo::default()
        }
        .sanitized();
        assert_eq!(garbage.container, None);
        assert_eq!(garbage.video_width, None);
        assert_eq!(garbage.video_fps, None);
        assert_eq!(garbage.buffered_secs, None);
        assert_eq!(garbage.av_sync_secs, None);
        assert_eq!(garbage.audio_channels, None);

        let partial: MediaInfo = serde_json::from_value(json!({ "container": "mp4" }))
            .expect("partial media info uses defaults");
        assert_eq!(partial.container.as_deref(), Some("mp4"));
        assert_eq!(partial.video_codec, None);
    }
}
