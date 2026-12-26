use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use super::error::Result;
use super::{
    MediaKind, MediaRef, ProfileContext, display_title, episode_label, guarded_profile_path,
    load_json_from, metadata_resolution, playback_service, save_json_array_to,
};
use playr::backend::download::{TorrentDiscoveryConfig, VpnPolicy, verified_file_len};

pub(crate) use playr::backend::download::{DownloadProgress, DownloadState as EngineDownloadState};
pub(crate) use playr::backend::download::{
    LinkDownloadHandle, LinkDownloadOptions, TorrentDownloadHandle, TorrentDownloadOptions,
};

pub(crate) const DOWNLOADS_FILE: &str = "vistora-downloads.json";
pub(crate) const DOWNLOAD_DIR_ENV: &str = "PLAYR_VISTORA_DOWNLOAD_DIR";

const MAX_TITLE_CHARS: usize = 80;
const MAX_FOLDER_TITLE_CHARS: usize = 48;
const MAX_FOLDER_NAME_ATTEMPTS: u32 = 100;
const DEFAULT_TITLE: &str = "Magnet download";
const LINK_TITLE: &str = "Link download";
const UNTITLED: &str = "Untitled";

static FALLBACK_COUNTER: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DownloadKind {
    Torrent,
    Link,
}

