use std::path::Path;
use std::process::Command;
use std::time::Duration;

use super::{CodecProbe, RemuxCancel, RemuxInput};
use crate::services::error::{Result, ServiceError};
use playr::backend::subprocess::{self, Bounds, Capture};

mod metadata;
#[cfg(test)]
pub(crate) use metadata::parse_stream_metadata;
pub(crate) use metadata::{StreamMetadata, probe_stream_metadata};

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

const PROBE_CAPTURE_BYTES: usize = 1024 * 1024;

fn normalize_codec(token: &str) -> String {
    let lower = token
        .trim()
        .trim_matches(|ch: char| !ch.is_alphanumeric())
        .to_ascii_lowercase();
    match lower.as_str() {
        "avc" | "avc1" | "h264" => "h264".to_string(),
        other => other.to_string(),
    }
}

#[must_use]
pub(crate) fn parse_ffprobe_output(output: &str) -> CodecProbe {
    let mut probe = CodecProbe::default();
    let mut pending_type: Option<String> = None;
    let mut pending_name: Option<String> = None;
    for line in output.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "codec_type" => pending_type = Some(normalize_codec(value)),
            "codec_name" => pending_name = Some(normalize_codec(value)),
            _ => continue,
        }
        if let (Some(stream_type), Some(codec)) = (&pending_type, &pending_name) {
            match stream_type.as_str() {
                "video" => {
                    if probe.video.is_none() {
                        probe.video = Some(codec.clone());
                    }
                }
                "audio" => probe.audio.push(codec.clone()),
                _ => {}
            }
            pending_type = None;
            pending_name = None;
        }
    }
    probe
}

#[must_use]
pub(crate) fn parse_ffmpeg_stderr(output: &str) -> CodecProbe {
    let mut probe = CodecProbe::default();
    for line in output.lines() {
        parse_ffmpeg_stream_line(line, &mut probe);
    }
    probe
}

fn parse_ffmpeg_stream_line(line: &str, probe: &mut CodecProbe) {
    let Some((_prefix, rest)) = line.split_once("Stream ") else {
        return;
    };
    let Some(audio_at) = rest.find("Audio:") else {
        let Some((_after_kind, video_rest)) = rest.split_once("Video:") else {
            return;
        };
        if let Some(codec) = first_codec_token(video_rest)
            && probe.video.is_none()
        {
            probe.video = Some(codec);
        }
        return;
    };
    let codec = first_codec_token(&rest[audio_at + "Audio:".len()..]);
    if let Some(codec) = codec {
        probe.audio.push(codec);
    }
}

fn first_codec_token(rest: &str) -> Option<String> {
    let token = rest.split_whitespace().next()?;
    let token = token.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '_');
    (!token.is_empty()).then(|| normalize_codec(token))
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chapter {
    pub start_secs: f64,
    pub title: String,
}

#[derive(Default)]
struct ChapterBlock {
    start_time: Option<f64>,
    start: Option<f64>,
    time_base: Option<(f64, f64)>,
    title: Option<String>,
}

impl ChapterBlock {
    fn start_secs(&self) -> Option<f64> {
        if let Some(start) = self
            .start_time
            .filter(|value| value.is_finite() && *value >= 0.0)
        {
            return Some(start);
        }
        let (start, (numerator, denominator)) = (self.start?, self.time_base?);
        let seconds = start * numerator / denominator;
        (seconds.is_finite() && seconds >= 0.0).then_some(seconds)
    }
}

#[must_use]
#[expect(
    clippy::float_cmp,
    reason = "identical start_time text parses to identical f64 bits; duplicate detection is exact by design"
)]
pub(crate) fn parse_ffprobe_chapters(output: &str) -> Vec<Chapter> {
    let mut pending: Option<ChapterBlock> = None;
    let mut raw: Vec<(f64, Option<String>)> = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed == "[CHAPTER]" {
            pending = Some(ChapterBlock::default());
            continue;
        }
        if trimmed == "[/CHAPTER]" {
            if let Some(block) = pending.take()
                && let Some(start_secs) = block.start_secs()
            {
                let title = block
                    .title
                    .map(|title| title.trim().to_string())
                    .filter(|title| !title.is_empty());
                raw.push((start_secs, title));
            }
            continue;
        }
        let Some(block) = pending.as_mut() else {
            continue;
        };
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "start_time" => block.start_time = value.parse().ok(),
            "start" => block.start = value.parse().ok(),
            "time_base" => {
                block.time_base = value.split_once('/').and_then(|(num, den)| {
                    let numerator: f64 = num.trim().parse().ok()?;
                    let denominator: f64 = den.trim().parse().ok()?;
                    (denominator != 0.0).then_some((numerator, denominator))
                });
            }
            key if key.eq_ignore_ascii_case("TAG:title") => {
                block.title = Some(value.to_string());
            }
            _ => {}
        }
    }
    raw.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    raw.dedup_by(|next, kept| next.0 == kept.0);
    raw.into_iter()
        .enumerate()
        .map(|(index, (start_secs, title))| Chapter {
            start_secs,
            title: title.unwrap_or_else(|| format!("Chapter {}", index + 1)),
        })
        .collect()
}

