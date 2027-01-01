//! Background torrent and yt-dlp link downloads for frontend consumers.

#![cfg_attr(
    not(feature = "frontend-api"),
    expect(
        dead_code,
        unused_imports,
        reason = "root-only test builds compile the frontend download API without its GUI consumer"
    )
)]

mod delete;
mod link;
mod parse;
mod share;
#[cfg(test)]
mod tests;
mod torrent;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
#[cfg(feature = "embedded-torrent")]
use std::time::Duration;

use crate::error::Error;

pub use crate::embedded::{VpnPolicy, VpnProtection};
pub use delete::{DeleteError, DeletionFile, DeletionPlan, execute_deletion, plan_deletion};
pub use link::{LinkDownloadHandle, LinkDownloadOptions, start_link_download};
pub use share::{
    ExportError, MAX_RATE_LIMIT_BPS, RATE_LIMIT_STEP_BPS, RATE_LIMIT_STEPS, SeedingDecision,
    SeedingPolicy, ShareError, ShareFile, ShareOptions, SharePlan, ShareProgress,
    ShareStartOptions, ShareState, TorrentError, TorrentFileEntry, TorrentShareHandle,
    TorrentSummary, adjust_rate_limit_bps, build_share_plan, export_torrent_bytes, format_magnet,
    inspect_seedable_torrent, rate_limit_from_step, rate_limit_step, sanitize_rate_limit_bps,
    share_trackers_for_mode, start_share, start_torrent_seed, validate_torrent_bytes,
};
pub use torrent::{TorrentDownloadHandle, TorrentDownloadOptions, start_torrent_download};

/// Lifecycle state of a background download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    /// Metadata or target information is still being resolved.
    Resolving,
    /// Piece hashes or existing files are being verified.
    Checking,
    /// Payload bytes are being transferred.
    Downloading,
    /// The transfer is paused by the caller.
    Paused,
    /// The torrent finished downloading and is seeding.
    Seeding,
    /// The caller stopped the transfer while preserving its data.
    Stopped,
    /// The download finished and produced a file.
    Completed,
    /// The download failed before completion.
    Failed,
    /// The download was cancelled and cleaned up.
    Cancelled,
}

/// Snapshot of a background download's observable progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadProgress {
    /// Current lifecycle state.
    pub state: DownloadState,
    /// Bytes transferred so far (checked bytes while [`DownloadState::Checking`]).
    pub progress_bytes: u64,
    /// Total bytes expected, when known.
    pub total_bytes: u64,
    /// Current download rate in bytes per second.
    pub download_bps: u64,
    /// Current upload rate in bytes per second.
    pub upload_bps: u64,
    /// Bytes uploaded so far.
    pub uploaded_bytes: u64,
    /// Connected peers, when the backend reports them.
    pub peers: Option<usize>,
    /// Selected torrent file index once torrent metadata is resolved.
    pub file_index: Option<u32>,
    /// Expected byte length of the selected file once known.
    pub file_len: Option<u64>,
    /// Final file path once the download completed or is seeding.
    pub file_path: Option<PathBuf>,
    /// Failure detail when the state is [`DownloadState::Failed`].
    pub error: Option<String>,
}

/// Return the regular-file length when `path` matches `expected_len`.
///
/// A missing, directory, symlink-target-missing, or wrong-sized file returns
/// `None`, so callers can gate completion on verified bytes on disk.
#[must_use]
pub fn verified_file_len(path: &Path, expected_len: Option<u64>) -> Option<u64> {
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let len = metadata.len();
    if expected_len.is_some_and(|expected| expected != len) {
        return None;
    }
    Some(len)
}

impl DownloadProgress {
    const fn resolving() -> Self {
        Self {
            state: DownloadState::Resolving,
            progress_bytes: 0,
            total_bytes: 0,
            download_bps: 0,
            upload_bps: 0,
            uploaded_bytes: 0,
            peers: None,
            file_index: None,
            file_len: None,
            file_path: None,
            error: None,
        }
    }
}

const MAX_ERROR_CHARS: usize = 4096;

pub(crate) fn bounded_error(text: &str) -> String {
    if text.chars().count() <= MAX_ERROR_CHARS {
        return text.to_string();
    }
    text.chars().take(MAX_ERROR_CHARS).collect()
}

/// Convert a byte delta over `elapsed` into whole bytes per second.
///
/// Zero elapsed time counts as one nanosecond, and overflow saturates at
/// `u64::MAX`.
#[cfg(feature = "embedded-torrent")]
#[must_use]
fn delta_bps(delta_bytes: u64, elapsed: Duration) -> u64 {
    if delta_bytes == 0 {
        return 0;
    }
    let nanos = elapsed.as_nanos().max(1);
    let bps = u128::from(delta_bytes).saturating_mul(1_000_000_000) / nanos;
    u64::try_from(bps).unwrap_or(u64::MAX)
}

pub(crate) struct DownloadShared {
    progress: Mutex<DownloadProgress>,
    cancel: AtomicBool,
    stop: AtomicBool,
    paused: AtomicBool,
    stop_seeding: AtomicBool,
    seed_after_complete: AtomicBool,
    download_limit_bps: AtomicU32,
    upload_limit_bps: AtomicU32,
    torrent_bytes: Mutex<Option<Vec<u8>>>,
}

impl DownloadShared {
    pub(crate) const fn new() -> Self {
        Self {
            progress: Mutex::new(DownloadProgress::resolving()),
            cancel: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            stop_seeding: AtomicBool::new(false),
            seed_after_complete: AtomicBool::new(false),
            download_limit_bps: AtomicU32::new(0),
            upload_limit_bps: AtomicU32::new(0),
            torrent_bytes: Mutex::new(None),
        }
    }

