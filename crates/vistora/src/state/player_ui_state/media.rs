use super::{AssOverride, PlayerTrack, RepeatMode, RgbaColor, SubtitlePosition, TrackKind};
use crate::services::playback::player_preferences::sanitize_seek_step_secs;

pub(crate) const SUBTITLE_OFFSET_STEP_SECS: f64 = 0.1;
pub(crate) const SUBTITLE_OFFSET_MAX_SECS: f64 = 10.0;
pub(crate) const SUBTITLE_EARLIER_LABEL: &str = "Subtitles earlier (0.1s)";
pub(crate) const SUBTITLE_LATER_LABEL: &str = "Subtitles later (0.1s)";
pub(crate) const SUBTITLE_SIZE_LABEL: &str = "Subtitle size";
#[cfg(test)]
pub(crate) const SEEK_BACK_LABEL: &str = "Back 10 seconds";
#[cfg(test)]
pub(crate) const SEEK_FORWARD_LABEL: &str = "Forward 10 seconds";
pub(crate) const BUFFERING_LABEL: &str = "Buffering…";
pub(crate) const OPEN_EXTERNAL_PLAYER_LABEL: &str = "OPEN IN EXTERNAL PLAYER";

const TEXT_COLOR_PRESETS: [(&str, RgbaColor); 5] = [
    (
        "White",
        RgbaColor {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        },
    ),
    (
        "Yellow",
        RgbaColor {
            r: 255,
            g: 230,
            b: 120,
            a: 255,
        },
    ),
    (
        "Cyan",
        RgbaColor {
            r: 120,
            g: 225,
            b: 255,
            a: 255,
        },
    ),
    (
        "Green",
        RgbaColor {
            r: 140,
            g: 240,
            b: 160,
            a: 255,
        },
    ),
    (
        "Black",
        RgbaColor {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        },
    ),
];

const BACKGROUND_COLOR_PRESETS: [(&str, RgbaColor); 4] = [
    (
        "Dark",
        RgbaColor {
            r: 0,
            g: 0,
            b: 0,
            a: 128,
        },
    ),
    (
        "Solid",
        RgbaColor {
            r: 0,
            g: 0,
            b: 0,
            a: 224,
        },
    ),
    (
        "Clear",
        RgbaColor {
            r: 0,
            g: 0,
            b: 0,
            a: 0,
        },
    ),
    (
        "Navy",
        RgbaColor {
            r: 12,
            g: 22,
            b: 44,
            a: 180,
        },
    ),
];

const OUTLINE_STEPS_PX: [f32; 5] = [0.0, 1.0, 2.0, 3.0, 4.0];
const SHADOW_STEPS_PX: [f32; 5] = [0.0, 1.0, 2.0, 3.0, 4.0];

#[must_use]
pub(crate) fn next_subtitle_offset(current: f64, delta: f64) -> f64 {
    let base = if current.is_finite() { current } else { 0.0 };
    let step = if delta.is_finite() { delta } else { 0.0 };
    let tenths = ((base + step) * 10.0).round().clamp(-100.0, 100.0);
    let snapped = tenths / 10.0;
    if snapped == 0.0 { 0.0 } else { snapped }
}

#[must_use]
pub(crate) const fn next_subtitle_size(current: u32) -> u32 {
    match current {
        100 => 125,
        125 => 150,
        _ => 100,
    }
}

#[must_use]
pub(crate) fn format_subtitle_offset(secs: f64) -> String {
    let normalized = next_subtitle_offset(secs, 0.0);
    if normalized == 0.0 {
        "0.0s".to_string()
    } else {
        format!("{normalized:+.1}s")
    }
}

#[must_use]
pub(crate) fn format_subtitle_size_percent(size: u32) -> String {
    format!("{size}%")
}

fn next_preset<T: Copy + PartialEq>(presets: &[(&str, T)], current: T) -> T {
    presets
        .iter()
        .position(|(_, value)| *value == current)
        .map_or(presets[0].1, |index| presets[(index + 1) % presets.len()].1)
}

fn preset_label<T: PartialEq>(presets: &[(&str, T)], current: &T) -> String {
    presets
        .iter()
        .find(|(_, value)| value == current)
        .map_or_else(|| "Custom".to_string(), |(name, _)| (*name).to_string())
}

#[must_use]
pub(crate) fn next_subtitle_text_color(current: RgbaColor) -> RgbaColor {
    next_preset(&TEXT_COLOR_PRESETS, current)
}

#[must_use]
pub(crate) fn subtitle_text_color_label(color: RgbaColor) -> String {
    preset_label(&TEXT_COLOR_PRESETS, &color)
}

#[must_use]
pub(crate) fn next_subtitle_background_color(current: RgbaColor) -> RgbaColor {
    next_preset(&BACKGROUND_COLOR_PRESETS, current)
}

#[must_use]
pub(crate) fn subtitle_background_color_label(color: RgbaColor) -> String {
    preset_label(&BACKGROUND_COLOR_PRESETS, &color)
}

#[must_use]
pub(crate) const fn next_subtitle_position(current: SubtitlePosition) -> SubtitlePosition {
    match current {
        SubtitlePosition::Bottom => SubtitlePosition::LowerThird,
        SubtitlePosition::LowerThird => SubtitlePosition::Middle,
        SubtitlePosition::Middle => SubtitlePosition::Top,
        SubtitlePosition::Top => SubtitlePosition::Bottom,
    }
}

