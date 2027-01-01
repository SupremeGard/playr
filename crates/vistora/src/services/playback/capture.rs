#![cfg_attr(
    not(feature = "native-player"),
    allow(
        dead_code,
        reason = "capture helpers serve the native-player backend and stay unused in WebView-only builds"
    )
)]

use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub(crate) const DEFAULT_CAPTURE_FOLDER_NAME: &str = "Vistora";
pub(crate) const SCREENSHOT_TITLE_FALLBACK: &str = "Vistora Screenshot";
pub(crate) const RECORDING_TITLE_FALLBACK: &str = "Vistora Recording";
pub(crate) const RECORDING_EXTENSION: &str = "mkv";
pub(crate) const STREAM_RECORD_PROPERTY: &str = "stream-record";
pub(crate) const STREAM_RECORD_STOP_VALUE: &str = "";
pub(crate) const SCREENSHOT_WAIT_TIMEOUT: Duration = Duration::from_secs(8);
pub(crate) const SCREENSHOT_WAIT_POLL: Duration = Duration::from_millis(20);
pub(crate) const RECORDING_STOP_TIMEOUT: Duration = Duration::from_secs(2);
pub(crate) const RECORDING_STOP_POLL: Duration = Duration::from_millis(10);
pub(crate) const CLIPBOARD_TEMP_PREFIX: &str = "vistora-clipboard-";
pub(crate) const CLIPBOARD_TEMP_SUFFIX: &str = ".png";

const MAX_FILENAME_CHARS: usize = 80;
const MAX_FOLDER_CHARS: usize = 1024;
const MAX_IMAGE_READ_BYTES: u64 = 256 * 1024 * 1024;
const MKV_PROBE_BYTES: u64 = 2 * 1024 * 1024;
const MKV_EBML_MAGIC: [u8; 4] = [0x1a, 0x45, 0xdf, 0xa3];
const MKV_CLUSTER_ID: [u8; 4] = [0x1f, 0x43, 0xb6, 0x75];
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
const RESERVED_WINDOWS_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

static CLIPBOARD_NONCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScreenshotFormat {
    #[default]
    Png,
    Jpeg,
}

impl ScreenshotFormat {
    #[must_use]
    pub(crate) const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
        }
    }

    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Png => Self::Jpeg,
            Self::Jpeg => Self::Png,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct CapturePreferences {
    pub(crate) format: ScreenshotFormat,
    pub(crate) screenshots_folder: Option<String>,
    pub(crate) recordings_folder: Option<String>,
    pub(crate) include_subtitles: bool,
    pub(crate) show_buttons: bool,
}

impl Default for CapturePreferences {
    fn default() -> Self {
        Self {
            format: ScreenshotFormat::Png,
            screenshots_folder: None,
            recordings_folder: None,
            include_subtitles: true,
            show_buttons: true,
        }
    }
}

