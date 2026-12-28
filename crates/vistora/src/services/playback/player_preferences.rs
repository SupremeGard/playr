use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::capture::CapturePreferences;

pub(crate) const EQ_BAND_COUNT: usize = 10;
pub(crate) const EQ_BAND_MIN_DB: f32 = -12.0;
pub(crate) const EQ_BAND_MAX_DB: f32 = 12.0;
pub(crate) const EQ_PRESET_NAME_MAX_CHARS: usize = 32;
pub(crate) const MAX_SAVED_EQ_PRESETS: usize = 16;
pub(crate) const PITCH_SEMITONES_MIN: f32 = -12.0;
pub(crate) const PITCH_SEMITONES_MAX: f32 = 12.0;
pub(crate) const DEFAULT_SEEK_STEP_SECS: u32 = 10;
pub(crate) const SEEK_STEP_CHOICES: [u32; 4] = [5, 10, 15, 30];
pub(crate) const SUBTITLE_SIZE_MIN_PERCENT: u32 = 50;
pub(crate) const SUBTITLE_SIZE_MAX_PERCENT: u32 = 300;
pub(crate) const VOLUME_CEILING_CHOICES: [u32; 3] = [100, 150, 200];
pub(crate) const DEFAULT_VOLUME_CEILING_PERCENT: u32 = 100;
const MAX_TEXT_CHARS: usize = 128;
const MAX_FILTER_CHARS: usize = 512;
const MAX_CODEPAGE_CHARS: usize = 64;
const MAX_DEVICE_NAME_CHARS: usize = 128;

#[must_use]
pub(crate) const fn sanitize_volume_ceiling(percent: u32) -> u32 {
    if percent <= 125 {
        VOLUME_CEILING_CHOICES[0]
    } else if percent <= 175 {
        VOLUME_CEILING_CHOICES[1]
    } else {
        VOLUME_CEILING_CHOICES[2]
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum AudioOutputDeviceSelection {
    #[default]
    Auto,
    Named(String),
}

impl AudioOutputDeviceSelection {
    #[must_use]
    pub(crate) fn from_raw(value: &str) -> Self {
        let cleaned = sanitize_text(value, MAX_DEVICE_NAME_CHARS);
        if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("auto") {
            Self::Auto
        } else {
            Self::Named(cleaned)
        }
    }

    #[must_use]
    pub(crate) fn sanitized(&self) -> Self {
        match self {
            Self::Auto => Self::Auto,
            Self::Named(name) => Self::from_raw(name),
        }
    }

    #[must_use]
    pub(crate) fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Auto, Self::Auto) => true,
            (Self::Named(left), Self::Named(right)) => left.eq_ignore_ascii_case(right),
            _ => false,
        }
    }
}

impl Serialize for AudioOutputDeviceSelection {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::Auto => serializer.serialize_str("auto"),
            Self::Named(name) => serializer.serialize_str(name),
        }
    }
}

impl<'de> Deserialize<'de> for AudioOutputDeviceSelection {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::from_raw(&raw))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PlayerPreferences {
    pub(crate) video: VideoAdjustments,
    pub(crate) subtitle_style: SubtitleStyle,
    pub(crate) audio: AudioPreferences,
    pub(crate) audio_effects: AudioEffects,
    pub(crate) playback: PlaybackExtras,
    pub(crate) capture: CapturePreferences,
}