impl DownloadKind {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Torrent => "Torrent",
            Self::Link => "Link",
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Torrent => "torrent",
            Self::Link => "link",
        }
    }

    fn from_key(value: &str) -> Option<Self> {
        match value {
            "torrent" => Some(Self::Torrent),
            "link" => Some(Self::Link),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DownloadOrigin {
    Title { query: String },
    Magnet { magnet: String },
    Link { url: String },
}

impl DownloadOrigin {
    #[must_use]
    pub(crate) const fn label(&self) -> &'static str {
        match self {
            Self::Title { .. } => "Title search",
            Self::Magnet { .. } => "Magnet",
            Self::Link { .. } => "Video link",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DownloadStatus {
    Resolving,
    Downloading {
        progress_bytes: u64,
        total_bytes: u64,
        download_bps: u64,
        peers: Option<usize>,
    },
    Paused {
        progress_bytes: u64,
        total_bytes: u64,
    },
    Completed {
        path: PathBuf,
    },
    Failed {
        message: String,
    },
    Cancelling,
}

impl DownloadStatus {
    #[must_use]
    pub(crate) const fn is_terminal(&self) -> bool {
        matches!(self, Self::Completed { .. } | Self::Failed { .. })
    }

    #[must_use]
    pub(crate) const fn badge_label(&self) -> &'static str {
        match self {
            Self::Resolving => "Finding peers…",
            Self::Downloading { .. } => "Downloading",
            Self::Paused { .. } => "Paused",
            Self::Completed { .. } => "Completed",
            Self::Failed { .. } => "Failed",
            Self::Cancelling => "Stopping",
        }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn from_progress(progress: &DownloadProgress) -> Option<Self> {
        Self::from_progress_with_expected(progress, None)
    }

    #[must_use]
    pub(crate) fn from_progress_with_expected(
        progress: &DownloadProgress,
        expected_len: Option<u64>,
    ) -> Option<Self> {
        match progress.state {
            EngineDownloadState::Resolving => Some(Self::Resolving),
            EngineDownloadState::Downloading => Some(Self::Downloading {
                progress_bytes: progress.progress_bytes,
                total_bytes: progress.total_bytes,
                download_bps: progress.download_bps,
                peers: progress.peers,
            }),
            EngineDownloadState::Paused => Some(Self::Paused {
                progress_bytes: progress.progress_bytes,
                total_bytes: progress.total_bytes,
            }),
            EngineDownloadState::Completed => Some(progress.file_path.as_ref().map_or_else(
                || Self::Failed {
                    message: "Download completed without an output file".to_string(),
                },
                |path| verified_completion_status(path, progress.file_len.or(expected_len)),
            )),
            EngineDownloadState::Failed => Some(Self::Failed {
                message: progress
                    .error
                    .clone()
                    .filter(|message| !message.trim().is_empty())
                    .unwrap_or_else(|| "Download failed".to_string()),
            }),
            EngineDownloadState::Cancelled => None,
        }
    }
}

#[must_use]
pub(crate) fn verified_completion_status(path: &Path, expected_len: Option<u64>) -> DownloadStatus {
    if verified_file_len(path, expected_len).is_some() {
        return DownloadStatus::Completed {
            path: path.to_path_buf(),
        };
    }
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => DownloadStatus::Failed {
            message: expected_len.map_or_else(
                || "File could not be verified; Retry to recheck".to_string(),
                |expected| {
                    format!(
                        "File incomplete ({} of {} bytes); Retry to recheck",
                        metadata.len(),
                        expected
                    )
                },
            ),
        },
        Ok(_) => DownloadStatus::Failed {
            message: "Completed path is not a file; Retry to recheck".to_string(),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => DownloadStatus::Failed {
            message: "File missing".to_string(),
        },
        Err(_) => DownloadStatus::Failed {
            message: "File could not be read; Retry to recheck".to_string(),
        },
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct TorrentSessionMeta {
    pub(crate) infohash: Option<String>,
    pub(crate) file_index: Option<u32>,
    pub(crate) file_len: Option<u64>,
    pub(crate) resume_on_load: bool,
}

impl TorrentSessionMeta {
    #[must_use]
    pub(crate) fn infohash_from_magnet(magnet: &str) -> Option<String> {
        playr::backend::embedded::parse_magnet(magnet)
            .ok()
            .and_then(|parsed| normalize_infohash(&parsed.infohash))
    }

    pub(crate) const fn apply_progress(&mut self, progress: &DownloadProgress) {
        if let Some(index) = progress.file_index {
            self.file_index = Some(index);
        }
        if let Some(len) = progress.file_len {
            self.file_len = Some(len);
        }
    }

    #[must_use]
    pub(crate) fn resume_identity(&self) -> Option<(&str, u32)> {
        let infohash = self.infohash.as_deref()?;
        let file_index = self.file_index?;
        Some((infohash, file_index))
    }
}

fn normalize_infohash(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (trimmed.len() == 40 && trimmed.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| trimmed.to_ascii_lowercase())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DownloadEntry {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) origin: DownloadOrigin,
    pub(crate) kind: DownloadKind,
    pub(crate) season: Option<u32>,
    pub(crate) episode: Option<u32>,
    pub(crate) episode_label: Option<String>,
    pub(crate) poster_path: Option<PathBuf>,
    pub(crate) folder: PathBuf,
    pub(crate) status: DownloadStatus,
    pub(crate) session: TorrentSessionMeta,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DownloadInputKind {
    Magnet { magnet: String },
    Link { url: String },
    Title { query: String },
    LocalFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClassifiedDownload {
    pub(crate) kind: DownloadInputKind,
    pub(crate) title: String,
    pub(crate) season: Option<u32>,
    pub(crate) episode: Option<u32>,
    pub(crate) episode_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MediaDownloadSource {
    Magnet { magnet: String },
    Link { url: String },
    Title { query: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MediaDownloadPlan {
    pub(crate) title: String,
    pub(crate) source: MediaDownloadSource,
    pub(crate) season: Option<u32>,
    pub(crate) episode: Option<u32>,
    pub(crate) episode_label: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct TorrentStartRequest<'a> {
    pub(crate) magnet: &'a str,
    pub(crate) output_dir: &'a Path,
    pub(crate) season: Option<u32>,
    pub(crate) episode: Option<u32>,
    pub(crate) file_hint: Option<&'a str>,
    pub(crate) vpn_iface: Option<&'a str>,
    pub(crate) discovery: TorrentDiscoveryConfig,
}

#[derive(Debug, Clone)]
pub(crate) struct LinkStartRequest<'a> {
    pub(crate) url: &'a str,
    pub(crate) output_dir: &'a Path,
    pub(crate) quality_cap: Option<u32>,
    pub(crate) audio_only: bool,
    pub(crate) ytdlp_bin: Option<&'a str>,
}

#[must_use]
pub(crate) fn resolve_download_root(
    override_dir: Option<&Path>,
    home: Option<&Path>,
    temp_dir: &Path,
) -> PathBuf {
    if let Some(dir) = override_dir.filter(|path| !path.as_os_str().is_empty()) {
        return dir.to_path_buf();
    }
    if let Some(home) = home.filter(|path| !path.as_os_str().is_empty()) {
        return home.join("Downloads").join("Vistora");
    }
    temp_dir.join("vistora-downloads")
}

#[must_use]
pub(crate) fn download_root() -> PathBuf {
    let override_dir = std::env::var_os(DOWNLOAD_DIR_ENV).map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_download_root(
        override_dir.as_deref(),
        home.as_deref(),
        &std::env::temp_dir(),
    )
}

#[must_use]
pub(crate) fn shorten_home(root: &Path, home: Option<&Path>) -> String {
    let Some(home) = home.filter(|path| !path.as_os_str().is_empty()) else {
        return root.display().to_string();
    };
    let Ok(rest) = root.strip_prefix(home) else {
        return root.display().to_string();
    };
    if rest.as_os_str().is_empty() {
        "~".to_string()
    } else {
        format!("~/{}", rest.display())
    }
}

#[must_use]
pub(crate) fn download_dir_label(root: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    shorten_home(root, home.as_deref())
}

#[must_use]
pub(crate) fn download_root_and_label() -> (PathBuf, String) {
    let root = download_root();
    let label = download_dir_label(&root);
    (root, label)
}

#[must_use]
pub(crate) fn existing_download_root() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os(DOWNLOAD_DIR_ENV)?);
    if root.as_os_str().is_empty() {
        return None;
    }
    std::fs::metadata(&root)
        .is_ok_and(|metadata| metadata.is_dir())
        .then_some(root)
}

#[must_use]
pub(crate) fn sanitize_folder_component(title: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    let mut count = 0usize;
    for ch in title.trim().chars() {
        if ch.is_alphanumeric() {
            if count >= MAX_FOLDER_TITLE_CHARS {
                break;
            }
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            out.push(ch);
            count += 1;
            pending_dash = false;
        } else if !out.is_empty() {
            pending_dash = true;
        }
    }
    if out.is_empty() {
        "Download".to_string()
    } else {
        out
    }
}

#[must_use]
pub(crate) fn planned_download_folder(root: &Path, title: &str, id: &str) -> PathBuf {
    root.join(format!("{}-{id}", sanitize_folder_component(title)))
}

#[must_use]
pub(crate) fn new_download_id() -> String {
    let mut bytes = [0u8; 4];
    if getrandom::fill(&mut bytes).is_ok() {
        return hex_bytes(&bytes);
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
        });
    let mixed = nanos.wrapping_add(FALLBACK_COUNTER.fetch_add(1, Ordering::Relaxed));
    hex_bytes(&mixed.to_le_bytes()[..4])
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn create_dedicated_folder(
    root: &Path,
    title: &str,
    id: &str,
) -> std::result::Result<PathBuf, String> {
    std::fs::create_dir_all(root).map_err(|error| {
        format!(
            "Could not create downloads folder {}: {error}",
            root.display()
        )
    })?;
    let base = format!("{}-{id}", sanitize_folder_component(title));
    for attempt in 0..MAX_FOLDER_NAME_ATTEMPTS {
        let name = if attempt == 0 {
            base.clone()
        } else {
            format!("{base}-{}", attempt.saturating_add(1))
        };
        let path = root.join(name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(format!(
                    "Could not create download folder {}: {error}",
                    path.display()
                ));
            }
        }
    }
    Err(format!(
        "Could not allocate a unique download folder for {title}"
    ))
}

pub(crate) fn ensure_download_folder(folder: &Path) -> std::result::Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|error| {
        format!(
            "Could not create download folder {}: {error}",
            folder.display()
        )
    })
}

pub(crate) fn cleanup_empty_folder(folder: &Path) {
    let Ok(mut entries) = std::fs::read_dir(folder) else {
        return;
    };
    if entries.next().is_none() {
        let _ = std::fs::remove_dir(folder);
    }
}

pub(crate) fn remove_download_folder(
    root: &Path,
    folder: &Path,
) -> std::result::Result<(), String> {
    if folder == root
        || !folder.starts_with(root)
        || folder
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "Refusing to remove download folder outside {}",
            root.display()
        ));
    }
    match std::fs::symlink_metadata(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "Could not inspect download folder {}: {error}",
                folder.display()
            ));
        }
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(format!(
                "Refusing to remove non-folder {}",
                folder.display()
            ));
        }
        Ok(_) => {}
    }
    match std::fs::remove_dir_all(folder) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "Could not remove download folder {}: {error}",
            folder.display()
        )),
    }
}

