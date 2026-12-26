use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) const EQ_BAND_COUNT: usize = 10;
pub(crate) const EQ_BAND_MIN_DB: f32 = -12.0;
pub(crate) const EQ_BAND_MAX_DB: f32 = 12.0;
pub(crate) const DEFAULT_SEEK_STEP_SECS: u32 = 10;
pub(crate) const SEEK_STEP_CHOICES: [u32; 4] = [5, 10, 15, 30];
pub(crate) const SUBTITLE_SIZE_MIN_PERCENT: u32 = 50;
pub(crate) const SUBTITLE_SIZE_MAX_PERCENT: u32 = 300;
const MAX_TEXT_CHARS: usize = 128;
const MAX_FILTER_CHARS: usize = 512;
const MAX_CODEPAGE_CHARS: usize = 64;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PlayerPreferences {
    pub(crate) video: VideoAdjustments,
    pub(crate) subtitle_style: SubtitleStyle,
    pub(crate) audio_effects: AudioEffects,
    pub(crate) playback: PlaybackExtras,
}

impl PlayerPreferences {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            video: self.video.sanitized(),
            subtitle_style: self.subtitle_style.sanitized(),
            audio_effects: self.audio_effects.sanitized(),
            playback: self.playback.sanitized(),
        }
    }

    pub(crate) fn from_legacy_flat(subtitle_size: u32) -> Self {
        let mut preferences = Self::default();
        preferences.subtitle_style.size_percent =
            subtitle_size.clamp(SUBTITLE_SIZE_MIN_PERCENT, SUBTITLE_SIZE_MAX_PERCENT);
        preferences
    }

    pub(crate) fn from_json_value(value: Option<&Value>) -> Self {
        let Some(object) = value.and_then(Value::as_object) else {
            return Self::default();
        };
        Self {
            video: parse_section(object.get("video"), VideoAdjustments::sanitized),
            subtitle_style: parse_section(object.get("subtitle_style"), SubtitleStyle::sanitized),
            audio_effects: parse_section(object.get("audio_effects"), AudioEffects::sanitized),
            playback: parse_section(object.get("playback"), PlaybackExtras::sanitized),
        }
    }

    pub(crate) fn to_json_value(&self) -> Value {
        serde_json::to_value(self.sanitized()).unwrap_or(Value::Null)
    }
}

