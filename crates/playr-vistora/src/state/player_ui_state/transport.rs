use super::format_speed_label;
use std::fmt;

pub(crate) const NATIVE_SPEED_MIN: f32 = 0.25;
pub(crate) const NATIVE_SPEED_MAX: f32 = 16.0;
pub(crate) const WEBVIEW_SPEED_MIN: f32 = 0.25;
pub(crate) const WEBVIEW_SPEED_MAX: f32 = 4.0;
pub(crate) const SPEED_PRESETS: [f32; 10] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 4.0, 8.0, 16.0];
pub(crate) const SHUTTLE_BACK_SECS: f64 = 10.0;
pub(crate) const WHEEL_LINE_PX: f32 = 24.0;
pub(crate) const WHEEL_SEEK_THRESHOLD_PX: f32 = 48.0;
pub(crate) const WHEEL_VOLUME_THRESHOLD_PX: f32 = 24.0;
pub(crate) const WHEEL_VOLUME_STEP: f32 = 0.05;
const MAX_WHEEL_STEPS_PER_EVENT: i16 = 4;
const SPEED_EPSILON: f32 = 0.001;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpeedRange {
    pub(crate) min: f32,
    pub(crate) max: f32,
}

impl SpeedRange {
    pub(crate) const NATIVE: Self = Self {
        min: NATIVE_SPEED_MIN,
        max: NATIVE_SPEED_MAX,
    };

    pub(crate) const WEBVIEW: Self = Self {
        min: WEBVIEW_SPEED_MIN,
        max: WEBVIEW_SPEED_MAX,
    };

    #[must_use]
    pub(crate) const fn clamp(self, speed: f32) -> f32 {
        let fallback = 1.0_f32.clamp(self.min, self.max);
        if speed.is_finite() {
            speed.clamp(self.min, self.max)
        } else {
            fallback
        }
    }

    #[must_use]
    pub(crate) fn presets(self) -> Vec<f32> {
        SPEED_PRESETS
            .iter()
            .copied()
            .filter(|speed| *speed >= self.min && *speed <= self.max)
            .collect()
    }
}

impl Default for SpeedRange {
    fn default() -> Self {
        Self::WEBVIEW
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "capability flags mirror independent backend capabilities"
)]
pub(crate) struct TransportCapabilities {
    pub(crate) speed_range: SpeedRange,
    pub(crate) repeat_file: bool,
    pub(crate) frame_step: bool,
    pub(crate) shuttle: bool,
    pub(crate) exact_seek: bool,
}

impl TransportCapabilities {
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn native() -> Self {
        Self {
            speed_range: SpeedRange::NATIVE,
            repeat_file: true,
            frame_step: true,
            shuttle: true,
            exact_seek: true,
        }
    }

