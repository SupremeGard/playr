use std::process::Command;
use std::time::{Duration, Instant};

use playr::backend::subprocess::{self, Bounds, Capture};

use super::super::{RemuxCancel, RemuxInput, StreamMetadata};
use super::timeline::VideoCrop;

/// Fractions of the decoded frame hidden behind baked letterbox/pillarbox
/// bars, sent to the embedded player so the `<video>` page can crop them
/// without re-encoding a direct-played file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VideoCropInsets {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
}

impl VideoCropInsets {
    #[must_use]
    #[expect(
        clippy::cast_precision_loss,
        reason = "video frame dimensions are far below 2^24, so the normalized fractions convert exactly to f32"
    )]
    pub(crate) fn from_crop(crop: VideoCrop, frame_width: u32, frame_height: u32) -> Option<Self> {
        if frame_width == 0 || frame_height == 0 {
            return None;
        }
        let right = crop.x.checked_add(crop.width)?;
        let bottom = crop.y.checked_add(crop.height)?;
        if crop.width == 0 || crop.height == 0 || right > frame_width || bottom > frame_height {
            return None;
        }
        let left = crop.x as f32 / frame_width as f32;
        let top = crop.y as f32 / frame_height as f32;
        let right = (frame_width - right) as f32 / frame_width as f32;
        let bottom = (frame_height - bottom) as f32 / frame_height as f32;
        let largest = left.max(top).max(right).max(bottom);
        if largest <= 0.0001 || left + right >= 0.98 || top + bottom >= 0.98 {
            return None;
        }
        Some(Self {
            left,
            top,
            right,
            bottom,
        })
    }
}

const SAMPLE_TIMEOUT: Duration = Duration::from_secs(2);
const LOCAL_BUDGET: Duration = Duration::from_secs(4);
const REMOTE_BUDGET: Duration = Duration::from_secs(3);
const FALLBACK_LOCAL_BUDGET: Duration = Duration::from_secs(4);
const FALLBACK_REMOTE_BUDGET: Duration = Duration::from_secs(2);
const CROP_CAPTURE_BYTES: usize = 256 * 1024;
const CROP_FILTER: &str = "format=yuv420p,cropdetect=limit=24:round=2:reset=0";

fn sample_times(input: &RemuxInput, metadata: &StreamMetadata) -> Vec<f64> {
    let duration = metadata.known_duration_secs();
    let mut times = vec![4.0, 12.0, 24.0, 40.0];
    if matches!(input, RemuxInput::Local(_))
        && let Some(duration) = duration
    {
        for fraction in [0.2, 0.4, 0.6, 0.8] {
            times.push(duration * fraction);
        }
    }
    if let Some(duration) = duration {
        times.retain(|time| *time > 0.0 && *time < duration - 0.1);
    }
    times.sort_by(f64::total_cmp);
    times.dedup_by(|next, kept| (*next - *kept).abs() < 0.25);
    times
}

fn parse_last_crop(output: &str) -> Option<VideoCrop> {
    output.lines().rev().find_map(|line| {
        if !line.contains("Parsed_cropdetect") {
            return None;
        }
        let (_, tail) = line.rsplit_once("crop=")?;
        let token = tail.split_whitespace().next()?;
        let mut fields = token.split(':');
        let width = fields.next()?.parse().ok()?;
        let height = fields.next()?.parse().ok()?;
        let x = fields.next()?.parse().ok()?;
        let y = fields.next()?.parse().ok()?;
        if fields.next().is_some() {
            return None;
        }
        Some(VideoCrop {
            x,
            y,
            width,
            height,
        })
    })
}

fn validate_crop(crop: VideoCrop, frame_width: u32, frame_height: u32) -> Option<VideoCrop> {
    let right = crop.x.checked_add(crop.width)?;
    let bottom = crop.y.checked_add(crop.height)?;
    if crop.width == 0
        || crop.height == 0
        || right > frame_width
        || bottom > frame_height
        || crop.width < frame_width / 4
        || crop.height < frame_height / 4
    {
        return None;
    }
    Some(crop)
}

struct SampleInput<'a> {
    input: &'a RemuxInput,
    cancel: Option<&'a RemuxCancel>,
    frame_width: u32,
    frame_height: u32,
}