fn parse_section<T>(value: Option<&Value>, sanitize: impl FnOnce(&T) -> T) -> T
where
    T: DeserializeOwned + Default,
{
    value
        .and_then(|value| serde_json::from_value::<T>(value.clone()).ok())
        .map_or_else(T::default, |parsed| sanitize(&parsed))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct VideoAdjustments {
    pub(crate) aspect: AspectRatio,
    pub(crate) crop: CropPreset,
    pub(crate) zoom: ZoomMode,
    pub(crate) rotation: Rotation,
    pub(crate) flip: FlipMode,
    pub(crate) deinterlace: DeinterlaceMode,
    pub(crate) brightness: f32,
    pub(crate) contrast: f32,
    pub(crate) saturation: f32,
    pub(crate) gamma: f32,
    pub(crate) hue: f32,
    pub(crate) custom_filters: String,
}

impl Default for VideoAdjustments {
    fn default() -> Self {
        Self {
            aspect: AspectRatio::Auto,
            crop: CropPreset::Off,
            zoom: ZoomMode::Fit,
            rotation: Rotation::None,
            flip: FlipMode::None,
            deinterlace: DeinterlaceMode::Off,
            brightness: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            gamma: 1.0,
            hue: 0.0,
            custom_filters: String::new(),
        }
    }
}

impl VideoAdjustments {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            aspect: self.aspect,
            crop: self.crop,
            zoom: self.zoom,
            rotation: self.rotation,
            flip: self.flip,
            deinterlace: self.deinterlace,
            brightness: clamp_finite(self.brightness, 0.0, -1.0, 1.0),
            contrast: clamp_finite(self.contrast, 1.0, 0.0, 2.0),
            saturation: clamp_finite(self.saturation, 1.0, 0.0, 2.0),
            gamma: clamp_finite(self.gamma, 1.0, 0.1, 3.0),
            hue: clamp_finite(self.hue, 0.0, -180.0, 180.0),
            custom_filters: sanitize_filter_text(&self.custom_filters),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AspectRatio {
    #[default]
    Auto,
    Standard16x9,
    Standard4x3,
    Wide21x9,
    Square,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CropPreset {
    #[default]
    Off,
    Fill,
    Standard16x9,
    Standard4x3,
    Wide21x9,
    Square,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ZoomMode {
    #[default]
    Fit,
    Fill,
    Half,
    Native,
    Double,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Rotation {
    #[default]
    None,
    Clockwise90,
    Clockwise180,
    Clockwise270,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FlipMode {
    #[default]
    None,
    Horizontal,
    Vertical,
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DeinterlaceMode {
    #[default]
    Off,
    Auto,
    Yadif,
    Bwdif,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SubtitleStyle {
    pub(crate) font_family: String,
    pub(crate) size_percent: u32,
    pub(crate) text_color: RgbaColor,
    pub(crate) background_color: RgbaColor,
    pub(crate) position: SubtitlePosition,
    pub(crate) outline_px: f32,
    pub(crate) shadow_px: f32,
    pub(crate) ass_override: AssOverride,
    pub(crate) codepage: Option<String>,
    pub(crate) embedded_fonts: bool,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            font_family: String::new(),
            size_percent: 100,
            text_color: RgbaColor {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
            background_color: RgbaColor {
                r: 0,
                g: 0,
                b: 0,
                a: 128,
            },
            position: SubtitlePosition::Bottom,
            outline_px: 1.0,
            shadow_px: 0.0,
            ass_override: AssOverride::Scale,
            codepage: None,
            embedded_fonts: true,
        }
    }
}

impl SubtitleStyle {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            font_family: sanitize_text(&self.font_family, MAX_TEXT_CHARS),
            size_percent: self
                .size_percent
                .clamp(SUBTITLE_SIZE_MIN_PERCENT, SUBTITLE_SIZE_MAX_PERCENT),
            text_color: self.text_color,
            background_color: self.background_color,
            position: self.position,
            outline_px: clamp_finite(self.outline_px, 1.0, 0.0, 8.0),
            shadow_px: clamp_finite(self.shadow_px, 0.0, 0.0, 8.0),
            ass_override: self.ass_override,
            codepage: self
                .codepage
                .as_deref()
                .map(|value| sanitize_text(value, MAX_CODEPAGE_CHARS))
                .filter(|value| !value.is_empty()),
            embedded_fonts: self.embedded_fonts,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RgbaColor {
    pub(crate) r: u8,
    pub(crate) g: u8,
    pub(crate) b: u8,
    pub(crate) a: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SubtitlePosition {
    #[default]
    Bottom,
    LowerThird,
    Middle,
    Top,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AssOverride {
    No,
    #[default]
    Scale,
    Yes,
    Force,
    Strip,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent persisted audio effect toggles"
)]
pub(crate) struct AudioEffects {
    pub(crate) equalizer: Equalizer,
    pub(crate) compressor: bool,
    pub(crate) normalizer: bool,
    pub(crate) stereo_widen: f32,
    pub(crate) crossfeed: f32,
    pub(crate) spatializer: bool,
    pub(crate) stereo_mode: StereoMode,
    pub(crate) pitch_semitones: f32,
    pub(crate) pitch_correction: bool,
    pub(crate) custom_filters: String,
}

impl Default for AudioEffects {
    fn default() -> Self {
        Self {
            equalizer: Equalizer::default(),
            compressor: false,
            normalizer: false,
            stereo_widen: 0.0,
            crossfeed: 0.0,
            spatializer: false,
            stereo_mode: StereoMode::Stereo,
            pitch_semitones: 0.0,
            pitch_correction: false,
            custom_filters: String::new(),
        }
    }
}

impl AudioEffects {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            equalizer: self.equalizer.sanitized(),
            compressor: self.compressor,
            normalizer: self.normalizer,
            stereo_widen: clamp_finite(self.stereo_widen, 0.0, 0.0, 1.0),
            crossfeed: clamp_finite(self.crossfeed, 0.0, 0.0, 1.0),
            spatializer: self.spatializer,
            stereo_mode: self.stereo_mode,
            pitch_semitones: clamp_finite(self.pitch_semitones, 0.0, -12.0, 12.0),
            pitch_correction: self.pitch_correction,
            custom_filters: sanitize_filter_text(&self.custom_filters),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Equalizer {
    pub(crate) enabled: bool,
    pub(crate) preamp_db: f32,
    pub(crate) bands_db: [f32; EQ_BAND_COUNT],
}

impl Default for Equalizer {
    fn default() -> Self {
        Self {
            enabled: false,
            preamp_db: 0.0,
            bands_db: [0.0; EQ_BAND_COUNT],
        }
    }
}

impl Equalizer {
    pub(crate) fn sanitized(&self) -> Self {
        let mut bands_db = [0.0; EQ_BAND_COUNT];
        for (target, source) in bands_db.iter_mut().zip(self.bands_db) {
            *target = clamp_finite(source, 0.0, EQ_BAND_MIN_DB, EQ_BAND_MAX_DB);
        }
        Self {
            enabled: self.enabled,
            preamp_db: clamp_finite(self.preamp_db, 0.0, EQ_BAND_MIN_DB, EQ_BAND_MAX_DB),
            bands_db,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StereoMode {
    #[default]
    Stereo,
    Mono,
    Left,
    Right,
    Reverse,
    Karaoke,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PlaybackExtras {
    pub(crate) repeat: RepeatMode,
    pub(crate) exact_seek: bool,
    pub(crate) seek_step_secs: u32,
}

impl Default for PlaybackExtras {
    fn default() -> Self {
        Self {
            repeat: RepeatMode::Off,
            exact_seek: false,
            seek_step_secs: DEFAULT_SEEK_STEP_SECS,
        }
    }
}

impl PlaybackExtras {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            repeat: self.repeat,
            exact_seek: self.exact_seek,
            seek_step_secs: if SEEK_STEP_CHOICES.contains(&self.seek_step_secs) {
                self.seek_step_secs
            } else {
                DEFAULT_SEEK_STEP_SECS
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RepeatMode {
    #[default]
    Off,
    File,
}

const fn clamp_finite(value: f32, default: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

fn sanitize_text(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

fn sanitize_filter_text(value: &str) -> String {
    let flattened: String = value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let collapsed = flattened.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(MAX_FILTER_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_are_flat_and_neutral() {
        let defaults = PlayerPreferences::default();
        assert_eq!(defaults.video.aspect, AspectRatio::Auto);
        assert_eq!(defaults.video.zoom, ZoomMode::Fit);
        assert_eq!(defaults.video.brightness, 0.0);
        assert_eq!(defaults.video.contrast, 1.0);
        assert_eq!(defaults.video.saturation, 1.0);
        assert_eq!(defaults.video.gamma, 1.0);
        assert_eq!(defaults.video.hue, 0.0);
        assert_eq!(defaults.subtitle_style.size_percent, 100);
        assert_eq!(defaults.subtitle_style.position, SubtitlePosition::Bottom);
        assert_eq!(defaults.subtitle_style.ass_override, AssOverride::Scale);
        assert!(defaults.subtitle_style.embedded_fonts);
        assert_eq!(defaults.audio_effects.equalizer.bands_db, [0.0; 10]);
        assert_eq!(defaults.audio_effects.stereo_mode, StereoMode::Stereo);
        assert_eq!(defaults.playback.repeat, RepeatMode::Off);
        assert!(!defaults.playback.exact_seek);
        assert_eq!(defaults.playback.seek_step_secs, 10);
        assert_eq!(defaults, defaults.sanitized());
    }

    #[test]
    fn sanitize_clamps_ranges_and_text() {
        let raw = PlayerPreferences {
            video: VideoAdjustments {
                brightness: 9.0,
                contrast: f32::NAN,
                saturation: -2.0,
                gamma: f32::INFINITY,
                hue: -999.0,
                custom_filters: "  scale=2\r\n\tcrop=1:1  ".to_string(),
                ..VideoAdjustments::default()
            },
            subtitle_style: SubtitleStyle {
                font_family: "  Fira\u{0000}Sans\n ".to_string(),
                size_percent: 900,
                outline_px: 99.0,
                shadow_px: -4.0,
                codepage: Some("  UTF-8\n ".to_string()),
                ..SubtitleStyle::default()
            },
            audio_effects: AudioEffects {
                equalizer: Equalizer {
                    enabled: true,
                    preamp_db: -99.0,
                    bands_db: [99.0, -99.0, f32::NAN, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                },
                stereo_widen: 3.0,
                crossfeed: f32::NAN,
                pitch_semitones: 20.0,
                custom_filters: "  volume=2 ".to_string(),
                ..AudioEffects::default()
            },
            playback: PlaybackExtras {
                seek_step_secs: 12,
                ..PlaybackExtras::default()
            },
        }
        .sanitized();
        assert_eq!(raw.video.brightness, 1.0);
        assert_eq!(raw.video.contrast, 1.0);
        assert_eq!(raw.video.saturation, 0.0);
        assert_eq!(raw.video.gamma, 1.0);
        assert_eq!(raw.video.hue, -180.0);
        assert_eq!(raw.video.custom_filters, "scale=2 crop=1:1");
        assert_eq!(raw.subtitle_style.font_family, "FiraSans");
        assert_eq!(raw.subtitle_style.size_percent, 300);
        assert_eq!(raw.subtitle_style.outline_px, 8.0);
        assert_eq!(raw.subtitle_style.shadow_px, 0.0);
        assert_eq!(raw.subtitle_style.codepage.as_deref(), Some("UTF-8"));
        assert_eq!(raw.audio_effects.equalizer.preamp_db, -12.0);
        assert_eq!(raw.audio_effects.equalizer.bands_db[0], 12.0);
        assert_eq!(raw.audio_effects.equalizer.bands_db[1], -12.0);
        assert_eq!(raw.audio_effects.equalizer.bands_db[2], 0.0);
        assert_eq!(raw.audio_effects.equalizer.bands_db[3], 3.0);
        assert_eq!(raw.audio_effects.stereo_widen, 1.0);
        assert_eq!(raw.audio_effects.crossfeed, 0.0);
        assert_eq!(raw.audio_effects.pitch_semitones, 12.0);
        assert_eq!(raw.audio_effects.custom_filters, "volume=2");
        assert_eq!(raw.playback.seek_step_secs, 10);
    }

    #[test]
    fn json_roundtrip_and_partial_sections_use_defaults() {
        let custom = PlayerPreferences {
            video: VideoAdjustments {
                aspect: AspectRatio::Standard16x9,
                rotation: Rotation::Clockwise90,
                flip: FlipMode::Horizontal,
                brightness: 0.25,
                ..VideoAdjustments::default()
            },
            subtitle_style: SubtitleStyle {
                size_percent: 125,
                position: SubtitlePosition::Top,
                ass_override: AssOverride::No,
                codepage: Some("windows-1252".to_string()),
                ..SubtitleStyle::default()
            },
            audio_effects: AudioEffects {
                equalizer: Equalizer {
                    enabled: true,
                    preamp_db: -3.0,
                    bands_db: [1.0, 2.0, 3.0, 4.0, 5.0, -1.0, -2.0, -3.0, -4.0, -5.0],
                },
                stereo_mode: StereoMode::Karaoke,
                pitch_semitones: -4.0,
                ..AudioEffects::default()
            },
            playback: PlaybackExtras {
                repeat: RepeatMode::File,
                exact_seek: true,
                seek_step_secs: 30,
            },
        };
        let value = custom.to_json_value();
        assert_eq!(value["video"]["aspect"], "standard16x9");
        assert_eq!(value["playback"]["seek_step_secs"], 30);
        assert_eq!(PlayerPreferences::from_json_value(Some(&value)), custom);

        let partial = PlayerPreferences::from_json_value(Some(&json!({
            "video": { "brightness": 2.0 },
            "playback": { "exact_seek": true, "seek_step_secs": 15 },
        })));
        assert_eq!(partial.video.brightness, 1.0);
        assert_eq!(partial.video.contrast, 1.0);
        assert!(partial.playback.exact_seek);
        assert_eq!(partial.playback.seek_step_secs, 15);

        let malformed = PlayerPreferences::from_json_value(Some(&json!({
            "video": "not-an-object",
            "audio_effects": { "equalizer": { "enabled": true, "bands_db": "bad" } },
        })));
        assert_eq!(malformed.video, VideoAdjustments::default());
        assert_eq!(malformed.audio_effects, AudioEffects::default());

        assert_eq!(
            PlayerPreferences::from_json_value(None),
            PlayerPreferences::default()
        );
        let legacy = PlayerPreferences::from_legacy_flat(150);
        assert_eq!(legacy.subtitle_style.size_percent, 150);
        assert_eq!(
            PlayerPreferences::from_legacy_flat(999)
                .subtitle_style
                .size_percent,
            300
        );
    }
}