impl PlayerPreferences {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            video: self.video.sanitized(),
            subtitle_style: self.subtitle_style.sanitized(),
            audio: self.audio.sanitized(),
            audio_effects: self.audio_effects.sanitized(),
            playback: self.playback.sanitized(),
            capture: self.capture.sanitized(),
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
            audio: parse_section(object.get("audio"), AudioPreferences::sanitized),
            audio_effects: parse_section(object.get("audio_effects"), AudioEffects::sanitized),
            playback: parse_section(object.get("playback"), PlaybackExtras::sanitized),
            capture: parse_section(object.get("capture"), CapturePreferences::sanitized),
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
    pub(crate) pan_x: f32,
    pub(crate) pan_y: f32,
    pub(crate) high_quality_scaling: bool,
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
            pan_x: 0.0,
            pan_y: 0.0,
            high_quality_scaling: false,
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
            pan_x: clamp_finite(self.pan_x, 0.0, -1.0, 1.0),
            pan_y: clamp_finite(self.pan_y, 0.0, -1.0, 1.0),
            high_quality_scaling: self.high_quality_scaling,
            custom_filters: sanitize_filter_text(&self.custom_filters),
        }
    }

    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    #[must_use]
    pub(crate) fn is_neutral(&self) -> bool {
        self.sanitized() == Self::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FilterChainError {
    ControlCharacter,
    ForbiddenCharacter(char),
    UnbalancedParentheses,
    EmptyFilter,
    InvalidFilterName,
    ForbiddenFilter,
    EmptyFilterArgument,
    ForbiddenFilterArgument,
    UrlNotAllowed,
    TooLong,
}

impl FilterChainError {
    #[must_use]
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::ControlCharacter => "filter text cannot contain control characters",
            Self::ForbiddenCharacter(_) => "filter text contains a disallowed character",
            Self::UnbalancedParentheses => "filter text has unbalanced parentheses",
            Self::EmptyFilter => "filter chain contains an empty filter",
            Self::InvalidFilterName => "filter names must use letters, digits, `_`, or `-`",
            Self::ForbiddenFilter => "this filter is not allowed in custom filters",
            Self::EmptyFilterArgument => "filter arguments cannot be empty",
            Self::ForbiddenFilterArgument => "filter arguments contain disallowed characters",
            Self::UrlNotAllowed => "URLs are not allowed in custom filters",
            Self::TooLong => "filter text is too long",
        }
    }
}

impl std::fmt::Display for FilterChainError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ForbiddenCharacter(ch) => write!(
                formatter,
                "filter text contains a disallowed character ({ch:?})"
            ),
            _ => formatter.write_str(self.message()),
        }
    }
}

impl std::error::Error for FilterChainError {}

const FORBIDDEN_FILTER_NAME_PARTS: [&str; 18] = [
    "movie",
    "amovie",
    "subtitles",
    "ass",
    "sub",
    "drawtext",
    "sendcmd",
    "asendcmd",
    "zmq",
    "opencl",
    "vulkan",
    "frei0r",
    "ladspa",
    "lv2",
    "dnn",
    "lavfi",
    "concat",
    "streamselect",
];
const FORBIDDEN_AUDIO_FILTER_NAMES: [&str; 10] = [
    "aevalsrc",
    "anoisesrc",
    "anullsrc",
    "sine",
    "azmq",
    "afir",
    "amovie",
    "asrc",
    "asendcmd",
    "movie",
];
const FORBIDDEN_FILTER_ARG_CHARS: [char; 12] =
    [';', '|', '&', '$', '`', '\\', '<', '>', '[', ']', '{', '}'];
const FORBIDDEN_FILTER_SCHEMES: [&str; 9] = [
    "://", "http:", "https:", "ftp:", "file:", "smb:", "data:", "concat:", "av:",
];

pub(crate) fn validate_filter_chain(value: &str) -> Result<(), FilterChainError> {
    if value.chars().count() > MAX_FILTER_CHARS {
        return Err(FilterChainError::TooLong);
    }
    if value.chars().any(char::is_control) {
        return Err(FilterChainError::ControlCharacter);
    }
    if value.trim().is_empty() {
        return Ok(());
    }
    for ch in value.chars() {
        if FORBIDDEN_FILTER_ARG_CHARS.contains(&ch) || ch == '"' || ch == '\'' {
            return Err(FilterChainError::ForbiddenCharacter(ch));
        }
    }
    let mut depth: i32 = 0;
    for ch in value.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return Err(FilterChainError::UnbalancedParentheses);
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(FilterChainError::UnbalancedParentheses);
    }
    let lower = value.to_ascii_lowercase();
    if FORBIDDEN_FILTER_SCHEMES
        .iter()
        .any(|scheme| lower.contains(scheme))
    {
        return Err(FilterChainError::UrlNotAllowed);
    }
    for segment in value.split(',') {
        let filter = segment.trim();
        if filter.is_empty() {
            return Err(FilterChainError::EmptyFilter);
        }
        if filter.chars().any(char::is_whitespace) {
            return Err(FilterChainError::InvalidFilterName);
        }
        let (name, args) = match filter.split_once('=') {
            Some((name, args)) => (name, Some(args)),
            None => (filter, None),
        };
        if !valid_filter_name(name) {
            return Err(FilterChainError::InvalidFilterName);
        }
        if FORBIDDEN_FILTER_NAME_PARTS
            .iter()
            .any(|forbidden| name.eq_ignore_ascii_case(forbidden))
        {
            return Err(FilterChainError::ForbiddenFilter);
        }
        if let Some(args) = args {
            if args.is_empty() {
                return Err(FilterChainError::EmptyFilterArgument);
            }
            if args.chars().any(|ch| !safe_filter_argument_char(ch)) {
                return Err(FilterChainError::ForbiddenFilterArgument);
            }
            let args_lower = args.to_ascii_lowercase();
            if FORBIDDEN_FILTER_SCHEMES
                .iter()
                .any(|scheme| args_lower.contains(scheme))
            {
                return Err(FilterChainError::UrlNotAllowed);
            }
        }
    }
    Ok(())
}