fn probe_sample(
    sample: &SampleInput<'_>,
    time: f64,
    skip_non_keyframes: bool,
    timeout: Duration,
) -> Option<VideoCrop> {
    let mut command = Command::new("ffmpeg");
    command.args([
        "-nostdin",
        "-hide_banner",
        "-nostats",
        "-loglevel",
        "info",
        "-an",
        "-sn",
        "-dn",
    ]);
    if skip_non_keyframes {
        command.args(["-skip_frame", "nokey"]);
    }
    command
        .args(["-ss", &format!("{time:.3}"), "-i", &sample.input.argument()])
        .args(["-frames:v", "2", "-vf", CROP_FILTER, "-f", "null", "-"]);
    let bounds = Bounds::deadline(timeout, Capture::Discard, Capture::Head(CROP_CAPTURE_BYTES));
    let output = subprocess::run_with_cancel(&mut command, bounds, || {
        sample.cancel.is_some_and(RemuxCancel::is_cancelled)
    })
    .ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let crop = parse_last_crop(&stderr)?;
    validate_crop(crop, sample.frame_width, sample.frame_height)
}

fn letterbox_crop(boxes: &[&VideoCrop], width: u32, height: u32) -> Option<VideoCrop> {
    if boxes.is_empty() {
        return None;
    }
    let top = boxes.iter().map(|crop| crop.y).min()?;
    let bottom = boxes
        .iter()
        .map(|crop| crop.y.saturating_add(crop.height))
        .max()?;
    if bottom <= top || top >= height || bottom > height {
        return None;
    }
    let removed = top.saturating_add(height.saturating_sub(bottom));
    let min_removed = (height / 50).max(2);
    if removed < min_removed {
        return None;
    }
    let even_top = top & !1;
    let even_bottom = bottom & !1;
    let crop_height = even_bottom.checked_sub(even_top)?;
    if crop_height < height / 2 || crop_height >= height {
        return None;
    }
    if boxes.len() == 1 && top.abs_diff(height.saturating_sub(bottom)) > min_removed {
        return None;
    }
    Some(VideoCrop {
        x: 0,
        y: even_top,
        width: width & !1,
        height: crop_height,
    })
}

fn pillarbox_crop(boxes: &[&VideoCrop], width: u32, height: u32) -> Option<VideoCrop> {
    if boxes.is_empty() {
        return None;
    }
    let left = boxes.iter().map(|crop| crop.x).min()?;
    let right = boxes
        .iter()
        .map(|crop| crop.x.saturating_add(crop.width))
        .max()?;
    if right <= left || left >= width || right > width {
        return None;
    }
    let removed = left.saturating_add(width.saturating_sub(right));
    let min_removed = (width / 50).max(2);
    if removed < min_removed {
        return None;
    }
    let even_left = left & !1;
    let even_right = right & !1;
    let crop_width = even_right.checked_sub(even_left)?;
    if crop_width < width / 2 || crop_width >= width {
        return None;
    }
    if boxes.len() == 1 && left.abs_diff(width.saturating_sub(right)) > min_removed {
        return None;
    }
    Some(VideoCrop {
        x: even_left,
        y: 0,
        width: crop_width,
        height: height & !1,
    })
}

fn evaluate_boxes(boxes: &[VideoCrop], width: u32, height: u32) -> (Option<VideoCrop>, bool) {
    let tolerance_x = (width / 200).max(2);
    let tolerance_y = (height / 200).max(2);
    let full_width: Vec<&VideoCrop> = boxes
        .iter()
        .filter(|crop| {
            crop.width.saturating_add(tolerance_x) >= width
                && crop.height.saturating_add(tolerance_y) < height
        })
        .collect();
    if let Some(crop) = letterbox_crop(&full_width, width, height) {
        return (Some(crop), full_width.len() >= 2);
    }
    let full_height: Vec<&VideoCrop> = boxes
        .iter()
        .filter(|crop| {
            crop.height.saturating_add(tolerance_y) >= height
                && crop.width.saturating_add(tolerance_x) < width
        })
        .collect();
    if let Some(crop) = pillarbox_crop(&full_height, width, height) {
        return (Some(crop), full_height.len() >= 2);
    }
    (None, false)
}