    #[must_use]
    pub(crate) const fn webview() -> Self {
        Self {
            speed_range: SpeedRange::WEBVIEW,
            repeat_file: false,
            frame_step: false,
            shuttle: false,
            exact_seek: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SeekMode {
    Keyframe,
    Exact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameStepDirection {
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShuttleAction {
    Slower,
    Reset,
    Faster,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShuttleTransition {
    pub(crate) play: Option<bool>,
    pub(crate) speed: Option<f32>,
    pub(crate) seek_delta_secs: Option<f64>,
}

#[must_use]
pub(crate) fn shuttle_transition(
    action: ShuttleAction,
    playing: bool,
    speed: f32,
    range: SpeedRange,
) -> ShuttleTransition {
    match action {
        ShuttleAction::Slower => {
            if playing {
                slower_speed_preset(speed, range).map_or(
                    ShuttleTransition {
                        play: None,
                        speed: None,
                        seek_delta_secs: Some(-SHUTTLE_BACK_SECS),
                    },
                    |slower| ShuttleTransition {
                        play: None,
                        speed: Some(slower),
                        seek_delta_secs: None,
                    },
                )
            } else {
                ShuttleTransition {
                    play: None,
                    speed: None,
                    seek_delta_secs: Some(-SHUTTLE_BACK_SECS),
                }
            }
        }
        ShuttleAction::Reset => ShuttleTransition {
            play: Some(!playing),
            speed: Some(range.clamp(1.0)),
            seek_delta_secs: None,
        },
        ShuttleAction::Faster => {
            let next = faster_speed_preset(speed, range).unwrap_or(range.max);
            ShuttleTransition {
                play: Some(true),
                speed: Some(next),
                seek_delta_secs: None,
            }
        }
    }
}

#[must_use]
pub(crate) fn shuttle_feedback(action: ShuttleAction, transition: &ShuttleTransition) -> String {
    match action {
        ShuttleAction::Slower => transition.speed.map_or_else(
            || format!("Back {SHUTTLE_BACK_SECS:.0} seconds"),
            |speed| format!("Slower · {}", format_speed_label(speed)),
        ),
        ShuttleAction::Reset => {
            if transition.play == Some(true) {
                "Playing · 1x".to_string()
            } else {
                "Paused · 1x".to_string()
            }
        }
        ShuttleAction::Faster => {
            let speed = transition.speed.unwrap_or(1.0);
            format!("Playing · {}", format_speed_label(speed))
        }
    }
}

#[must_use]
pub(crate) fn next_speed_in_range(current: f32, range: SpeedRange) -> f32 {
    let presets = range.presets();
    let Some(first) = presets.first().copied() else {
        return range.clamp(1.0);
    };
    let Some(index) = presets
        .iter()
        .position(|speed| (*speed - current).abs() < SPEED_EPSILON)
    else {
        return range.clamp(1.0);
    };
    presets.get(index + 1).copied().unwrap_or(first)
}

#[must_use]
pub(crate) fn slower_speed_preset(current: f32, range: SpeedRange) -> Option<f32> {
    if !current.is_finite() {
        return None;
    }
    range
        .presets()
        .into_iter()
        .rev()
        .find(|speed| *speed < current - SPEED_EPSILON)
}

#[must_use]
pub(crate) fn faster_speed_preset(current: f32, range: SpeedRange) -> Option<f32> {
    if !current.is_finite() {
        return None;
    }
    range
        .presets()
        .into_iter()
        .find(|speed| *speed > current + SPEED_EPSILON)
}

#[must_use]
pub(crate) fn speed_preset_slug(speed: f32) -> String {
    format_speed_label(speed).replace('.', "-")
}

#[must_use]
pub(crate) fn speed_preset_aria_label(speed: f32) -> String {
    format!("Playback speed {}", format_speed_label(speed))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GoToTimeError {
    Empty,
    InvalidFormat,
    OutOfRange,
}

impl GoToTimeError {
    #[must_use]
    pub(crate) const fn message(self) -> &'static str {
        match self {
            Self::Empty => "Enter a time, like 1:23 or 1:02:03.",
            Self::InvalidFormat => "Use mm:ss or hh:mm:ss, like 1:23 or 1:02:03.",
            Self::OutOfRange => "That time is past the end of the video.",
        }
    }
}

impl fmt::Display for GoToTimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.message())
    }
}

pub(crate) fn parse_go_to_time(input: &str, duration_secs: f64) -> Result<f64, GoToTimeError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(GoToTimeError::Empty);
    }
    let parts: Vec<&str> = trimmed.split(':').collect();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [minutes, seconds] => (
            0_u32,
            parse_time_field(minutes, 59)?,
            parse_time_field(seconds, 59)?,
        ),
        [hours, minutes, seconds] => (
            parse_time_field(hours, 999)?,
            parse_time_field(minutes, 59)?,
            parse_time_field(seconds, 59)?,
        ),
        _ => return Err(GoToTimeError::InvalidFormat),
    };
    let total = hours * 3600 + minutes * 60 + seconds;
    let target = f64::from(total);
    if duration_secs.is_finite() && duration_secs > 0.0 && target > duration_secs {
        return Err(GoToTimeError::OutOfRange);
    }
    Ok(target)
}

