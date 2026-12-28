use std::path::Path;

use tracing::debug;

use super::RemuxInput;
use playr::backend::disk_space::{ensure_space_for, required_bytes};
use playr::backend::error::Error;
use playr::backend::media::is_local_host;
use playr::backend::media_limit::{remote_video_limit, within_remote_limit};
use playr::backend::search::{USER_AGENT, shared_agent};

pub(crate) fn remote_size_preflight(input: &RemuxInput) -> Result<Option<u64>, String> {
    remote_size_preflight_with(input, is_local_host)
}

fn remote_size_preflight_with(
    input: &RemuxInput,
    is_exempt_host: impl Fn(&str) -> bool,
) -> Result<Option<u64>, String> {
    remote_size_preflight_with_probe(input, is_exempt_host, probe_remote_size)
}

fn remote_size_preflight_with_probe(
    input: &RemuxInput,
    is_exempt_host: impl Fn(&str) -> bool,
    probe: impl Fn(&str) -> Result<u64, String>,
) -> Result<Option<u64>, String> {
    let RemuxInput::Url(url) = input else {
        return Ok(None);
    };
    if is_exempt_host(url) {
        return Ok(None);
    }
    let label = input.to_string();
    let size = probe(url).map_err(|detail| {
        format!(
            "could not determine remote file size for {label} ({detail}); \
             refusing to remux an unbounded remote source"
        )
    })?;
    check_remote_size_cap(&label, size)?;
    Ok(Some(size))
}

pub(crate) fn direct_remote_size_check(input: &RemuxInput) -> Result<(), String> {
    direct_remote_size_check_with(input, is_local_host, probe_remote_size)
}

fn direct_remote_size_check_with(
    input: &RemuxInput,
    is_exempt_host: impl Fn(&str) -> bool,
    probe: impl Fn(&str) -> Result<u64, String>,
) -> Result<(), String> {
    let RemuxInput::Url(url) = input else {
        return Ok(());
    };
    if is_exempt_host(url) {
        return Ok(());
    }
    match probe(url) {
        Ok(size) => check_remote_size_cap(&input.to_string(), size),
        Err(detail) => {
            debug!(
                "direct remote size probe unavailable for {input}: {detail}; media proxy enforces actual bytes"
            );
            Ok(())
        }
    }
}

fn check_remote_size_cap(label: &str, size: u64) -> Result<(), String> {
    let limit = remote_video_limit();
    if within_remote_limit(size, limit) {
        return Ok(());
    }
    Err(Error::RemoteVideoTooLarge {
        file: label.to_string(),
        bytes: size,
        limit_bytes: limit,
    }
    .to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompleteRemuxSpace {
    Verified,
    SkippedUnknownSourceSize,
}

pub(crate) fn ensure_complete_remux_space(
    input: &RemuxInput,
    known_remote_bytes: Option<u64>,
) -> Result<CompleteRemuxSpace, String> {
    let source_bytes = match input {
        RemuxInput::Local(path) => local_file_bytes(path)?,
        RemuxInput::Url(url) => match known_remote_bytes {
            Some(bytes) => bytes,
            None if is_local_host(url) => match probe_remote_size(url) {
                Ok(bytes) => bytes,
                Err(error) => {
                    debug!(
                        "served torrent size unavailable for complete-remux disk guard: {error}"
                    );
                    return Ok(CompleteRemuxSpace::SkippedUnknownSourceSize);
                }
            },
            None => {
                return Err(format!(
                    "could not determine remote file size for {input}; \
                     refusing to remux an unbounded remote source"
                ));
            }
        },
    };
    ensure_complete_space_at(&std::env::temp_dir(), source_bytes)?;
    Ok(CompleteRemuxSpace::Verified)
}

pub(crate) fn ensure_local_complete_space(path: &Path) -> Result<(), String> {
    ensure_complete_space_at(&std::env::temp_dir(), local_file_bytes(path)?)
}

#[must_use]
const fn required_complete_output_bytes(source_bytes: u64) -> u64 {
    required_bytes(source_bytes, 0)
}

fn ensure_complete_space_at(path: &Path, source_bytes: u64) -> Result<(), String> {
    ensure_space_for(path, required_complete_output_bytes(source_bytes))
        .map_err(|error| error.to_string())
}

fn local_file_bytes(path: &Path) -> Result<u64, String> {
    std::fs::metadata(path)
        .map(|metadata| metadata.len())
        .map_err(|error| {
            format!(
                "could not read local file size for {}: {error}",
                path.display()
            )
        })
}

fn probe_remote_size(url: &str) -> Result<u64, String> {
    let mut notes = Vec::new();
    match probe_head_size(url) {
        Ok(Some(size)) => return Ok(size),
        Ok(None) => notes.push("HEAD returned no usable Content-Length".to_string()),
        Err(note) => notes.push(note),
    }
    match probe_range_size(url) {
        Ok(Some(size)) => return Ok(size),
        Ok(None) => notes.push("range probe returned no usable file size".to_string()),
        Err(note) => notes.push(note),
    }
    Err(notes.join("; "))
}

fn probe_head_size(url: &str) -> Result<Option<u64>, String> {
    let response = shared_agent()
        .head(url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|error| format!("HEAD request failed ({})", request_failure_label(&error)))?;
    Ok(
        header_text(response.headers(), ureq::http::header::CONTENT_LENGTH)
            .and_then(|value| parse_content_length(&value)),
    )
}

fn probe_range_size(url: &str) -> Result<Option<u64>, String> {
    let response = shared_agent()
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Range", "bytes=0-0")
        .call()
        .map_err(|error| format!("range request failed ({})", request_failure_label(&error)))?;
    let status = response.status().as_u16();
    if status == 206 {
        return Ok(
            header_text(response.headers(), ureq::http::header::CONTENT_RANGE)
                .and_then(|value| parse_content_range_total(&value)),
        );
    }
    if status == 200 {
        return Ok(
            header_text(response.headers(), ureq::http::header::CONTENT_LENGTH)
                .and_then(|value| parse_content_length(&value)),
        );
    }
    Ok(None)
}

fn header_text(
    headers: &ureq::http::HeaderMap,
    name: ureq::http::header::HeaderName,
) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn request_failure_label(error: &ureq::Error) -> String {
    match error {
        ureq::Error::StatusCode(code) => format!("HTTP {code}"),
        _ => "request failed".to_string(),
    }
}

#[must_use]
fn parse_content_length(value: &str) -> Option<u64> {
    value.trim().parse::<u64>().ok()
}

#[must_use]
fn parse_content_range_total(value: &str) -> Option<u64> {
    let (unit, range) = value.trim().split_once(' ')?;
    if !unit.eq_ignore_ascii_case("bytes") {
        return None;
    }
    let (span, total) = range.trim().split_once('/')?;
    let (start, end) = span.split_once('-')?;
    let start: u64 = start.trim().parse().ok()?;
    let end: u64 = end.trim().parse().ok()?;
    if start > end {
        return None;
    }
    total.trim().parse::<u64>().ok()
}

#[cfg(test)]
mod tests;
