use serde::{Deserialize, Serialize};

use crate::services::text::plural;

const MAX_TRACK_TEXT_CHARS: usize = 512;
const MAX_SHORT_TEXT_CHARS: usize = 64;
const MAX_DIMENSION: u32 = 65_535;

pub(crate) const INFO_PANEL_TITLE: &str = "Media information";
pub(crate) const INFO_EMPTY_MESSAGE: &str = "No media information available yet.";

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
    pub(crate) file_size_bytes: Option<u64>,
    pub(crate) video_codec: Option<String>,
    pub(crate) video_width: Option<u32>,
    pub(crate) video_height: Option<u32>,
    pub(crate) video_fps: Option<f64>,
    pub(crate) video_fps_estimated: Option<f64>,
    pub(crate) video_bitrate_bps: Option<u64>,
    pub(crate) video_pixel_format: Option<String>,
    pub(crate) video_color_matrix: Option<String>,
    pub(crate) video_color_transfer: Option<String>,
    pub(crate) video_color_primaries: Option<String>,
    pub(crate) video_color_range: Option<String>,
    pub(crate) video_decoder: Option<String>,
    pub(crate) video_hwdec: Option<String>,
    pub(crate) audio_codec: Option<String>,
    pub(crate) audio_channels: Option<u32>,
    pub(crate) audio_channel_layout: Option<String>,
    pub(crate) audio_sample_rate: Option<u32>,
    pub(crate) audio_bitrate_bps: Option<u64>,
    pub(crate) dropped_frames: Option<u64>,
    pub(crate) decoder_dropped_frames: Option<u64>,
    pub(crate) buffered_secs: Option<f64>,
    pub(crate) cache_paused: Option<bool>,
    pub(crate) av_sync_secs: Option<f64>,
}

