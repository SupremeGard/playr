use std::process::Command;

use super::{
    PROBE_CAPTURE_BYTES, PROBE_TIMEOUT, RemuxCancel, RemuxInput, ffprobe_args_for, run_cancellable,
};
use playr::backend::subprocess::{Bounds, Capture};

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct StreamMetadata {
    pub duration_secs: Option<f64>,
    pub fps: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub color_transfer: Option<String>,
}

impl StreamMetadata {
    #[must_use]
    pub(crate) fn is_hdr(&self) -> bool {
        self.color_transfer.as_deref().is_some_and(|transfer| {
            matches!(
                transfer.trim().to_ascii_lowercase().as_str(),
                "smpte2084" | "arib-std-b67"
            )
        })
    }

    #[must_use]
    pub(crate) fn known_duration_secs(&self) -> Option<f64> {
        self.duration_secs
            .filter(|duration| duration.is_finite() && *duration > 0.0)
    }

    #[must_use]
    pub(crate) fn source_fps(&self) -> Option<f64> {
        self.fps.filter(|fps| fps.is_finite() && *fps > 0.0)
    }
}

fn parse_rate(value: &str) -> Option<f64> {
    let trimmed = value.trim();
    if let Some((numerator, denominator)) = trimmed.split_once('/') {
        let numerator: u32 = numerator.trim().parse().ok()?;
        let denominator: u32 = denominator.trim().parse().ok()?;
        if numerator == 0 || denominator == 0 {
            return None;
        }
        let rate = f64::from(numerator) / f64::from(denominator);
        return (rate.is_finite() && rate > 0.0).then_some(rate);
    }
    let rate: f64 = trimmed.parse().ok()?;
    (rate.is_finite() && rate > 0.0).then_some(rate)
}

#[must_use]
pub(crate) fn parse_stream_metadata(output: &str) -> StreamMetadata {
    let mut metadata = StreamMetadata::default();
    let mut avg_fps = None;
    for line in output.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "width" => metadata.width = value.parse::<u32>().ok().filter(|width| *width > 0),
            "height" => metadata.height = value.parse::<u32>().ok().filter(|height| *height > 0),
            "r_frame_rate" => {
                if metadata.fps.is_none() {
                    metadata.fps = parse_rate(value);
                }
            }
            "avg_frame_rate" => avg_fps = parse_rate(value),
            "duration" => {
                metadata.duration_secs = value
                    .parse::<f64>()
                    .ok()
                    .filter(|duration| duration.is_finite() && *duration > 0.0);
            }
            "color_transfer" => {
                let transfer = value.to_ascii_lowercase();
                metadata.color_transfer = (!transfer.is_empty()).then_some(transfer);
            }
            _ => {}
        }
    }
    if let Some(fps) = avg_fps {
        metadata.fps = Some(fps);
    }
    metadata
}

#[must_use]
pub(crate) fn probe_stream_metadata(
    input: &RemuxInput,
    cancel: Option<&RemuxCancel>,
) -> StreamMetadata {
    if cancel.is_some_and(RemuxCancel::is_cancelled) {
        return StreamMetadata::default();
    }
    let mut command = Command::new("ffprobe");
    command.args(ffprobe_args_for(
        &[
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "format=duration:stream=width,height,r_frame_rate,avg_frame_rate,color_transfer,color_primaries,color_space",
            "-of",
            "default=noprint_wrappers=1",
        ],
        &input.argument(),
    ));
    let bounds = Bounds::deadline(
        PROBE_TIMEOUT,
        Capture::Head(PROBE_CAPTURE_BYTES),
        Capture::Discard,
    );
    let Ok(output) = run_cancellable(&mut command, bounds, cancel) else {
        return StreamMetadata::default();
    };
    if !output.status.success() {
        return StreamMetadata::default();
    }
    parse_stream_metadata(&String::from_utf8_lossy(&output.stdout))
}
