use std::path::{Component, Path, PathBuf};

use super::{
    MediaKind, MediaRef, ProfileContext, display_title, episode_label, guarded_profile_path,
    metadata_resolution, playback_service,
};

use playr::backend::download::{
    DeleteError, DeletionPlan, ExportError, ShareOptions, ShareStartOptions,
    TorrentDiscoveryConfig, TorrentSummary, VpnPolicy, build_share_plan, execute_deletion,
    export_torrent_bytes, inspect_seedable_torrent, plan_deletion, share_trackers_for_mode,
    start_share, start_torrent_seed, validate_torrent_bytes, verified_file_len,
};
pub(crate) use playr::backend::download::{
    DownloadProgress, DownloadState as EngineDownloadState, SeedingDecision, SeedingPolicy,
    SharePlan, ShareProgress, ShareState, TorrentShareHandle, adjust_rate_limit_bps,
    rate_limit_from_step, rate_limit_step,
};
pub(crate) use playr::backend::download::{
    LinkDownloadHandle, LinkDownloadOptions, TorrentDownloadHandle, TorrentDownloadOptions,
};

pub(crate) const DOWNLOADS_FILE: &str = "vistora-downloads.json";
pub(crate) const DOWNLOAD_DIR_ENV: &str = "PLAYR_VISTORA_DOWNLOAD_DIR";

mod handles;
mod paths;
mod runtime;
mod storage;
#[cfg(all(test, feature = "vistora-tests"))]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;

pub(crate) use handles::{ActiveHandle, ShareHandle};
pub(crate) use paths::{
    cleanup_empty_folder, create_dedicated_folder, download_root_and_label, ensure_download_folder,
    existing_download_root, expand_input_path, new_download_id, planned_download_folder,
    remove_download_folder, sanitize_folder_component,
};
pub(crate) use runtime::{DownloadRuntime, EntryCleanup};
pub(crate) use storage::{load, save};

const MAX_TITLE_CHARS: usize = 80;
const MAX_FOLDER_TITLE_CHARS: usize = 48;
const DEFAULT_TITLE: &str = "Magnet download";
const LINK_TITLE: &str = "Link download";
const UNTITLED: &str = "Untitled";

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
    Checking {
        progress_bytes: u64,
        total_bytes: u64,
    },
    Downloading {
        progress_bytes: u64,
        total_bytes: u64,
        download_bps: u64,
        upload_bps: u64,
        uploaded_bytes: u64,
        peers: Option<usize>,
    },
    Paused {
        progress_bytes: u64,
        total_bytes: u64,
    },
    Seeding {
        path: PathBuf,
        total_bytes: u64,
        uploaded_bytes: u64,
        upload_bps: u64,
        peers: Option<usize>,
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
            Self::Checking { .. } => "Checking",
            Self::Downloading { .. } => "Downloading",
            Self::Paused { .. } => "Paused",
            Self::Seeding { .. } => "Seeding",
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
            EngineDownloadState::Checking => Some(Self::Checking {
                progress_bytes: progress.progress_bytes,
                total_bytes: progress.total_bytes,
            }),
            EngineDownloadState::Downloading => Some(Self::Downloading {
                progress_bytes: progress.progress_bytes,
                total_bytes: progress.total_bytes,
                download_bps: progress.download_bps,
                upload_bps: progress.upload_bps,
                uploaded_bytes: progress.uploaded_bytes,
                peers: progress.peers,
            }),
            EngineDownloadState::Paused | EngineDownloadState::Stopped => Some(Self::Paused {
                progress_bytes: progress.progress_bytes,
                total_bytes: progress.total_bytes,
            }),
            EngineDownloadState::Seeding => Some(progress.file_path.as_ref().map_or_else(
                || Self::Failed {
                    message: "Seeding started without an output file".to_string(),
                },
                |path| Self::Seeding {
                    path: path.clone(),
                    total_bytes: progress.total_bytes,
                    uploaded_bytes: progress.uploaded_bytes,
                    upload_bps: progress.upload_bps,
                    peers: progress.peers,
                },
            )),
            EngineDownloadState::Completed => Some(progress.file_path.as_ref().map_or_else(
                || Self::Failed {
                    message: "Download completed without an output file".to_string(),
                },
                |path| verified_completion_status(path, progress.file_len.or(expected_len)),
            )),
            EngineDownloadState::Failed => Some(Self::Failed {
                message: non_empty_error_message(progress.error.as_deref(), "Download failed"),
            }),
            EngineDownloadState::Cancelled => None,
        }
    }

    #[must_use]
    pub(crate) fn from_share_progress(progress: &ShareProgress, path: &Path) -> Self {
        match progress.state {
            ShareState::Checking => Self::Checking {
                progress_bytes: progress.verified_bytes,
                total_bytes: progress.total_bytes,
            },
            ShareState::Seeding => Self::Seeding {
                path: path.to_path_buf(),
                total_bytes: progress.total_bytes,
                uploaded_bytes: progress.uploaded_bytes,
                upload_bps: progress.upload_bps,
                peers: progress.peers,
            },
            ShareState::Paused => Self::Paused {
                progress_bytes: progress.verified_bytes,
                total_bytes: progress.total_bytes,
            },
            ShareState::Failed => Self::Failed {
                message: non_empty_error_message(progress.error.as_deref(), "Seeding failed"),
            },
            ShareState::Stopped => Self::Completed {
                path: path.to_path_buf(),
            },
        }
    }
}