#[must_use]
pub(crate) const fn subtitle_position_label(position: SubtitlePosition) -> &'static str {
    match position {
        SubtitlePosition::Bottom => "Bottom",
        SubtitlePosition::LowerThird => "Lower third",
        SubtitlePosition::Middle => "Middle",
        SubtitlePosition::Top => "Top",
    }
}

#[must_use]
pub(crate) const fn next_subtitle_ass_override(current: AssOverride) -> AssOverride {
    match current {
        AssOverride::No => AssOverride::Scale,
        AssOverride::Scale => AssOverride::Yes,
        AssOverride::Yes => AssOverride::Force,
        AssOverride::Force => AssOverride::Strip,
        AssOverride::Strip => AssOverride::No,
    }
}

#[must_use]
pub(crate) const fn subtitle_ass_override_label(ass_override: AssOverride) -> &'static str {
    match ass_override {
        AssOverride::No => "No",
        AssOverride::Scale => "Scale",
        AssOverride::Yes => "Yes",
        AssOverride::Force => "Force",
        AssOverride::Strip => "Strip",
    }
}

fn next_px_step(current: f32, steps: &[f32; 5], fallback: f32) -> f32 {
    if !current.is_finite() {
        return fallback;
    }
    steps
        .iter()
        .position(|value| (current - value).abs() < 0.05)
        .map_or(fallback, |index| steps[(index + 1) % steps.len()])
}

#[must_use]
pub(crate) fn next_subtitle_outline_px(current: f32) -> f32 {
    next_px_step(current, &OUTLINE_STEPS_PX, 1.0)
}

#[must_use]
pub(crate) fn next_subtitle_shadow_px(current: f32) -> f32 {
    next_px_step(current, &SHADOW_STEPS_PX, 0.0)
}

#[must_use]
pub(crate) fn format_subtitle_px(value: f32) -> String {
    let value = if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    };
    if value < 0.05 {
        "Off".to_string()
    } else if (value - value.round()).abs() < 0.05 {
        format!("{value:.0} px")
    } else {
        format!("{value:.1} px")
    }
}

#[must_use]
pub(crate) const fn play_pause_label(playing: bool) -> &'static str {
    if playing { "PAUSE" } else { "PLAY" }
}

#[cfg(test)]
#[must_use]
pub(crate) fn next_speed(current: f32) -> f32 {
    super::transport::next_speed_in_range(current, super::transport::SpeedRange::NATIVE)
}

#[must_use]
pub(crate) const fn clamp_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(
            super::transport::NATIVE_SPEED_MIN,
            super::transport::NATIVE_SPEED_MAX,
        )
    } else {
        1.0
    }
}

#[must_use]
pub(crate) fn format_speed_label(speed: f32) -> String {
    let clamped = clamp_speed(speed);
    let text = format!("{clamped:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}x")
}

#[must_use]
pub(crate) fn next_audio_track(count: i32, active: Option<usize>) -> Option<usize> {
    let count = usize::try_from(count).ok().filter(|count| *count > 1)?;
    Some(match active {
        Some(index) if index < count => (index + 1) % count,
        _ => 0,
    })
}

#[must_use]
pub(crate) fn format_audio_track_label(count: i32, active: Option<usize>) -> Option<String> {
    let count = usize::try_from(count).ok().filter(|count| *count > 1)?;
    let current = active
        .filter(|index| *index < count)
        .map_or_else(|| "?".to_string(), |index| (index + 1).to_string());
    Some(format!("{current}/{count}"))
}

fn audio_track_descriptor(track: &PlayerTrack) -> Option<String> {
    let primary = track
        .title
        .as_deref()
        .or(track.language.as_deref())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let codec = track
        .codec
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match (primary, codec) {
        (Some(primary), Some(codec)) => Some(format!("{primary} · {codec}")),
        (Some(primary), None) => Some(primary.to_string()),
        (None, Some(codec)) => Some(codec.to_string()),
        (None, None) => None,
    }
}

#[must_use]
pub(crate) fn format_audio_track_label_with_tracks(
    tracks: &[PlayerTrack],
    count: i32,
    active: Option<usize>,
) -> Option<String> {
    let label = format_audio_track_label(count, active)?;
    let descriptor = active
        .filter(|index| usize::try_from(count).is_ok_and(|count| *index < count))
        .and_then(|index| {
            tracks
                .iter()
                .filter(|track| track.kind == TrackKind::Audio)
                .nth(index)
        })
        .and_then(audio_track_descriptor);
    Some(descriptor.map_or(label.clone(), |descriptor| {
        format!("{label} · {descriptor}")
    }))
}

#[must_use]
pub(crate) const fn next_repeat_mode(current: RepeatMode) -> RepeatMode {
    match current {
        RepeatMode::Off => RepeatMode::File,
        RepeatMode::File => RepeatMode::Off,
    }
}

#[must_use]
pub(crate) const fn repeat_mode_label(mode: RepeatMode) -> &'static str {
    match mode {
        RepeatMode::Off => "Off",
        RepeatMode::File => "On",
    }
}

#[must_use]
pub(crate) fn next_seek_step_secs(current: u32) -> u32 {
    match sanitize_seek_step_secs(current) {
        5 => 10,
        10 => 15,
        15 => 30,
        _ => 5,
    }
}

#[must_use]
pub(crate) fn seek_step_label(secs: u32) -> String {
    format!("{}s", sanitize_seek_step_secs(secs))
}

#[must_use]
pub(crate) const fn exact_seek_label(exact: bool) -> &'static str {
    if exact { "Exact" } else { "Keyframe" }
}
