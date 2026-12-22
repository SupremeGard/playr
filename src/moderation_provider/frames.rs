use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tracing::debug;

use crate::subprocess::{self, Bounds, Capture, tail_chars};

use super::{ImageModerator, ImageVerdict};

const FRAME_EXTRACTION_TIMEOUT: Duration = Duration::from_secs(20);

const FRAME_ERROR_TAIL_BYTES: usize = 4096;

fn resolve_ffmpeg_bin() -> String {
    if crate::util::command_exists("ffmpeg") {
        return "ffmpeg".to_string();
    }
    if let Some(path) = crate::tools::provisioned_path(
        crate::tools::Tool::Ffmpeg,
        &crate::tools::default_tools_dir(),
    ) {
        return path.to_string_lossy().into_owned();
    }
    "ffmpeg".to_string()
}

pub(super) fn format_seek(at_secs: f64) -> String {
    if !at_secs.is_finite() || at_secs <= 0.0 {
        return "0".to_string();
    }
    at_secs.to_string()
}

#[must_use]
pub(crate) fn frame_command(ffmpeg: &str, input: &str, at_secs: f64, out: &str) -> Vec<String> {
    vec![
        ffmpeg.to_string(),
        "-ss".to_string(),
        format_seek(at_secs),
        "-i".to_string(),
        input.to_string(),
        "-frames:v".to_string(),
        "1".to_string(),
        "-q:v".to_string(),
        "3".to_string(),
        out.to_string(),
    ]
}

pub(crate) fn extract_frame(input: &str, at_secs: f64) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let out = std::env::temp_dir()
        .join(crate::temp_names::MODERATION_TEMP_SUBDIR)
        .join(format!("frame-{}-{nanos}.jpg", std::process::id()));
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create frame directory: {error}"))?;
    }
    let command = frame_command(
        &resolve_ffmpeg_bin(),
        input,
        at_secs,
        &out.to_string_lossy(),
    );
    let Some((program, rest)) = command.split_first() else {
        return Err("empty ffmpeg command".to_string());
    };
    let mut child = Command::new(program);
    child.args(rest);
    let bounds = Bounds::deadline(
        FRAME_EXTRACTION_TIMEOUT,
        Capture::Discard,
        Capture::Tail(FRAME_ERROR_TAIL_BYTES),
    );
    let output = match subprocess::run(&mut child, bounds) {
        Ok(output) => output,
        Err(error) => {
            let _ = std::fs::remove_file(&out);
            return Err(format!(
                "could not run ffmpeg to extract a frame from “{input}”: {error}"
            ));
        }
    };
    if !output.status.success() {
        let _ = std::fs::remove_file(&out);
        let tail = tail_chars(&output.stderr, 500);
        let tail = tail.trim();
        return Err(if tail.is_empty() {
            format!("ffmpeg frame extraction from “{input}” failed")
        } else {
            format!("ffmpeg frame extraction from “{input}” failed: {tail}")
        });
    }
    match std::fs::metadata(&out) {
        Ok(metadata) if metadata.len() > 0 => Ok(out),
        _ => {
            let _ = std::fs::remove_file(&out);
            Err(format!(
                "ffmpeg frame extraction from “{input}” produced no output"
            ))
        }
    }
}

#[must_use]
pub(crate) fn verdict_for_video_frame(
    moderator: &dyn ImageModerator,
    input: &str,
    at_secs: f64,
) -> ImageVerdict {
    if !moderator.is_configured() {
        return ImageVerdict::NotConfigured;
    }
    match extract_frame(input, at_secs) {
        Ok(path) => {
            let verdict = moderator.verdict_for_image_file(&path);
            let _ = std::fs::remove_file(&path);
            verdict
        }
        Err(error) => {
            debug!(%error, input, at_secs, "frame extraction failed; failing closed");
            ImageVerdict::Uncertain
        }
    }
}
