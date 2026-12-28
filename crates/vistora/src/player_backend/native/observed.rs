use std::cmp::Ordering;

use super::ffi::{Mpv, NodeValue};
use crate::state::player_ui_state::{
    AudioOutputDevice, AudioOutputDeviceSelection, ChapterUi, MediaInfo, PlayerTrack, TrackId,
    TrackKind,
};

pub(crate) const MAX_TRACKS: usize = 64;
pub(crate) const MAX_CHAPTERS: usize = 512;
pub(crate) const MAX_AUDIO_DEVICES: usize = 64;
const MAX_TRACK_COUNT: i64 = 64;

pub(crate) const OBSERVED_PROPERTIES: &[&str] = &[
    "time-pos",
    "duration",
    "pause",
    "paused-for-cache",
    "volume",
    "mute",
    "speed",
    "eof-reached",
    "sub-visibility",
    "vid",
    "aid",
    "sid",
    "secondary-sid",
    "width",
    "height",
    "track-list",
    "chapter-list",
    "file-format",
    "file-size",
    "container-fps",
    "estimated-vf-fps",
    "video-codec",
    "audio-codec",
    "video-format",
    "video-params",
    "audio-params",
    "current-tracks/video/decoder",
    "video-bitrate",
    "audio-bitrate",
    "hwdec-current",
    "avsync",
    "frame-drop-count",
    "decoder-frame-drop-count",
    "demuxer-cache-duration",
    "colormatrix",
    "colormatrix-primaries",
    "colormatrix-gamma",
    "colormatrix-input-range",
    "audio-device-list",
    "audio-device",
    "volume-max",
    "replaygain",
    "audio-channels",
    "audio-spdif",
    "audio-delay",
];