impl CapturePreferences {
    #[must_use]
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            format: self.format,
            screenshots_folder: self
                .screenshots_folder
                .as_deref()
                .and_then(sanitize_folder_input),
            recordings_folder: self
                .recordings_folder
                .as_deref()
                .and_then(sanitize_folder_input),
            include_subtitles: self.include_subtitles,
            show_buttons: self.show_buttons,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CaptureCapabilities {
    pub(crate) screenshots: bool,
    pub(crate) clipboard: bool,
    pub(crate) recording: bool,
}

impl CaptureCapabilities {
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn all() -> Self {
        Self {
            screenshots: true,
            clipboard: true,
            recording: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub(crate) enum CaptureError {
    #[error("capture folder must be an absolute path: {0}")]
    RelativeFolder(String),
    #[error("capture folder cannot contain '..': {0}")]
    ParentFolder(String),
    #[error("capture folder cannot be the filesystem root")]
    RootFolder,
    #[error("home folder is not set; choose a folder in Settings")]
    MissingHome,
    #[error("could not create {kind} folder {path}: {message}")]
    CreateFolder {
        kind: &'static str,
        path: String,
        message: String,
    },
    #[error("{kind} folder is not a directory: {path}")]
    NotDirectory { kind: &'static str, path: String },
    #[error("path is not valid UTF-8: {0}")]
    NonUtf8Path(String),
    #[error("no video frame is available to capture")]
    NoVideoFrame,
    #[error("no media is loaded")]
    NoMediaLoaded,
    #[error("capture cancelled")]
    Cancelled,
    #[error("mpv rejected the capture command: {0}")]
    Command(String),
    #[error("timed out waiting for {path}")]
    WaitTimeout { path: String },
    #[error("captured file is empty: {path}")]
    EmptyFile { path: String },
    #[error("captured image is invalid: {0}")]
    InvalidImage(String),
    #[error("could not read {path}: {message}")]
    ReadFile { path: String, message: String },
    #[error("recording is already in progress")]
    AlreadyRecording,
    #[error("no recording is in progress")]
    NotRecording,
    #[error("recording contained no playable media: {path}")]
    EmptyRecording { path: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaptureFolderKind {
    Screenshots,
    Recordings,
}

impl CaptureFolderKind {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Screenshots => "screenshot",
            Self::Recordings => "recording",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct UserDirs {
    pub(crate) pictures: Option<PathBuf>,
    pub(crate) videos: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct CaptureFoldersEnvironment {
    pub(crate) home: Option<PathBuf>,
    pub(crate) user_dirs_contents: Option<String>,
}

impl CaptureFoldersEnvironment {
    #[must_use]
    pub(crate) fn from_process() -> Self {
        let home = std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .or_else(|| std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()))
            .map(PathBuf::from);
        let config_home = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| home.as_ref().map(|home| home.join(".config")));
        let user_dirs_contents = config_home
            .and_then(|directory| fs::read_to_string(directory.join("user-dirs.dirs")).ok());
        Self {
            home,
            user_dirs_contents,
        }
    }
}

#[must_use]
pub(crate) fn parse_xdg_user_dirs(contents: &str, home: Option<&Path>) -> UserDirs {
    let mut dirs = UserDirs::default();
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        let value = strip_quotes(value);
        let value = value.replace("\\\"", "\"").replace("\\\\", "\\");
        let path = expand_user_dirs_value(&value, home);
        match key.trim() {
            "XDG_PICTURES_DIR" => dirs.pictures = path,
            "XDG_VIDEOS_DIR" => dirs.videos = path,
            _ => {}
        }
    }
    dirs
}

fn strip_quotes(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn expand_user_dirs_value(value: &str, home: Option<&Path>) -> Option<PathBuf> {
    let home = home?;
    if value == "$HOME" || value == "${HOME}" {
        return Some(home.to_path_buf());
    }
    for prefix in ["$HOME/", "${HOME}/"] {
        if let Some(rest) = value.strip_prefix(prefix) {
            return Some(home.join(rest));
        }
    }
    let path = Path::new(value);
    path.is_absolute().then(|| path.to_path_buf())
}

#[must_use]
pub(crate) fn sanitize_folder_input(value: &str) -> Option<String> {
    let cleaned: String = value
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_FOLDER_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

pub(crate) fn resolve_capture_folder(
    configured: Option<&str>,
    kind: CaptureFolderKind,
    environment: &CaptureFoldersEnvironment,
) -> Result<PathBuf, CaptureError> {
    if let Some(raw) = configured.and_then(sanitize_folder_input) {
        return expand_capture_folder(&raw, environment.home.as_deref());
    }
    let user_dirs = environment
        .user_dirs_contents
        .as_deref()
        .map_or_else(UserDirs::default, |contents| {
            parse_xdg_user_dirs(contents, environment.home.as_deref())
        });
    let base = match kind {
        CaptureFolderKind::Screenshots => user_dirs
            .pictures
            .or_else(|| environment.home.as_ref().map(|home| home.join("Pictures"))),
        CaptureFolderKind::Recordings => user_dirs
            .videos
            .or_else(|| environment.home.as_ref().map(|home| home.join("Videos"))),
    };
    let base = base.ok_or(CaptureError::MissingHome)?;
    validate_absolute_capture_folder(base.join(DEFAULT_CAPTURE_FOLDER_NAME))
}

fn expand_capture_folder(raw: &str, home: Option<&Path>) -> Result<PathBuf, CaptureError> {
    let is_tilde = raw == "~" || raw.starts_with("~/") || raw.starts_with("~\\");
    let expanded = if is_tilde {
        let home = home.ok_or(CaptureError::MissingHome)?;
        let rest = raw.trim_start_matches('~').trim_start_matches(['/', '\\']);
        if rest.is_empty() {
            home.to_path_buf()
        } else {
            home.join(rest)
        }
    } else {
        PathBuf::from(raw)
    };
    validate_absolute_capture_folder(expanded)
}

fn validate_absolute_capture_folder(path: PathBuf) -> Result<PathBuf, CaptureError> {
    if !path.is_absolute() {
        return Err(CaptureError::RelativeFolder(path.display().to_string()));
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(CaptureError::ParentFolder(path.display().to_string()));
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    if normalized.file_name().is_none() {
        return Err(CaptureError::RootFolder);
    }
    Ok(normalized)
}

pub(crate) fn ensure_capture_folder(
    folder: &Path,
    kind: CaptureFolderKind,
) -> Result<(), CaptureError> {
    let kind_label = kind.label();
    if let Ok(metadata) = fs::metadata(folder) {
        if !metadata.is_dir() {
            return Err(CaptureError::NotDirectory {
                kind: kind_label,
                path: folder.display().to_string(),
            });
        }
        return Ok(());
    }
    fs::create_dir_all(folder).map_err(|error| CaptureError::CreateFolder {
        kind: kind_label,
        path: folder.display().to_string(),
        message: error.to_string(),
    })?;
    if !folder.is_dir() {
        return Err(CaptureError::NotDirectory {
            kind: kind_label,
            path: folder.display().to_string(),
        });
    }
    Ok(())
}

#[must_use]
pub(crate) fn sanitize_title_stem(title: &str, fallback: &str) -> String {
    let mapped: String = title
        .chars()
        .take(MAX_FILENAME_CHARS * 2)
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                )
            {
                ' '
            } else {
                character
            }
        })
        .collect();
    let without_parent_markers = mapped.replace("..", " ");
    let collapsed = without_parent_markers
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed =
        collapsed.trim_matches(|character: char| character == '.' || character.is_whitespace());
    let limited: String = trimmed.chars().take(MAX_FILENAME_CHARS).collect();
    let limited =
        limited.trim_matches(|character: char| character == '.' || character.is_whitespace());
    let fallback = if fallback.trim().is_empty() {
        "Capture"
    } else {
        fallback.trim()
    };
    let stem = if limited.is_empty() {
        fallback.to_string()
    } else {
        limited.to_string()
    };
    if is_reserved_windows_name(&stem) {
        format!("_{stem}")
    } else {
        stem
    }
}

fn is_reserved_windows_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or(name)
        .trim_end_matches([' ', '.']);
    RESERVED_WINDOWS_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
}

#[must_use]
pub(crate) fn unique_capture_path(
    folder: &Path,
    stem: &str,
    extension: &str,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    let extension = extension.trim_start_matches('.');
    let first = folder.join(format!("{stem}.{extension}"));
    if !exists(&first) {
        return first;
    }
    for index in 2..=9999_u32 {
        let candidate = folder.join(format!("{stem} ({index}).{extension}"));
        if !exists(&candidate) {
            return candidate;
        }
    }
    folder.join(format!("{stem} (10000).{extension}"))
}

#[must_use]
pub(crate) fn screenshot_path(
    folder: &Path,
    title: &str,
    format: ScreenshotFormat,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    let stem = sanitize_title_stem(title, SCREENSHOT_TITLE_FALLBACK);
    unique_capture_path(folder, &stem, format.extension(), exists)
}

#[must_use]
pub(crate) fn recording_path(
    folder: &Path,
    title: &str,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    let stem = sanitize_title_stem(title, RECORDING_TITLE_FALLBACK);
    unique_capture_path(folder, &stem, RECORDING_EXTENSION, exists)
}

pub(crate) fn path_to_mpv_arg(path: &Path) -> Result<String, CaptureError> {
    let value = path
        .to_str()
        .ok_or_else(|| CaptureError::NonUtf8Path(path.display().to_string()))?;
    if value.is_empty() || value.contains('\0') {
        return Err(CaptureError::NonUtf8Path(path.display().to_string()));
    }
    Ok(value.to_string())
}

#[must_use]
pub(crate) const fn screenshot_flag(include_subtitles: bool) -> &'static str {
    if include_subtitles {
        "subtitles"
    } else {
        "video"
    }
}

pub(crate) fn screenshot_command_args(
    path: &Path,
    include_subtitles: bool,
) -> Result<[String; 3], CaptureError> {
    Ok([
        "screenshot-to-file".to_string(),
        path_to_mpv_arg(path)?,
        screenshot_flag(include_subtitles).to_string(),
    ])
}

#[must_use]
pub(crate) fn clipboard_temp_png_path(temp_dir: &Path, nonce: u64) -> PathBuf {
    temp_dir.join(format!(
        "{CLIPBOARD_TEMP_PREFIX}{}-{nonce:016x}{CLIPBOARD_TEMP_SUFFIX}",
        std::process::id()
    ))
}

#[must_use]
pub(crate) fn fresh_clipboard_temp_png_path() -> PathBuf {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let counter = CLIPBOARD_NONCE.fetch_add(1, Ordering::Relaxed);
    let nonce = elapsed.as_secs().rotate_left(32)
        ^ u64::from(elapsed.subsec_nanos())
        ^ (counter << 16)
        ^ (u64::from(std::process::id()) << 32);
    clipboard_temp_png_path(&std::env::temp_dir(), nonce)
}

#[must_use]
pub(crate) fn is_managed_clipboard_temp(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    path.parent() == Some(std::env::temp_dir().as_path())
        && name.starts_with(CLIPBOARD_TEMP_PREFIX)
        && name.ends_with(CLIPBOARD_TEMP_SUFFIX)
}

pub(crate) fn cleanup_clipboard_temp(path: &Path) {
    if !is_managed_clipboard_temp(path) {
        return;
    }
    if let Err(error) = fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(%error, path = %path.display(), "clipboard temp cleanup failed");
    }
}

pub(crate) fn wait_for_stable_file(
    path: &Path,
    timeout: Duration,
    poll_interval: Duration,
) -> Result<u64, CaptureError> {
    wait_for_stable_file_cancellable(path, timeout, poll_interval, || false)
}

pub(crate) fn wait_for_stable_file_cancellable(
    path: &Path,
    timeout: Duration,
    poll_interval: Duration,
    cancelled: impl Fn() -> bool,
) -> Result<u64, CaptureError> {
    let deadline = Instant::now() + timeout;
    let poll = if poll_interval.is_zero() {
        Duration::from_millis(1)
    } else {
        poll_interval
    };
    let stable_window = poll.max(Duration::from_millis(40));
    let mut stable_length: Option<(u64, Instant)> = None;
    loop {
        if cancelled() {
            return Err(CaptureError::Cancelled);
        }
        let now = Instant::now();
        if let Ok(metadata) = fs::metadata(path)
            && metadata.is_file()
        {
            let length = metadata.len();
            if length > 0 {
                match stable_length {
                    Some((stable, since))
                        if stable == length && now.duration_since(since) >= stable_window =>
                    {
                        return Ok(length);
                    }
                    Some((stable, _)) if stable == length => {}
                    _ => stable_length = Some((length, now)),
                }
            } else {
                stable_length = None;
            }
        } else {
            stable_length = None;
        }
        if now >= deadline {
            return Err(if path.exists() {
                CaptureError::EmptyFile {
                    path: path.display().to_string(),
                }
            } else {
                CaptureError::WaitTimeout {
                    path: path.display().to_string(),
                }
            });
        }
        std::thread::sleep(poll);
    }
}

fn read_capture_bytes(path: &Path) -> Result<Vec<u8>, CaptureError> {
    let metadata = fs::metadata(path).map_err(|error| CaptureError::ReadFile {
        path: path.display().to_string(),
        message: error.to_string(),
    })?;
    if metadata.len() > MAX_IMAGE_READ_BYTES {
        return Err(CaptureError::ReadFile {
            path: path.display().to_string(),
            message: format!("file exceeds {MAX_IMAGE_READ_BYTES} bytes"),
        });
    }
    fs::read(path).map_err(|error| CaptureError::ReadFile {
        path: path.display().to_string(),
        message: error.to_string(),
    })
}

pub(crate) fn image_dimensions(
    bytes: &[u8],
    format: ScreenshotFormat,
) -> Result<(u32, u32), CaptureError> {
    match format {
        ScreenshotFormat::Png => png_dimensions(bytes),
        ScreenshotFormat::Jpeg => jpeg_dimensions(bytes),
    }
}

fn png_dimensions(bytes: &[u8]) -> Result<(u32, u32), CaptureError> {
    if bytes.len() < 24 || bytes[..8] != PNG_MAGIC || &bytes[12..16] != b"IHDR" {
        return Err(CaptureError::InvalidImage(
            "not a PNG image header".to_string(),
        ));
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 {
        return Err(CaptureError::InvalidImage(
            "PNG image has zero dimensions".to_string(),
        ));
    }
    Ok((width, height))
}

fn jpeg_dimensions(bytes: &[u8]) -> Result<(u32, u32), CaptureError> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return Err(CaptureError::InvalidImage(
            "not a JPEG image header".to_string(),
        ));
    }
    let mut index = 2;
    while index + 1 < bytes.len() {
        if bytes[index] != 0xFF {
            index += 1;
            continue;
        }
        while index < bytes.len() && bytes[index] == 0xFF {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        let marker = bytes[index];
        index += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        if index + 1 >= bytes.len() {
            break;
        }
        let segment_length = usize::from(u16::from_be_bytes([bytes[index], bytes[index + 1]]));
        if segment_length < 2 || index + segment_length > bytes.len() {
            break;
        }
        if is_jpeg_sof(marker) {
            if segment_length < 7 {
                break;
            }
            let height = u32::from(u16::from_be_bytes([bytes[index + 3], bytes[index + 4]]));
            let width = u32::from(u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]));
            if width == 0 || height == 0 {
                break;
            }
            return Ok((width, height));
        }
        index += segment_length;
    }
    Err(CaptureError::InvalidImage(
        "JPEG dimensions are missing".to_string(),
    ))
}

const fn is_jpeg_sof(marker: u8) -> bool {
    matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF)
}