fn non_empty_error_message(message: Option<&str>, fallback: &str) -> String {
    message
        .filter(|message| !message.trim().is_empty())
        .unwrap_or(fallback)
        .to_string()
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
    pub(crate) torrent_path: Option<PathBuf>,
    pub(crate) completed_path: Option<PathBuf>,
    pub(crate) was_seeding: bool,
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
    pub(crate) seeding_prompt: bool,
}

impl DownloadEntry {
    #[must_use]
    pub(crate) fn completed_file(&self) -> Option<&Path> {
        match &self.status {
            DownloadStatus::Completed { path } | DownloadStatus::Seeding { path, .. } => {
                Some(path.as_path())
            }
            _ => self.session.completed_path.as_deref(),
        }
    }

    /// Whether this entry can be kept seeding from stored torrent bytes.
    #[must_use]
    pub(crate) fn can_seed_from_stored(&self, ctx: &ProfileContext) -> bool {
        can_seed_from_stored(ctx, self)
    }
}

fn torrent_relative_disk_path(folder: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(folder.to_path_buf(), |mut path, part| {
            path.push(part);
            path
        })
}

#[must_use]
pub(crate) fn seedable_torrent_summary(
    ctx: &ProfileContext,
    entry: &DownloadEntry,
) -> Option<TorrentSummary> {
    if entry.kind != DownloadKind::Torrent {
        return None;
    }
    let torrent_path = entry.session.torrent_path.as_deref()?;
    let completed_path = entry.session.completed_path.as_deref()?;
    let bytes = load_stored_torrent_bytes(ctx, torrent_path).ok()?;
    let summary = inspect_seedable_torrent(&bytes, &entry.folder).ok()?;
    let completed_matches = summary.files().iter().any(|file| {
        torrent_relative_disk_path(&entry.folder, file.relative_path()) == completed_path
    });
    completed_matches.then_some(summary)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoadedSeedingAction {
    None,
    Prompt,
    StartSeed,
    ClearPrompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LoadedSeedingUpdate {
    pub(crate) changed: bool,
    pub(crate) should_start: bool,
}

#[must_use]
pub(crate) const fn apply_loaded_seeding_action(
    entry: &mut DownloadEntry,
    action: LoadedSeedingAction,
) -> LoadedSeedingUpdate {
    let was_seeding = entry.session.was_seeding;
    entry.session.was_seeding = false;
    let (changed, should_start) = match action {
        LoadedSeedingAction::None => (false, false),
        LoadedSeedingAction::Prompt => {
            let changed = !entry.seeding_prompt;
            if changed {
                entry.seeding_prompt = true;
            }
            (changed, false)
        }
        LoadedSeedingAction::ClearPrompt => {
            let prompt_changed = entry.seeding_prompt;
            if prompt_changed {
                entry.seeding_prompt = false;
            }
            (prompt_changed || was_seeding, false)
        }
        LoadedSeedingAction::StartSeed => {
            let prompt_changed = entry.seeding_prompt;
            if prompt_changed {
                entry.seeding_prompt = false;
            }
            (prompt_changed || was_seeding, true)
        }
    };
    LoadedSeedingUpdate {
        changed,
        should_start,
    }
}

#[must_use]
pub(crate) const fn loaded_seeding_action(
    policy: SeedingPolicy,
    seedable: bool,
    was_seeding: bool,
    prompt: bool,
) -> LoadedSeedingAction {
    if !seedable {
        return if prompt || was_seeding {
            LoadedSeedingAction::ClearPrompt
        } else {
            LoadedSeedingAction::None
        };
    }
    match policy.decision() {
        SeedingDecision::Prompt => {
            if was_seeding {
                LoadedSeedingAction::StartSeed
            } else if prompt {
                LoadedSeedingAction::Prompt
            } else {
                LoadedSeedingAction::None
            }
        }
        SeedingDecision::Seed => LoadedSeedingAction::StartSeed,
        SeedingDecision::Stop => {
            if prompt || was_seeding {
                LoadedSeedingAction::ClearPrompt
            } else {
                LoadedSeedingAction::None
            }
        }
    }
}

#[must_use]
pub(crate) const fn should_prompt_after_completion(policy: SeedingPolicy, seedable: bool) -> bool {
    seedable && matches!(policy.decision(), SeedingDecision::Prompt)
}

#[must_use]
pub(crate) fn can_seed_from_stored(ctx: &ProfileContext, entry: &DownloadEntry) -> bool {
    seedable_torrent_summary(ctx, entry).is_some()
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
    pub(crate) download_limit_bps: Option<u32>,
    pub(crate) upload_limit_bps: Option<u32>,
    pub(crate) seed_after_complete: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct LinkStartRequest<'a> {
    pub(crate) url: &'a str,
    pub(crate) output_dir: &'a Path,
    pub(crate) quality_cap: Option<u32>,
    pub(crate) audio_only: bool,
    pub(crate) ytdlp_bin: Option<&'a str>,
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
        download_limit_bps: request.download_limit_bps,
        upload_limit_bps: request.upload_limit_bps,
    };
    match playr::backend::download::start_torrent_download(request.magnet, &options) {
        Ok(handle) => {
            handle.set_seed_after_complete(request.seed_after_complete);
            Ok(handle)
        }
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

#[derive(Debug, Clone)]
pub(crate) struct ShareStartRequest<'a> {
    pub(crate) plan: &'a SharePlan,
    pub(crate) discovery: TorrentDiscoveryConfig,
    pub(crate) vpn_iface: Option<&'a str>,
    pub(crate) download_limit_bps: u32,
    pub(crate) upload_limit_bps: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct SeedStartRequest<'a> {
    pub(crate) torrent_bytes: &'a [u8],
    pub(crate) output_dir: &'a Path,
    pub(crate) discovery: TorrentDiscoveryConfig,
    pub(crate) vpn_iface: Option<&'a str>,
    pub(crate) download_limit_bps: u32,
    pub(crate) upload_limit_bps: u32,
}

pub(crate) const fn limit_option(bps: u32) -> Option<u32> {
    if bps == 0 { None } else { Some(bps) }
}

#[must_use]
pub(crate) fn share_options_for_discovery(discovery: &TorrentDiscoveryConfig) -> ShareOptions {
    ShareOptions {
        piece_length: None,
        trackers: share_trackers_for_mode(discovery.mode()),
    }
}

pub(crate) fn plan_share_source(
    source: &Path,
    discovery: &TorrentDiscoveryConfig,
) -> std::result::Result<SharePlan, String> {
    build_share_plan(source, &share_options_for_discovery(discovery))
        .map_err(|error| error.to_string())
}

const fn share_vpn_policy() -> VpnPolicy {
    if cfg!(any(test, feature = "vistora-tests")) {
        VpnPolicy::AllowAbsent
    } else {
        VpnPolicy::Required
    }
}

pub(crate) fn start_share_plan(
    request: &ShareStartRequest<'_>,
) -> std::result::Result<TorrentShareHandle, String> {
    let options = ShareStartOptions {
        discovery: request.discovery.clone(),
        vpn_iface: request.vpn_iface,
        vpn_policy: share_vpn_policy(),
        initial_peers: None,
        download_limit_bps: limit_option(request.download_limit_bps),
        upload_limit_bps: limit_option(request.upload_limit_bps),
    };
    start_share(request.plan, &options).map_err(|error| error.to_string())
}

pub(crate) fn start_stored_seed(
    request: &SeedStartRequest<'_>,
) -> std::result::Result<TorrentShareHandle, String> {
    let options = ShareStartOptions {
        discovery: request.discovery.clone(),
        vpn_iface: request.vpn_iface,
        vpn_policy: share_vpn_policy(),
        initial_peers: None,
        download_limit_bps: limit_option(request.download_limit_bps),
        upload_limit_bps: limit_option(request.upload_limit_bps),
    };
    start_torrent_seed(request.torrent_bytes, request.output_dir, &options)
        .map_err(|error| error.to_string())
}

const TORRENT_STATE_PREFIX: &str = "vistora-torrent-";
const TORRENT_STATE_SUFFIX: &str = ".torrent";

fn torrent_state_file_name(entry_id: &str) -> String {
    let safe = entry_id
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
        .take(48)
        .collect::<String>();
    let safe = if safe.is_empty() {
        "entry".to_string()
    } else {
        safe
    };
    format!("{TORRENT_STATE_PREFIX}{safe}{TORRENT_STATE_SUFFIX}")
}

pub(crate) fn store_torrent_bytes(
    ctx: &ProfileContext,
    entry_id: &str,
    bytes: &[u8],
) -> std::result::Result<PathBuf, String> {
    validate_torrent_bytes(bytes).map_err(|error| format!("Invalid torrent data: {error}"))?;
    let path = guarded_profile_path(ctx, &torrent_state_file_name(entry_id))
        .map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create torrent state folder: {error}"))?;
    }
    playr::backend::util::atomic_write_unique(
        &path,
        bytes,
        playr::backend::util::FileMode::OwnerOnly,
    )
    .map_err(|error| format!("Could not store .torrent: {error}"))?;
    Ok(path)
}

fn validate_torrent_state_path(
    ctx: &ProfileContext,
    path: &Path,
) -> std::result::Result<(), String> {
    let state_dir = ctx.state_dir();
    let Some(parent) = path.parent() else {
        return Err("Refusing untrusted .torrent path".to_string());
    };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Err("Refusing untrusted .torrent path".to_string());
    };
    if parent != state_dir
        || !name.starts_with(TORRENT_STATE_PREFIX)
        || !name.ends_with(TORRENT_STATE_SUFFIX)
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err("Refusing untrusted .torrent path".to_string());
    }
    Ok(())
}