pub(crate) fn observe_properties(mpv: &Mpv) {
    for name in OBSERVED_PROPERTIES {
        if let Err(error) = mpv.observe_property_node(0, name) {
            tracing::debug!(property = %name, %error, "native property observation unavailable");
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrackSummary {
    pub(crate) video_count: i64,
    pub(crate) audio_count: i32,
    pub(crate) audio_active: Option<usize>,
    pub(crate) audio_ids: Vec<i64>,
    pub(crate) subtitle_count: i32,
    pub(crate) subtitle_active: Option<usize>,
    pub(crate) subtitle_ids: Vec<i64>,
}

pub(crate) fn summarize_track_list(
    node: Option<&NodeValue>,
    aid: Option<i64>,
    sid: Option<i64>,
) -> TrackSummary {
    let Some(NodeValue::Array(tracks)) = node else {
        return TrackSummary {
            video_count: -1,
            audio_count: -1,
            audio_active: None,
            audio_ids: Vec::new(),
            subtitle_count: -1,
            subtitle_active: None,
            subtitle_ids: Vec::new(),
        };
    };
    let mut video_count: i64 = 0;
    let mut audio_ids = Vec::new();
    let mut subtitle_ids = Vec::new();
    for track in tracks {
        let NodeValue::Map(entries) = track else {
            continue;
        };
        match map_text(entries, "type") {
            Some("video") => {
                if video_count < MAX_TRACK_COUNT {
                    video_count += 1;
                }
            }
            Some("audio") => {
                if audio_ids.len() < MAX_TRACKS
                    && let Some(id) = map_i64(entries, "id")
                {
                    audio_ids.push(id);
                }
            }
            Some("sub") => {
                if subtitle_ids.len() < MAX_TRACKS
                    && let Some(id) = map_i64(entries, "id")
                {
                    subtitle_ids.push(id);
                }
            }
            _ => {}
        }
    }
    let audio_count = i32::try_from(audio_ids.len()).unwrap_or(i32::MAX);
    let audio_active = aid.and_then(|aid| audio_ids.iter().position(|id| *id == aid));
    let subtitle_count = i32::try_from(subtitle_ids.len()).unwrap_or(i32::MAX);
    let subtitle_active = sid.and_then(|sid| subtitle_ids.iter().position(|id| *id == sid));
    TrackSummary {
        video_count,
        audio_count,
        audio_active,
        audio_ids,
        subtitle_count,
        subtitle_active,
        subtitle_ids,
    }
}

pub(crate) fn parse_tracks(
    node: Option<&NodeValue>,
    vid: Option<i64>,
    aid: Option<i64>,
    sid: Option<i64>,
) -> Vec<PlayerTrack> {
    let Some(NodeValue::Array(entries)) = node else {
        return Vec::new();
    };
    let mut tracks = Vec::new();
    let mut counts = [0_usize; 3];
    for entry in entries {
        let NodeValue::Map(fields) = entry else {
            continue;
        };
        let Some(kind) = track_kind(map_text(fields, "type")) else {
            continue;
        };
        let slot = match kind {
            TrackKind::Video => 0,
            TrackKind::Audio => 1,
            TrackKind::Subtitle => 2,
            TrackKind::Other => continue,
        };
        if counts[slot] >= MAX_TRACKS {
            continue;
        }
        let Some(id) = map_i64(fields, "id") else {
            continue;
        };
        counts[slot] += 1;
        let active = match kind {
            TrackKind::Video => vid,
            TrackKind::Audio => aid,
            TrackKind::Subtitle => sid,
            TrackKind::Other => None,
        };
        let selected = map_bool(fields, "selected").unwrap_or_else(|| active == Some(id));
        let track = PlayerTrack {
            id: TrackId(id),
            kind,
            title: map_string(fields, "title"),
            language: map_string(fields, "lang").or_else(|| map_string(fields, "language")),
            codec: map_string(fields, "codec"),
            external_path: map_string(fields, "external-filename"),
            rotation: track_rotation(fields).and_then(|value| i32::try_from(value).ok()),
            width: map_dimension(fields, ["w", "demux-w"]),
            height: map_dimension(fields, ["h", "demux-h"]),
            albumart: map_bool(fields, "albumart").unwrap_or(false),
            selected,
        };
        tracks.push(track.sanitized());
    }
    tracks
}

pub(crate) fn parse_audio_device_list(node: Option<&NodeValue>) -> Option<Vec<AudioOutputDevice>> {
    let Some(NodeValue::Array(entries)) = node else {
        return None;
    };
    let mut devices: Vec<AudioOutputDevice> = Vec::new();
    for entry in entries.iter().take(MAX_AUDIO_DEVICES) {
        let NodeValue::Map(fields) = entry else {
            continue;
        };
        let Some(name) = map_string(fields, "name") else {
            continue;
        };
        if name.is_empty() || devices.iter().any(|device| device.name == name) {
            continue;
        }
        let device = AudioOutputDevice {
            name,
            description: map_string(fields, "description").unwrap_or_default(),
            driver: map_string(fields, "driver"),
        };
        if let Some(device) = device.sanitized() {
            devices.push(device);
        }
    }
    Some(devices)
}

pub(crate) fn parse_chapters(node: Option<&NodeValue>) -> Vec<ChapterUi> {
    let Some(NodeValue::Array(entries)) = node else {
        return Vec::new();
    };
    let mut chapters: Vec<ChapterUi> = entries
        .iter()
        .take(MAX_CHAPTERS)
        .filter_map(chapter_from_node)
        .collect();
    chapters.sort_by(|left, right| left.start_secs.total_cmp(&right.start_secs));
    chapters.dedup_by(|next, kept| next.start_secs.total_cmp(&kept.start_secs) == Ordering::Equal);
    for (index, chapter) in chapters.iter_mut().enumerate() {
        if chapter.title.is_empty() {
            chapter.title = format!("Chapter {}", index + 1);
        }
    }
    chapters
}

fn chapter_from_node(value: &NodeValue) -> Option<ChapterUi> {
    let NodeValue::Map(fields) = value else {
        return None;
    };
    let start_secs = map_f64(fields, "time")
        .or_else(|| map_f64(fields, "start_secs"))
        .or_else(|| map_f64(fields, "time-start"))?;
    if !start_secs.is_finite() || start_secs < 0.0 {
        return None;
    }
    Some(ChapterUi {
        start_secs,
        title: map_string(fields, "title").unwrap_or_default(),
    })
}

#[derive(Debug, Default)]
pub(crate) struct ObservedProperties {
    pub(super) time_pos: Option<f64>,
    pub(super) duration: Option<f64>,
    pub(super) pause: Option<bool>,
    pub(super) paused_for_cache: Option<bool>,
    pub(super) volume: Option<f64>,
    pub(super) mute: Option<bool>,
    pub(super) speed: Option<f64>,
    pub(super) eof_reached: Option<bool>,
    pub(super) sub_visibility: Option<bool>,
    pub(super) vid: Option<i64>,
    pub(super) aid: Option<i64>,
    pub(super) sid: Option<i64>,
    pub(super) secondary_sid: Option<i64>,
    pub(super) width: Option<f64>,
    pub(super) height: Option<f64>,
    pub(super) track_list: Option<NodeValue>,
    pub(super) chapter_list: Option<NodeValue>,
    pub(super) file_format: Option<String>,
    pub(super) file_size: Option<u64>,
    pub(super) container_fps: Option<f64>,
    pub(super) estimated_vf_fps: Option<f64>,
    pub(super) video_codec: Option<String>,
    pub(super) audio_codec: Option<String>,
    pub(super) video_format: Option<String>,
    pub(super) video_params: Option<NodeValue>,
    pub(super) audio_params: Option<NodeValue>,
    pub(super) current_video_decoder: Option<String>,
    pub(super) video_bitrate: Option<u64>,
    pub(super) audio_bitrate: Option<u64>,
    pub(super) hwdec_current: Option<String>,
    pub(super) avsync: Option<f64>,
    pub(super) frame_drop_count: Option<u64>,
    pub(super) decoder_frame_drop_count: Option<u64>,
    pub(super) demuxer_cache_duration: Option<f64>,
    pub(super) colormatrix: Option<String>,
    pub(super) colormatrix_primaries: Option<String>,
    pub(super) colormatrix_gamma: Option<String>,
    pub(super) colormatrix_input_range: Option<String>,
    pub(super) audio_device_list: Option<NodeValue>,
    pub(super) audio_device: Option<AudioOutputDeviceSelection>,
    pub(super) volume_max: Option<f64>,
    pub(super) replaygain: Option<String>,
    pub(super) audio_channels: Option<String>,
    pub(super) audio_spdif: Option<String>,
    pub(super) audio_delay: Option<f64>,
}

impl ObservedProperties {
    pub(super) fn apply(&mut self, name: &str, value: NodeValue) {
        match name {
            "time-pos" => self.time_pos = node_f64(&value),
            "duration" => self.duration = node_f64(&value),
            "pause" => self.pause = node_bool(&value),
            "paused-for-cache" => self.paused_for_cache = node_bool(&value),
            "volume" => self.volume = node_f64(&value),
            "mute" => self.mute = node_bool(&value),
            "speed" => self.speed = node_f64(&value),
            "eof-reached" => self.eof_reached = node_bool(&value),
            "sub-visibility" => self.sub_visibility = node_bool(&value),
            "vid" => self.vid = node_i64(&value),
            "aid" => self.aid = node_i64(&value),
            "sid" => self.sid = node_i64(&value),
            "secondary-sid" => self.secondary_sid = node_i64(&value),
            "width" => self.width = node_f64(&value),
            "height" => self.height = node_f64(&value),
            "track-list" => self.track_list = non_none(value),
            "chapter-list" => self.chapter_list = non_none(value),
            "file-format" => self.file_format = node_string(&value),
            "file-size" => self.file_size = node_u64(&value),
            "container-fps" => self.container_fps = node_f64(&value),
            "estimated-vf-fps" => self.estimated_vf_fps = node_f64(&value),
            "video-codec" => self.video_codec = node_string(&value),
            "audio-codec" => self.audio_codec = node_string(&value),
            "video-format" => self.video_format = node_string(&value),
            "video-params" => self.video_params = non_none(value),
            "audio-params" => self.audio_params = non_none(value),
            "current-tracks/video/decoder" => {
                self.current_video_decoder = node_string(&value);
            }
            "video-bitrate" => self.video_bitrate = node_u64(&value),
            "audio-bitrate" => self.audio_bitrate = node_u64(&value),
            "hwdec-current" => self.hwdec_current = node_string(&value),
            "avsync" => self.avsync = node_f64(&value),
            "frame-drop-count" => self.frame_drop_count = node_u64(&value),
            "decoder-frame-drop-count" => self.decoder_frame_drop_count = node_u64(&value),
            "demuxer-cache-duration" => self.demuxer_cache_duration = node_f64(&value),
            "colormatrix" => self.colormatrix = node_string(&value),
            "colormatrix-primaries" => self.colormatrix_primaries = node_string(&value),
            "colormatrix-gamma" => self.colormatrix_gamma = node_string(&value),
            "colormatrix-input-range" => {
                self.colormatrix_input_range = node_string(&value);
            }
            "audio-device-list" => self.audio_device_list = non_none(value),
            "audio-device" => {
                self.audio_device =
                    node_string(&value).map(|raw| AudioOutputDeviceSelection::from_raw(&raw));
            }
            "volume-max" => self.volume_max = node_f64(&value),
            "replaygain" => self.replaygain = node_string(&value),
            "audio-channels" => self.audio_channels = node_string(&value),
            "audio-spdif" => self.audio_spdif = node_string(&value),
            "audio-delay" => self.audio_delay = node_f64(&value),
            _ => {}
        }
    }

    pub(super) fn clear_media_metadata(&mut self) {
        self.track_list = None;
        self.chapter_list = None;
        self.vid = None;
        self.width = None;
        self.height = None;
        self.file_format = None;
        self.file_size = None;
        self.container_fps = None;
        self.estimated_vf_fps = None;
        self.video_codec = None;
        self.audio_codec = None;
        self.video_format = None;
        self.video_params = None;
        self.audio_params = None;
        self.current_video_decoder = None;
        self.video_bitrate = None;
        self.audio_bitrate = None;
        self.hwdec_current = None;
        self.avsync = None;
        self.frame_drop_count = None;
        self.decoder_frame_drop_count = None;
        self.demuxer_cache_duration = None;
        self.paused_for_cache = None;
        self.colormatrix = None;
        self.colormatrix_primaries = None;
        self.colormatrix_gamma = None;
        self.colormatrix_input_range = None;
    }

    pub(super) fn media_info(&self, tracks: &[PlayerTrack]) -> MediaInfo {
        let video_track = first_video_track(tracks);
        let audio_track = tracks.iter().find(|track| track.kind == TrackKind::Audio);
        let video_params = map_entries(self.video_params.as_ref());
        let audio_params = map_entries(self.audio_params.as_ref());
        let info = MediaInfo {
            container: self.file_format.clone(),
            file_size_bytes: self.file_size,
            video_codec: self
                .video_codec
                .clone()
                .or_else(|| video_track.and_then(|track| track.codec.clone()))
                .or_else(|| self.video_format.clone()),
            video_width: self
                .width
                .and_then(positive_u32)
                .or_else(|| video_track.and_then(|track| track.width)),
            video_height: self
                .height
                .and_then(positive_u32)
                .or_else(|| video_track.and_then(|track| track.height)),
            video_fps: self
                .container_fps
                .filter(|value| value.is_finite() && *value > 0.0),
            video_fps_estimated: self.estimated_vf_fps,
            video_bitrate_bps: self.video_bitrate,
            video_pixel_format: map_string_value(video_params, "hw-pixelformat")
                .or_else(|| map_string_value(video_params, "pixelformat")),
            video_color_matrix: self.colormatrix.clone().or_else(|| {
                map_string_value(video_params, "colormatrix")
                    .or_else(|| map_string_value(video_params, "colorspace"))
            }),
            video_color_transfer: self.colormatrix_gamma.clone().or_else(|| {
                map_string_value(video_params, "colormatrix-gamma")
                    .or_else(|| map_string_value(video_params, "gamma"))
            }),
            video_color_primaries: self.colormatrix_primaries.clone().or_else(|| {
                map_string_value(video_params, "colormatrix-primaries")
                    .or_else(|| map_string_value(video_params, "primaries"))
            }),
            video_color_range: self.colormatrix_input_range.clone().or_else(|| {
                map_string_value(video_params, "colormatrix-input-range")
                    .or_else(|| map_string_value(video_params, "colorlevels"))
            }),
            video_decoder: self.current_video_decoder.clone(),
            video_hwdec: self
                .hwdec_current
                .clone()
                .filter(|value| !value.eq_ignore_ascii_case("no")),
            audio_codec: self
                .audio_codec
                .clone()
                .or_else(|| audio_track.and_then(|track| track.codec.clone())),
            audio_channels: map_u64_value(audio_params, "channels")
                .or_else(|| map_u64_value(audio_params, "channel-count"))
                .and_then(|value| u32::try_from(value).ok()),
            audio_channel_layout: map_string_value(audio_params, "channel-layout")
                .or_else(|| map_string_value(audio_params, "channel_layout")),
            audio_sample_rate: map_u64_value(audio_params, "samplerate")
                .or_else(|| map_u64_value(audio_params, "sample-rate"))
                .and_then(|value| u32::try_from(value).ok()),
            audio_bitrate_bps: self.audio_bitrate,
            dropped_frames: self.frame_drop_count,
            decoder_dropped_frames: self.decoder_frame_drop_count,
            buffered_secs: self.demuxer_cache_duration,
            cache_paused: self.paused_for_cache,
            av_sync_secs: self.avsync,
        };
        info.sanitized()
    }
}

fn first_video_track(tracks: &[PlayerTrack]) -> Option<&PlayerTrack> {
    tracks
        .iter()
        .find(|track| track.kind == TrackKind::Video && !track.albumart)
        .or_else(|| tracks.iter().find(|track| track.kind == TrackKind::Video))
}

fn track_kind(value: Option<&str>) -> Option<TrackKind> {
    match value? {
        "video" => Some(TrackKind::Video),
        "audio" => Some(TrackKind::Audio),
        "sub" | "subtitle" => Some(TrackKind::Subtitle),
        _ => None,
    }
}

fn map_dimension(fields: &[(String, NodeValue)], keys: [&str; 2]) -> Option<u32> {
    let value = keys.iter().find_map(|key| map_i64(fields, key))?;
    u32::try_from(value).ok().filter(|value| *value > 0)
}

fn non_none(value: NodeValue) -> Option<NodeValue> {
    (!matches!(value, NodeValue::None)).then_some(value)
}

fn map_value<'a>(entries: &'a [(String, NodeValue)], key: &str) -> Option<&'a NodeValue> {
    entries
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn map_text<'a>(entries: &'a [(String, NodeValue)], key: &str) -> Option<&'a str> {
    match map_value(entries, key) {
        Some(NodeValue::String(value)) => Some(value.as_str()),
        _ => None,
    }
}