fn parse_time_field(field: &str, max: u32) -> Result<u32, GoToTimeError> {
    if field.is_empty() || !field.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(GoToTimeError::InvalidFormat);
    }
    let value = field
        .parse::<u32>()
        .map_err(|_| GoToTimeError::OutOfRange)?;
    if value > max {
        return Err(GoToTimeError::InvalidFormat);
    }
    Ok(value)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct WheelAccumulator {
    seek_px: f32,
    volume_px: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WheelOutcome {
    pub(crate) seek_steps: i16,
    pub(crate) volume_steps: i16,
}

impl WheelAccumulator {
    pub(crate) const fn clear(&mut self) {
        self.seek_px = 0.0;
        self.volume_px = 0.0;
    }

    pub(crate) fn push(&mut self, horizontal: f32, vertical: f32) -> WheelOutcome {
        let dx = if horizontal.is_finite() {
            horizontal
        } else {
            0.0
        };
        let dy = if vertical.is_finite() { vertical } else { 0.0 };
        self.seek_px += dx;
        self.volume_px += dy;
        let seek_steps = take_steps(&mut self.seek_px, WHEEL_SEEK_THRESHOLD_PX);
        let volume_steps = take_steps(&mut self.volume_px, WHEEL_VOLUME_THRESHOLD_PX);
        WheelOutcome {
            seek_steps,
            volume_steps,
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "steps are clamped to a small range before the integer cast"
)]
fn take_steps(accumulator: &mut f32, threshold: f32) -> i16 {
    if !accumulator.is_finite() {
        *accumulator = 0.0;
        return 0;
    }
    let raw = f64::from(*accumulator) / f64::from(threshold);
    let limit = f64::from(MAX_WHEEL_STEPS_PER_EVENT);
    let clamped = raw.trunc().clamp(-limit, limit);
    let steps = clamped as i16;
    if (raw.trunc() - clamped).abs() > 0.0 {
        *accumulator = 0.0;
    } else {
        *accumulator -= f32::from(steps) * threshold;
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_ranges_presets_labels_and_clamping() {
        assert_eq!(SpeedRange::NATIVE.presets().len(), 10);
        assert_eq!(
            SpeedRange::WEBVIEW.presets(),
            vec![0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 4.0]
        );
        assert_eq!(SpeedRange::NATIVE.clamp(20.0), 16.0);
        assert_eq!(SpeedRange::NATIVE.clamp(0.1), 0.25);
        assert_eq!(SpeedRange::NATIVE.clamp(f32::NAN), 1.0);
        assert_eq!(SpeedRange::WEBVIEW.clamp(8.0), 4.0);
        assert_eq!(format_speed_label(16.0), "16x");
        assert_eq!(format_speed_label(0.25), "0.25x");
        assert_eq!(speed_preset_slug(1.25), "1-25x");
        assert_eq!(speed_preset_aria_label(8.0), "Playback speed 8x");
        assert_eq!(next_speed_in_range(1.0, SpeedRange::NATIVE), 1.25);
        assert_eq!(next_speed_in_range(16.0, SpeedRange::NATIVE), 0.25);
        assert_eq!(next_speed_in_range(4.0, SpeedRange::WEBVIEW), 0.25);
        assert_eq!(next_speed_in_range(1.75, SpeedRange::NATIVE), 1.0);
    }

    #[test]
    fn slower_faster_and_shuttle_transitions_cover_native_and_webview() {
        assert_eq!(slower_speed_preset(1.25, SpeedRange::NATIVE), Some(1.0));
        assert_eq!(slower_speed_preset(0.25, SpeedRange::NATIVE), None);
        assert_eq!(faster_speed_preset(1.0, SpeedRange::NATIVE), Some(1.25));
        assert_eq!(faster_speed_preset(16.0, SpeedRange::NATIVE), None);
        assert_eq!(faster_speed_preset(4.0, SpeedRange::WEBVIEW), None);

        let slower = shuttle_transition(ShuttleAction::Slower, true, 2.0, SpeedRange::NATIVE);
        assert_eq!(slower.speed, Some(1.5));
        assert_eq!(slower.seek_delta_secs, None);
        assert_eq!(
            shuttle_feedback(ShuttleAction::Slower, &slower),
            "Slower · 1.5x"
        );

        let floor = shuttle_transition(ShuttleAction::Slower, true, 0.25, SpeedRange::NATIVE);
        assert_eq!(floor.seek_delta_secs, Some(-10.0));
        assert_eq!(
            shuttle_feedback(ShuttleAction::Slower, &floor),
            "Back 10 seconds"
        );

        let paused = shuttle_transition(ShuttleAction::Slower, false, 2.0, SpeedRange::NATIVE);
        assert_eq!(paused.seek_delta_secs, Some(-10.0));
        assert_eq!(paused.speed, None);

        let pause_reset = shuttle_transition(ShuttleAction::Reset, true, 2.0, SpeedRange::NATIVE);
        assert_eq!(pause_reset.play, Some(false));
        assert_eq!(pause_reset.speed, Some(1.0));
        assert_eq!(
            shuttle_feedback(ShuttleAction::Reset, &pause_reset),
            "Paused · 1x"
        );

        let faster = shuttle_transition(ShuttleAction::Faster, false, 1.0, SpeedRange::NATIVE);
        assert_eq!(faster.play, Some(true));
        assert_eq!(faster.speed, Some(1.25));
        assert_eq!(
            shuttle_feedback(ShuttleAction::Faster, &faster),
            "Playing · 1.25x"
        );

        let ceiling = shuttle_transition(ShuttleAction::Faster, true, 16.0, SpeedRange::NATIVE);
        assert_eq!(ceiling.speed, Some(16.0));
        let web = shuttle_transition(ShuttleAction::Faster, true, 4.0, SpeedRange::WEBVIEW);
        assert_eq!(web.speed, Some(4.0));
    }

    #[test]
    fn go_to_time_parses_formats_bounds_and_errors() {
        assert_eq!(parse_go_to_time("1:23", 600.0), Ok(83.0));
        assert_eq!(parse_go_to_time(" 01:02 ", 600.0), Ok(62.0));
        assert_eq!(parse_go_to_time("1:02:03", 4000.0), Ok(3723.0));
        assert_eq!(parse_go_to_time("0:00", 600.0), Ok(0.0));
        assert_eq!(parse_go_to_time("10:00", 600.0), Ok(600.0));
        assert_eq!(
            parse_go_to_time("1:23", 0.0),
            Ok(83.0),
            "unknown duration allows any parsed time"
        );
        assert_eq!(parse_go_to_time("", 600.0), Err(GoToTimeError::Empty));
        assert_eq!(parse_go_to_time("   ", 600.0), Err(GoToTimeError::Empty));
        for invalid in [
            "abc", "1", "1:", ":23", "1:2:3:4", "1:60", "60:00", "-1:00", "1:-2",
        ] {
            assert_eq!(
                parse_go_to_time(invalid, 600.0),
                Err(GoToTimeError::InvalidFormat),
                "{invalid:?}"
            );
        }
        assert_eq!(
            parse_go_to_time("10:01", 600.0),
            Err(GoToTimeError::OutOfRange)
        );
        assert_eq!(
            GoToTimeError::InvalidFormat.to_string(),
            "Use mm:ss or hh:mm:ss, like 1:23 or 1:02:03."
        );
    }

    #[test]
    fn wheel_accumulator_thresholds_directions_and_overflow() {
        let mut wheel = WheelAccumulator::default();
        assert_eq!(wheel.push(20.0, 10.0), WheelOutcome::default());
        assert_eq!(
            wheel.push(30.0, 15.0),
            WheelOutcome {
                seek_steps: 1,
                volume_steps: 1,
            }
        );
        assert_eq!(
            wheel.push(-100.0, -60.0),
            WheelOutcome {
                seek_steps: -2,
                volume_steps: -2,
            }
        );
        assert_eq!(wheel.push(-1000.0, f32::NAN).seek_steps, -4);
        assert_eq!(wheel.push(0.0, 0.0), WheelOutcome::default());
        wheel.clear();
        assert_eq!(wheel.push(47.0, 23.0), WheelOutcome::default());
        assert_eq!(
            wheel.push(1.0, 1.0),
            WheelOutcome {
                seek_steps: 1,
                volume_steps: 1
            }
        );
    }
}