fn probe_samples(
    sample: &SampleInput<'_>,
    times: &[f64],
    skip_non_keyframes: bool,
    deadline: Instant,
    boxes: &mut Vec<VideoCrop>,
) {
    for &time in times {
        if sample.cancel.is_some_and(RemuxCancel::is_cancelled) {
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        if let Some(crop) = probe_sample(
            sample,
            time,
            skip_non_keyframes,
            remaining.min(SAMPLE_TIMEOUT),
        ) {
            boxes.push(crop);
            if evaluate_boxes(boxes, sample.frame_width, sample.frame_height).1 {
                break;
            }
        }
    }
}

pub(crate) fn detect_baked_crop(
    input: &RemuxInput,
    metadata: &StreamMetadata,
    cancel: Option<&RemuxCancel>,
) -> Option<VideoCrop> {
    let width = metadata.width?;
    let height = metadata.height?;
    if width < 16 || height < 16 {
        return None;
    }
    let times = sample_times(input, metadata);
    if times.is_empty() {
        return None;
    }
    let local = matches!(input, RemuxInput::Local(_));
    let sample = SampleInput {
        input,
        cancel,
        frame_width: width,
        frame_height: height,
    };
    let mut boxes = Vec::new();
    let deadline = Instant::now() + if local { LOCAL_BUDGET } else { REMOTE_BUDGET };
    probe_samples(&sample, &times, true, deadline, &mut boxes);
    if boxes.is_empty() && !cancel.is_some_and(RemuxCancel::is_cancelled) {
        let fallback_deadline = Instant::now()
            + if local {
                FALLBACK_LOCAL_BUDGET
            } else {
                FALLBACK_REMOTE_BUDGET
            };
        probe_samples(&sample, &times, false, fallback_deadline, &mut boxes);
    }
    evaluate_boxes(&boxes, width, height).0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crop(x: u32, y: u32, width: u32, height: u32) -> VideoCrop {
        VideoCrop {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn letterbox_boxes_union_content_bounds_and_ignore_full_frame() {
        let boxes = [
            crop(0, 268, 3840, 1622),
            crop(0, 260, 3840, 1632),
            crop(0, 0, 3840, 2160),
        ];
        assert_eq!(
            evaluate_boxes(&boxes, 3840, 2160),
            (Some(crop(0, 260, 3840, 1632)), true)
        );
        assert_eq!(
            evaluate_boxes(&[crop(0, 0, 3840, 2160)], 3840, 2160),
            (None, false)
        );
    }

    #[test]
    fn pillarbox_boxes_union_side_bars() {
        let boxes = [crop(140, 0, 1920, 1080), crop(144, 0, 1912, 1080)];
        assert_eq!(
            evaluate_boxes(&boxes, 2560, 1080),
            (Some(crop(140, 0, 1920, 1080)), true)
        );
    }

    #[test]
    fn crop_insets_convert_detected_bars_to_frame_fractions() {
        let letterbox =
            VideoCropInsets::from_crop(crop(0, 20, 720, 440), 720, 480).expect("letterbox insets");
        assert!((letterbox.top - 20.0 / 480.0).abs() < 0.0001);
        assert!((letterbox.bottom - 20.0 / 480.0).abs() < 0.0001);
        assert!(letterbox.left.abs() < 0.0001 && letterbox.right.abs() < 0.0001);
        let pillarbox = VideoCropInsets::from_crop(crop(140, 0, 1920, 1080), 2560, 1080)
            .expect("pillarbox insets");
        assert!((pillarbox.left - 140.0 / 2560.0).abs() < 0.0001);
        assert!((pillarbox.right - 500.0 / 2560.0).abs() < 0.0001);
        assert!(pillarbox.top.abs() < 0.0001 && pillarbox.bottom.abs() < 0.0001);
        assert_eq!(
            VideoCropInsets::from_crop(crop(0, 0, 720, 480), 720, 480),
            None,
            "full-frame crop needs no page crop"
        );
        assert_eq!(
            VideoCropInsets::from_crop(crop(0, 0, 0, 480), 720, 480),
            None
        );
        assert_eq!(
            VideoCropInsets::from_crop(crop(0, 0, 721, 480), 720, 480),
            None
        );
    }
}