fn map_string(entries: &[(String, NodeValue)], key: &str) -> Option<String> {
    map_text(entries, key).and_then(|value| {
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_string())
    })
}

fn map_i64(entries: &[(String, NodeValue)], key: &str) -> Option<i64> {
    map_value(entries, key).and_then(node_i64)
}

fn track_rotation(entries: &[(String, NodeValue)]) -> Option<i64> {
    map_i64(entries, "demux-rotation").or_else(|| map_i64(entries, "rotate"))
}

pub(crate) fn rotation_from_track_list(node: Option<&NodeValue>, vid: Option<i64>) -> Option<i64> {
    let Some(NodeValue::Array(entries)) = node else {
        return None;
    };
    let mut first_video = None;
    for entry in entries {
        let NodeValue::Map(fields) = entry else {
            continue;
        };
        if map_text(fields, "type") != Some("video") || map_bool(fields, "albumart") == Some(true) {
            continue;
        }
        let selected = map_bool(fields, "selected").unwrap_or(false)
            || (vid.is_some() && map_i64(fields, "id") == vid);
        if selected {
            return track_rotation(fields);
        }
        if first_video.is_none() {
            first_video = Some(track_rotation(fields));
        }
    }
    first_video.flatten()
}

pub(crate) fn rotation_from_video_params(node: Option<&NodeValue>) -> Option<i64> {
    let Some(NodeValue::Map(fields)) = node else {
        return None;
    };
    track_rotation(fields)
}