impl MediaInfo {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            container: clean_optional_text(self.container.as_deref(), MAX_SHORT_TEXT_CHARS),
            file_size_bytes: self.file_size_bytes.filter(|bytes| *bytes > 0),
            video_codec: clean_optional_text(self.video_codec.as_deref(), MAX_SHORT_TEXT_CHARS),
            video_width: clean_dimension(self.video_width),
            video_height: clean_dimension(self.video_height),
            video_fps: positive_finite(self.video_fps),
            video_fps_estimated: positive_finite(self.video_fps_estimated),
            video_bitrate_bps: self.video_bitrate_bps.filter(|bps| *bps > 0),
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
            video_hwdec: clean_optional_text(self.video_hwdec.as_deref(), MAX_SHORT_TEXT_CHARS),
            audio_codec: clean_optional_text(self.audio_codec.as_deref(), MAX_SHORT_TEXT_CHARS),
            audio_channels: self.audio_channels.filter(|channels| *channels > 0),
            audio_channel_layout: clean_optional_text(
                self.audio_channel_layout.as_deref(),
                MAX_SHORT_TEXT_CHARS,
            ),
            audio_sample_rate: self.audio_sample_rate.filter(|rate| *rate > 0),
            audio_bitrate_bps: self.audio_bitrate_bps.filter(|bps| *bps > 0),
            dropped_frames: self.dropped_frames,
            decoder_dropped_frames: self.decoder_dropped_frames,
            buffered_secs: non_negative_finite(self.buffered_secs),
            cache_paused: self.cache_paused,
            av_sync_secs: self.av_sync_secs.filter(|value| value.is_finite()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PlayerMenuInfoRow {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) value: String,
    pub(crate) aria_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct PlayerMenuInfoGroup {
    pub(crate) title: &'static str,
    pub(crate) rows: Vec<PlayerMenuInfoRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub(crate) struct PlayerMenuInfo {
    pub(crate) groups: Vec<PlayerMenuInfoGroup>,
}

impl PlayerMenuInfo {
    pub(crate) fn from_media_info(info: &MediaInfo) -> Self {
        let info = info.sanitized();
        let groups = [
            ("Media", media_info_rows(&info)),
            ("Video", video_info_rows(&info)),
            ("Audio", audio_info_rows(&info)),
            ("Stream health", health_info_rows(&info)),
        ]
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(title, rows)| PlayerMenuInfoGroup { title, rows })
        .collect();
        Self { groups }
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }
}

fn media_info_rows(info: &MediaInfo) -> Vec<PlayerMenuInfoRow> {
    let mut rows = Vec::new();
    push_info_row(&mut rows, "container", "Container", info.container.clone());
    push_info_row(
        &mut rows,
        "file_size",
        "File size",
        info.file_size_bytes.map(format_file_size),
    );
    rows
}

fn video_info_rows(info: &MediaInfo) -> Vec<PlayerMenuInfoRow> {
    let mut rows = Vec::new();
    push_info_row(
        &mut rows,
        "video_codec",
        "Video codec",
        info.video_codec.clone(),
    );
    if let (Some(width), Some(height)) = (info.video_width, info.video_height) {
        push_info_row(
            &mut rows,
            "resolution",
            "Resolution",
            Some(format_dimensions(width, height)),
        );
    }
    push_info_row(
        &mut rows,
        "frame_rate",
        "Frame rate",
        frame_rate_value(info),
    );
    push_info_row(
        &mut rows,
        "video_bitrate",
        "Video bitrate",
        info.video_bitrate_bps.map(format_bitrate),
    );
    push_info_row(
        &mut rows,
        "color_format",
        "Color format",
        info.video_pixel_format.clone(),
    );
    push_info_row(
        &mut rows,
        "color_matrix",
        "Color matrix",
        info.video_color_matrix.clone(),
    );
    push_info_row(
        &mut rows,
        "color_primaries",
        "Color primaries",
        info.video_color_primaries.clone(),
    );
    push_info_row(
        &mut rows,
        "color_transfer",
        "Color transfer",
        info.video_color_transfer.clone(),
    );
    push_info_row(
        &mut rows,
        "color_range",
        "Color range",
        info.video_color_range.clone(),
    );
    push_info_row(
        &mut rows,
        "video_decoder",
        "Video decoder",
        info.video_decoder.clone(),
    );
    push_info_row(
        &mut rows,
        "hardware_decode",
        "Hardware decode",
        info.video_hwdec.clone(),
    );
    rows
}

fn audio_info_rows(info: &MediaInfo) -> Vec<PlayerMenuInfoRow> {
    let mut rows = Vec::new();
    push_info_row(
        &mut rows,
        "audio_codec",
        "Audio codec",
        info.audio_codec.clone(),
    );
    push_info_row(
        &mut rows,
        "channels",
        "Channels",
        info.audio_channels.map(format_channel_count),
    );
    push_info_row(
        &mut rows,
        "channel_layout",
        "Channel layout",
        info.audio_channel_layout.clone(),
    );
    push_info_row(
        &mut rows,
        "sample_rate",
        "Sample rate",
        info.audio_sample_rate.map(format_sample_rate),
    );
    push_info_row(
        &mut rows,
        "audio_bitrate",
        "Audio bitrate",
        info.audio_bitrate_bps.map(format_bitrate),
    );
    rows
}

fn health_info_rows(info: &MediaInfo) -> Vec<PlayerMenuInfoRow> {
    let mut rows = Vec::new();
    push_info_row(
        &mut rows,
        "dropped_frames",
        "Dropped frames",
        format_dropped_frames(info.dropped_frames, info.decoder_dropped_frames),
    );
    push_info_row(
        &mut rows,
        "buffered",
        "Buffered",
        format_buffered_duration(info.buffered_secs, info.cache_paused),
    );
    push_info_row(
        &mut rows,
        "av_sync",
        "A/V sync",
        info.av_sync_secs.map(format_av_sync),
    );
    rows
}

fn push_info_row(
    rows: &mut Vec<PlayerMenuInfoRow>,
    id: &'static str,
    label: &'static str,
    value: Option<String>,
) {
    let Some(value) = value else {
        return;
    };
    let aria_label = format!("{label}: {value}");
    rows.push(PlayerMenuInfoRow {
        id,
        label,
        value,
        aria_label,
    });
}

fn frame_rate_value(info: &MediaInfo) -> Option<String> {
    match (info.video_fps, info.video_fps_estimated) {
        (Some(container), Some(estimated)) if (container - estimated).abs() > 0.05 => {
            Some(format!(
                "{} · {} estimated",
                format_frame_rate(container),
                format_frame_rate(estimated)
            ))
        }
        (Some(container), _) => Some(format_frame_rate(container)),
        (None, Some(estimated)) => Some(format!("{} (estimated)", format_frame_rate(estimated))),
        (None, None) => None,
    }
}

#[derive(Clone, Copy)]
enum UnitPrecision {
    Whole,
    Tenths,
    Hundredths,
}

impl UnitPrecision {
    const fn factor(self) -> u128 {
        match self {
            Self::Whole => 1,
            Self::Tenths => 10,
            Self::Hundredths => 100,
        }
    }
}

const fn unit_precision(whole_units: u64) -> UnitPrecision {
    if whole_units >= 100 {
        UnitPrecision::Whole
    } else if whole_units >= 10 {
        UnitPrecision::Tenths
    } else {
        UnitPrecision::Hundredths
    }
}

fn scaled_value(value: u64, divisor: u64, precision: UnitPrecision) -> u128 {
    let factor = precision.factor();
    let divisor = u128::from(divisor);
    (u128::from(value) * factor + divisor / 2) / divisor
}

fn render_scaled_unit(scaled: u128, precision: UnitPrecision, unit: &str) -> String {
    match precision {
        UnitPrecision::Whole => format!("{scaled} {unit}"),
        UnitPrecision::Tenths => {
            let whole = scaled / 10;
            let fraction = scaled % 10;
            if fraction == 0 {
                format!("{whole} {unit}")
            } else {
                format!("{whole}.{fraction} {unit}")
            }
        }
        UnitPrecision::Hundredths => {
            let whole = scaled / 100;
            let fraction = scaled % 100;
            if fraction == 0 {
                format!("{whole} {unit}")
            } else {
                let raw = format!("{fraction:02}");
                let trimmed = raw.trim_end_matches('0');
                format!("{whole}.{trimmed} {unit}")
            }
        }
    }
}

pub(crate) fn format_file_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut unit = 0_usize;
    let mut divisor = 1_u64;
    while unit + 1 < UNITS.len() && bytes / divisor >= 1024 {
        divisor *= 1024;
        unit += 1;
    }
    loop {
        let precision = unit_precision(bytes / divisor);
        let scaled = scaled_value(bytes, divisor, precision);
        if unit + 1 < UNITS.len() && scaled >= 1024 * precision.factor() {
            divisor *= 1024;
            unit += 1;
            continue;
        }
        return render_scaled_unit(scaled, precision, UNITS[unit]);
    }
}

pub(crate) fn format_bitrate(bits_per_second: u64) -> String {
    if bits_per_second < 1_000 {
        return format!("{bits_per_second} bps");
    }
    let mut divisor = 1_000_u64;
    let mut precision = UnitPrecision::Tenths;
    loop {
        let scaled = scaled_value(bits_per_second, divisor, precision);
        if divisor == 1_000 && scaled >= 1_000 * precision.factor() {
            divisor = 1_000_000;
            precision = UnitPrecision::Hundredths;
            continue;
        }
        let unit = if divisor == 1_000 { "kbps" } else { "Mbps" };
        return render_scaled_unit(scaled, precision, unit);
    }
}

pub(crate) fn format_frame_rate(fps: f64) -> String {
    format!("{} fps", trim_decimal(format!("{fps:.3}")))
}

pub(crate) fn format_dimensions(width: u32, height: u32) -> String {
    format!("{width} × {height}")
}

pub(crate) fn format_sample_rate(hertz: u32) -> String {
    if hertz >= 1_000 {
        let scaled = scaled_value(u64::from(hertz), 1_000, UnitPrecision::Tenths);
        render_scaled_unit(scaled, UnitPrecision::Tenths, "kHz")
    } else {
        format!("{hertz} Hz")
    }
}

pub(crate) fn format_channel_count(channels: u32) -> String {
    format!(
        "{channels} {}",
        plural(channels == 1, "channel", "channels")
    )
}

pub(crate) fn format_dropped_frames(
    output_frames: Option<u64>,
    decoder_frames: Option<u64>,
) -> Option<String> {
    match (output_frames, decoder_frames) {
        (Some(output), Some(decoder)) => Some(format!("{output} output · {decoder} decoder")),
        (Some(output), None) => Some(format!("{output} output")),
        (None, Some(decoder)) => Some(format!("{decoder} decoder")),
        (None, None) => None,
    }
}

pub(crate) fn format_buffered_duration(
    buffered_secs: Option<f64>,
    cache_paused: Option<bool>,
) -> Option<String> {
    let duration = buffered_secs.map(|secs| format!("{} s", trim_decimal(format!("{secs:.1}"))));
    match (duration, cache_paused) {
        (Some(duration), Some(true)) => Some(format!("{duration} · waiting for cache")),
        (Some(duration), _) => Some(duration),
        (None, Some(true)) => Some("Waiting for cache".to_string()),
        (None, _) => None,
    }
}

pub(crate) fn format_av_sync(secs: f64) -> String {
    let millis = (secs * 1000.0).round();
    if millis == 0.0 {
        "0 ms".to_string()
    } else if millis > 0.0 {
        format!("+{} ms", trim_decimal(format!("{millis:.0}")))
    } else {
        format!("-{} ms", trim_decimal(format!("{:.0}", -millis)))
    }
}

fn trim_decimal(text: String) -> String {
    match text.split_once('.') {
        Some((whole, fraction)) => {
            let fraction = fraction.trim_end_matches('0');
            if fraction.is_empty() {
                whole.to_string()
            } else {
                format!("{whole}.{fraction}")
            }
        }
        None => text,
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
            file_size_bytes: Some(4_294_967_296),
            video_codec: Some(" h264 ".to_string()),
            video_width: Some(1920),
            video_height: Some(1080),
            video_fps: Some(23.976),
            video_fps_estimated: Some(59.94),
            video_bitrate_bps: Some(8_000_000),
            video_pixel_format: Some("yuv420p".to_string()),
            video_color_matrix: Some("bt709".to_string()),
            video_color_transfer: Some("bt709".to_string()),
            video_color_primaries: Some("bt709".to_string()),
            video_color_range: Some("tv".to_string()),
            video_decoder: Some("h264".to_string()),
            video_hwdec: Some(" vaapi ".to_string()),
            audio_codec: Some("aac".to_string()),
            audio_channels: Some(6),
            audio_channel_layout: Some(" 5.1 ".to_string()),
            audio_sample_rate: Some(48_000),
            audio_bitrate_bps: Some(384_000),
            dropped_frames: Some(2),
            decoder_dropped_frames: Some(1),
            buffered_secs: Some(12.5),
            cache_paused: Some(true),
            av_sync_secs: Some(-0.012),
        }
        .sanitized();
        let value = serde_json::to_value(&info).expect("serialize media info");
        assert_eq!(value["container"], "matroska,webm");
        assert_eq!(value["file_size_bytes"], 4_294_967_296_u64);
        assert_eq!(value["video_fps_estimated"], 59.94);
        assert_eq!(value["video_hwdec"], "vaapi");
        assert_eq!(value["audio_channel_layout"], "5.1");
        assert_eq!(value["cache_paused"], true);
        let parsed: MediaInfo = serde_json::from_value(value.clone()).expect("parse media info");
        assert_eq!(parsed, info);

        let garbage = MediaInfo {
            container: Some("\n".to_string()),
            file_size_bytes: Some(0),
            video_width: Some(0),
            video_fps: Some(f64::NAN),
            video_fps_estimated: Some(0.0),
            video_bitrate_bps: Some(0),
            video_hwdec: Some("\u{7}vaapi\n".to_string()),
            audio_channels: Some(0),
            audio_channel_layout: Some("  ".to_string()),
            audio_bitrate_bps: Some(0),
            buffered_secs: Some(-1.0),
            av_sync_secs: Some(f64::INFINITY),
            ..MediaInfo::default()
        }
        .sanitized();
        assert_eq!(garbage.container, None);
        assert_eq!(garbage.file_size_bytes, None);
        assert_eq!(garbage.video_width, None);
        assert_eq!(garbage.video_fps, None);
        assert_eq!(garbage.video_fps_estimated, None);
        assert_eq!(garbage.video_bitrate_bps, None);
        assert_eq!(garbage.video_hwdec.as_deref(), Some("vaapi"));
        assert_eq!(garbage.audio_channels, None);
        assert_eq!(garbage.audio_channel_layout, None);
        assert_eq!(garbage.audio_bitrate_bps, None);
        assert_eq!(garbage.buffered_secs, None);
        assert_eq!(garbage.av_sync_secs, None);

        let partial: MediaInfo = serde_json::from_value(json!({ "container": "mp4" }))
            .expect("partial media info uses defaults");
        assert_eq!(partial.container.as_deref(), Some("mp4"));
        assert_eq!(partial.video_codec, None);
        assert_eq!(partial.file_size_bytes, None);
    }