pub(crate) fn load_stored_torrent_bytes(
    ctx: &ProfileContext,
    path: &Path,
) -> std::result::Result<Vec<u8>, String> {
    validate_torrent_state_path(ctx, path)?;
    let bytes = std::fs::read(path).map_err(|error| format!("Could not read .torrent: {error}"))?;
    validate_torrent_bytes(&bytes)
        .map_err(|error| format!("Stored .torrent is invalid: {error}"))?;
    Ok(bytes)
}

pub(crate) fn remove_stored_torrent_bytes(
    ctx: &ProfileContext,
    path: &Path,
) -> std::result::Result<(), String> {
    validate_torrent_state_path(ctx, path)?;
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not remove stored .torrent: {error}")),
    }
}

pub(crate) fn remove_stored_torrent_for_id(
    ctx: &ProfileContext,
    entry_id: &str,
) -> std::result::Result<(), String> {
    let path = guarded_profile_path(ctx, &torrent_state_file_name(entry_id))
        .map_err(|error| error.to_string())?;
    remove_stored_torrent_bytes(ctx, &path)
}

pub(crate) fn cleanup_entry_torrent_state(ctx: &ProfileContext, entry: &DownloadEntry) {
    let Some(path) = entry.session.torrent_path.as_deref() else {
        return;
    };
    if let Err(error) = remove_stored_torrent_bytes(ctx, path) {
        tracing::debug!(%error, download = %entry.id, "downloads: could not remove stored .torrent");
    }
}