pub(crate) fn observed_video_rotation(properties: &ObservedProperties) -> Option<i64> {
    rotation_from_track_list(properties.track_list.as_ref(), properties.vid)
        .or_else(|| rotation_from_video_params(properties.video_params.as_ref()))
}

fn map_bool(entries: &[(String, NodeValue)], key: &str) -> Option<bool> {
    map_value(entries, key).and_then(node_bool)
}

fn map_f64(entries: &[(String, NodeValue)], key: &str) -> Option<f64> {
    map_value(entries, key).and_then(node_f64)
}

const fn map_entries(value: Option<&NodeValue>) -> Option<&[(String, NodeValue)]> {
    match value {
        Some(NodeValue::Map(entries)) => Some(entries.as_slice()),
        _ => None,
    }
}

fn map_string_value(entries: Option<&[(String, NodeValue)]>, key: &str) -> Option<String> {
    entries.and_then(|entries| map_string(entries, key))
}

fn map_u64_value(entries: Option<&[(String, NodeValue)]>, key: &str) -> Option<u64> {
    entries
        .and_then(|entries| map_value(entries, key))
        .and_then(node_u64)
}

pub(super) const fn node_f64(value: &NodeValue) -> Option<f64> {
    match value {
        NodeValue::Float(number) => Some(*number),
        NodeValue::Int(number) => Some(integer_to_f64(*number)),
        _ => None,
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "mpv integer scalar properties are small enough for the f64 snapshot"
)]
const fn integer_to_f64(value: i64) -> f64 {
    value as f64
}

pub(super) const fn node_i64(value: &NodeValue) -> Option<i64> {
    match value {
        NodeValue::Int(number) => Some(*number),
        _ => None,
    }
}

pub(super) const fn node_bool(value: &NodeValue) -> Option<bool> {
    match value {
        NodeValue::Flag(flag) => Some(*flag),
        NodeValue::Int(0) => Some(false),
        NodeValue::Int(_) => Some(true),
        _ => None,
    }
}