pub(super) fn ffprobe_args(options: &[&str], path: &Path) -> Vec<String> {
    ffprobe_args_for(options, &path.to_string_lossy())
}

fn ffprobe_args_for(options: &[&str], input: &str) -> Vec<String> {
    options
        .iter()
        .map(|arg| (*arg).to_string())
        .chain(["--".to_string(), input.to_string()])
        .collect()
}

#[must_use]
pub(crate) fn probe_chapters(path: &Path) -> Vec<Chapter> {
    let mut command = Command::new("ffprobe");
    command.args(ffprobe_args(
        &[
            "-v",
            "error",
            "-show_chapters",
            "-of",
            "default=noprint_wrappers=0",
        ],
        path,
    ));
    let bounds = Bounds::deadline(
        PROBE_TIMEOUT,
        Capture::Head(PROBE_CAPTURE_BYTES),
        Capture::Discard,
    );
    match subprocess::run(&mut command, bounds) {
        Ok(output) => parse_ffprobe_chapters(&String::from_utf8_lossy(&output.stdout)),
        Err(_) => Vec::new(),
    }
}

pub(crate) fn probe_codecs(path: &Path) -> Result<CodecProbe> {
    probe_codecs_input(&RemuxInput::Local(path.to_path_buf()), None)
}

pub(crate) fn probe_codecs_with_cancel(path: &Path, cancel: &RemuxCancel) -> Result<CodecProbe> {
    probe_codecs_input(&RemuxInput::Local(path.to_path_buf()), Some(cancel))
}

fn probe_cancelled_error(input: &RemuxInput) -> ServiceError {
    ServiceError::External(format!("inspection of “{input}” was cancelled"))
}

fn run_cancellable(
    command: &mut Command,
    bounds: Bounds,
    cancel: Option<&RemuxCancel>,
) -> std::io::Result<subprocess::Output> {
    match cancel {
        Some(cancel) => subprocess::run_with_cancel(command, bounds, || cancel.is_cancelled()),
        None => subprocess::run(command, bounds),
    }
}

pub(crate) fn probe_codecs_input(
    input: &RemuxInput,
    cancel: Option<&RemuxCancel>,
) -> Result<CodecProbe> {
    if cancel.is_some_and(RemuxCancel::is_cancelled) {
        return Err(probe_cancelled_error(input));
    }
    let input_arg = input.argument();
    let mut command = Command::new("ffprobe");
    command.args(ffprobe_args_for(
        &[
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name",
            "-of",
            "default=noprint_wrappers=1",
        ],
        &input_arg,
    ));
    let bounds = Bounds::deadline(
        PROBE_TIMEOUT,
        Capture::Head(PROBE_CAPTURE_BYTES),
        Capture::Discard,
    );
    match run_cancellable(&mut command, bounds, cancel) {
        Ok(output) => {
            let probe = parse_ffprobe_output(&String::from_utf8_lossy(&output.stdout));
            if probe.video.is_some() {
                return Ok(probe);
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {
            return Err(probe_cancelled_error(input));
        }
        Err(_) => {}
    }
    probe_with_ffmpeg(input, cancel)
}

fn probe_with_ffmpeg(input: &RemuxInput, cancel: Option<&RemuxCancel>) -> Result<CodecProbe> {
    if cancel.is_some_and(RemuxCancel::is_cancelled) {
        return Err(probe_cancelled_error(input));
    }
    let mut command = Command::new("ffmpeg");
    command.args(["-hide_banner", "-i"]).arg(input.argument());
    let bounds = Bounds::deadline(
        PROBE_TIMEOUT,
        Capture::Head(PROBE_CAPTURE_BYTES),
        Capture::Head(PROBE_CAPTURE_BYTES),
    );
    let output = run_cancellable(&mut command, bounds, cancel).map_err(|error| {
        if error.kind() == std::io::ErrorKind::Interrupted {
            probe_cancelled_error(input)
        } else {
            ServiceError::External(format!(
                "could not run ffmpeg/ffprobe to inspect “{input}”: {error}"
            ))
        }
    })?;
    let mut text = String::from_utf8_lossy(&output.stderr).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    let probe = parse_ffmpeg_stderr(&text);
    if probe.video.is_none() {
        return Err(ServiceError::External(format!(
            "could not determine video codec of “{input}”"
        )));
    }
    Ok(probe)
}