pub(crate) fn start_torrent(
    request: &TorrentStartRequest<'_>,
) -> std::result::Result<TorrentDownloadHandle, String> {
    ensure_download_folder(request.output_dir)?;
    let options = TorrentDownloadOptions {
        output_dir: request.output_dir,
        season: request.season,
        episode: request.episode,
        file_hint: request.file_hint,
        initial_peers: None,
        discovery: request.discovery.clone(),
        vpn_iface: request.vpn_iface,
        vpn_policy: VpnPolicy::Required,
        download_limit_bps: None,
        upload_limit_bps: None,
    };
    match playr::backend::download::start_torrent_download(request.magnet, &options) {
        Ok(handle) => Ok(handle),
        Err(error) => {
            cleanup_empty_folder(request.output_dir);
            Err(error.to_string())
        }
    }
}

pub(crate) fn start_link(
    request: &LinkStartRequest<'_>,
) -> std::result::Result<LinkDownloadHandle, String> {
    ensure_download_folder(request.output_dir)?;
    let options = LinkDownloadOptions {
        output_dir: request.output_dir,
        quality_cap: request.quality_cap,
        audio_only: request.audio_only,
        ytdlp_bin: request.ytdlp_bin,
    };
    match playr::backend::download::start_link_download(request.url, &options) {
        Ok(handle) => Ok(handle),
        Err(error) => {
            cleanup_empty_folder(request.output_dir);
            Err(error.to_string())
        }
    }
}

#[must_use]
pub(crate) fn is_http_url(text: &str) -> bool {
    let trimmed = text.trim();
    let Some((scheme, _)) = trimmed.split_once("://") else {
        return false;
    };
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

#[must_use]
pub(crate) fn is_download_direct(input: &str) -> bool {
    let trimmed = input.trim();
    playr::backend::media::is_magnet(trimmed) || is_http_url(trimmed)
}

#[must_use]
pub(crate) fn resolve_source_origin(source: &str) -> Option<(DownloadOrigin, DownloadKind)> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return None;
    }
    if playr::backend::media::is_magnet(trimmed) {
        Some((
            DownloadOrigin::Magnet {
                magnet: trimmed.to_string(),
            },
            DownloadKind::Torrent,
        ))
    } else if is_http_url(trimmed) {
        Some((
            DownloadOrigin::Link {
                url: trimmed.to_string(),
            },
            DownloadKind::Link,
        ))
    } else {
        None
    }
}

fn bound_title(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = collapsed.chars().take(keep).collect();
    out.push('…');
    out
}

fn parsed_title_parts(raw: &str) -> (String, Option<u32>, Option<u32>, Option<String>) {
    let (query, season, episode) = playr::backend::release::query_episode(raw);
    let title = if query.trim().is_empty() {
        bound_title(raw, MAX_TITLE_CHARS)
    } else {
        bound_title(&query, MAX_TITLE_CHARS)
    };
    let label = episode_label::episode_label_for(season, episode);
    (title, season, episode, label)
}

fn magnet_title_parts(magnet: &str) -> (String, Option<u32>, Option<u32>, Option<String>) {
    let raw_name = playr::backend::embedded::parse_magnet(magnet)
        .ok()
        .and_then(|parsed| parsed.name)
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());
    let Some(raw_name) = raw_name else {
        return (DEFAULT_TITLE.to_string(), None, None, None);
    };
    let (_, season, episode) = playr::backend::release::query_episode(&raw_name);
    let cleaned = display_title::clean_display_title(&raw_name);
    let title = if cleaned.trim().is_empty() {
        bound_title(&raw_name, MAX_TITLE_CHARS)
    } else {
        bound_title(&cleaned, MAX_TITLE_CHARS)
    };
    let label = episode_label::episode_label_for(season, episode);
    (title, season, episode, label)
}

fn url_host(url: &str) -> Option<String> {
    let (_, rest) = url.trim().split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        &host_port[..=end]
    } else {
        host_port.split(':').next()?
    };
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("WWW."))
        .unwrap_or(host)
        .trim_end_matches('.');
    (!host.is_empty()).then(|| host.to_string())
}

fn url_last_path_stem(url: &str) -> Option<String> {
    let (_, rest) = url.trim().split_once("://")?;
    let path_start = rest.find('/')?;
    let path = rest[path_start..].split(['?', '#']).next()?;
    let segment = path.trim_end_matches('/').rsplit('/').next()?.trim();
    if segment.is_empty() {
        return None;
    }
    let stem = segment.rsplit_once('.').map_or(segment, |(stem, _)| stem);
    let stem = stem.trim_matches(['_', '-', ' ', '.']);
    (!stem.is_empty()).then(|| stem.to_string())
}

fn is_meaningful_url_stem(stem: &str) -> bool {
    !matches!(
        stem.to_ascii_lowercase().as_str(),
        "watch"
            | "video"
            | "videos"
            | "embed"
            | "index"
            | "download"
            | "file"
            | "files"
            | "link"
            | "play"
            | "stream"
    )
}

fn url_title_parts(url: &str) -> (String, Option<u32>, Option<u32>, Option<String>) {
    let stem = url_last_path_stem(url).filter(|stem| is_meaningful_url_stem(stem));
    let host = url_host(url);
    let from_path = stem.is_some();
    let raw = stem.or(host).unwrap_or_else(|| LINK_TITLE.to_string());
    let (query, season, episode) = playr::backend::release::query_episode(&raw);
    let has_episode = season.is_some() || episode.is_some();
    let title = if from_path || has_episode {
        let cleaned = display_title::clean_display_title(&query);
        if cleaned.trim().is_empty() {
            bound_title(&raw, MAX_TITLE_CHARS)
        } else {
            bound_title(&cleaned, MAX_TITLE_CHARS)
        }
    } else {
        bound_title(&raw, MAX_TITLE_CHARS)
    };
    let label = episode_label::episode_label_for(season, episode);
    (title, season, episode, label)
}

fn looks_like_local_input(trimmed: &str) -> bool {
    let path = Path::new(trimmed);
    path.is_absolute()
        || trimmed.starts_with("~/")
        || trimmed.starts_with("~\\")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || playr::backend::media::is_direct_media(trimmed)
        || playr::backend::media::is_existing_path(trimmed)
}

