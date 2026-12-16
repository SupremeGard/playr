//! Fast, re-encode-free remux of a local media file into `MP4` for the
//! embedded player.
//!
//! A browser `<video>` element cannot decode Matroska/MPEG-TS
//! containers, but many of them carry `H.264` video with `AAC` (or no,
//! or `MP3`) audio, which `ffmpeg -c copy` can rewrap into `MP4` in
//! seconds with no quality loss. This module probes a local file's
//! codecs (`ffprobe` when present, otherwise the stream list in
//! `ffmpeg -i` stderr — `ffmpeg` prints it and exits non-zero; both
//! are best-effort, no new dependencies), decides copy-remux
//! eligibility, and runs the remux into a unique owner-only per-remux
//! directory directly under `std::env::temp_dir()`
//! (`playr-remux-<pid>-<nanos>-<seq>/`).
//!
//! Background-thread-safe pure/`std` work only: no `GPUI` types, and
//! errors are `ServiceError`s (never panics). Scope is deliberately
//! local files only — magnet-served files are not remuxed here (see
//! the app shell's next-hit preference / not-embeddable page).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::super::error::{Result, ServiceError};
use crate::subprocess::{self, Bounds, Capture, tail_chars};

/// Hard deadline for best-effort ffprobe/ffmpeg metadata probes.
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// Maximum captured output per probe stream.
const PROBE_CAPTURE_BYTES: usize = 1024 * 1024;

/// Inactivity bound for copy-remuxing a local file: large files can take
/// minutes, so healthy remuxes are allowed to run as long as ffmpeg keeps
/// producing progress output.
const REMUX_INACTIVITY: Duration = Duration::from_secs(300);

/// Retained stderr tail for remux errors (the last 500 characters are
/// reported, so a bounded tail is enough).
const ERROR_TAIL_BYTES: usize = 4096;

/// Codecs probed from one media file: the first video stream's codec
/// and every audio stream's codec, lowercased (`h264`, `aac`, …).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CodecProbe {
    /// First video stream codec name, if any was found.
    pub video: Option<String>,
    /// Every audio stream codec name, in stream order.
    pub audio: Vec<String>,
}

/// Whether a probe is eligible for a copy-remux to `MP4`: video is
/// `H.264` and every audio stream is `AAC` or `MP3` (or there is no
/// audio at all). Anything else (HEVC video, DTS/AC-3 audio, no video
/// stream) would need a re-encode or would not play in a browser
/// `<video>` element even after rewrapping.
#[must_use]
pub(crate) fn is_copy_remux_eligible(probe: &CodecProbe) -> bool {
    probe.video.as_deref() == Some("h264")
        && probe
            .audio
            .iter()
            .all(|codec| matches!(codec.as_str(), "aac" | "mp3"))
}

/// Normalise a probed codec token: lowercase, trim, drop a trailing
/// parenthesised/profile suffix's leading punctuation. Aliases map to
/// the canonical names the eligibility check understands.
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

/// Parse `ffprobe -show_entries stream=codec_type,codec_name` default
/// output into a [`CodecProbe`]. Pure; unknown lines are ignored.
/// Real ffprobe emits `codec_name` BEFORE `codec_type` per stream
/// (issue #40) — pairing is order-independent: a stream is recorded
/// once both its name and type have been seen, in either order, and
/// an incomplete trailing pair is dropped.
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

/// Parse the stream list `ffmpeg -i <file>` prints to stderr
/// (`Stream #0:0: Video: h264 (High) …`, `… Audio: aac …`) into a
/// [`CodecProbe`]. Pure and best-effort; works whether or not
/// `ffprobe` is installed.
#[must_use]
pub(crate) fn parse_ffmpeg_stderr(output: &str) -> CodecProbe {
    let mut probe = CodecProbe::default();
    for line in output.lines() {
        parse_ffmpeg_stream_line(line, &mut probe);
    }
    probe
}