pub(crate) fn normalize_filter_chain(value: &str) -> String {
    value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

pub(crate) fn validate_audio_filter_chain(value: &str) -> Result<(), FilterChainError> {
    validate_filter_chain(value)?;
    for segment in value.split(',') {
        let filter = segment.trim();
        let name = filter
            .split_once('=')
            .map_or(filter, |(name, _arguments)| name);
        if FORBIDDEN_AUDIO_FILTER_NAMES
            .iter()
            .any(|forbidden| name.eq_ignore_ascii_case(forbidden))
        {
            return Err(FilterChainError::ForbiddenFilter);
        }
    }
    Ok(())
}

fn valid_filter_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.as_bytes()[0].is_ascii_alphabetic()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

const fn safe_filter_argument_char(ch: char) -> bool {
    !ch.is_whitespace()
        && !ch.is_control()
        && (ch.is_ascii_alphanumeric()
            || matches!(
                ch,
                ':' | '=' | ',' | '.' | '_' | '-' | '+' | '*' | '/' | '(' | ')' | '%' | '^' | '~'
            ))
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
pub(crate) struct AudioPreferences {
    pub(crate) output_device: AudioOutputDeviceSelection,
    pub(crate) volume_ceiling_percent: u32,
    pub(crate) replay_gain: ReplayGainMode,
    pub(crate) channel_layout: AudioChannelLayout,
    pub(crate) passthrough: AudioPassthrough,
}

impl Default for AudioPreferences {
    fn default() -> Self {
        Self {
            output_device: AudioOutputDeviceSelection::Auto,
            volume_ceiling_percent: DEFAULT_VOLUME_CEILING_PERCENT,
            replay_gain: ReplayGainMode::Off,
            channel_layout: AudioChannelLayout::Auto,
            passthrough: AudioPassthrough::Off,
        }
    }
}

impl AudioPreferences {
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            output_device: self.output_device.sanitized(),
            volume_ceiling_percent: sanitize_volume_ceiling(self.volume_ceiling_percent),
            replay_gain: self.replay_gain,
            channel_layout: self.channel_layout,
            passthrough: self.passthrough,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ReplayGainMode {
    #[default]
    Off,
    Track,
    Album,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AudioChannelLayout {
    #[default]
    Auto,
    Mono,
    Stereo,
    Surround51,
    Surround71,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AudioPassthrough {
    #[default]
    Off,
    Ac3,
    Ac3Dts,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BuiltInEqualizerPreset {
    pub(crate) name: &'static str,
    pub(crate) bands_db: [f32; EQ_BAND_COUNT],
}

pub(crate) const BUILTIN_EQUALIZER_PRESETS: [BuiltInEqualizerPreset; 7] = [
    BuiltInEqualizerPreset {
        name: "Flat",
        bands_db: [0.0; EQ_BAND_COUNT],
    },
    BuiltInEqualizerPreset {
        name: "Rock",
        bands_db: [4.0, 3.0, 1.0, -1.0, -2.0, 0.0, 2.0, 3.0, 4.0, 4.0],
    },
    BuiltInEqualizerPreset {
        name: "Pop",
        bands_db: [-1.0, 0.0, 2.0, 4.0, 4.0, 2.0, 0.0, -1.0, -2.0, -2.0],
    },
    BuiltInEqualizerPreset {
        name: "Jazz",
        bands_db: [3.0, 2.0, 1.0, 2.0, -1.0, -1.0, 0.0, 1.0, 2.0, 3.0],
    },
    BuiltInEqualizerPreset {
        name: "Classical",
        bands_db: [3.0, 2.0, 0.0, -1.0, -2.0, -1.0, 0.0, 2.0, 3.0, 3.0],
    },
    BuiltInEqualizerPreset {
        name: "Bass Boost",
        bands_db: [6.0, 5.0, 4.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    },
    BuiltInEqualizerPreset {
        name: "Vocal",
        bands_db: [-2.0, -1.0, 0.0, 2.0, 4.0, 4.0, 3.0, 1.0, 0.0, -1.0],
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EqualizerPresetError {
    EmptyName,
    NameTooLong,
    BuiltInName,
    LimitReached,
}

impl EqualizerPresetError {
    #[must_use]
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::EmptyName => "Enter a preset name.",
            Self::NameTooLong => "Preset names can use at most 32 characters.",
            Self::BuiltInName => "Built-in preset names cannot be replaced.",
            Self::LimitReached => "Saved preset limit reached. Delete a preset first.",
        }
    }
}

impl std::fmt::Display for EqualizerPresetError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for EqualizerPresetError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct EqualizerPreset {
    pub(crate) name: String,
    pub(crate) preamp_db: f32,
    pub(crate) bands_db: [f32; EQ_BAND_COUNT],
}

impl Default for EqualizerPreset {
    fn default() -> Self {
        Self {
            name: String::new(),
            preamp_db: 0.0,
            bands_db: [0.0; EQ_BAND_COUNT],
        }
    }
}

impl EqualizerPreset {
    #[must_use]
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            name: sanitize_text(&self.name, EQ_PRESET_NAME_MAX_CHARS),
            preamp_db: sanitize_equalizer_db(self.preamp_db),
            bands_db: sanitize_equalizer_bands(self.bands_db),
        }
    }
}

#[must_use]
pub(crate) fn sanitize_equalizer_db(value: f32) -> f32 {
    let clamped = clamp_finite(value, 0.0, EQ_BAND_MIN_DB, EQ_BAND_MAX_DB);
    let rounded = (clamped * 10.0).round() / 10.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

#[must_use]
fn sanitize_equalizer_bands(bands: [f32; EQ_BAND_COUNT]) -> [f32; EQ_BAND_COUNT] {
    let mut sanitized = [0.0; EQ_BAND_COUNT];
    for (target, source) in sanitized.iter_mut().zip(bands) {
        *target = sanitize_equalizer_db(source);
    }
    sanitized
}

#[must_use]
pub(crate) fn sanitize_pitch_semitones(value: f32) -> f32 {
    let clamped = clamp_finite(value, 0.0, PITCH_SEMITONES_MIN, PITCH_SEMITONES_MAX);
    let rounded = (clamped * 10.0).round() / 10.0;
    if rounded == 0.0 { 0.0 } else { rounded }
}

#[must_use]
pub(crate) fn sanitize_effect_amount(value: f32) -> f32 {
    let clamped = clamp_finite(value, 0.0, 0.0, 1.0);
    (clamped * 100.0).round() / 100.0
}

fn same_preset_name(left: &str, right: &str) -> bool {
    left.trim().to_lowercase() == right.trim().to_lowercase()
}

#[must_use]
pub(crate) fn builtin_equalizer_preset_by_name(name: &str) -> Option<EqualizerPreset> {
    let name = sanitize_text(name, EQ_PRESET_NAME_MAX_CHARS);
    BUILTIN_EQUALIZER_PRESETS
        .iter()
        .find(|preset| same_preset_name(preset.name, &name))
        .map(|preset| EqualizerPreset {
            name: preset.name.to_string(),
            preamp_db: 0.0,
            bands_db: preset.bands_db,
        })
}

fn sanitize_saved_equalizer_presets(presets: &[EqualizerPreset]) -> Vec<EqualizerPreset> {
    let mut sanitized: Vec<EqualizerPreset> = Vec::new();
    for preset in presets {
        let preset = preset.sanitized();
        if preset.name.is_empty() {
            continue;
        }
        if let Some(existing) = sanitized
            .iter_mut()
            .find(|existing| same_preset_name(&existing.name, &preset.name))
        {
            *existing = preset;
        } else if sanitized.len() < MAX_SAVED_EQ_PRESETS {
            sanitized.push(preset);
        }
    }
    sanitized
}

fn sanitize_preset_name_input(name: &str) -> Result<String, EqualizerPresetError> {
    let cleaned = sanitize_text(name, usize::MAX);
    if cleaned.is_empty() {
        return Err(EqualizerPresetError::EmptyName);
    }
    if cleaned.chars().count() > EQ_PRESET_NAME_MAX_CHARS {
        return Err(EqualizerPresetError::NameTooLong);
    }
    Ok(cleaned)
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
            pitch_correction: true,
            custom_filters: String::new(),
        }
    }
}

impl AudioEffects {
    #[must_use]
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            equalizer: self.equalizer.sanitized(),
            compressor: self.compressor,
            normalizer: self.normalizer,
            stereo_widen: sanitize_effect_amount(self.stereo_widen),
            crossfeed: sanitize_effect_amount(self.crossfeed),
            spatializer: self.spatializer,
            stereo_mode: self.stereo_mode,
            pitch_semitones: sanitize_pitch_semitones(self.pitch_semitones),
            pitch_correction: self.pitch_correction,
            custom_filters: sanitize_filter_text(&self.custom_filters),
        }
    }

    pub(crate) fn reset(&mut self) {
        let saved_presets = sanitize_saved_equalizer_presets(&self.equalizer.saved_presets);
        *self = Self::default();
        self.equalizer.saved_presets = saved_presets;
    }

    #[must_use]
    pub(crate) fn is_neutral(&self) -> bool {
        let mut active = self.sanitized();
        active.equalizer.saved_presets.clear();
        active == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Equalizer {
    pub(crate) enabled: bool,
    pub(crate) headroom: bool,
    pub(crate) preamp_db: f32,
    pub(crate) bands_db: [f32; EQ_BAND_COUNT],
    pub(crate) saved_presets: Vec<EqualizerPreset>,
}

impl Default for Equalizer {
    fn default() -> Self {
        Self {
            enabled: false,
            headroom: false,
            preamp_db: 0.0,
            bands_db: [0.0; EQ_BAND_COUNT],
            saved_presets: Vec::new(),
        }
    }
}

impl Equalizer {
    #[must_use]
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            enabled: self.enabled,
            headroom: self.headroom,
            preamp_db: sanitize_equalizer_db(self.preamp_db),
            bands_db: sanitize_equalizer_bands(self.bands_db),
            saved_presets: sanitize_saved_equalizer_presets(&self.saved_presets),
        }
    }

    pub(crate) fn apply_preset(&mut self, preset: &EqualizerPreset) {
        let preset = preset.sanitized();
        self.enabled = true;
        self.preamp_db = preset.preamp_db;
        self.bands_db = preset.bands_db;
        self.saved_presets = sanitize_saved_equalizer_presets(&self.saved_presets);
    }

    pub(crate) fn lookup_preset(&self, name: &str) -> Option<EqualizerPreset> {
        builtin_equalizer_preset_by_name(name).or_else(|| {
            self.saved_presets
                .iter()
                .map(EqualizerPreset::sanitized)
                .find(|preset| same_preset_name(&preset.name, name))
        })
    }

    pub(crate) fn save_preset(&mut self, name: &str) -> Result<String, EqualizerPresetError> {
        let name = sanitize_preset_name_input(name)?;
        if builtin_equalizer_preset_by_name(&name).is_some() {
            return Err(EqualizerPresetError::BuiltInName);
        }
        let mut presets = sanitize_saved_equalizer_presets(&self.saved_presets);
        let preset = EqualizerPreset {
            name: name.clone(),
            preamp_db: sanitize_equalizer_db(self.preamp_db),
            bands_db: sanitize_equalizer_bands(self.bands_db),
        };
        if let Some(existing) = presets
            .iter_mut()
            .find(|existing| same_preset_name(&existing.name, &preset.name))
        {
            *existing = preset;
            self.saved_presets = presets;
            return Ok(name);
        }
        if presets.len() >= MAX_SAVED_EQ_PRESETS {
            return Err(EqualizerPresetError::LimitReached);
        }
        presets.push(preset);
        self.saved_presets = presets;
        Ok(name)
    }

    pub(crate) fn delete_preset(&mut self, name: &str) -> bool {
        let mut presets = sanitize_saved_equalizer_presets(&self.saved_presets);
        let before = presets.len();
        presets.retain(|preset| !same_preset_name(&preset.name, name));
        let removed = presets.len() != before;
        self.saved_presets = presets;
        removed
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
            seek_step_secs: sanitize_seek_step_secs(self.seek_step_secs),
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

#[must_use]
pub(crate) fn sanitize_seek_step_secs(secs: u32) -> u32 {
    if SEEK_STEP_CHOICES.contains(&secs) {
        secs
    } else {
        DEFAULT_SEEK_STEP_SECS
    }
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

pub(crate) fn sanitize_filter_text(value: &str) -> String {
    let flattened: String = value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let collapsed = flattened.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(MAX_FILTER_CHARS).collect()
}

#[cfg(test)]
mod tests;