pub(super) fn node_string(value: &NodeValue) -> Option<String> {
    match value {
        NodeValue::String(text) => {
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        _ => None,
    }
}

fn node_u64(value: &NodeValue) -> Option<u64> {
    match value {
        NodeValue::Int(number) => u64::try_from(*number).ok(),
        NodeValue::Float(number) => float_to_u64(*number),
        _ => None,
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "finite non-negative value within u64 bounds is rounded before conversion"
)]
fn float_to_u64(value: f64) -> Option<u64> {
    if !value.is_finite() || value < 0.0 || value > 18_446_744_073_709_551_616.0 {
        return None;
    }
    Some(value.round() as u64)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "finite positive value within u32 bounds is rounded before conversion"
)]
fn positive_u32(value: f64) -> Option<u32> {
    if !value.is_finite() || value <= 0.0 || value > f64::from(u32::MAX) {
        return None;
    }
    Some(value.round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(entries: &[(&str, NodeValue)]) -> NodeValue {
        NodeValue::Map(
            entries
                .iter()
                .map(|(key, value)| ((*key).to_string(), value.clone()))
                .collect(),
        )
    }

    fn track(kind: &str, id: i64) -> NodeValue {
        map(&[
            ("type", NodeValue::String(kind.to_string())),
            ("id", NodeValue::Int(id)),
        ])
    }

    #[test]
    fn parse_tracks_enriches_metadata_and_selected_state() {
        let node = NodeValue::Array(vec![
            map(&[
                ("type", NodeValue::String("video".to_string())),
                ("id", NodeValue::Int(1)),
                ("codec", NodeValue::String("h264".to_string())),
                ("w", NodeValue::Int(1920)),
                ("h", NodeValue::Int(1080)),
                ("rotate", NodeValue::Int(90)),
                ("demux-rotation", NodeValue::Int(270)),
                ("selected", NodeValue::Flag(true)),
            ]),
            map(&[
                ("type", NodeValue::String("audio".to_string())),
                ("id", NodeValue::Int(2)),
                ("title", NodeValue::String(" Commentary ".to_string())),
                ("lang", NodeValue::String("eng".to_string())),
                ("codec", NodeValue::String("ac3".to_string())),
                (
                    "external-filename",
                    NodeValue::String("/tmp/commentary.ac3".to_string()),
                ),
                ("albumart", NodeValue::Flag(false)),
            ]),
            map(&[
                ("type", NodeValue::String("sub".to_string())),
                ("id", NodeValue::Int(3)),
                ("title", NodeValue::String("English".to_string())),
                ("lang", NodeValue::String("eng".to_string())),
                ("codec", NodeValue::String("subrip".to_string())),
                ("selected", NodeValue::Flag(true)),
            ]),
            map(&[
                ("type", NodeValue::String("video".to_string())),
                ("id", NodeValue::Int(4)),
                ("albumart", NodeValue::Flag(true)),
                ("w", NodeValue::Int(600)),
                ("h", NodeValue::Int(600)),
            ]),
            track("unknown", 9),
        ]);
        let tracks = parse_tracks(Some(&node), Some(1), Some(2), Some(3));
        assert_eq!(tracks.len(), 4);
        assert_eq!(tracks[0].id, TrackId(1));
        assert_eq!(tracks[0].kind, TrackKind::Video);
        assert_eq!(tracks[0].width, Some(1920));
        assert_eq!(tracks[0].height, Some(1080));
        assert_eq!(
            tracks[0].rotation,
            Some(270),
            "track metadata prefers demux-rotation over the legacy rotate field"
        );
        assert!(tracks[0].selected);
        assert_eq!(tracks[1].language.as_deref(), Some("eng"));
        assert_eq!(tracks[1].title.as_deref(), Some("Commentary"));
        assert_eq!(tracks[1].codec.as_deref(), Some("ac3"));
        assert_eq!(
            tracks[1].external_path.as_deref(),
            Some("/tmp/commentary.ac3")
        );
        assert!(tracks[1].selected, "active audio id selects the track");
        assert!(!tracks[1].albumart);
        assert!(tracks[2].selected);
        assert!(tracks[3].albumart);
        assert!(!tracks[3].selected);
        assert_eq!(
            parse_tracks(None, None, None, None),
            Vec::<PlayerTrack>::new()
        );
    }

    #[test]
    fn parse_chapters_sorts_dedupes_and_falls_back_titles() {
        let node = NodeValue::Array(vec![
            map(&[
                ("title", NodeValue::String("Part Two".to_string())),
                ("time", NodeValue::Float(300.0)),
            ]),
            map(&[
                ("title", NodeValue::String("Opening".to_string())),
                ("time", NodeValue::Float(0.0)),
            ]),
            map(&[
                ("title", NodeValue::String("Duplicate".to_string())),
                ("time", NodeValue::Float(300.0)),
            ]),
            map(&[("time", NodeValue::Float(12.5))]),
            map(&[("title", NodeValue::String("Bad".to_string()))]),
            map(&[("time", NodeValue::Float(-1.0))]),
        ]);
        let chapters = parse_chapters(Some(&node));
        assert_eq!(
            chapters,
            vec![
                ChapterUi {
                    start_secs: 0.0,
                    title: "Opening".to_string(),
                },
                ChapterUi {
                    start_secs: 12.5,
                    title: "Chapter 2".to_string(),
                },
                ChapterUi {
                    start_secs: 300.0,
                    title: "Part Two".to_string(),
                },
            ]
        );
        assert_eq!(parse_chapters(None), Vec::new());
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one fixture exercises every observed property in the cached snapshot"
    )]
    fn observed_property_cache_extracts_tracks_chapters_and_media_info() {
        let mut properties = ObservedProperties::default();
        properties.apply("time-pos", NodeValue::Float(12.5));
        properties.apply("duration", NodeValue::Float(100.0));
        properties.apply("pause", NodeValue::Flag(false));
        properties.apply("paused-for-cache", NodeValue::Flag(true));
        properties.apply("volume", NodeValue::Float(80.0));
        properties.apply("mute", NodeValue::Flag(true));
        properties.apply("speed", NodeValue::Float(1.5));
        properties.apply("width", NodeValue::Int(1920));
        properties.apply("height", NodeValue::Int(1080));
        properties.apply("aid", NodeValue::Int(2));
        properties.apply("sid", NodeValue::Int(3));
        properties.apply("vid", NodeValue::Int(1));
        properties.apply("file-format", NodeValue::String("matroska".to_string()));
        properties.apply("file-size", NodeValue::Int(12_345_678));
        properties.apply("container-fps", NodeValue::Float(23.976));
        properties.apply("estimated-vf-fps", NodeValue::Float(59.94));
        properties.apply("video-codec", NodeValue::String("h264".to_string()));
        properties.apply("audio-codec", NodeValue::String("aac".to_string()));
        properties.apply("video-format", NodeValue::String("h264".to_string()));
        properties.apply(
            "video-params",
            map(&[("pixelformat", NodeValue::String("yuv420p".to_string()))]),
        );
        properties.apply("video-bitrate", NodeValue::Int(8_000_000));
        properties.apply("audio-bitrate", NodeValue::Int(384_000));
        properties.apply("hwdec-current", NodeValue::String("vaapi".to_string()));
        properties.apply("avsync", NodeValue::Float(-0.012));
        properties.apply("frame-drop-count", NodeValue::Int(3));
        properties.apply("decoder-frame-drop-count", NodeValue::Int(1));
        properties.apply("demuxer-cache-duration", NodeValue::Float(9.5));
        properties.apply("colormatrix", NodeValue::String("bt709".to_string()));
        properties.apply(
            "colormatrix-primaries",
            NodeValue::String("bt709".to_string()),
        );
        properties.apply("colormatrix-gamma", NodeValue::String("pq".to_string()));
        properties.apply(
            "colormatrix-input-range",
            NodeValue::String("limited".to_string()),
        );
        properties.apply(
            "audio-params",
            map(&[
                ("channels", NodeValue::Int(6)),
                ("channel-layout", NodeValue::String("5.1".to_string())),
                ("samplerate", NodeValue::Int(48_000)),
            ]),
        );
        properties.apply(
            "current-tracks/video/decoder",
            NodeValue::String("h264".to_string()),
        );
        properties.apply(
            "track-list",
            NodeValue::Array(vec![
                map(&[
                    ("type", NodeValue::String("video".to_string())),
                    ("id", NodeValue::Int(1)),
                    ("codec", NodeValue::String("h264".to_string())),
                    ("w", NodeValue::Int(1920)),
                    ("h", NodeValue::Int(1080)),
                ]),
                map(&[
                    ("type", NodeValue::String("audio".to_string())),
                    ("id", NodeValue::Int(2)),
                    ("codec", NodeValue::String("aac".to_string())),
                ]),
            ]),
        );
        properties.apply(
            "chapter-list",
            NodeValue::Array(vec![map(&[
                ("title", NodeValue::String("Opening".to_string())),
                ("time", NodeValue::Float(0.0)),
            ])]),
        );

        let tracks = parse_tracks(
            properties.track_list.as_ref(),
            properties.vid,
            properties.aid,
            properties.sid,
        );
        let chapters = parse_chapters(properties.chapter_list.as_ref());
        let info = properties.media_info(&tracks);
        assert_eq!(properties.time_pos, Some(12.5));
        assert_eq!(properties.duration, Some(100.0));
        assert_eq!(properties.pause, Some(false));
        assert_eq!(properties.volume, Some(80.0));
        assert_eq!(properties.mute, Some(true));
        assert_eq!(properties.speed, Some(1.5));
        assert_eq!(tracks.len(), 2);
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].title, "Opening");
        assert_eq!(info.container.as_deref(), Some("matroska"));
        assert_eq!(info.video_codec.as_deref(), Some("h264"));
        assert_eq!(info.video_width, Some(1920));
        assert_eq!(info.video_height, Some(1080));
        assert_eq!(info.file_size_bytes, Some(12_345_678));
        assert_eq!(info.video_fps, Some(23.976));
        assert_eq!(info.video_fps_estimated, Some(59.94));
        assert_eq!(info.video_bitrate_bps, Some(8_000_000));
        assert_eq!(
            info.video_pixel_format.as_deref(),
            Some("yuv420p"),
            "color format comes from video-params pixelformat, not video-format codec"
        );
        assert_ne!(info.video_pixel_format.as_deref(), Some("h264"));
        assert_eq!(info.video_color_matrix.as_deref(), Some("bt709"));
        assert_eq!(info.video_color_transfer.as_deref(), Some("pq"));
        assert_eq!(info.video_color_primaries.as_deref(), Some("bt709"));
        assert_eq!(info.video_color_range.as_deref(), Some("limited"));
        assert_eq!(info.video_decoder.as_deref(), Some("h264"));
        assert_eq!(info.video_hwdec.as_deref(), Some("vaapi"));
        assert_eq!(info.audio_codec.as_deref(), Some("aac"));
        assert_eq!(info.audio_channels, Some(6));
        assert_eq!(info.audio_channel_layout.as_deref(), Some("5.1"));
        assert_eq!(info.audio_sample_rate, Some(48_000));
        assert_eq!(info.audio_bitrate_bps, Some(384_000));
        assert_eq!(info.dropped_frames, Some(3));
        assert_eq!(info.decoder_dropped_frames, Some(1));
        assert_eq!(info.buffered_secs, Some(9.5));
        assert_eq!(info.cache_paused, Some(true));
        assert_eq!(info.av_sync_secs, Some(-0.012));

        properties.apply("file-format", NodeValue::None);
        properties.apply("track-list", NodeValue::None);
        assert_eq!(properties.file_format, None);
        assert_eq!(properties.track_list, None);
    }

    #[test]
    fn observed_property_cache_tracks_secondary_sid() {
        assert!(OBSERVED_PROPERTIES.contains(&"secondary-sid"));
        let mut properties = ObservedProperties::default();
        properties.apply("secondary-sid", NodeValue::Int(8));
        assert_eq!(properties.secondary_sid, Some(8));
        properties.apply("secondary-sid", NodeValue::String("no".to_string()));
        assert_eq!(properties.secondary_sid, None);
        properties.apply("secondary-sid", NodeValue::None);
        assert_eq!(properties.secondary_sid, None);
    }

    #[test]
    fn observed_property_cache_tracks_audio_properties() {
        for property in [
            "audio-device-list",
            "audio-device",
            "volume-max",
            "replaygain",
            "audio-channels",
            "audio-spdif",
            "audio-delay",
        ] {
            assert!(
                OBSERVED_PROPERTIES.contains(&property),
                "missing observed property {property}"
            );
        }
        let mut properties = ObservedProperties::default();
        properties.apply(
            "audio-device-list",
            NodeValue::Array(vec![map(&[
                ("name", NodeValue::String("auto".to_string())),
                ("description", NodeValue::String("Autoselect".to_string())),
            ])]),
        );
        properties.apply("audio-device", NodeValue::String("pulse".to_string()));
        properties.apply("volume-max", NodeValue::Float(150.0));
        properties.apply("replaygain", NodeValue::String("track".to_string()));
        properties.apply("audio-channels", NodeValue::String("stereo".to_string()));
        properties.apply("audio-spdif", NodeValue::String("ac3,dts".to_string()));
        properties.apply("audio-delay", NodeValue::Float(-0.05));
        assert!(properties.audio_device_list.is_some());
        assert_eq!(
            properties.audio_device,
            Some(AudioOutputDeviceSelection::Named("pulse".to_string()))
        );
        properties.apply("audio-device", NodeValue::String("auto".to_string()));
        assert_eq!(
            properties.audio_device,
            Some(AudioOutputDeviceSelection::Auto)
        );
        properties.apply("audio-device", NodeValue::String("pulse".to_string()));
        assert_eq!(properties.volume_max, Some(150.0));
        assert_eq!(properties.replaygain.as_deref(), Some("track"));
        assert_eq!(properties.audio_channels.as_deref(), Some("stereo"));
        assert_eq!(properties.audio_spdif.as_deref(), Some("ac3,dts"));
        assert_eq!(properties.audio_delay, Some(-0.05));
        properties.apply("audio-device-list", NodeValue::None);
        properties.apply("audio-device", NodeValue::None);
        assert_eq!(properties.audio_device_list, None);
        assert_eq!(properties.audio_device, None);
    }

    #[test]
    fn parse_audio_device_list_handles_auto_empty_duplicates_and_invalid_nodes() {
        assert_eq!(parse_audio_device_list(None), None);
        assert_eq!(
            parse_audio_device_list(Some(&NodeValue::String("bad".to_string()))),
            None
        );
        assert_eq!(
            parse_audio_device_list(Some(&NodeValue::Array(Vec::new()))),
            Some(Vec::new())
        );
        let node = NodeValue::Array(vec![
            map(&[
                ("name", NodeValue::String("auto".to_string())),
                ("description", NodeValue::String("Autoselect".to_string())),
            ]),
            map(&[
                ("name", NodeValue::String("pulse".to_string())),
                ("description", NodeValue::String("Speakers".to_string())),
                ("driver", NodeValue::String("pulse".to_string())),
            ]),
            map(&[("name", NodeValue::String("pulse".to_string()))]),
            map(&[("description", NodeValue::String("missing name".to_string()))]),
            NodeValue::String("garbage".to_string()),
            map(&[
                ("name", NodeValue::String("  hdmi\n ".to_string())),
                ("description", NodeValue::String(String::new())),
            ]),
        ]);
        let devices = parse_audio_device_list(Some(&node)).expect("device list parsed");
        assert_eq!(
            devices,
            vec![
                AudioOutputDevice {
                    name: "auto".to_string(),
                    description: "Autoselect".to_string(),
                    driver: None,
                },
                AudioOutputDevice {
                    name: "pulse".to_string(),
                    description: "Speakers".to_string(),
                    driver: Some("pulse".to_string()),
                },
                AudioOutputDevice {
                    name: "hdmi".to_string(),
                    description: String::new(),
                    driver: None,
                },
            ]
        );
    }

    #[test]
    fn media_info_prefers_hw_pixel_format_for_vaapi_and_falls_back_to_software_format() {
        let mut properties = ObservedProperties::default();
        properties.apply("video-format", NodeValue::String("h264".to_string()));
        properties.apply("hwdec-current", NodeValue::String("vaapi".to_string()));
        properties.apply(
            "video-params",
            map(&[
                ("pixelformat", NodeValue::String("vaapi".to_string())),
                ("hw-pixelformat", NodeValue::String("nv12".to_string())),
            ]),
        );
        let info = properties.media_info(&[]);
        assert_eq!(
            info.video_pixel_format.as_deref(),
            Some("nv12"),
            "VAAPI surfaces display the rendered hw-pixelformat, never vaapi or h264"
        );
        assert_eq!(
            info.video_hwdec.as_deref(),
            Some("vaapi"),
            "hardware decode row still reports hwdec-current"
        );

        properties.apply(
            "video-params",
            map(&[("pixelformat", NodeValue::String("yuv420p".to_string()))]),
        );
        assert_eq!(
            properties.media_info(&[]).video_pixel_format.as_deref(),
            Some("yuv420p"),
            "software decode reports pixelformat directly"
        );

        properties.apply(
            "video-params",
            map(&[("hw-pixelformat", NodeValue::String("p010".to_string()))]),
        );
        assert_eq!(
            properties.media_info(&[]).video_pixel_format.as_deref(),
            Some("p010"),
            "hw-pixelformat alone still supplies color format"
        );

        properties.apply("video-params", NodeValue::None);
        let info = properties.media_info(&[]);
        assert_eq!(
            info.video_pixel_format, None,
            "absent video-params omits color format instead of reporting the video-format codec"
        );
        assert_eq!(
            info.video_codec.as_deref(),
            Some("h264"),
            "video-format remains a codec fallback when no codec property or track codec exists"
        );
    }

    #[test]
    fn observed_property_cache_reads_direct_video_decoder_path_and_clears_it() {
        assert!(OBSERVED_PROPERTIES.contains(&"current-tracks/video/decoder"));
        assert!(!OBSERVED_PROPERTIES.contains(&"current-tracks"));
        let mut properties = ObservedProperties::default();
        properties.apply(
            "current-tracks/video/decoder",
            NodeValue::String("h264".to_string()),
        );
        let info = properties.media_info(&[]);
        assert_eq!(
            info.video_decoder.as_deref(),
            Some("h264"),
            "direct current-tracks/video/decoder path populates the decoder row"
        );
        assert!(
            info.sanitized().video_decoder.is_some(),
            "decoder survives sanitization into the snapshot model"
        );

        properties.clear_media_metadata();
        assert_eq!(
            properties.media_info(&[]).video_decoder,
            None,
            "decoder clears on source media metadata reset"
        );
        properties.apply("current-tracks/video/decoder", NodeValue::None);
        assert_eq!(properties.media_info(&[]).video_decoder, None);
        properties.apply(
            "current-tracks/video/decoder",
            NodeValue::String("hevc".to_string()),
        );
        assert_eq!(
            properties.media_info(&[]).video_decoder.as_deref(),
            Some("hevc")
        );
    }

    #[test]
    fn observed_property_cache_reports_separate_decoder_and_missing_fields_cleanly() {
        let mut properties = ObservedProperties::default();
        properties.apply("video-codec", NodeValue::String("hevc".to_string()));
        properties.apply("audio-codec", NodeValue::String("opus".to_string()));
        properties.apply("hwdec-current", NodeValue::String("no".to_string()));
        properties.apply("estimated-vf-fps", NodeValue::Float(59.94));
        properties.apply("container-fps", NodeValue::Float(0.0));
        let tracks = vec![
            PlayerTrack {
                id: TrackId(1),
                kind: TrackKind::Video,
                codec: Some("hevc".to_string()),
                width: Some(1920),
                height: Some(1080),
                ..PlayerTrack::default()
            },
            PlayerTrack {
                id: TrackId(2),
                kind: TrackKind::Audio,
                codec: Some("opus".to_string()),
                ..PlayerTrack::default()
            },
        ];
        let info = properties.media_info(&tracks);
        assert_eq!(info.container, None);
        assert_eq!(info.file_size_bytes, None);
        assert_eq!(info.video_codec.as_deref(), Some("hevc"));
        assert_eq!(info.video_width, Some(1920));
        assert_eq!(info.video_height, Some(1080));
        assert_eq!(info.video_fps, None);
        assert_eq!(info.video_fps_estimated, Some(59.94));
        assert_eq!(info.video_decoder, None);
        assert_eq!(info.video_hwdec, None);
        assert_eq!(info.audio_codec.as_deref(), Some("opus"));
        assert_eq!(info.audio_channels, None);
        assert_eq!(info.audio_channel_layout, None);
        assert_eq!(info.cache_paused, None);
    }

    #[test]
    fn observed_property_cache_tracks_file_size_property_and_clears_it() {
        assert!(OBSERVED_PROPERTIES.contains(&"file-size"));
        let mut properties = ObservedProperties::default();
        properties.apply("file-size", NodeValue::Int(4_096));
        assert_eq!(properties.media_info(&[]).file_size_bytes, Some(4_096));
        properties.apply("file-size", NodeValue::None);
        assert_eq!(properties.media_info(&[]).file_size_bytes, None);
        properties.apply("file-size", NodeValue::String("unknown".to_string()));
        assert_eq!(properties.media_info(&[]).file_size_bytes, None);
    }

    #[test]
    fn clear_media_metadata_drops_previous_source_values_before_new_observations() {
        let mut properties = ObservedProperties::default();
        properties.apply("file-format", NodeValue::String("matroska".to_string()));
        properties.apply("file-size", NodeValue::Int(4_096));
        properties.apply("estimated-vf-fps", NodeValue::Float(24.0));
        properties.apply("video-codec", NodeValue::String("h264".to_string()));
        properties.apply("audio-codec", NodeValue::String("aac".to_string()));
        properties.apply("video-format", NodeValue::String("h264".to_string()));
        properties.apply(
            "current-tracks/video/decoder",
            NodeValue::String("h264".to_string()),
        );
        properties.apply("video-bitrate", NodeValue::Int(8_000_000));
        properties.apply("audio-bitrate", NodeValue::Int(384_000));
        properties.apply("hwdec-current", NodeValue::String("vaapi".to_string()));
        properties.apply("paused-for-cache", NodeValue::Flag(true));
        properties.apply("avsync", NodeValue::Float(0.02));
        properties.apply("frame-drop-count", NodeValue::Int(4));
        properties.apply("decoder-frame-drop-count", NodeValue::Int(2));
        properties.apply("demuxer-cache-duration", NodeValue::Float(12.0));
        properties.apply("colormatrix", NodeValue::String("bt709".to_string()));

        properties.clear_media_metadata();
        let info = properties.media_info(&[]);
        assert_eq!(info.container, None);
        assert_eq!(info.file_size_bytes, None);
        assert_eq!(info.video_codec, None);
        assert_eq!(info.video_decoder, None);
        assert_eq!(info.audio_codec, None);
        assert_eq!(info.video_fps_estimated, None);
        assert_eq!(info.video_bitrate_bps, None);
        assert_eq!(info.audio_bitrate_bps, None);
        assert_eq!(
            info.video_hwdec, None,
            "hwdec-current is per-decoder state and clears across source switches"
        );
        assert_eq!(info.cache_paused, None);
        assert_eq!(info.av_sync_secs, None);
        assert_eq!(info.dropped_frames, None);
        assert_eq!(info.decoder_dropped_frames, None);
        assert_eq!(info.buffered_secs, None);
        assert_eq!(info.video_color_matrix, None);

        properties.apply("file-format", NodeValue::String("mp4".to_string()));
        properties.apply("file-size", NodeValue::Int(2_048));
        properties.apply("video-codec", NodeValue::String("av1".to_string()));
        properties.apply("container-fps", NodeValue::Float(30.0));
        properties.apply("hwdec-current", NodeValue::String("cuda".to_string()));
        properties.apply(
            "current-tracks/video/decoder",
            NodeValue::String("dav1d".to_string()),
        );
        let info = properties.media_info(&[]);
        assert_eq!(info.container.as_deref(), Some("mp4"));
        assert_eq!(info.file_size_bytes, Some(2_048));
        assert_eq!(info.video_codec.as_deref(), Some("av1"));
        assert_eq!(info.video_fps, Some(30.0));
        assert_eq!(info.video_decoder.as_deref(), Some("dav1d"));
        assert_eq!(info.video_hwdec.as_deref(), Some("cuda"));
        assert_eq!(info.audio_codec, None);
    }
}