    #[test]
    fn format_file_size_and_bitrate_units_promote_after_rounding() {
        assert_eq!(format_file_size(0), "0 B");
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(1023), "1023 B");
        assert_eq!(format_file_size(1024), "1 KB");
        assert_eq!(format_file_size(1536), "1.5 KB");
        assert_eq!(
            format_file_size(1024 * 1024 - 1),
            "1 MB",
            "rounded 1024 KB promotes into MB"
        );
        assert_eq!(format_file_size(12_582_912), "12 MB");
        assert_eq!(format_file_size(1_572_864), "1.5 MB");
        assert_eq!(format_file_size(1_234_567_890), "1.15 GB");
        assert_eq!(
            format_file_size(1024 * 1024 * 1024 - 1),
            "1 GB",
            "rounded 1024 MB promotes into GB"
        );
        assert_eq!(format_file_size(1_099_511_627_776), "1 TB");

        assert_eq!(format_bitrate(0), "0 bps");
        assert_eq!(format_bitrate(900), "900 bps");
        assert_eq!(format_bitrate(1_234), "1.2 kbps");
        assert_eq!(format_bitrate(384_000), "384 kbps");
        assert_eq!(format_bitrate(384_500), "384.5 kbps");
        assert_eq!(
            format_bitrate(999_949),
            "999.9 kbps",
            "values below the rounding boundary stay in kbps"
        );
        assert_eq!(
            format_bitrate(999_950),
            "1 Mbps",
            "rounded 1000.0 kbps promotes into Mbps"
        );
        assert_eq!(format_bitrate(1_000_000), "1 Mbps");
        assert_eq!(format_bitrate(8_000_000), "8 Mbps");
        assert_eq!(format_bitrate(8_500_000), "8.5 Mbps");
        assert_eq!(format_bitrate(8_050_000), "8.05 Mbps");
    }

    #[test]
    fn format_fps_resolution_sample_rate_and_channels() {
        assert_eq!(
            format_frame_rate(23.976),
            "23.976 fps",
            "three decimal places"
        );
        assert_eq!(format_frame_rate(29.970), "29.97 fps");
        assert_eq!(format_frame_rate(29.9999), "30 fps");
        assert_eq!(format_frame_rate(60.0), "60 fps");
        assert_eq!(format_frame_rate(0.0), "0 fps");
        assert_eq!(format_dimensions(1920, 1080), "1920 × 1080");
        assert_eq!(format_sample_rate(48_000), "48 kHz");
        assert_eq!(format_sample_rate(44_100), "44.1 kHz");
        assert_eq!(format_sample_rate(800), "800 Hz");
        assert_eq!(format_channel_count(1), "1 channel");
        assert_eq!(format_channel_count(2), "2 channels");
        assert_eq!(format_channel_count(6), "6 channels");
    }

    #[test]
    fn format_health_values_joins_or_omits_missing_fields() {
        assert_eq!(
            format_dropped_frames(Some(3), Some(1)).as_deref(),
            Some("3 output · 1 decoder")
        );
        assert_eq!(
            format_dropped_frames(Some(3), None).as_deref(),
            Some("3 output")
        );
        assert_eq!(
            format_dropped_frames(None, Some(1)).as_deref(),
            Some("1 decoder")
        );
        assert_eq!(format_dropped_frames(None, None), None);

        assert_eq!(
            format_buffered_duration(Some(12.5), Some(false)).as_deref(),
            Some("12.5 s"),
            "one decimal place"
        );
        assert_eq!(
            format_buffered_duration(Some(9.96), None).as_deref(),
            Some("10 s"),
            "one-decimal rounding boundary"
        );
        assert_eq!(
            format_buffered_duration(Some(9.0), Some(true)).as_deref(),
            Some("9 s · waiting for cache")
        );
        assert_eq!(
            format_buffered_duration(None, Some(true)).as_deref(),
            Some("Waiting for cache")
        );
        assert_eq!(format_buffered_duration(None, Some(false)), None);

        assert_eq!(format_av_sync(-0.012), "-12 ms");
        assert_eq!(format_av_sync(0.004), "+4 ms");
        assert_eq!(format_av_sync(0.0), "0 ms");
        assert_eq!(format_av_sync(0.0004), "0 ms");
        assert_eq!(format_av_sync(-0.0004), "0 ms");
        assert_eq!(format_av_sync(0.0006), "+1 ms");
    }

    #[test]
    fn info_model_groups_rows_and_omits_unknown_fields() {
        let full = MediaInfo {
            container: Some("matroska,webm".to_string()),
            file_size_bytes: Some(4_294_967_296),
            video_codec: Some("hevc".to_string()),
            video_width: Some(3840),
            video_height: Some(2160),
            video_fps: Some(23.976),
            video_bitrate_bps: Some(40_000_000),
            video_pixel_format: Some("yuv420p10le".to_string()),
            video_color_matrix: Some("bt2020nc".to_string()),
            video_color_transfer: Some("smpte2084".to_string()),
            video_color_primaries: Some("bt2020".to_string()),
            video_color_range: Some("limited".to_string()),
            video_decoder: Some("hevc".to_string()),
            video_hwdec: Some("vaapi".to_string()),
            audio_codec: Some("eac3".to_string()),
            audio_channels: Some(6),
            audio_channel_layout: Some("5.1".to_string()),
            audio_sample_rate: Some(48_000),
            audio_bitrate_bps: Some(640_000),
            dropped_frames: Some(2),
            decoder_dropped_frames: Some(1),
            buffered_secs: Some(8.0),
            cache_paused: Some(false),
            av_sync_secs: Some(-0.012),
            ..MediaInfo::default()
        };
        let menu = PlayerMenuInfo::from_media_info(&full);
        assert!(!menu.is_empty());
        let titles: Vec<&str> = menu.groups.iter().map(|group| group.title).collect();
        assert_eq!(titles, vec!["Media", "Video", "Audio", "Stream health"]);
        let all_rows: Vec<&PlayerMenuInfoRow> = menu
            .groups
            .iter()
            .flat_map(|group| group.rows.iter())
            .collect();
        let row = |id: &str| {
            all_rows
                .iter()
                .find(|row| row.id == id)
                .unwrap_or_else(|| panic!("missing info row {id}"))
        };
        assert_eq!(row("container").value, "matroska,webm");
        assert_eq!(row("container").aria_label, "Container: matroska,webm");
        assert_eq!(row("file_size").value, "4 GB");
        assert_eq!(row("video_codec").value, "hevc");
        assert_eq!(row("resolution").value, "3840 × 2160");
        assert_eq!(row("frame_rate").value, "23.976 fps");
        assert_eq!(row("video_bitrate").value, "40 Mbps");
        assert_eq!(row("color_format").value, "yuv420p10le");
        assert_eq!(row("color_matrix").value, "bt2020nc");
        assert_eq!(row("color_primaries").value, "bt2020");
        assert_eq!(row("color_transfer").value, "smpte2084");
        assert_eq!(row("color_range").value, "limited");
        assert_eq!(row("video_decoder").value, "hevc");
        assert_eq!(row("hardware_decode").value, "vaapi");
        assert_eq!(row("audio_codec").value, "eac3");
        assert_eq!(row("channels").value, "6 channels");
        assert_eq!(row("channel_layout").value, "5.1");
        assert_eq!(row("sample_rate").value, "48 kHz");
        assert_eq!(row("audio_bitrate").value, "640 kbps");
        assert_eq!(row("dropped_frames").value, "2 output · 1 decoder");
        assert_eq!(row("buffered").value, "8 s");
        assert_eq!(row("av_sync").value, "-12 ms");

        assert!(PlayerMenuInfo::from_media_info(&MediaInfo::default()).is_empty());

        let partial = MediaInfo {
            container: Some("mp4".to_string()),
            video_codec: Some("h264".to_string()),
            video_width: Some(1920),
            audio_codec: Some("aac".to_string()),
            decoder_dropped_frames: Some(0),
            ..MediaInfo::default()
        };
        let menu = PlayerMenuInfo::from_media_info(&partial);
        let titles: Vec<&str> = menu.groups.iter().map(|group| group.title).collect();
        assert_eq!(titles, vec!["Media", "Video", "Audio", "Stream health"]);
        let ids: Vec<&str> = menu
            .groups
            .iter()
            .flat_map(|group| group.rows.iter().map(|row| row.id))
            .collect();
        assert_eq!(
            ids,
            vec!["container", "video_codec", "audio_codec", "dropped_frames"],
            "incomplete dimensions and missing fields are omitted, zero decoder drops remain"
        );
    }

    #[test]
    fn info_model_marks_estimated_frame_rate_and_joins_mismatched_fps() {
        let estimated_only = MediaInfo {
            video_fps_estimated: Some(59.94),
            ..MediaInfo::default()
        };
        let menu = PlayerMenuInfo::from_media_info(&estimated_only);
        assert_eq!(menu.groups[0].rows[0].value, "59.94 fps (estimated)");

        let mismatched = MediaInfo {
            video_fps: Some(23.976),
            video_fps_estimated: Some(59.94),
            ..MediaInfo::default()
        };
        let menu = PlayerMenuInfo::from_media_info(&mismatched);
        assert_eq!(
            menu.groups[0].rows[0].value,
            "23.976 fps · 59.94 fps estimated"
        );

        let matching = MediaInfo {
            video_fps: Some(60.0),
            video_fps_estimated: Some(60.01),
            ..MediaInfo::default()
        };
        let menu = PlayerMenuInfo::from_media_info(&matching);
        assert_eq!(menu.groups[0].rows[0].value, "60 fps");
    }
}