#[must_use]
pub(crate) fn classify_download_input(raw: &str) -> Option<ClassifiedDownload> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if playr::backend::media::is_magnet(trimmed) {
        let (title, season, episode, label) = magnet_title_parts(trimmed);
        return Some(ClassifiedDownload {
            kind: DownloadInputKind::Magnet {
                magnet: trimmed.to_string(),
            },
            title,
            season,
            episode,
            episode_label: label,
        });
    }
    if is_http_url(trimmed) {
        let (title, season, episode, label) = url_title_parts(trimmed);
        return Some(ClassifiedDownload {
            kind: DownloadInputKind::Link {
                url: trimmed.to_string(),
            },
            title,
            season,
            episode,
            episode_label: label,
        });
    }
    if looks_like_local_input(trimmed) {
        return Some(ClassifiedDownload {
            kind: DownloadInputKind::LocalFile,
            title: bound_title(trimmed, MAX_TITLE_CHARS),
            season: None,
            episode: None,
            episode_label: None,
        });
    }
    let (title, season, episode, label) = parsed_title_parts(trimmed);
    Some(ClassifiedDownload {
        kind: DownloadInputKind::Title {
            query: trimmed.to_string(),
        },
        title,
        season,
        episode,
        episode_label: label,
    })
}

fn title_download_query(title: &str, label: Option<&str>) -> String {
    let title = title.trim();
    let Some(label) = label.map(str::trim).filter(|label| !label.is_empty()) else {
        return title.to_string();
    };
    if title
        .to_ascii_lowercase()
        .contains(&label.to_ascii_lowercase())
    {
        title.to_string()
    } else {
        format!("{title} {label}")
    }
}

#[must_use]
pub(crate) fn media_download_plan(media: &MediaRef) -> Option<MediaDownloadPlan> {
    if matches!(media.kind, MediaKind::LocalVideo | MediaKind::LocalAudio)
        || media.source_label == "Local Library"
    {
        return None;
    }
    let title_field = media.title.trim();
    let label = media
        .episode_label
        .as_deref()
        .map(str::trim)
        .filter(|label| !label.is_empty());
    let (season, episode) = playback_service::tv_episode_coordinates(media);
    let plan = |title: String, source: MediaDownloadSource| MediaDownloadPlan {
        title,
        source,
        season,
        episode,
        episode_label: label.map(ToString::to_string),
    };
    if let Some(target) = media
        .play_target
        .as_deref()
        .map(str::trim)
        .filter(|target| !target.is_empty())
    {
        if playr::backend::media::is_magnet(target) {
            let title = if title_field.is_empty() {
                magnet_title_parts(target).0
            } else {
                bound_title(title_field, MAX_TITLE_CHARS)
            };
            return Some(plan(
                title,
                MediaDownloadSource::Magnet {
                    magnet: target.to_string(),
                },
            ));
        }
        if is_http_url(target) {
            let title = if title_field.is_empty() {
                url_title_parts(target).0
            } else {
                bound_title(title_field, MAX_TITLE_CHARS)
            };
            return Some(plan(
                title,
                MediaDownloadSource::Link {
                    url: target.to_string(),
                },
            ));
        }
        if looks_like_local_input(target) {
            return None;
        }
        let base = if title_field.is_empty() {
            target.to_string()
        } else {
            title_field.to_string()
        };
        let query = title_download_query(&base, label);
        return Some(plan(
            bound_title(&base, MAX_TITLE_CHARS),
            MediaDownloadSource::Title { query },
        ));
    }
    if !metadata_resolution::metadata_title_resolvable(media) {
        return None;
    }
    let base = title_field.to_string();
    let query = title_download_query(&base, label);
    Some(plan(
        bound_title(&base, MAX_TITLE_CHARS),
        MediaDownloadSource::Title { query },
    ))
}

#[must_use]
pub(crate) fn media_can_download(media: &MediaRef) -> bool {
    media_download_plan(media).is_some()
}

fn origin_to_json(origin: &DownloadOrigin) -> Value {
    let (kind, value) = match origin {
        DownloadOrigin::Title { query } => ("title", query.as_str()),
        DownloadOrigin::Magnet { magnet } => ("magnet", magnet.as_str()),
        DownloadOrigin::Link { url } => ("link", url.as_str()),
    };
    let mut object = Map::new();
    object.insert("type".to_string(), Value::String(kind.to_string()));
    object.insert("value".to_string(), Value::String(value.to_string()));
    Value::Object(object)
}

fn origin_from_json(value: &Value) -> Option<DownloadOrigin> {
    let object = value.as_object()?;
    let kind = object.get("type")?.as_str()?;
    let value = object.get("value")?.as_str()?;
    if value.trim().is_empty() {
        return None;
    }
    match kind {
        "title" => Some(DownloadOrigin::Title {
            query: value.to_string(),
        }),
        "magnet" => Some(DownloadOrigin::Magnet {
            magnet: value.to_string(),
        }),
        "link" => Some(DownloadOrigin::Link {
            url: value.to_string(),
        }),
        _ => None,
    }
}

fn pending_outcome(progress_bytes: u64, total_bytes: u64, paused: bool) -> Value {
    let mut object = Map::new();
    object.insert("state".to_string(), Value::String("pending".to_string()));
    object.insert("progress_bytes".to_string(), Value::from(progress_bytes));
    object.insert("total_bytes".to_string(), Value::from(total_bytes));
    object.insert("paused".to_string(), Value::Bool(paused));
    Value::Object(object)
}

fn outcome_to_json(status: &DownloadStatus) -> Value {
    match status {
        DownloadStatus::Completed { path } => {
            let mut object = Map::new();
            object.insert("state".to_string(), Value::String("completed".to_string()));
            object.insert(
                "path".to_string(),
                Value::String(path.to_string_lossy().into_owned()),
            );
            Value::Object(object)
        }
        DownloadStatus::Failed { message } => {
            let mut object = Map::new();
            object.insert("state".to_string(), Value::String("failed".to_string()));
            object.insert("message".to_string(), Value::String(message.clone()));
            Value::Object(object)
        }
        DownloadStatus::Resolving => pending_outcome(0, 0, false),
        DownloadStatus::Downloading {
            progress_bytes,
            total_bytes,
            ..
        } => pending_outcome(*progress_bytes, *total_bytes, false),
        DownloadStatus::Paused {
            progress_bytes,
            total_bytes,
        } => pending_outcome(*progress_bytes, *total_bytes, true),
        DownloadStatus::Cancelling => pending_outcome(0, 0, true),
    }
}

