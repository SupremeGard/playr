use serde::{Deserialize, Serialize};

use super::PlayerTrack;

pub(crate) use crate::services::playback::player_preferences::{
    AudioChannelLayout, AudioOutputDeviceSelection, AudioPassthrough, AudioPreferences,
    ReplayGainMode, sanitize_volume_ceiling,
};

pub(crate) const AUDIO_DELAY_STEP_SECS: f64 = 0.05;
pub(crate) const AUDIO_DELAY_MAX_SECS: f64 = 10.0;
pub(crate) const AUDIO_EARLIER_LABEL: &str = "Audio earlier (50 ms)";
pub(crate) const AUDIO_LATER_LABEL: &str = "Audio later (50 ms)";
pub(crate) const AUDIO_DEVICE_UNAVAILABLE_MESSAGE: &str = "Audio output devices are unavailable.";
pub(crate) const AUDIO_DEVICE_EMPTY_MESSAGE: &str = "No audio output devices found.";
pub(crate) const AUDIO_DEVICE_GONE_MESSAGE: &str =
    "That audio output device is no longer available.";

const AUDIO_DELAY_STEP_UNITS: f64 = 20.0;
const MAX_DEVICE_TEXT_CHARS: usize = 160;
const MAX_AUDIO_DEVICE_EXTRAS_CHARS: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent audio I/O capability flags reported by the backend"
)]
pub(crate) struct AudioCapabilities {
    pub(crate) rich_tracks: bool,
    pub(crate) output_device: bool,
    pub(crate) delay: bool,
    pub(crate) volume_ceiling: bool,
    pub(crate) replay_gain: bool,
    pub(crate) channel_layout: bool,
    pub(crate) passthrough: bool,
    pub(crate) external_file: bool,
    pub(crate) effects: bool,
}

