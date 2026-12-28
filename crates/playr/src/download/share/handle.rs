use std::path::{Path, PathBuf};

#[cfg(feature = "embedded-torrent")]
use std::net::SocketAddr;
#[cfg(feature = "embedded-torrent")]
use std::num::NonZeroU32;
#[cfg(feature = "embedded-torrent")]
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
#[cfg(feature = "embedded-torrent")]
use std::sync::{Arc, Mutex};
#[cfg(feature = "embedded-torrent")]
use std::thread::JoinHandle;

#[cfg(feature = "embedded-torrent")]
use crate::embedded::{TorrentDiscoveryConfig, VpnPolicy};

#[cfg(feature = "embedded-torrent")]
use super::plan::{format_magnet, verify_source_files};
#[cfg(feature = "embedded-torrent")]
use super::validation::inspect_seedable_torrent;
#[cfg(feature = "embedded-torrent")]
use super::worker::{ShareWorkerParams, run_share_worker};
use super::{ShareError, SharePlan};

#[cfg(feature = "embedded-torrent")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Observable state of an in-place share or seed.
pub enum ShareState {
    /// Pieces are being verified before any announce.
    Checking,
    /// Verified and actively seeding.
    Seeding,
    /// Seeding is paused by the caller.
    Paused,
    /// Sharing failed.
    Failed,
    /// Sharing stopped cleanly.
    Stopped,
}

#[cfg(feature = "embedded-torrent")]
#[derive(Debug, Clone, PartialEq, Eq)]
/// Snapshot of share/seed progress and upload telemetry.
pub struct ShareProgress {
    /// Current share lifecycle state.
    pub state: ShareState,
    /// Total content bytes.
    pub total_bytes: u64,
    /// Bytes verified against piece hashes.
    pub verified_bytes: u64,
    /// Bytes uploaded so far.
    pub uploaded_bytes: u64,
    /// Current upload rate in bytes per second.
    pub upload_bps: u64,
    /// Connected peers, when the engine reports them.
    pub peers: Option<usize>,
    /// Failure detail when the state is [`ShareState::Failed`].
    pub error: Option<String>,
}

#[cfg(feature = "embedded-torrent")]
impl ShareProgress {
    const fn checking(total_bytes: u64, verified_bytes: u64) -> Self {
        Self {
            state: ShareState::Checking,
            total_bytes,
            verified_bytes,
            uploaded_bytes: 0,
            upload_bps: 0,
            peers: None,
            error: None,
        }
    }
}

#[cfg(feature = "embedded-torrent")]
/// Options for starting an in-place share or stored-torrent seed.
#[derive(Debug, Clone)]
pub struct ShareStartOptions<'a> {
    /// Discovery and persistent network-state configuration.
    pub discovery: TorrentDiscoveryConfig,
    /// Required VPN interface name.
    pub vpn_iface: Option<&'a str>,
    /// VPN enforcement policy.
    pub vpn_policy: VpnPolicy,
    /// Initial peers for explicit local transfers.
    pub initial_peers: Option<&'a [SocketAddr]>,
    /// Download rate limit in bytes per second.
    pub download_limit_bps: Option<u32>,
    /// Upload rate limit in bytes per second.
    pub upload_limit_bps: Option<u32>,
}

#[cfg(feature = "embedded-torrent")]
pub(super) struct ShareShared {
    progress: Mutex<ShareProgress>,
    paused: AtomicBool,
    stop: AtomicBool,
    download_limit: AtomicU32,
    upload_limit: AtomicU32,
    listen_addr: Mutex<Option<SocketAddr>>,
}

#[cfg(feature = "embedded-torrent")]
impl ShareShared {
    fn new(total_bytes: u64, options: &ShareStartOptions<'_>) -> Self {
        Self {
            progress: Mutex::new(ShareProgress::checking(total_bytes, 0)),
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            download_limit: AtomicU32::new(options.download_limit_bps.unwrap_or(0)),
            upload_limit: AtomicU32::new(options.upload_limit_bps.unwrap_or(0)),
            listen_addr: Mutex::new(None),
        }
    }

    fn snapshot(&self) -> ShareProgress {
        self.progress
            .lock()
            .expect("share progress lock poisoned")
            .clone()
    }

    pub(super) fn set_progress(&self, progress: ShareProgress) {
        *self.progress.lock().expect("share progress lock poisoned") = progress;
    }

    pub(super) fn set_checking(&self, verified_bytes: u64, total_bytes: u64) {
        let mut progress = self.progress.lock().expect("share progress lock poisoned");
        progress.state = ShareState::Checking;
        progress.total_bytes = total_bytes;
        progress.verified_bytes = verified_bytes.min(total_bytes);
        progress.upload_bps = 0;
        progress.peers = None;
        progress.error = None;
    }