pub(crate) fn image_file_dimensions(
    path: &Path,
    format: ScreenshotFormat,
) -> Result<(u32, u32), CaptureError> {
    let bytes = read_capture_bytes(path)?;
    image_dimensions(&bytes, format)
}

pub(crate) fn cleanup_capture_file(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(%error, path = %path.display(), "capture file cleanup failed");
    }
}

pub(crate) fn read_clipboard_png(path: &Path) -> Result<(Vec<u8>, u32, u32), CaptureError> {
    let bytes = read_capture_bytes(path)?;
    let (width, height) = png_dimensions(&bytes)?;
    Ok((bytes, width, height))
}

fn read_file_probe(path: &Path, length: u64) -> Result<Vec<u8>, CaptureError> {
    let file = fs::File::open(path).map_err(|error| CaptureError::ReadFile {
        path: path.display().to_string(),
        message: error.to_string(),
    })?;
    let limit = length.min(MKV_PROBE_BYTES);
    let mut bytes = Vec::new();
    let mut reader = file.take(limit);
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| CaptureError::ReadFile {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
    Ok(bytes)
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

pub(crate) fn validate_recording_file(path: &Path) -> Result<u64, CaptureError> {
    let empty_error = CaptureError::EmptyRecording {
        path: path.display().to_string(),
    };
    let Ok(metadata) = fs::metadata(path) else {
        return Err(empty_error);
    };
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(empty_error);
    }
    let probe = read_file_probe(path, metadata.len())?;
    let valid =
        probe.len() >= 4 && probe[..4] == MKV_EBML_MAGIC && contains_bytes(&probe, &MKV_CLUSTER_ID);
    if !valid {
        return Err(empty_error);
    }
    Ok(metadata.len())
}

pub(crate) fn cleanup_recording_file(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, path = %path.display(), "recording cleanup failed");
    }
}

#[cfg(test)]
mod tests;