impl AudioCapabilities {
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn all() -> Self {
        Self {
            rich_tracks: true,
            output_device: true,
            delay: true,
            volume_ceiling: true,
            replay_gain: true,
            channel_layout: true,
            passthrough: true,
            external_file: true,
            effects: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct AudioOutputDevice {
    pub(crate) name: String,
    pub(crate) description: String,
    pub(crate) driver: Option<String>,
}

impl AudioOutputDevice {
    #[must_use]
    pub(crate) fn sanitized(&self) -> Option<Self> {
        let name = sanitize_device_text(&self.name, MAX_DEVICE_TEXT_CHARS);
        if name.is_empty() {
            return None;
        }
        Some(Self {
            name,
            description: sanitize_device_text(&self.description, MAX_DEVICE_TEXT_CHARS),
            driver: Some(sanitize_device_text(
                self.driver.as_deref().unwrap_or_default(),
                MAX_AUDIO_DEVICE_EXTRAS_CHARS,
            ))
            .filter(|driver| !driver.is_empty()),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AudioObserved {
    pub(crate) device: Option<AudioOutputDeviceSelection>,
    pub(crate) devices: Option<Vec<AudioOutputDevice>>,
}

fn sanitize_device_text(value: &str, max_chars: usize) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

#[must_use]
pub(crate) fn audio_output_device_label(device: &AudioOutputDevice) -> String {
    let name = device.name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case("auto") {
        return "Auto".to_string();
    }
    let description = device.description.trim();
    if description.is_empty() {
        name.to_string()
    } else {
        description.to_string()
    }
}

#[must_use]
pub(crate) fn audio_output_device_label_for(
    output_device: &AudioOutputDeviceSelection,
    devices: Option<&[AudioOutputDevice]>,
) -> String {
    let AudioOutputDeviceSelection::Named(name) = output_device else {
        return "Auto".to_string();
    };
    devices
        .and_then(|devices| {
            devices
                .iter()
                .find(|device| device.name.eq_ignore_ascii_case(name))
        })
        .map_or_else(|| name.clone(), audio_output_device_label)
}

#[must_use]
pub(crate) fn audio_device_selection_available(
    selection: &AudioOutputDeviceSelection,
    devices: Option<&[AudioOutputDevice]>,
) -> bool {
    match selection {
        AudioOutputDeviceSelection::Auto => true,
        AudioOutputDeviceSelection::Named(name) => devices.is_some_and(|devices| {
            devices
                .iter()
                .any(|candidate| candidate.name.eq_ignore_ascii_case(name))
        }),
    }
}

#[cfg(any(test, feature = "native-player"))]
#[must_use]
pub(crate) const fn audio_device_mpv_value(selection: &AudioOutputDeviceSelection) -> &str {
    match selection {
        AudioOutputDeviceSelection::Auto => "auto",
        AudioOutputDeviceSelection::Named(name) => name.as_str(),
    }
}

#[must_use]
pub(crate) fn format_volume_ceiling(percent: u32) -> String {
    format!("{}%", sanitize_volume_ceiling(percent))
}

#[must_use]
pub(crate) const fn next_volume_ceiling(current: u32) -> u32 {
    match sanitize_volume_ceiling(current) {
        150 => 200,
        200 => 100,
        _ => 150,
    }
}

#[must_use]
pub(crate) const fn next_replay_gain_mode(current: ReplayGainMode) -> ReplayGainMode {
    match current {
        ReplayGainMode::Off => ReplayGainMode::Track,
        ReplayGainMode::Track => ReplayGainMode::Album,
        ReplayGainMode::Album => ReplayGainMode::Off,
    }
}

#[must_use]
pub(crate) const fn replay_gain_label(mode: ReplayGainMode) -> &'static str {
    match mode {
        ReplayGainMode::Off => "Off",
        ReplayGainMode::Track => "Track",
        ReplayGainMode::Album => "Album",
    }
}

#[cfg(any(test, feature = "native-player"))]
#[must_use]
pub(crate) const fn replay_gain_mpv_value(mode: ReplayGainMode) -> &'static str {
    match mode {
        ReplayGainMode::Off => "no",
        ReplayGainMode::Track => "track",
        ReplayGainMode::Album => "album",
    }
}

#[must_use]
pub(crate) const fn next_audio_channel_layout(layout: AudioChannelLayout) -> AudioChannelLayout {
    match layout {
        AudioChannelLayout::Auto => AudioChannelLayout::Mono,
        AudioChannelLayout::Mono => AudioChannelLayout::Stereo,
        AudioChannelLayout::Stereo => AudioChannelLayout::Surround51,
        AudioChannelLayout::Surround51 => AudioChannelLayout::Surround71,
        AudioChannelLayout::Surround71 => AudioChannelLayout::Auto,
    }
}

#[must_use]
pub(crate) const fn audio_channel_layout_label(layout: AudioChannelLayout) -> &'static str {
    match layout {
        AudioChannelLayout::Auto => "Auto",
        AudioChannelLayout::Mono => "Mono",
        AudioChannelLayout::Stereo => "Stereo",
        AudioChannelLayout::Surround51 => "5.1",
        AudioChannelLayout::Surround71 => "7.1",
    }
}

#[cfg(any(test, feature = "native-player"))]
#[must_use]
pub(crate) const fn audio_channel_layout_mpv_value(layout: AudioChannelLayout) -> &'static str {
    match layout {
        AudioChannelLayout::Auto => "auto",
        AudioChannelLayout::Mono => "mono",
        AudioChannelLayout::Stereo => "stereo",
        AudioChannelLayout::Surround51 => "5.1",
        AudioChannelLayout::Surround71 => "7.1",
    }
}

#[must_use]
pub(crate) const fn next_audio_passthrough(mode: AudioPassthrough) -> AudioPassthrough {
    match mode {
        AudioPassthrough::Off => AudioPassthrough::Ac3,
        AudioPassthrough::Ac3 => AudioPassthrough::Ac3Dts,
        AudioPassthrough::Ac3Dts => AudioPassthrough::All,
        AudioPassthrough::All => AudioPassthrough::Off,
    }
}

#[must_use]
pub(crate) const fn audio_passthrough_label(mode: AudioPassthrough) -> &'static str {
    match mode {
        AudioPassthrough::Off => "Off",
        AudioPassthrough::Ac3 => "AC3",
        AudioPassthrough::Ac3Dts => "AC3 + DTS",
        AudioPassthrough::All => "All codecs",
    }
}

#[cfg(any(test, feature = "native-player"))]
#[must_use]
pub(crate) const fn audio_passthrough_mpv_value(mode: AudioPassthrough) -> &'static str {
    match mode {
        AudioPassthrough::Off => "",
        AudioPassthrough::Ac3 => "ac3",
        AudioPassthrough::Ac3Dts => "ac3,dts",
        AudioPassthrough::All => "ac3,eac3,dts,dts-hd,truehd",
    }
}

#[must_use]
pub(crate) fn sanitize_audio_delay(secs: f64) -> f64 {
    if !secs.is_finite() {
        return 0.0;
    }
    let units = (secs * AUDIO_DELAY_STEP_UNITS).round().clamp(
        -AUDIO_DELAY_MAX_SECS * AUDIO_DELAY_STEP_UNITS,
        AUDIO_DELAY_MAX_SECS * AUDIO_DELAY_STEP_UNITS,
    );
    let snapped = units / AUDIO_DELAY_STEP_UNITS;
    if snapped == 0.0 { 0.0 } else { snapped }
}

#[must_use]
pub(crate) fn next_audio_delay(current: f64, delta: f64) -> f64 {
    let base = if current.is_finite() { current } else { 0.0 };
    let step = if delta.is_finite() { delta } else { 0.0 };
    sanitize_audio_delay(base + step)
}

#[must_use]
pub(crate) fn format_audio_delay(secs: f64) -> String {
    let normalized = sanitize_audio_delay(secs);
    if normalized == 0.0 {
        "0.00s".to_string()
    } else {
        format!("{normalized:+.2}s")
    }
}

#[must_use]
pub(crate) fn audio_track_descriptor(track: &PlayerTrack, index: usize) -> (String, String) {
    let language = track
        .language
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let title = track
        .title
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let mut label_parts: Vec<&str> = Vec::new();
    if let Some(language) = language {
        label_parts.push(language);
    }
    if let Some(title) = title
        && !language.is_some_and(|language| language.eq_ignore_ascii_case(title))
    {
        label_parts.push(title);
    }
    let label = if label_parts.is_empty() {
        format!("Audio {}", index + 1)
    } else {
        label_parts.join(" · ")
    };
    let mut detail_parts: Vec<&str> = Vec::new();
    if let Some(codec) = track
        .codec
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        detail_parts.push(codec);
    }
    detail_parts.push(if track.external_path.is_some() {
        "External"
    } else {
        "Embedded"
    });
    (label, detail_parts.join(" · "))
}

#[must_use]
pub(crate) fn audio_track_aria_label(label: &str, detail: &str) -> String {
    if detail.trim().is_empty() {
        label.to_string()
    } else {
        format!("{label} · {detail}")
    }
}