    pub(super) fn set_verified_total(&self, total_bytes: u64) {
        let mut progress = self.progress.lock().expect("share progress lock poisoned");
        progress.total_bytes = total_bytes;
        progress.verified_bytes = total_bytes;
    }

    pub(super) fn fail(&self, detail: impl AsRef<str>) {
        let mut progress = self.progress.lock().expect("share progress lock poisoned");
        progress.state = ShareState::Failed;
        progress.upload_bps = 0;
        progress.peers = None;
        progress.error = Some(detail.as_ref().to_string());
    }

    pub(super) fn mark_stopped(&self) {
        let mut progress = self.progress.lock().expect("share progress lock poisoned");
        if progress.state != ShareState::Failed {
            progress.state = ShareState::Stopped;
        }
        progress.upload_bps = 0;
        progress.peers = None;
    }

    pub(super) fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub(super) fn pause_requested(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub(super) fn limits(&self) -> (Option<NonZeroU32>, Option<NonZeroU32>) {
        let download = NonZeroU32::new(self.download_limit.load(Ordering::SeqCst));
        let upload = NonZeroU32::new(self.upload_limit.load(Ordering::SeqCst));
        (download, upload)
    }

    pub(super) fn set_listen_addr(&self, addr: SocketAddr) {
        *self
            .listen_addr
            .lock()
            .expect("share listen address lock poisoned") = Some(addr);
    }
}

#[cfg(feature = "embedded-torrent")]
/// Handle to an in-place share or stored-torrent seed worker.
pub struct TorrentShareHandle {
    shared: Arc<ShareShared>,
    share_name: String,
    source: PathBuf,
    output_folder: PathBuf,
    info_hash: String,
    magnet: String,
    torrent_bytes: Vec<u8>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

#[cfg(feature = "embedded-torrent")]
impl TorrentShareHandle {
    /// Snapshot the latest share progress and upload telemetry.
    #[must_use]
    pub fn progress(&self) -> ShareProgress {
        self.shared.snapshot()
    }

    /// Torrent display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.share_name
    }

    /// Original shared path (or the seeded output folder for stored torrents).
    #[must_use]
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// Output folder used by the engine for relative paths.
    #[must_use]
    pub fn output_folder(&self) -> &Path {
        &self.output_folder
    }

    /// Lowercase hex v1 infohash.
    #[must_use]
    pub fn info_hash(&self) -> &str {
        &self.info_hash
    }

    /// Magnet link copied by the UI.
    #[must_use]
    pub fn magnet(&self) -> &str {
        &self.magnet
    }

    /// Bencoded `.torrent` bytes for this share.
    #[must_use]
    pub fn torrent_bytes(&self) -> Vec<u8> {
        self.torrent_bytes.clone()
    }

    /// Bound listen address once the session has started.
    ///
    /// # Panics
    ///
    /// Panics only if the internal listen-address lock was poisoned.
    #[must_use]
    pub fn listen_addr(&self) -> Option<SocketAddr> {
        *self
            .shared
            .listen_addr
            .lock()
            .expect("share listen address lock poisoned")
    }

    /// Pause seeding.
    ///
    /// # Panics
    ///
    /// Panics only if the internal progress lock was poisoned.
    pub fn pause(&self) {
        self.shared.paused.store(true, Ordering::SeqCst);
        let mut progress = self
            .shared
            .progress
            .lock()
            .expect("share progress lock poisoned");
        if progress.state == ShareState::Seeding {
            progress.state = ShareState::Paused;
            progress.upload_bps = 0;
        }
    }

    /// Resume paused seeding.
    pub fn resume(&self) {
        self.shared.paused.store(false, Ordering::SeqCst);
    }

    /// Update live rate limits; `None` or zero means unlimited.
    pub fn set_limits(&self, download_limit_bps: Option<u32>, upload_limit_bps: Option<u32>) {
        self.shared.download_limit.store(
            download_limit_bps.filter(|bps| *bps != 0).unwrap_or(0),
            Ordering::SeqCst,
        );
        self.shared.upload_limit.store(
            upload_limit_bps.filter(|bps| *bps != 0).unwrap_or(0),
            Ordering::SeqCst,
        );
    }

    /// Stop seeding, preserve source files, and join the worker.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.join_worker();
    }