pub(crate) fn cleanup_orphan_torrent_files(ctx: &ProfileContext, entries: &[DownloadEntry]) {
    let state_dir = ctx.state_dir();
    let Ok(items) = std::fs::read_dir(&state_dir) else {
        return;
    };
    for item in items.flatten() {
        let file_name = item.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if !name.starts_with(TORRENT_STATE_PREFIX) || !name.ends_with(TORRENT_STATE_SUFFIX) {
            continue;
        }
        let referenced = entries.iter().any(|entry| {
            entry
                .session
                .torrent_path
                .as_deref()
                .and_then(Path::file_name)
                .is_some_and(|referenced| referenced == file_name)
        });
        if referenced {
            continue;
        }
        let path = item.path();
        if let Err(error) = remove_stored_torrent_bytes(ctx, &path) {
            tracing::debug!(%error, "downloads: could not remove orphan .torrent");
        }
    }
}

pub(crate) fn entry_torrent_bytes(
    ctx: &ProfileContext,
    entry: &DownloadEntry,
    active_bytes: Option<Vec<u8>>,
) -> std::result::Result<Vec<u8>, String> {
    if let Some(path) = entry.session.torrent_path.as_deref() {
        return load_stored_torrent_bytes(ctx, path);
    }
    if let Some(bytes) = active_bytes {
        validate_torrent_bytes(&bytes)
            .map_err(|error| format!("Torrent data is invalid: {error}"))?;
        return Ok(bytes);
    }
    Err("No stored .torrent for this download yet".to_string())
}