fn pending_resume_on_load(value: Option<&Value>) -> bool {
    let Some(object) = value.and_then(Value::as_object) else {
        return false;
    };
    object.get("state").and_then(Value::as_str) == Some("pending")
        && object.get("paused").and_then(Value::as_bool) == Some(false)
}

fn outcome_from_json(value: Option<&Value>, expected_len: Option<u64>) -> Option<DownloadStatus> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Some(DownloadStatus::Paused {
            progress_bytes: 0,
            total_bytes: 0,
        });
    };
    let object = value.as_object()?;
    match object.get("state")?.as_str()? {
        "completed" => {
            let path = object
                .get("path")
                .and_then(Value::as_str)
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)?;
            Some(verified_completion_status(&path, expected_len))
        }
        "failed" => Some(DownloadStatus::Failed {
            message: object
                .get("message")
                .and_then(Value::as_str)
                .filter(|message| !message.trim().is_empty())
                .unwrap_or("Download failed")
                .to_string(),
        }),
        "pending" => Some(DownloadStatus::Paused {
            progress_bytes: object
                .get("progress_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            total_bytes: object
                .get("total_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        }),
        _ => None,
    }
}

fn entry_to_json(entry: &DownloadEntry) -> Value {
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(entry.id.clone()));
    object.insert("title".to_string(), Value::String(entry.title.clone()));
    object.insert("origin".to_string(), origin_to_json(&entry.origin));
    object.insert(
        "kind".to_string(),
        Value::String(entry.kind.as_str().to_string()),
    );
    object.insert(
        "season".to_string(),
        entry.season.map_or(Value::Null, Value::from),
    );
    object.insert(
        "episode".to_string(),
        entry.episode.map_or(Value::Null, Value::from),
    );
    object.insert(
        "episode_label".to_string(),
        entry
            .episode_label
            .clone()
            .map_or(Value::Null, Value::String),
    );
    object.insert(
        "poster_path".to_string(),
        entry.poster_path.as_ref().map_or(Value::Null, |path| {
            Value::String(path.to_string_lossy().into_owned())
        }),
    );
    object.insert(
        "folder".to_string(),
        Value::String(entry.folder.to_string_lossy().into_owned()),
    );
    if let Some(infohash) = &entry.session.infohash {
        object.insert("infohash".to_string(), Value::String(infohash.clone()));
    }
    if let Some(file_index) = entry.session.file_index {
        object.insert("file_index".to_string(), Value::from(file_index));
    }
    if let Some(file_len) = entry.session.file_len {
        object.insert("file_len".to_string(), Value::from(file_len));
    }
    object.insert("outcome".to_string(), outcome_to_json(&entry.status));
    Value::Object(object)
}

fn optional_label(object: &Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(ToString::to_string)
}

fn optional_u32(object: &Map<String, Value>, key: &str) -> Option<u32> {
    object
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
}

fn optional_u64(object: &Map<String, Value>, key: &str) -> Option<u64> {
    object.get(key).and_then(Value::as_u64)
}

fn entry_from_json(value: &Value) -> Option<DownloadEntry> {
    let object = value.as_object()?;
    let id = optional_label(object, "id")?;
    let title = optional_label(object, "title").unwrap_or_else(|| UNTITLED.to_string());
    let origin = origin_from_json(object.get("origin")?)?;
    let kind = DownloadKind::from_key(object.get("kind")?.as_str()?)?;
    let poster_path = optional_label(object, "poster_path").map(PathBuf::from);
    let folder = optional_label(object, "folder").map(PathBuf::from)?;
    let mut infohash = optional_label(object, "infohash").and_then(|raw| normalize_infohash(&raw));
    if infohash.is_none()
        && let DownloadOrigin::Magnet { magnet } = &origin
    {
        infohash = TorrentSessionMeta::infohash_from_magnet(magnet);
    }
    let session = TorrentSessionMeta {
        infohash,
        file_index: optional_u32(object, "file_index"),
        file_len: optional_u64(object, "file_len"),
        resume_on_load: pending_resume_on_load(object.get("outcome")),
    };
    let status = outcome_from_json(object.get("outcome"), session.file_len)?;
    Some(DownloadEntry {
        id,
        title,
        origin,
        kind,
        season: optional_u32(object, "season"),
        episode: optional_u32(object, "episode"),
        episode_label: optional_label(object, "episode_label"),
        poster_path,
        folder,
        status,
        session,
    })
}

fn decode_entries(value: &Value) -> Option<Vec<DownloadEntry>> {
    let rows = value.as_array()?;
    Some(rows.iter().filter_map(entry_from_json).collect())
}

#[must_use]
pub(crate) fn load(ctx: &ProfileContext) -> Vec<DownloadEntry> {
    let Ok(path) = guarded_profile_path(ctx, DOWNLOADS_FILE) else {
        return Vec::new();
    };
    load_from(&path)
}

fn load_from(path: &Path) -> Vec<DownloadEntry> {
    load_json_from(path, decode_entries).unwrap_or_default()
}

pub(crate) fn save(ctx: &ProfileContext, entries: &[DownloadEntry]) -> Result<()> {
    let path = guarded_profile_path(ctx, DOWNLOADS_FILE)?;
    save_to(&path, entries)
}

fn save_to(path: &Path, entries: &[DownloadEntry]) -> Result<()> {
    save_json_array_to(path, entries.iter().map(entry_to_json))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::services::{StateHomeGuard, corrupt_backups, settings_service};

    fn magnet_link(name: &str) -> String {
        format!("magnet:?xt=urn:btih:{}&dn={name}", "a".repeat(40))
    }

    fn sample_entry(id: &str, status: DownloadStatus) -> DownloadEntry {
        DownloadEntry {
            id: id.to_string(),
            title: format!("Title {id}"),
            origin: DownloadOrigin::Magnet {
                magnet: magnet_link("Title"),
            },
            kind: DownloadKind::Torrent,
            season: Some(1),
            episode: Some(2),
            episode_label: Some("S01E02".to_string()),
            poster_path: Some(PathBuf::from("/tmp/poster.jpg")),
            folder: PathBuf::from(format!("/tmp/downloads/{id}")),
            status,
            session: TorrentSessionMeta::default(),
        }
    }

    #[test]
    fn download_root_resolution_prefers_override_then_home_then_temp() {
        let home = Path::new("/home/alice");
        let temp = Path::new("/tmp");
        assert_eq!(
            resolve_download_root(Some(Path::new("/custom/dir")), Some(home), temp),
            PathBuf::from("/custom/dir")
        );
        assert_eq!(
            resolve_download_root(None, Some(home), temp),
            PathBuf::from("/home/alice/Downloads/Vistora")
        );
        assert_eq!(
            resolve_download_root(Some(Path::new("")), None, temp),
            PathBuf::from("/tmp/vistora-downloads")
        );
        assert_eq!(
            shorten_home(Path::new("/home/alice/Downloads/Vistora"), Some(home)),
            "~/Downloads/Vistora"
        );
        assert_eq!(
            shorten_home(Path::new("/srv/downloads"), Some(home)),
            "/srv/downloads"
        );
        assert_eq!(shorten_home(Path::new("/home/alice"), Some(home)), "~");
        assert_eq!(shorten_home(Path::new("/srv"), None), "/srv");
    }

    #[test]
    fn download_id_is_short_lowercase_hex_and_varies() {
        let first = new_download_id();
        let second = new_download_id();
        assert_eq!(first.len(), 8, "id should be 8 hex characters");
        assert!(
            first
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase()),
            "id should be lowercase hex: {first}"
        );
        assert_ne!(first, second);
    }

    #[test]
    fn folder_component_sanitizes_titles_and_falls_back() {
        assert_eq!(
            sanitize_folder_component("  Severance  S01E02 "),
            "Severance-S01E02"
        );
        assert_eq!(sanitize_folder_component("A/B: C*D?"), "A-B-C-D");
        assert_eq!(sanitize_folder_component("   "), "Download");
        assert_eq!(
            sanitize_folder_component(&"x".repeat(80)).chars().count(),
            MAX_FOLDER_TITLE_CHARS
        );
    }

    #[test]
    fn dedicated_folder_allocates_unique_paths_for_colliding_names() {
        let root = tempfile::tempdir().expect("tempdir");
        let planned = planned_download_folder(root.path(), "Movie", "abcd1234");
        assert_eq!(planned, root.path().join("Movie-abcd1234"));
        let first =
            create_dedicated_folder(root.path(), "Movie", "abcd1234").expect("first folder");
        let second =
            create_dedicated_folder(root.path(), "Movie", "abcd1234").expect("second folder");
        assert_eq!(first, root.path().join("Movie-abcd1234"));
        assert_eq!(second, root.path().join("Movie-abcd1234-2"));
        assert!(first.is_dir());
        assert!(second.is_dir());
    }

    #[test]
    fn remove_download_folder_refuses_paths_outside_root() {
        let root = tempfile::tempdir().expect("root");
        let other = tempfile::tempdir().expect("other");
        let inside = root.path().join("Movie-abcd1234");
        fs::create_dir_all(&inside).expect("inside");
        fs::write(inside.join("partial.bin"), b"x").expect("partial");
        assert!(remove_download_folder(root.path(), &inside).is_ok());
        assert!(!inside.exists());
        assert!(
            remove_download_folder(root.path(), other.path()).is_err(),
            "outside folder must be refused"
        );
        assert!(other.path().is_dir());
        assert!(remove_download_folder(root.path(), root.path()).is_err());
    }

    #[test]
    fn classifies_magnet_links_titles_and_local_paths() {
        let magnet = magnet_link("Severance%20S01E02%201080p");
        let classified = classify_download_input(&magnet).expect("magnet");
        assert!(matches!(classified.kind, DownloadInputKind::Magnet { .. }));
        assert_eq!(classified.title, "Severance");
        assert_eq!((classified.season, classified.episode), (Some(1), Some(2)));
        assert_eq!(classified.episode_label.as_deref(), Some("S01E02"));

        let link = classify_download_input("https://example.com/harbor.mp4").expect("link");
        assert!(matches!(link.kind, DownloadInputKind::Link { .. }));
        assert_eq!(link.title, "harbor");
        let host_link =
            classify_download_input("https://www.example.com/watch?v=abc").expect("host link");
        assert_eq!(host_link.title, "example.com");
        let episode_link = classify_download_input("https://cdn.example.com/Show.S01E02.mkv")
            .expect("episode link");
        assert_eq!(episode_link.title, "Show");
        assert_eq!(episode_link.episode_label.as_deref(), Some("S01E02"));

        let title = classify_download_input("Severance S01E02").expect("title");
        assert!(matches!(title.kind, DownloadInputKind::Title { .. }));
        assert_eq!(title.title, "Severance");
        assert_eq!(title.episode_label.as_deref(), Some("S01E02"));
        assert!(classify_download_input("   ").is_none());

        let local = tempfile::NamedTempFile::new().expect("local temp file");
        let path = local.path().display().to_string();
        let classified = classify_download_input(&path).expect("local path");
        assert_eq!(classified.kind, DownloadInputKind::LocalFile);
        assert_eq!(
            classify_download_input("film.mp4")
                .expect("bare filename")
                .kind,
            DownloadInputKind::LocalFile
        );
    }

    #[test]
    fn media_download_plan_maps_targets_and_rejects_local_items() {
        let magnet = magnet_link("Severance");
        let mut episode = MediaRef {
            title: "Severance".to_string(),
            kind: MediaKind::Episode,
            source_label: "Catalog".to_string(),
            episode_label: Some("S01E02".to_string()),
            play_target: Some(magnet.clone()),
            ..MediaRef::default()
        };
        let plan = media_download_plan(&episode).expect("magnet plan");
        assert_eq!(plan.title, "Severance");
        assert_eq!((plan.season, plan.episode), (Some(1), Some(2)));
        assert_eq!(
            plan.source,
            MediaDownloadSource::Magnet {
                magnet: magnet.clone()
            }
        );

        episode.play_target = Some("https://example.com/harbor.mp4".to_string());
        let link_plan = media_download_plan(&episode).expect("link plan");
        assert_eq!(
            link_plan.source,
            MediaDownloadSource::Link {
                url: "https://example.com/harbor.mp4".to_string()
            }
        );

        let metadata = MediaRef {
            title: "Fallback Film".to_string(),
            kind: MediaKind::Movie,
            source_label: "Catalog".to_string(),
            play_target: None,
            ..MediaRef::default()
        };
        let title_plan = media_download_plan(&metadata).expect("title plan");
        assert_eq!(
            title_plan.source,
            MediaDownloadSource::Title {
                query: "Fallback Film".to_string()
            }
        );
        let mut series = metadata.clone();
        series.kind = MediaKind::Series;
        series.title = "Dark".to_string();
        series.episode_label = Some("S02E03".to_string());
        let series_plan = media_download_plan(&series).expect("series plan");
        assert_eq!(
            series_plan.source,
            MediaDownloadSource::Title {
                query: "Dark S02E03".to_string()
            }
        );
        assert_eq!(
            (series_plan.season, series_plan.episode),
            (Some(2), Some(3))
        );

        let local = MediaRef {
            title: "Local".to_string(),
            kind: MediaKind::LocalVideo,
            source_label: "Local Library".to_string(),
            play_target: Some("/tmp/Local.mkv".to_string()),
            ..MediaRef::default()
        };
        assert!(media_download_plan(&local).is_none());
        let mut local_path = metadata;
        local_path.play_target = Some("/tmp/Elsewhere/Film.mkv".to_string());
        assert!(media_download_plan(&local_path).is_none());
        assert!(media_can_download(&local_path).eq(&false));
    }

    #[test]
    fn status_from_progress_maps_every_engine_state() {
        let base = DownloadProgress {
            state: EngineDownloadState::Resolving,
            progress_bytes: 0,
            total_bytes: 0,
            download_bps: 0,
            upload_bps: 0,
            peers: None,
            file_index: None,
            file_len: None,
            file_path: None,
            error: None,
        };
        assert_eq!(
            DownloadStatus::from_progress(&base),
            Some(DownloadStatus::Resolving)
        );
        let mut progress = base.clone();
        progress.state = EngineDownloadState::Downloading;
        progress.progress_bytes = 10;
        progress.total_bytes = 20;
        progress.download_bps = 5;
        progress.peers = Some(3);
        assert_eq!(
            DownloadStatus::from_progress(&progress),
            Some(DownloadStatus::Downloading {
                progress_bytes: 10,
                total_bytes: 20,
                download_bps: 5,
                peers: Some(3),
            })
        );
        progress.state = EngineDownloadState::Paused;
        assert_eq!(
            DownloadStatus::from_progress(&progress),
            Some(DownloadStatus::Paused {
                progress_bytes: 10,
                total_bytes: 20,
            })
        );
        progress.state = EngineDownloadState::Completed;
        let temp = tempfile::tempdir().expect("tempdir");
        let completed_path = temp.path().join("Movie.mkv");
        fs::write(&completed_path, b"video").expect("write completed");
        progress.file_path = Some(completed_path.clone());
        progress.file_len = Some(5);
        assert_eq!(
            DownloadStatus::from_progress(&progress),
            Some(DownloadStatus::Completed {
                path: completed_path.clone()
            })
        );
        progress.file_len = Some(6);
        assert!(matches!(
            DownloadStatus::from_progress(&progress),
            Some(DownloadStatus::Failed { .. })
        ));
        progress.file_len = Some(5);
        progress.file_path = None;
        assert!(matches!(
            DownloadStatus::from_progress(&progress),
            Some(DownloadStatus::Failed { .. })
        ));
        progress.state = EngineDownloadState::Failed;
        progress.error = Some("network down".to_string());
        assert_eq!(
            DownloadStatus::from_progress(&progress),
            Some(DownloadStatus::Failed {
                message: "network down".to_string()
            })
        );
        progress.error = None;
        assert!(matches!(
            DownloadStatus::from_progress(&progress),
            Some(DownloadStatus::Failed { .. })
        ));
        progress.state = EngineDownloadState::Cancelled;
        assert_eq!(DownloadStatus::from_progress(&progress), None);
    }

    #[test]
    fn persistence_round_trips_entries_and_load_normalizes_pending_status() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state_home = tempfile::tempdir().expect("state home");
        let _guard = StateHomeGuard::set(state_home.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let completed_file = dir.path().join("completed.mkv");
        fs::write(&completed_file, b"video").expect("write completed");
        let entries = vec![
            DownloadEntry {
                title: "Completed Film".to_string(),
                origin: DownloadOrigin::Title {
                    query: "Completed Film".to_string(),
                },
                kind: DownloadKind::Torrent,
                ..sample_entry(
                    "done1234",
                    DownloadStatus::Completed {
                        path: completed_file.clone(),
                    },
                )
            },
            DownloadEntry {
                origin: DownloadOrigin::Link {
                    url: "https://example.com/a.mp4".to_string(),
                },
                kind: DownloadKind::Link,
                status: DownloadStatus::Failed {
                    message: "VPN required".to_string(),
                },
                ..sample_entry("fail5678", DownloadStatus::Resolving)
            },
            DownloadEntry {
                status: DownloadStatus::Downloading {
                    progress_bytes: 5,
                    total_bytes: 10,
                    download_bps: 3,
                    peers: Some(2),
                },
                ..sample_entry("pending9", DownloadStatus::Resolving)
            },
        ];
        save(&ctx, &entries).expect("save");
        assert!(ctx.path(DOWNLOADS_FILE).components().count() > 2);
        let loaded = load(&ctx);
        assert_eq!(loaded.len(), 3);
        assert_eq!(
            loaded[0].status,
            DownloadStatus::Completed {
                path: completed_file
            }
        );
        assert_eq!(
            loaded[0].origin,
            DownloadOrigin::Title {
                query: "Completed Film".to_string()
            }
        );
        assert_eq!(
            loaded[1].status,
            DownloadStatus::Failed {
                message: "VPN required".to_string()
            }
        );
        assert_eq!(
            loaded[2].status,
            DownloadStatus::Paused {
                progress_bytes: 5,
                total_bytes: 10,
            },
            "in-flight status becomes a resumable paused entry with persisted progress"
        );
        assert!(
            loaded[2].session.resume_on_load,
            "active pending entry is marked for recheck/resume on load"
        );
        assert_eq!(loaded[0].season, Some(1));
        assert_eq!(loaded[0].episode_label.as_deref(), Some("S01E02"));
        assert_eq!(
            loaded[0].poster_path,
            Some(PathBuf::from("/tmp/poster.jpg"))
        );
    }

    #[test]
    fn persistence_marks_missing_completed_files_and_quarantines_wrong_shape() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(DOWNLOADS_FILE);
        let missing = dir.path().join("gone.mkv");
        let entry = DownloadEntry {
            origin: DownloadOrigin::Link {
                url: "https://example.com/gone.mp4".to_string(),
            },
            kind: DownloadKind::Link,
            ..sample_entry("gone1234", DownloadStatus::Completed { path: missing })
        };
        save_to(&path, &[entry]).expect("save");
        let loaded = load_from(&path);
        assert_eq!(
            loaded[0].status,
            DownloadStatus::Failed {
                message: "File missing".to_string()
            }
        );

        fs::write(&path, r#"{"not":"an array"}"#).expect("wrong shape");
        assert_eq!(load_from(&path), Vec::<DownloadEntry>::new());
        assert_eq!(corrupt_backups(dir.path(), DOWNLOADS_FILE).len(), 1);
        assert_eq!(load_from(&path), Vec::<DownloadEntry>::new());
        assert_eq!(corrupt_backups(dir.path(), DOWNLOADS_FILE).len(), 1);
    }

    #[test]
    fn persistence_skips_bad_rows_without_quarantining_the_array() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(DOWNLOADS_FILE);
        let good = entry_to_json(&sample_entry(
            "good1234",
            DownloadStatus::Failed {
                message: "boom".to_string(),
            },
        ));
        let value = Value::Array(vec![
            good,
            Value::String("bad row".to_string()),
            serde_json::json!({"id": "missing fields"}),
        ]);
        fs::write(&path, serde_json::to_string(&value).expect("json")).expect("write");
        let loaded = load_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, "good1234");
        assert!(path.exists());
        assert_eq!(corrupt_backups(dir.path(), DOWNLOADS_FILE).len(), 0);
    }

    #[test]
    fn profile_path_uses_state_root_and_settings_service_canonical_path() {
        let state_home = tempfile::tempdir().expect("state home");
        let state_root = Some(state_home.path().to_path_buf());
        let ctx = ProfileContext::with_state_root(Some("bob".to_string()), state_root);
        let expected = settings_service::canonical_settings_path(Some(state_home.path()))
            .parent()
            .expect("state dir")
            .join("profiles")
            .join("bob")
            .join(DOWNLOADS_FILE);
        assert_eq!(ctx.path(DOWNLOADS_FILE), expected);
    }
    #[test]
    fn pending_entries_round_trip_metadata_and_paused_state() {
        let state_home = tempfile::tempdir().expect("state home");
        let _guard = StateHomeGuard::set(state_home.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let active = DownloadEntry {
            session: TorrentSessionMeta {
                infohash: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
                file_index: Some(3),
                file_len: Some(4096),
                resume_on_load: true,
            },
            status: DownloadStatus::Downloading {
                progress_bytes: 1024,
                total_bytes: 4096,
                download_bps: 100,
                peers: Some(2),
            },
            ..sample_entry("active01", DownloadStatus::Resolving)
        };
        let paused = DownloadEntry {
            session: TorrentSessionMeta {
                infohash: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
                file_index: Some(3),
                file_len: Some(4096),
                resume_on_load: false,
            },
            status: DownloadStatus::Paused {
                progress_bytes: 2048,
                total_bytes: 4096,
            },
            ..sample_entry("paused02", DownloadStatus::Resolving)
        };
        save(&ctx, &[active, paused]).expect("save pending entries");
        let loaded = load(&ctx);
        assert_eq!(loaded.len(), 2);
        assert_eq!(
            loaded[0].status,
            DownloadStatus::Paused {
                progress_bytes: 1024,
                total_bytes: 4096,
            }
        );
        assert!(
            loaded[0].session.resume_on_load,
            "active entry auto-resumes"
        );
        assert_eq!(
            loaded[0].session.infohash.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(loaded[0].session.file_index, Some(3));
        assert_eq!(loaded[0].session.file_len, Some(4096));
        assert_eq!(
            loaded[1].status,
            DownloadStatus::Paused {
                progress_bytes: 2048,
                total_bytes: 4096,
            }
        );
        assert!(
            !loaded[1].session.resume_on_load,
            "explicitly paused entry stays paused after restart"
        );
    }

    #[test]
    fn completed_entries_are_verified_against_persisted_length() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state_home = tempfile::tempdir().expect("state home");
        let _guard = StateHomeGuard::set(state_home.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let path = dir.path().join("Movie.mkv");
        fs::write(&path, b"video").expect("write completed");
        let entry = DownloadEntry {
            session: TorrentSessionMeta {
                file_len: Some(5),
                ..TorrentSessionMeta::default()
            },
            ..sample_entry("done0001", DownloadStatus::Completed { path: path.clone() })
        };
        save(&ctx, &[entry]).expect("save completed");
        let loaded = load(&ctx);
        assert_eq!(
            loaded[0].status,
            DownloadStatus::Completed { path: path.clone() }
        );

        fs::write(&path, b"vid").expect("truncate completed file");
        let loaded = load(&ctx);
        match &loaded[0].status {
            DownloadStatus::Failed { message } => {
                assert!(message.contains("File incomplete"), "{message}");
                assert!(message.contains("3 of 5 bytes"), "{message}");
                assert!(message.contains("Retry to recheck"), "{message}");
            }
            other => panic!("truncated completed file must fail verification: {other:?}"),
        }

        fs::remove_file(&path).expect("remove completed file");
        let loaded = load(&ctx);
        assert_eq!(
            loaded[0].status,
            DownloadStatus::Failed {
                message: "File missing".to_string()
            }
        );

        let legacy = DownloadEntry {
            session: TorrentSessionMeta::default(),
            ..sample_entry("legacy01", DownloadStatus::Completed { path: path.clone() })
        };
        save(&ctx, &[legacy]).expect("save legacy completed");
        fs::write(&path, b"short").expect("write legacy file");
        assert!(matches!(
            load(&ctx)[0].status,
            DownloadStatus::Completed { .. }
        ));
    }

    #[test]
    fn torrent_session_meta_extracts_and_validates_resume_identity() {
        let magnet = format!("magnet:?xt=urn:btih:{}&dn=Movie", "A".repeat(40));
        let infohash = TorrentSessionMeta::infohash_from_magnet(&magnet).expect("infohash");
        assert_eq!(infohash, "a".repeat(40));
        let meta = TorrentSessionMeta {
            infohash: Some(infohash),
            file_index: Some(2),
            ..TorrentSessionMeta::default()
        };
        assert_eq!(
            meta.resume_identity(),
            Some((meta.infohash.as_deref().expect("hash"), 2))
        );
        assert_eq!(TorrentSessionMeta::default().resume_identity(), None);
        assert_eq!(normalize_infohash("not-a-hash"), None);
        assert_eq!(
            normalize_infohash("A".repeat(40).as_str()),
            Some("a".repeat(40))
        );
    }
}