    fn join_worker(&self) {
        let worker = self
            .worker
            .lock()
            .expect("share worker lock poisoned")
            .take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

#[cfg(feature = "embedded-torrent")]
impl Drop for TorrentShareHandle {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.join_worker();
    }
}

#[cfg(feature = "embedded-torrent")]
fn start_share_worker(
    params: ShareWorkerParams,
    shared: Arc<ShareShared>,
) -> Result<TorrentShareHandle, ShareError> {
    crate::embedded::ensure_vpn(params.vpn_iface.as_deref(), params.vpn_policy)
        .map_err(|error| ShareError::Engine(format!("VPN gate failed: {error}")))?;
    let worker_name = format!(
        "playr-torrent-share-{}",
        params
            .info_hash
            .get(..8)
            .unwrap_or(params.info_hash.as_str())
    );
    let output_folder = params.output_folder.clone();
    let handle = TorrentShareHandle {
        shared,
        share_name: params.name.clone(),
        source: params.source.clone(),
        output_folder: params.output_folder.clone(),
        info_hash: params.info_hash.clone(),
        magnet: params.magnet.clone(),
        torrent_bytes: params.torrent_bytes.clone(),
        worker: Mutex::new(None),
    };
    let worker_shared = Arc::clone(&handle.shared);
    let worker = std::thread::Builder::new()
        .name(worker_name)
        .spawn(move || run_share_worker(&worker_shared, &params))
        .map_err(|source| ShareError::Inspect {
            path: output_folder,
            source,
        })?;
    *handle.worker.lock().expect("share worker lock poisoned") = Some(worker);
    Ok(handle)
}

#[cfg(feature = "embedded-torrent")]
/// Start seeding an already-planned source in place.
///
/// # Errors
///
/// Returns a [`ShareError`] for VPN refusal, invalid source layout, or worker
/// startup failures. Engine failures surface through [`TorrentShareHandle::progress`].
pub fn start_share(
    plan: &SharePlan,
    options: &ShareStartOptions<'_>,
) -> Result<TorrentShareHandle, ShareError> {
    verify_source_files(
        &plan.source,
        plan.single_file,
        &plan
            .files
            .iter()
            .map(|file| (file.source_path.clone(), file.length))
            .collect::<Vec<_>>(),
    )?;
    let expected_files = plan
        .files
        .iter()
        .map(|file| (file.source_path.clone(), file.length))
        .collect();
    let shared = Arc::new(ShareShared::new(plan.total_length, options));
    let params = ShareWorkerParams {
        name: plan.name.clone(),
        source: plan.source.clone(),
        info_hash: plan.info_hash.clone(),
        magnet: plan.magnet.clone(),
        output_folder: plan.output_folder.clone(),
        expected_files,
        total_bytes: plan.total_length,
        torrent_bytes: plan.torrent_bytes.clone(),
        discovery: options.discovery.clone(),
        vpn_iface: options.vpn_iface.map(ToOwned::to_owned),
        vpn_policy: options.vpn_policy,
        initial_peers: options
            .initial_peers
            .map_or_else(Vec::new, <[SocketAddr]>::to_vec),
    };
    start_share_worker(params, shared)
}

#[cfg(feature = "embedded-torrent")]
/// Seed an existing folder from stored `.torrent` bytes (completed downloads).
///
/// # Errors
///
/// Returns a [`ShareError`] for invalid torrent bytes, a missing/non-directory
/// output folder, VPN refusal, or worker startup failures.
pub fn start_torrent_seed(
    torrent_bytes: &[u8],
    output_folder: &Path,
    options: &ShareStartOptions<'_>,
) -> Result<TorrentShareHandle, ShareError> {
    let summary = inspect_seedable_torrent(torrent_bytes, output_folder)?;
    let expected_files = summary
        .files
        .iter()
        .map(|file| {
            let mut path = output_folder.to_path_buf();
            for component in file.relative_path.split('/') {
                path.push(component);
            }
            (path, file.length)
        })
        .collect::<Vec<_>>();
    let magnet = format_magnet(&summary.name, &summary.info_hash, &[]);
    let shared = Arc::new(ShareShared::new(summary.total_length, options));
    let params = ShareWorkerParams {
        name: summary.name.clone(),
        source: output_folder.to_path_buf(),
        info_hash: summary.info_hash.clone(),
        magnet: magnet.clone(),
        output_folder: output_folder.to_path_buf(),
        expected_files,
        total_bytes: summary.total_length,
        torrent_bytes: torrent_bytes.to_vec(),
        discovery: options.discovery.clone(),
        vpn_iface: options.vpn_iface.map(ToOwned::to_owned),
        vpn_policy: options.vpn_policy,
        initial_peers: options
            .initial_peers
            .map_or_else(Vec::new, <[SocketAddr]>::to_vec),
    };
    start_share_worker(params, shared)
}

#[cfg(not(feature = "embedded-torrent"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Observable state of an in-place share or seed.
pub enum ShareState {
    /// Pieces are being verified before any announce.
    Checking,
    /// Verified and actively seeding.
    Seeding,
    /// Seeding is paused by the caller.
    Paused,
    /// Sharing failed.
    Failed,
    /// Sharing stopped cleanly.
    Stopped,
}

#[cfg(not(feature = "embedded-torrent"))]
#[derive(Debug, Clone, PartialEq, Eq)]
/// Snapshot of share/seed progress and upload telemetry.
pub struct ShareProgress {
    /// Current share lifecycle state.
    pub state: ShareState,
    /// Total content bytes.
    pub total_bytes: u64,
    /// Bytes verified against piece hashes.
    pub verified_bytes: u64,
    /// Bytes uploaded so far.
    pub uploaded_bytes: u64,
    /// Current upload rate in bytes per second.
    pub upload_bps: u64,
    /// Connected peers, when the engine reports them.
    pub peers: Option<usize>,
    /// Failure detail when the state is [`ShareState::Failed`].
    pub error: Option<String>,
}

#[cfg(not(feature = "embedded-torrent"))]
/// Options for starting an in-place share or stored-torrent seed.
#[derive(Debug, Clone)]
pub struct ShareStartOptions<'a> {
    /// Discovery and persistent network-state configuration.
    pub discovery: crate::embedded::TorrentDiscoveryConfig,
    /// Required VPN interface name.
    pub vpn_iface: Option<&'a str>,
    /// VPN enforcement policy.
    pub vpn_policy: crate::embedded::VpnPolicy,
    /// Initial peers for explicit local transfers (ignored without the engine).
    pub initial_peers: Option<&'a [std::net::SocketAddr]>,
    /// Download rate limit in bytes per second.
    pub download_limit_bps: Option<u32>,
    /// Upload rate limit in bytes per second.
    pub upload_limit_bps: Option<u32>,
}