/// Parse one `ffmpeg -i` stream line (see [`parse_ffmpeg_stderr`]).
fn parse_ffmpeg_stream_line(line: &str, probe: &mut CodecProbe) {
    let Some((_prefix, rest)) = line.split_once("Stream ") else {
        return;
    };
    // rest: "#0:1(eng): Audio: aac (LC), ..."
    let Some(audio_at) = rest.find("Audio:") else {
        // Not audio; try video below.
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

/// First whitespace-separated token after `Video:`/`Audio:` in an
/// `ffmpeg -i` stream line, e.g. `h264` from `h264 (High), …`.
fn first_codec_token(rest: &str) -> Option<String> {
    let token = rest.split_whitespace().next()?;
    let token = token.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '_');
    (!token.is_empty()).then(|| normalize_codec(token))
}

/// One media chapter: its start time in seconds and its display
/// title (issue #67). Titles come from the container's chapter
/// tags; a chapter without a usable title is named `Chapter N`
/// (1-based position after sorting/filtering) by the parser —
/// never invented beyond that honest fallback label.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chapter {
    /// Chapter start time in seconds.
    pub start_secs: f64,
    /// Chapter title, or `Chapter N` when the container has none.
    pub title: String,
}

/// Pending `[CHAPTER]` block while parsing (see
/// [`parse_ffprobe_chapters`]); every field is optional until the
/// block closes, so field order inside the block never matters.
#[derive(Default)]
struct ChapterBlock {
    start_time: Option<f64>,
    start: Option<f64>,
    time_base: Option<(f64, f64)>,
    title: Option<String>,
}

impl ChapterBlock {
    /// Resolved start time: `start_time` when usable, else
    /// `start * time_base` when both are present and sane.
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

/// Parse `ffprobe -show_chapters -of default=noprint_wrappers=0`
/// output into chapters sorted by start time (issue #67). Pure.
/// (Wrappers stay ON deliberately: with `noprint_wrappers=1` —
/// the codec probe's spelling — ffprobe suppresses the
/// `[CHAPTER]`/`[/CHAPTER]` block markers the parser flushes on,
/// verified against real ffprobe output.)
///
/// Like [`parse_ffprobe_output`], pairing is order-independent
/// (issue #40 lesson): a chapter is resolved only when its
/// `[/CHAPTER]` block closes, from whatever fields arrived in any
/// order. Entries with no usable start (missing, unparseable,
/// negative, non-finite — including an unterminated trailing
/// block) are dropped; duplicate starts keep the first title.
/// A missing/blank `TAG:title` becomes `Chapter N` (1-based, after
/// sorting). No chapters in the output yields an empty vec — the
/// caller then shows no chapter UI at all (never faked).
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

/// Return a media path safe to pass as an ffmpeg option value: a
/// leading `-` is resolved to an absolute path (without touching the
/// filesystem) so it cannot be mistaken for an option.
fn safe_media_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !text.starts_with('-') {
        return text.into_owned();
    }
    std::path::absolute(path).map_or_else(
        |_| format!("./{text}"),
        |absolute| absolute.to_string_lossy().into_owned(),
    )
}

/// Build `ffprobe` argv: option flags, then `--` before the positional
/// media path (ffprobe supports `--` as end-of-options; verified with
/// ffprobe 9.1). Pure so the argument boundary is unit-testable.
fn ffprobe_args(options: &[&str], path: &Path) -> Vec<String> {
    options
        .iter()
        .map(|arg| (*arg).to_string())
        .chain(["--".to_string(), path.to_string_lossy().into_owned()])
        .collect()
}