    pub(crate) fn set_limits(
        &self,
        download_limit_bps: Option<u32>,
        upload_limit_bps: Option<u32>,
    ) {
        self.download_limit_bps.store(
            download_limit_bps.filter(|bps| *bps != 0).unwrap_or(0),
            Ordering::SeqCst,
        );
        self.upload_limit_bps.store(
            upload_limit_bps.filter(|bps| *bps != 0).unwrap_or(0),
            Ordering::SeqCst,
        );
    }

    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn limit_values(&self) -> (u32, u32) {
        (
            self.download_limit_bps.load(Ordering::SeqCst),
            self.upload_limit_bps.load(Ordering::SeqCst),
        )
    }

    pub(crate) fn set_seed_after_complete(&self, keep_seeding: bool) {
        self.seed_after_complete
            .store(keep_seeding, Ordering::SeqCst);
    }

    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn seed_after_complete(&self) -> bool {
        self.seed_after_complete.load(Ordering::SeqCst)
    }

    pub(crate) fn request_stop_seeding(&self) {
        self.stop_seeding.store(true, Ordering::SeqCst);
    }

    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn stop_seeding_requested(&self) -> bool {
        self.stop_seeding.load(Ordering::SeqCst)
    }

    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn store_torrent_bytes(&self, bytes: Vec<u8>) {
        *self
            .torrent_bytes
            .lock()
            .expect("download torrent bytes lock poisoned") = Some(bytes);
    }

    pub(crate) fn torrent_bytes(&self) -> Option<Vec<u8>> {
        self.torrent_bytes
            .lock()
            .expect("download torrent bytes lock poisoned")
            .clone()
    }

    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn update_checking(&self, checked_bytes: u64, total_bytes: u64) {
        let mut progress = self
            .progress
            .lock()
            .expect("download progress lock poisoned");
        if matches!(
            progress.state,
            DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
        ) {
            return;
        }
        progress.state = DownloadState::Checking;
        progress.progress_bytes = checked_bytes;
        if total_bytes > 0 {
            progress.total_bytes = total_bytes;
        }
        progress.download_bps = 0;
        progress.upload_bps = 0;
        progress.peers = None;
        progress.error = None;
    }

    pub(crate) fn snapshot(&self) -> DownloadProgress {
        self.progress
            .lock()
            .expect("download progress lock poisoned")
            .clone()
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Requests cancellation under the progress lock so link completion either
    /// observes it or linearizes before it.
    pub(crate) fn request_cancel(&self) {
        let progress = self
            .progress
            .lock()
            .expect("download progress lock poisoned");
        self.cancel.store(true, Ordering::SeqCst);
        drop(progress);
    }

    pub(crate) fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub(crate) fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::SeqCst);
    }

    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn pause_requested(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub(crate) fn update_while_active(&self, update: impl FnOnce(&mut DownloadProgress)) {
        let mut progress = self
            .progress
            .lock()
            .expect("download progress lock poisoned");
        if matches!(
            progress.state,
            DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
        ) {
            return;
        }
        update(&mut progress);
        drop(progress);
    }

    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn mark_stopped(&self) {
        let mut progress = self
            .progress
            .lock()
            .expect("download progress lock poisoned");
        if !matches!(
            progress.state,
            DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
        ) {
            progress.state = DownloadState::Stopped;
        }
        progress.download_bps = 0;
        progress.upload_bps = 0;
        progress.peers = None;
        progress.error = None;
        drop(progress);
        self.seed_after_complete.store(false, Ordering::SeqCst);
        self.stop_seeding.store(false, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
    }

    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn complete(&self, file_path: PathBuf) {
        let mut progress = self
            .progress
            .lock()
            .expect("download progress lock poisoned");
        Self::mark_completed(&mut progress, file_path);
    }

    /// Marks a link completed unless cancellation already won the progress lock.
    pub(crate) fn complete_link_unless_cancelled(&self, file_path: PathBuf) {
        let mut progress = self
            .progress
            .lock()
            .expect("download progress lock poisoned");
        if self.cancel.load(Ordering::SeqCst) {
            Self::mark_cancelled(&mut progress);
        } else {
            Self::mark_completed(&mut progress, file_path);
        }
    }

    fn mark_completed(progress: &mut DownloadProgress, file_path: PathBuf) {
        progress.state = DownloadState::Completed;
        progress.file_path = Some(file_path);
        progress.error = None;
        progress.download_bps = 0;
        progress.upload_bps = 0;
        progress.peers = None;
    }

    fn mark_cancelled(progress: &mut DownloadProgress) {
        progress.state = DownloadState::Cancelled;
        progress.file_path = None;
        progress.error = None;
        progress.download_bps = 0;
        progress.upload_bps = 0;
        progress.peers = None;
    }

    pub(crate) fn fail(&self, detail: impl AsRef<str>) {
        let mut progress = self
            .progress
            .lock()
            .expect("download progress lock poisoned");
        progress.state = DownloadState::Failed;
        progress.error = Some(bounded_error(detail.as_ref()));
        progress.download_bps = 0;
        progress.upload_bps = 0;
        progress.peers = None;
    }

    pub(crate) fn fail_error(&self, error: &Error) {
        self.fail(error.to_string());
    }

    pub(crate) fn finish_cancelled(&self) {
        let mut progress = self
            .progress
            .lock()
            .expect("download progress lock poisoned");
        Self::mark_cancelled(&mut progress);
    }
}