#[cfg(not(feature = "embedded-torrent"))]
/// Handle stub for builds without the embedded torrent engine.
#[derive(Debug)]
pub struct TorrentShareHandle {
    share_name: String,
    source: PathBuf,
    output_folder: PathBuf,
    info_hash: String,
    magnet: String,
    torrent_bytes: Vec<u8>,
}

#[cfg(not(feature = "embedded-torrent"))]
impl TorrentShareHandle {
    /// Snapshot the latest share progress and upload telemetry.
    #[must_use]
    pub fn progress(&self) -> ShareProgress {
        ShareProgress {
            state: ShareState::Failed,
            total_bytes: 0,
            verified_bytes: 0,
            uploaded_bytes: 0,
            upload_bps: 0,
            peers: None,
            error: Some("embedded torrent engine is unavailable".to_string()),
        }
    }

    /// Torrent display name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.share_name
    }

    /// Original shared path.
    #[must_use]
    pub fn source(&self) -> &Path {
        &self.source
    }

    /// Output folder used by the engine for relative paths.
    #[must_use]
    pub fn output_folder(&self) -> &Path {
        &self.output_folder
    }

    /// Lowercase hex v1 infohash.
    #[must_use]
    pub fn info_hash(&self) -> &str {
        &self.info_hash
    }

    /// Magnet link copied by the UI.
    #[must_use]
    pub fn magnet(&self) -> &str {
        &self.magnet
    }

    /// Bencoded `.torrent` bytes for this share.
    #[must_use]
    pub fn torrent_bytes(&self) -> Vec<u8> {
        self.torrent_bytes.clone()
    }

    /// Bound listen address once the session has started.
    #[must_use]
    pub const fn listen_addr(&self) -> Option<std::net::SocketAddr> {
        None
    }

    /// Pause seeding.
    pub const fn pause(&self) {}

    /// Resume paused seeding.
    pub const fn resume(&self) {}

    /// Update live rate limits; `None` or zero means unlimited.
    pub const fn set_limits(
        &self,
        _download_limit_bps: Option<u32>,
        _upload_limit_bps: Option<u32>,
    ) {
    }

    /// Stop seeding, preserve source files, and join the worker.
    pub const fn stop(&self) {}
}

#[cfg(not(feature = "embedded-torrent"))]
/// Start seeding an already-planned source in place.
///
/// # Errors
///
/// Always returns [`ShareError::EngineDisabled`] in builds without the engine.
pub const fn start_share(
    _plan: &SharePlan,
    _options: &ShareStartOptions<'_>,
) -> Result<TorrentShareHandle, ShareError> {
    Err(ShareError::EngineDisabled)
}

#[cfg(not(feature = "embedded-torrent"))]
/// Seed an existing folder from stored `.torrent` bytes.
///
/// # Errors
///
/// Always returns [`ShareError::EngineDisabled`] in builds without the engine.
pub const fn start_torrent_seed(
    _torrent_bytes: &[u8],
    _output_folder: &Path,
    _options: &ShareStartOptions<'_>,
) -> Result<TorrentShareHandle, ShareError> {
    Err(ShareError::EngineDisabled)
}
