use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::commands::build_remux_command_for;
use super::paths::{cleanup_remux_output, create_remux_dir, remux_output_path_for_input};
use super::probe::probe_codecs_input;
use super::{RemuxCancel, RemuxInput, RemuxPlan, remux_plan};
use crate::services::error::{Result, ServiceError};
use playr::backend::subprocess::{self, Bounds, Capture, tail_chars};

const REMUX_INACTIVITY: Duration = Duration::from_secs(300);

const VIDEO_TRANSCODE_DEADLINE: Duration = Duration::from_secs(300);

const ERROR_TAIL_BYTES: usize = 4096;

pub(crate) fn remux_local_file_with_cancel(input: &Path, cancel: &RemuxCancel) -> Result<PathBuf> {
    remux_input_with_cancel(&RemuxInput::Local(input.to_path_buf()), cancel)
}

pub(crate) fn remux_input_with_cancel(input: &RemuxInput, cancel: &RemuxCancel) -> Result<PathBuf> {
    remux_input_cancellable(input, Some(cancel))
}

pub(super) const fn remux_bounds(plan: RemuxPlan) -> Bounds {
    match plan {
        RemuxPlan::Copy | RemuxPlan::CopyVideoTranscodeAudio => Bounds::inactivity(
            REMUX_INACTIVITY,
            Capture::Discard,
            Capture::Tail(ERROR_TAIL_BYTES),
        ),
        RemuxPlan::TranscodeVideo => Bounds::deadline(
            VIDEO_TRANSCODE_DEADLINE,
            Capture::Discard,
            Capture::Tail(ERROR_TAIL_BYTES),
        ),
    }
}

fn run_ffmpeg(
    command: &mut Command,
    bounds: Bounds,
    cancel: Option<&RemuxCancel>,
) -> std::io::Result<subprocess::Output> {
    match cancel {
        Some(cancel) => subprocess::run_with_cancel(command, bounds, || cancel.is_cancelled()),
        None => subprocess::run(command, bounds),
    }
}

fn cancelled_remux_error(input: &RemuxInput) -> ServiceError {
    ServiceError::External(format!("remux of “{input}” was cancelled"))
}

fn sanitized_stderr_tail(input: &RemuxInput, stderr: &[u8]) -> String {
    let argument = input.argument();
    let text = String::from_utf8_lossy(stderr);
    if argument.is_empty() {
        text.into_owned()
    } else {
        text.replace(&argument, &input.to_string())
    }
}

fn remux_input_cancellable(input: &RemuxInput, cancel: Option<&RemuxCancel>) -> Result<PathBuf> {
    if cancel.is_some_and(RemuxCancel::is_cancelled) {
        return Err(cancelled_remux_error(input));
    }
    let probe = probe_codecs_input(input, cancel)?;
    let Some(plan) = remux_plan(&probe) else {
        return Err(ServiceError::Validation(format!(
            "“{input}” has no playable video stream"
        )));
    };
    let output_dir = create_remux_dir()?;
    let output = remux_output_path_for_input(input, &output_dir);
    let args = build_remux_command_for(input, &output, plan);
    let mut command = Command::new("ffmpeg");
    command.args(&args);
    let output_process = match run_ffmpeg(&mut command, remux_bounds(plan), cancel) {
        Ok(output) => output,
        Err(error) => {
            cleanup_remux_output(&output);
            if error.kind() == std::io::ErrorKind::Interrupted {
                return Err(cancelled_remux_error(input));
            }
            return Err(ServiceError::External(format!(
                "ffmpeg {} of “{input}” failed: {error}",
                plan.label()
            )));
        }
    };
    if !output_process.status.success() {
        cleanup_remux_output(&output);
        let redacted = sanitized_stderr_tail(input, &output_process.stderr);
        let tail = tail_chars(redacted.as_bytes(), 500);
        let tail = tail.trim();
        return Err(ServiceError::External(if tail.is_empty() {
            format!("ffmpeg remux of “{input}” failed")
        } else {
            format!("ffmpeg remux of “{input}” failed: {tail}")
        }));
    }
    match std::fs::metadata(&output) {
        Ok(metadata) if metadata.len() > 0 => Ok(output),
        _ => {
            cleanup_remux_output(&output);
            Err(ServiceError::External(format!(
                "ffmpeg remux of “{input}” produced no output"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffmpeg_stderr_tail_redacts_proxy_url_capability() {
        let token = "0123456789abcdef".repeat(4);
        let proxy_url = format!("http://127.0.0.1:4242/p/{token}/1/movie.mkv");
        let input = RemuxInput::Url(proxy_url.clone());
        let stderr = format!("[http] {proxy_url}: Server returned 503 Service Unavailable\n");
        let tail = sanitized_stderr_tail(&input, stderr.as_bytes());
        assert!(
            tail.contains("remote stream (movie.mkv)"),
            "label replaces the raw URL: {tail}"
        );
        for leaked in [&token, &proxy_url, "127.0.0.1:4242"] {
            assert!(
                !tail.contains(leaked),
                "stderr tail leaked {leaked}: {tail}"
            );
        }
    }
}