pub(crate) fn export_torrent_file(
    destination: &Path,
    bytes: &[u8],
) -> std::result::Result<(), ExportError> {
    export_torrent_bytes(destination, bytes)
}

#[must_use]
pub(crate) fn default_export_path(root: &Path, title: &str) -> PathBuf {
    let stem = sanitize_folder_component(title);
    for attempt in 1..=100_u32 {
        let name = if attempt == 1 {
            format!("{stem}.torrent")
        } else {
            format!("{stem}-{attempt}.torrent")
        };
        let candidate = root.join(name);
        if std::fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    root.join(format!("{stem}-{}.torrent", new_download_id()))
}

#[must_use]
pub(crate) fn collect_regular_files(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if metadata.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[must_use]
pub(crate) fn deletion_candidates(entry: &DownloadEntry) -> Vec<PathBuf> {
    if let Some(path) = entry.completed_file() {
        return vec![path.to_path_buf()];
    }
    matches!(
        entry.status,
        DownloadStatus::Paused { .. } | DownloadStatus::Failed { .. }
    )
    .then(|| collect_regular_files(&entry.folder))
    .unwrap_or_default()
}

pub(crate) fn plan_entry_deletion(
    root: &Path,
    entry: &DownloadEntry,
    protected: &[PathBuf],
) -> std::result::Result<DeletionPlan, DeleteError> {
    let candidates = deletion_candidates(entry);
    plan_deletion(root, &entry.folder, &candidates, protected)
}

pub(crate) fn plan_listed_deletion(
    root: &Path,
    folder: &Path,
    listed: &[PathBuf],
    protected: &[PathBuf],
) -> std::result::Result<DeletionPlan, DeleteError> {
    plan_deletion(root, folder, listed, protected)
}

pub(crate) fn execute_entry_deletion(
    plan: &DeletionPlan,
) -> std::result::Result<usize, DeleteError> {
    execute_deletion(plan)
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