/// Probe `path`'s chapters with `ffprobe -show_chapters`
/// (issue #67). Best effort by design: any failure (no `ffprobe`,
/// unreadable file, no chapters reported) yields an empty vec,
/// which callers treat as "no chapter UI" — never an error state.
/// Local files (and the originals behind local remuxes) only;
/// remote/served streams are never probed this way.
#[must_use]
pub(crate) fn probe_chapters(path: &Path) -> Vec<Chapter> {
    let mut command = Command::new("ffprobe");
    command.args(ffprobe_args(
        &[
            "-v",
            "error",
            "-show_chapters",
            "-of",
            // Wrappers ON (see `parse_ffprobe_chapters`): the
            // `[CHAPTER]` block markers are the flush boundaries.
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

/// Probe `path` with `ffprobe` if it spawns, else with `ffmpeg -i`.
///
/// Best effort by design: a spawn failure of `ffprobe` (not installed)
/// falls back to `ffmpeg`; `ffmpeg -i` exits non-zero after printing
/// the stream list, which is success for our purposes. Returns
/// `Err` only when neither tool can be run, or neither found a video
/// stream.
///
/// # Errors
///
/// Returns `ServiceError::External` when `ffmpeg`/`ffprobe` cannot
/// be run at all, or when no video codec could be determined for
/// `path`.
pub(crate) fn probe_codecs(path: &Path) -> Result<CodecProbe> {
    let mut command = Command::new("ffprobe");
    command.args(ffprobe_args(
        &[
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name",
            "-of",
            "default=noprint_wrappers=1",
        ],
        path,
    ));
    let bounds = Bounds::deadline(
        PROBE_TIMEOUT,
        Capture::Head(PROBE_CAPTURE_BYTES),
        Capture::Discard,
    );
    if let Ok(output) = subprocess::run(&mut command, bounds) {
        let probe = parse_ffprobe_output(&String::from_utf8_lossy(&output.stdout));
        if probe.video.is_some() {
            return Ok(probe);
        }
        // ffprobe ran but found nothing usable; try ffmpeg's list.
    }
    probe_with_ffmpeg(path)
}

/// Probe `path` by parsing `ffmpeg -i` stderr (see [`probe_codecs`]).
fn probe_with_ffmpeg(path: &Path) -> Result<CodecProbe> {
    let mut command = Command::new("ffmpeg");
    command
        .args(["-hide_banner", "-i"])
        .arg(safe_media_path(path));
    let bounds = Bounds::deadline(
        PROBE_TIMEOUT,
        Capture::Head(PROBE_CAPTURE_BYTES),
        Capture::Head(PROBE_CAPTURE_BYTES),
    );
    let output = subprocess::run(&mut command, bounds).map_err(|error| {
        ServiceError::External(format!(
            "could not run ffmpeg/ffprobe to inspect “{}”: {error}",
            path.display()
        ))
    })?;
    let mut text = String::from_utf8_lossy(&output.stderr).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    let probe = parse_ffmpeg_stderr(&text);
    if probe.video.is_none() {
        return Err(ServiceError::External(format!(
            "could not determine video codec of “{}”",
            path.display()
        )));
    }
    Ok(probe)
}

/// Build the `ffmpeg` argument list for a copy-remux:
/// `-y -i <input> -map 0:v:0 -map 0:a? -c copy -dn -movflags
/// +faststart -- <output>`.
///
/// Pure (no process is spawned): the input is read, the first video
/// stream and every audio stream are stream-copied (`-c copy`, no
/// re-encode), subtitle/data streams are dropped (`-dn`, several
/// subtitle codecs cannot live in `MP4` even copied), and
/// `+faststart` moves the `moov` atom to the front so the embedded
/// player can start playback promptly. `--` ends option parsing before
/// the positional output (ffmpeg supports it; verified with ffmpeg
/// 9.1), and an option-like input is normalized. Arguments are passed
/// as an argv vector (never through a shell), so paths with spaces or
/// quotes need no quoting.
#[must_use]
pub(crate) fn build_remux_command(input: &Path, output: &Path) -> Vec<String> {
    vec![
        "-y".to_string(),
        "-i".to_string(),
        safe_media_path(input),
        "-map".to_string(),
        "0:v:0".to_string(),
        "-map".to_string(),
        "0:a?".to_string(),
        "-c".to_string(),
        "copy".to_string(),
        "-dn".to_string(),
        "-movflags".to_string(),
        "+faststart".to_string(),
        "--".to_string(),
        output.to_string_lossy().into_owned(),
    ]
}

/// Process-wide sequence for unique remux session directories.
static REMUX_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Directories created by this process via [`create_remux_dir`], so
/// [`is_remux_output_path`]/[`cleanup_remux_output`] only ever touch
/// paths belonging to a session directory this process created.
static TRACKED_REMUX_DIRS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

fn tracked_remux_dirs() -> &'static Mutex<HashSet<PathBuf>> {
    TRACKED_REMUX_DIRS.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Pure leaf-name construction for one remux session directory:
/// `playr-remux-<pid>-<nanos>-<seq>`.
fn remux_dir_name(pid: u32, nanos: u128, seq: usize) -> String {
    format!("playr-remux-{pid}-{nanos}-{seq}")
}

/// Create a fresh unique owner-only (`0700` on Unix) temp directory for
/// one remux operation directly under `std::env::temp_dir()`, created
/// exclusively so a pre-planted path or symlink is never reused. The
/// path is tracked so cleanup only removes this process's own outputs.
///
/// # Errors
///
/// Returns [`ServiceError::Io`] when the directory cannot be created.
pub(crate) fn create_remux_dir() -> Result<PathBuf> {
    let mut last_error: Option<std::io::Error> = None;
    for _ in 0..16 {
        let seq = REMUX_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir = std::env::temp_dir().join(remux_dir_name(std::process::id(), nanos, seq));
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        match builder.create(&dir) {
            Ok(()) => {
                tracked_remux_dirs()
                    .lock()
                    .expect("remux dir registry lock poisoned")
                    .insert(dir.clone());
                return Ok(dir);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
            }
            Err(error) => {
                return Err(ServiceError::io_with_context(
                    format!("could not create remux directory: {error}"),
                    &error,
                ));
            }
        }
    }
    let error = last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique remux directory",
        )
    });
    Err(ServiceError::io_with_context(
        format!("could not create remux directory: {error}"),
        &error,
    ))
}

/// Output `MP4` path for remuxing `input` inside session directory
/// `dir`: `dir/<stem>.mp4`. The stem is sanitised to `[A-Za-z0-9._-]`;
/// a missing stem becomes `video`. Pure.
#[must_use]
pub(crate) fn remux_output_path(input: &Path, dir: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or_else(|| "video".to_string());
    let sanitised: String = stem
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    dir.join(format!("{sanitised}.mp4"))
}

/// Whether `path` is a direct `MP4` child of a remux session directory
/// created by this process via [`create_remux_dir`]. Only such paths
/// are ever deleted by [`cleanup_remux_output`], so files the user owns
/// elsewhere are never touched.
#[must_use]
pub(crate) fn is_remux_output_path(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
    {
        return false;
    }
    tracked_remux_dirs()
        .lock()
        .expect("remux dir registry lock poisoned")
        .contains(parent)
}

/// Best-effort deletion of a remux output created under a tracked
/// session directory (see [`is_remux_output_path`]) and of that
/// now-empty session directory; errors — including already-deleted
/// entries — are ignored. Callers track the successful output of
/// [`remux_local_file`] and clean it up when the player session that
/// plays it ends.
pub(crate) fn cleanup_remux_output(path: &Path) {
    if !is_remux_output_path(path) {
        return;
    }
    let Some(parent) = path.parent() else {
        return;
    };
    let _ = std::fs::remove_file(path);
    let removed = match std::fs::remove_dir(parent) {
        Ok(()) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
    };
    if removed {
        tracked_remux_dirs()
            .lock()
            .expect("remux dir registry lock poisoned")
            .remove(parent);
    }
}

/// Remux a local media file to a playable temp `MP4` with no
/// re-encoding. Probes the codecs first: ineligible files (anything
/// but `H.264` video with `AAC`/`MP3`/no audio) fail with a
/// descriptive `Err` before `ffmpeg` is run for the remux itself.
///
/// Blocking (subprocesses + file I/O): call from a background thread.
/// On failure any partial output file is removed.
///
/// # Errors
///
/// Returns `ServiceError::Validation` when the file is not
/// copy-remux eligible, `ServiceError::Io` when the remux directory
/// cannot be created, and `ServiceError::External` when probing
/// fails, `ffmpeg` cannot be run or exits non-zero, or no output is
/// produced.
pub(crate) fn remux_local_file(input: &Path) -> Result<PathBuf> {
    let probe = probe_codecs(input)?;
    if !is_copy_remux_eligible(&probe) {
        let video = probe.video.as_deref().unwrap_or("unknown");
        let audio = if probe.audio.is_empty() {
            "none".to_string()
        } else {
            probe.audio.join(", ")
        };
        return Err(ServiceError::Validation(format!(
            "“{}” uses {video} video / {audio} audio, which can't be copy-remuxed into the built-in player",
            input.display()
        )));
    }
    let output_dir = create_remux_dir()?;
    let output = remux_output_path(input, &output_dir);
    let args = build_remux_command(input, &output);
    let mut command = Command::new("ffmpeg");
    command.args(&args);
    let bounds = Bounds::inactivity(
        REMUX_INACTIVITY,
        Capture::Discard,
        Capture::Tail(ERROR_TAIL_BYTES),
    );
    let output_process = match subprocess::run(&mut command, bounds) {
        Ok(output) => output,
        Err(error) => {
            cleanup_remux_output(&output);
            return Err(ServiceError::External(format!(
                "could not run ffmpeg to remux “{}”: {error}",
                input.display()
            )));
        }
    };
    if !output_process.status.success() {
        cleanup_remux_output(&output);
        let tail = tail_chars(&output_process.stderr, 500);
        let tail = tail.trim();
        return Err(ServiceError::External(if tail.is_empty() {
            format!("ffmpeg remux of “{}” failed", input.display())
        } else {
            format!("ffmpeg remux of “{}” failed: {tail}", input.display())
        }));
    }
    match std::fs::metadata(&output) {
        Ok(metadata) if metadata.len() > 0 => Ok(output),
        _ => {
            cleanup_remux_output(&output);
            Err(ServiceError::External(format!(
                "ffmpeg remux of “{}” produced no output",
                input.display()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CodecProbe, build_remux_command, cleanup_remux_output, create_remux_dir, ffprobe_args,
        is_copy_remux_eligible, is_remux_output_path, parse_ffmpeg_stderr, parse_ffprobe_output,
        remux_output_path,
    };
    use std::path::{Path, PathBuf};

    #[test]
    fn eligibility_requires_h264_and_aac_or_mp3_or_no_audio() {
        let eligible = [
            CodecProbe {
                video: Some("h264".to_string()),
                audio: vec![],
            },
            CodecProbe {
                video: Some("h264".to_string()),
                audio: vec!["aac".to_string()],
            },
            CodecProbe {
                video: Some("h264".to_string()),
                audio: vec!["mp3".to_string()],
            },
            CodecProbe {
                video: Some("h264".to_string()),
                audio: vec!["aac".to_string(), "mp3".to_string()],
            },
        ];
        for probe in &eligible {
            assert!(is_copy_remux_eligible(probe), "eligible: {probe:?}");
        }
        let ineligible = [
            CodecProbe {
                video: Some("hevc".to_string()),
                audio: vec!["aac".to_string()],
            },
            CodecProbe {
                video: Some("av1".to_string()),
                audio: vec![],
            },
            CodecProbe {
                video: Some("mpeg4".to_string()),
                audio: vec!["aac".to_string()],
            },
            CodecProbe {
                video: Some("h264".to_string()),
                audio: vec!["dts".to_string()],
            },
            CodecProbe {
                video: Some("h264".to_string()),
                audio: vec!["aac".to_string(), "ac3".to_string()],
            },
            CodecProbe {
                video: None,
                audio: vec!["aac".to_string()],
            },
            CodecProbe::default(),
        ];
        for probe in &ineligible {
            assert!(!is_copy_remux_eligible(probe), "ineligible: {probe:?}");
        }
    }

    #[test]
    fn parses_ffprobe_default_output() {
        let output = "\
codec_type=video\ncodec_name=h264\ncodec_type=audio\ncodec_name=aac\n\
codec_type=audio\ncodec_name=dts\ncodec_type=subtitle\ncodec_name=ass\n";
        assert_eq!(
            parse_ffprobe_output(output),
            CodecProbe {
                video: Some("h264".to_string()),
                audio: vec!["aac".to_string(), "dts".to_string()],
            }
        );
        assert_eq!(parse_ffprobe_output(""), CodecProbe::default());
        // First video stream wins; later video (cover art) is ignored.
        let two_videos = "codec_type=video\ncodec_name=hevc\ncodec_type=video\ncodec_name=mjpeg\n";
        assert_eq!(
            parse_ffprobe_output(two_videos).video.as_deref(),
            Some("hevc")
        );
    }

    #[test]
    fn parses_ffprobe_name_first_output() {
        // Real ffprobe emits codec_name BEFORE codec_type per stream
        // (captured verbatim from ffprobe on an h264/aac/subrip MKV,
        // issue #40): pairing must not shift by one stream.
        let output = "\
codec_name=h264\ncodec_type=video\ncodec_name=aac\ncodec_type=audio\n\
codec_name=subrip\ncodec_type=subtitle\n";
        let probe = parse_ffprobe_output(output);
        assert_eq!(
            probe,
            CodecProbe {
                video: Some("h264".to_string()),
                audio: vec!["aac".to_string()],
            }
        );
        assert!(is_copy_remux_eligible(&probe));
        // Incomplete trailing pair (name without type) is dropped.
        let truncated = "codec_name=hevc\ncodec_type=video\ncodec_name=aac\n";
        assert_eq!(
            parse_ffprobe_output(truncated),
            CodecProbe {
                video: Some("hevc".to_string()),
                audio: Vec::new(),
            }
        );
    }

    #[test]
    fn parses_ffmpeg_stderr_stream_list() {
        let stderr = "\
  Stream #0:0: Video: h264 (High) (yuv420p(progressive)), 1920x1080, 23.98 fps\n\
  Stream #0:1(eng): Audio: aac (LC), 48000 Hz, 5.1(side), fltp, 384 kb/s (default)\n\
  Stream #0:2(fre): Audio: mp3, 48000 Hz, stereo\n\
  Stream #0:3(eng): Subtitle: subrip (srt)\n";
        assert_eq!(
            parse_ffmpeg_stderr(stderr),
            CodecProbe {
                video: Some("h264".to_string()),
                audio: vec!["aac".to_string(), "mp3".to_string()],
            }
        );
        // HEVC/DTS: parsed faithfully (eligibility rejects it).
        let hevc = "Stream #0:0: Video: hevc (Main 10), yuv420p10le\n\
                    Stream #0:1: Audio: dts (DTS-HD MA), 48000 Hz\n";
        let probe = parse_ffmpeg_stderr(hevc);
        assert_eq!(probe.video.as_deref(), Some("hevc"));
        assert_eq!(probe.audio, vec!["dts".to_string()]);
        assert!(!is_copy_remux_eligible(&probe));
        assert_eq!(
            parse_ffmpeg_stderr("no streams here"),
            CodecProbe::default()
        );
    }

    #[test]
    fn parses_ffprobe_chapters_with_title_fallback_and_sorting() {
        use super::{Chapter, parse_ffprobe_chapters};
        // Realistic `-show_chapters` default output; entries are
        // deliberately out of order and the third has no title.
        let output = "\
[CHAPTER]\nid=1\ntime_base=1/1000\nstart=600000\nstart_time=600.000000\nend=1200000\nend_time=1200.500000\nTAG:title=Main Feature\n[/CHAPTER]\n\
[CHAPTER]\nid=0\ntime_base=1/1000000000\nstart=0\nstart_time=0.000000\nend=600000000\nend_time=600.000000\nTAG:title=Opening Credits\n[/CHAPTER]\n\
[CHAPTER]\nid=2\nstart_time=1200.500000\nend_time=1800.000000\n[/CHAPTER]\n";
        assert_eq!(
            parse_ffprobe_chapters(output),
            vec![
                Chapter {
                    start_secs: 0.0,
                    title: "Opening Credits".to_string(),
                },
                Chapter {
                    start_secs: 600.0,
                    title: "Main Feature".to_string(),
                },
                Chapter {
                    start_secs: 1200.5,
                    title: "Chapter 3".to_string(),
                },
            ]
        );
    }

    #[test]
    fn parses_ffprobe_chapters_order_independent_and_start_fallback() {
        use super::{Chapter, parse_ffprobe_chapters};
        // Field order inside a block is not guaranteed (issue #40
        // lesson): TAG/times/time_base shuffled must parse the
        // same, and a missing `start_time` falls back to
        // `start * time_base`.
        let shuffled = "\
[CHAPTER]\nTAG:title=Shuffled\nend_time=20.000000\nstart=5000\ntime_base=1/1000\nid=0\n[/CHAPTER]\n";
        assert_eq!(
            parse_ffprobe_chapters(shuffled),
            vec![Chapter {
                start_secs: 5.0,
                title: "Shuffled".to_string(),
            }]
        );
        // Title values containing '=' survive (split on first '=').
        let equals = "[CHAPTER]\nstart_time=1.500000\nTAG:title=Part = One\n[/CHAPTER]\n";
        assert_eq!(parse_ffprobe_chapters(equals)[0].title, "Part = One");
    }

    #[test]
    fn ffprobe_chapters_absent_or_malformed_yield_no_chapters() {
        use super::{Chapter, parse_ffprobe_chapters};
        assert_eq!(parse_ffprobe_chapters(""), Vec::<Chapter>::new());
        assert_eq!(
            parse_ffprobe_chapters("codec_name=h264\ncodec_type=video\n"),
            Vec::<Chapter>::new()
        );
        // Negative, unparseable, and start-less entries are dropped;
        // an unterminated trailing block is dropped too.
        let malformed = "\
[CHAPTER]\nstart_time=-5.000000\nTAG:title=Negative\n[/CHAPTER]\n\
[CHAPTER]\nstart_time=abc\nTAG:title=Garbage\n[/CHAPTER]\n\
[CHAPTER]\nTAG:title=No Start\n[/CHAPTER]\n\
[CHAPTER]\nstart_time=30.000000\nTAG:title=Unterminated\n";
        assert_eq!(parse_ffprobe_chapters(malformed), Vec::<Chapter>::new());
        // Duplicate starts keep the first title only.
        let duplicates = "\
[CHAPTER]\nstart_time=10.000000\nTAG:title=First\n[/CHAPTER]\n\
[CHAPTER]\nstart_time=10.000000\nTAG:title=Second\n[/CHAPTER]\n";
        let chapters = parse_ffprobe_chapters(duplicates);
        assert_eq!(chapters.len(), 1);
        assert_eq!(chapters[0].title, "First");
    }

    #[test]
    fn remux_command_is_copy_with_faststart_and_no_shell_quoting() {
        let input = Path::new("/films/My Movie (2020).mkv");
        let output = Path::new("/tmp/playr-remux/My_Movie-clip.mp4");
        let args = build_remux_command(input, output);
        assert_eq!(
            args,
            vec![
                "-y".to_string(),
                "-i".to_string(),
                "/films/My Movie (2020).mkv".to_string(),
                "-map".to_string(),
                "0:v:0".to_string(),
                "-map".to_string(),
                "0:a?".to_string(),
                "-c".to_string(),
                "copy".to_string(),
                "-dn".to_string(),
                "-movflags".to_string(),
                "+faststart".to_string(),
                "--".to_string(),
                "/tmp/playr-remux/My_Movie-clip.mp4".to_string(),
            ]
        );
        // The path with spaces is a single argv entry: no quoting.
        assert!(args.iter().any(|arg| arg == "/films/My Movie (2020).mkv"));
    }

    #[test]
    fn ffprobe_args_end_option_parsing_before_media_path() {
        let args = ffprobe_args(&["-v", "error"], Path::new("-leading.mkv"));
        assert_eq!(
            args,
            vec!["-v", "error", "--", "-leading.mkv"]
                .into_iter()
                .map(str::to_string)
                .collect::<Vec<_>>()
        );
        let normal = ffprobe_args(&["-show_entries"], Path::new("/films/clip.mkv"));
        assert_eq!(
            normal
                .get(normal.len().saturating_sub(2))
                .map(String::as_str),
            Some("--")
        );
        assert_eq!(normal.last().map(String::as_str), Some("/films/clip.mkv"));
    }

    #[test]
    fn remux_command_separates_output_and_normalizes_dash_input() {
        let output = Path::new("/tmp/out.mp4");
        let args = build_remux_command(Path::new("-leading.mkv"), output);
        assert_eq!(
            args.get(args.len().saturating_sub(2)).map(String::as_str),
            Some("--"),
            "output must follow `--`: {args:?}"
        );
        assert_eq!(args.last().map(String::as_str), Some("/tmp/out.mp4"));
        let input_at = args.iter().position(|arg| arg == "-i").expect("input flag");
        let input = &args[input_at + 1];
        assert!(
            !input.starts_with('-'),
            "option-like input must be normalized: {input:?}"
        );
    }

    #[test]
    fn remux_output_path_is_mp4_with_sanitised_stem_inside_session_dir() {
        let dir = create_remux_dir().expect("remux dir");
        let path: PathBuf = remux_output_path(Path::new("/films/My Movie (2020).mkv"), &dir);
        assert_eq!(path.parent(), Some(dir.as_path()));
        assert!(
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
        );
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        assert!(
            file_name.starts_with("My_Movie__2020_"),
            "stem: {file_name}"
        );
        assert!(
            file_name
                .rsplit('.')
                .next()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
            "file: {file_name}"
        );

        let fallback = remux_output_path(Path::new("/films/.mkv"), &dir);
        let fallback_name = fallback
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        assert!(
            fallback_name
                .rsplit('.')
                .next()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
            "file: {fallback_name}"
        );
        cleanup_remux_output(&path);
        assert!(!dir.exists(), "session dir removed by cleanup");
    }

    #[test]
    fn cleanup_only_deletes_children_of_tracked_remux_session_dirs() {
        let dir = create_remux_dir().expect("remux dir");
        let created = remux_output_path(Path::new("/films/clip.mkv"), &dir);
        assert!(is_remux_output_path(&created), "{created:?}");
        assert!(!is_remux_output_path(&dir), "the dir itself is not output");
        assert!(
            !is_remux_output_path(&dir.join("nested/clip.mp4")),
            "nested paths must not be treated as our outputs"
        );
        assert!(
            !is_remux_output_path(&std::env::temp_dir().join("user-film.mp4")),
            "a user file in the temp root must not be treated as ours"
        );
        assert!(
            !is_remux_output_path(Path::new("/films/clip.mp4")),
            "a user file outside the temp dir must not be treated as ours"
        );
        let untracked = tempfile::tempdir().expect("tempdir");
        assert!(
            !is_remux_output_path(&untracked.path().join("clip.mp4")),
            "an untracked temp dir must not be treated as ours"
        );
        cleanup_remux_output(&created);
        assert!(!dir.exists());
    }

    #[test]
    fn cleanup_removes_created_output_and_session_dir_but_spares_other_files() {
        let dir = create_remux_dir().expect("remux dir");
        let owned = remux_output_path(Path::new("/films/cleanup-owned.mkv"), &dir);
        std::fs::write(&owned, b"remuxed").expect("write owned remux output");
        assert!(owned.exists());
        cleanup_remux_output(&owned);
        assert!(!owned.exists(), "owned remux output should be removed");
        assert!(!dir.exists(), "owned remux session dir should be removed");

        // A foreign file is left alone (then removed by hand so the
        // test leaves nothing behind).
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let foreign = std::env::temp_dir().join(format!(
            "playr-remux-foreign-test-{}-{stamp}.mp4",
            std::process::id()
        ));
        std::fs::write(&foreign, b"user file").expect("write foreign file");
        cleanup_remux_output(&foreign);
        let foreign_survived = foreign.exists();
        let _ = std::fs::remove_file(&foreign);
        assert!(foreign_survived, "foreign file must not be deleted");
    }

    #[test]
    fn remux_dirs_are_unique_owner_only_and_removed_on_cleanup() {
        let dirs = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..6)
                .map(|_| scope.spawn(|| create_remux_dir().expect("remux dir")))
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("worker thread"))
                .collect::<Vec<_>>()
        });
        let unique: std::collections::HashSet<PathBuf> = dirs.iter().cloned().collect();
        assert_eq!(unique.len(), dirs.len(), "session dirs must be unique");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            for dir in &dirs {
                let mode = std::fs::metadata(dir)
                    .expect("dir metadata")
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o777, 0o700, "owner-only remux dir");
            }
        }
        for (index, dir) in dirs.iter().enumerate() {
            let output = remux_output_path(Path::new("/films/clip.mkv"), dir);
            if index == 0 {
                std::fs::write(&output, b"partial").expect("write partial output");
            }
            cleanup_remux_output(&output);
            assert!(!dir.exists(), "session dir removed on cleanup: {dir:?}");
            assert!(!is_remux_output_path(&output));
        }
    }
}
