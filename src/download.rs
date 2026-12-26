//! Background torrent and yt-dlp link downloads for frontend consumers.

mod link;
mod parse;
#[cfg(test)]
mod tests;
mod torrent;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::Error;

pub use crate::embedded::VpnPolicy;
pub use link::{LinkDownloadHandle, LinkDownloadOptions, start_link_download};
pub use torrent::{TorrentDownloadHandle, TorrentDownloadOptions, start_torrent_download};

/// Lifecycle state of a background download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadState {
    /// Metadata or target information is still being resolved.
    Resolving,
    /// Payload bytes are being transferred.
    Downloading,
    /// The transfer is paused by the caller.
    Paused,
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
    /// Bytes transferred so far.
    pub progress_bytes: u64,
    /// Total bytes expected, when known.
    pub total_bytes: u64,
    /// Current download rate in bytes per second.
    pub download_bps: u64,
    /// Current upload rate in bytes per second.
    pub upload_bps: u64,
    /// Connected peers, when the backend reports them.
    pub peers: Option<usize>,
    /// Selected torrent file index once torrent metadata is resolved.
    pub file_index: Option<u32>,
    /// Expected byte length of the selected file once known.
    pub file_len: Option<u64>,
    /// Final file path once the download completed.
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

pub(crate) struct DownloadShared {
    progress: Mutex<DownloadProgress>,
    cancel: AtomicBool,
    stop: AtomicBool,
    paused: AtomicBool,
}

impl DownloadShared {
    pub(crate) const fn new() -> Self {
        Self {
            progress: Mutex::new(DownloadProgress::resolving()),
            cancel: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            paused: AtomicBool::new(false),
        }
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

    pub(crate) fn request_cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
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

    pub(crate) fn complete(&self, file_path: PathBuf) {
        let mut progress = self
            .progress
            .lock()
            .expect("download progress lock poisoned");
        progress.state = DownloadState::Completed;
        progress.file_path = Some(file_path);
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
        progress.state = DownloadState::Cancelled;
        progress.file_path = None;
        progress.error = None;
        progress.download_bps = 0;
        progress.upload_bps = 0;
        progress.peers = None;
    }
}
