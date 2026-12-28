use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[cfg(feature = "embedded-torrent")]
use std::num::NonZeroU32;
#[cfg(feature = "embedded-torrent")]
use std::path::PathBuf;
#[cfg(feature = "embedded-torrent")]
use std::time::{Duration, Instant};

use crate::embedded::{TorrentDiscoveryConfig, VpnPolicy};
use crate::error::{Error, Result};

#[cfg(feature = "embedded-torrent")]
use super::DownloadState;
use super::{DownloadProgress, DownloadShared};

/// Options for downloading a magnet link with the embedded torrent engine.
#[derive(Debug, Clone)]
pub struct TorrentDownloadOptions<'a> {
    /// Dedicated directory that receives the downloaded video.
    pub output_dir: &'a Path,
    /// Season number to prefer when selecting a video file.
    pub season: Option<u32>,
    /// Episode number to prefer when selecting a video file.
    pub episode: Option<u32>,
    /// File-name hint used to select a video file.
    pub file_hint: Option<&'a str>,
    /// Initial peers for explicit local-mode transfers; public sessions add
    /// trackers and DHT discovery instead.
    pub initial_peers: Option<&'a [SocketAddr]>,
    /// Discovery configuration (public trackers/DHT/UPnP or local-only).
    pub discovery: TorrentDiscoveryConfig,
    /// Required VPN interface name.
    pub vpn_iface: Option<&'a str>,
    /// VPN enforcement policy.
    pub vpn_policy: VpnPolicy,
    /// Download rate limit in bytes per second.
    pub download_limit_bps: Option<u32>,
    /// Upload rate limit in bytes per second.
    pub upload_limit_bps: Option<u32>,
}

/// Handle to a background embedded-torrent download.
pub struct TorrentDownloadHandle {
    shared: Arc<DownloadShared>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl TorrentDownloadHandle {
    /// Snapshot the latest download progress.
    #[must_use]
    pub fn progress(&self) -> DownloadProgress {
        self.shared.snapshot()
    }

    /// Pause the torrent transfer.
    pub fn pause(&self) {
        self.shared.set_paused(true);
    }

    #[cfg(all(test, feature = "embedded-torrent"))]
    pub(super) fn request_cancel_for_test(&self) {
        self.shared.request_cancel();
    }

    #[cfg(all(test, feature = "embedded-torrent"))]
    pub(super) fn request_stop_for_test(&self) {
        self.shared.request_stop();
    }

    /// Resume a paused torrent transfer.
    pub fn resume(&self) {
        self.shared.set_paused(false);
    }

    /// Update live download and upload limits; `None` or zero means unlimited.
    pub fn set_limits(&self, download_limit_bps: Option<u32>, upload_limit_bps: Option<u32>) {
        self.shared.set_limits(download_limit_bps, upload_limit_bps);
    }

    /// Keep seeding when the transfer finishes, or stop and mark completed.
    pub fn set_seed_after_complete(&self, keep_seeding: bool) {
        self.shared.set_seed_after_complete(keep_seeding);
    }

    /// Stop seeding a completed transfer while keeping its files.
    pub fn stop_seeding(&self) {
        self.shared.request_stop_seeding();
    }

    /// Stored torrent bytes for this transfer, once metadata was resolved.
    #[must_use]
    pub fn torrent_bytes(&self) -> Option<Vec<u8>> {
        self.shared.torrent_bytes()
    }

    /// Stop the transfer and preserve partial or completed files.
    pub fn stop_preserving_files(&self) {
        self.shared.request_stop();
        self.join_worker();
    }

    /// Cancel the download, remove partial files, and wait for cleanup.
    pub fn cancel(&self) {
        self.shared.request_cancel();
        self.join_worker();
    }

    fn join_worker(&self) {
        let worker = self
            .worker
            .lock()
            .expect("torrent download worker lock poisoned")
            .take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

impl Drop for TorrentDownloadHandle {
    fn drop(&mut self) {
        if let Some(worker) = self
            .worker
            .lock()
            .expect("torrent download worker lock poisoned")
            .take()
        {
            self.shared.request_stop();
            let _ = worker.join();
        }
    }
}

/// Start downloading a magnet link in a background thread.
///
/// # Errors
///
/// Returns [`Error::EmbeddedTorrentDisabled`] when the crate was built without
/// the `embedded-torrent` feature, [`Error::InvalidMagnet`] for an unusable
/// magnet link, [`Error::TorrentVpnDown`] or [`Error::TorrentVpnNotRouted`]
/// when the VPN gate fails, or [`Error::Directory`] when `output_dir` cannot
/// be created.
#[cfg_attr(
    not(feature = "embedded-torrent"),
    expect(
        clippy::missing_const_for_fn,
        reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
    )
)]
pub fn start_torrent_download(
    magnet: &str,
    opts: &TorrentDownloadOptions<'_>,
) -> Result<TorrentDownloadHandle> {
    #[cfg(not(feature = "embedded-torrent"))]
    {
        let _ = (magnet, opts);
        Err(Error::EmbeddedTorrentDisabled)
    }
    #[cfg(feature = "embedded-torrent")]
    {
        let parsed = crate::embedded::parse_magnet(magnet)?;
        crate::embedded::ensure_vpn(opts.vpn_iface, opts.vpn_policy)?;
        std::fs::create_dir_all(opts.output_dir).map_err(|source| Error::Directory {
            path: opts.output_dir.to_path_buf(),
            source,
        })?;
        let worker_name = format!(
            "playr-torrent-download-{}",
            parsed.infohash.get(..8).unwrap_or(parsed.infohash.as_str())
        );
        let params = TorrentWorkerParams {
            magnet: magnet.to_string(),
            infohash: parsed.infohash,
            output_dir: opts.output_dir.to_path_buf(),
            season: opts.season,
            episode: opts.episode,
            file_hint: opts.file_hint.map(ToOwned::to_owned),
            vpn_iface: opts.vpn_iface.map(ToOwned::to_owned),
            vpn_policy: opts.vpn_policy,
            download_limit_bps: opts.download_limit_bps,
            upload_limit_bps: opts.upload_limit_bps,
            initial_peers: opts.initial_peers.map(<[SocketAddr]>::to_vec),
            discovery: opts.discovery.clone(),
        };
        let shared = Arc::new(DownloadShared::new());
        shared.set_limits(opts.download_limit_bps, opts.upload_limit_bps);
        let worker_shared = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name(worker_name)
            .spawn(move || run_worker(&worker_shared, params))
            .map_err(Error::Io)?;
        Ok(TorrentDownloadHandle {
            shared,
            worker: Mutex::new(Some(worker)),
        })
    }
}

#[cfg(feature = "embedded-torrent")]
struct TorrentWorkerParams {
    magnet: String,
    infohash: String,
    output_dir: PathBuf,
    season: Option<u32>,
    episode: Option<u32>,
    file_hint: Option<String>,
    vpn_iface: Option<String>,
    vpn_policy: VpnPolicy,
    download_limit_bps: Option<u32>,
    upload_limit_bps: Option<u32>,
    initial_peers: Option<Vec<SocketAddr>>,
    discovery: TorrentDiscoveryConfig,
}

#[cfg(feature = "embedded-torrent")]
struct TorrentMonitorSpec {
    setup: crate::embedded::DownloadSetup,
    params: TorrentWorkerParams,
}

#[cfg(feature = "embedded-torrent")]
struct TorrentDirs<'a> {
    output_dir: &'a Path,
    session_dir: &'a Path,
}

#[cfg(feature = "embedded-torrent")]
fn run_worker(shared: &DownloadShared, params: TorrentWorkerParams) {
    let (runtime, handle, session_dir) =
        match crate::embedded::create_download_runtime(&params.infohash) {
            Ok(resources) => resources,
            Err(error) => {
                shared.fail_error(&error);
                return;
            }
        };
    let session = match handle.block_on(crate::embedded::create_download_session(
        &session_dir,
        &params.discovery,
        &params.magnet,
    )) {
        Ok(session) => session,
        Err(error) => {
            runtime.shutdown_background();
            let _ = std::fs::remove_dir_all(&session_dir);
            shared.fail_error(&error);
            return;
        }
    };
    apply_session_limits(&session, shared.limit_values());
    let setup = {
        let options = crate::embedded::DownloadSetupOptions {
            magnet: &params.magnet,
            output_dir: &params.output_dir,
            season: params.season,
            episode: params.episode,
            file_hint: params.file_hint.as_deref(),
            initial_peers: params.initial_peers.as_deref(),
            discovery: params.discovery.clone(),
            download_limit_bps: params.download_limit_bps,
            upload_limit_bps: params.upload_limit_bps,
        };
        handle.block_on(crate::embedded::prepare_download_with_progress(
            &session,
            &options,
            || shared.is_cancelled(),
            || shared.is_stopped(),
            |checked, total| shared.update_checking(checked, total),
        ))
    };
    let setup = match setup {
        Ok(setup) => setup,
        Err(error) => {
            stop_and_release(runtime, session, None, &session_dir, false);
            if shared.is_cancelled() {
                let _ = std::fs::create_dir_all(&params.output_dir);
                shared.finish_cancelled();
            } else if shared.is_stopped() {
                shared.mark_stopped();
            } else {
                shared.fail_error(&error);
            }
            return;
        }
    };
    if shared.is_cancelled() {
        cancel_with_torrent(
            shared,
            runtime,
            session,
            setup.torrent,
            &TorrentDirs {
                output_dir: &params.output_dir,
                session_dir: &session_dir,
            },
        );
        return;
    }
    if shared.is_stopped() {
        stop_preserving_data(shared, runtime, session, setup.torrent, &session_dir);
        return;
    }
    shared.store_torrent_bytes(setup.torrent_bytes.clone());
    monitor_torrent(
        shared,
        runtime,
        session,
        TorrentMonitorSpec { setup, params },
        &session_dir,
    );
}

#[cfg(feature = "embedded-torrent")]
fn apply_session_limits(session: &Arc<librqbit::Session>, limits: (u32, u32)) {
    session
        .ratelimits
        .set_download_bps(NonZeroU32::new(limits.0));
    session.ratelimits.set_upload_bps(NonZeroU32::new(limits.1));
}

#[cfg(feature = "embedded-torrent")]
struct RateTracker {
    time: Instant,
    progress: u64,
    uploaded: u64,
}

#[cfg(feature = "embedded-torrent")]
impl RateTracker {
    fn new() -> Self {
        Self {
            time: Instant::now(),
            progress: 0,
            uploaded: 0,
        }
    }

    fn reset_time(&mut self) {
        self.time = Instant::now();
    }

    fn sample(&mut self, stats: &librqbit::TorrentStats, paused: bool) -> (u64, u64) {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.time);
        let (download_bps, upload_bps) = if paused {
            (0, 0)
        } else {
            (
                delta_bps(stats.progress_bytes.saturating_sub(self.progress), elapsed),
                delta_bps(stats.uploaded_bytes.saturating_sub(self.uploaded), elapsed),
            )
        };
        if elapsed >= Duration::from_millis(100) || stats.finished {
            self.time = now;
            self.progress = stats.progress_bytes;
            self.uploaded = stats.uploaded_bytes;
        }
        (download_bps, upload_bps)
    }
}

#[cfg(feature = "embedded-torrent")]
enum TorrentMonitorExit {
    Cancelled,
    Stopped,
    Failed(String),
    Completed,
}

#[cfg(feature = "embedded-torrent")]
struct TorrentMonitorState<'a> {
    shared: &'a DownloadShared,
    params: &'a TorrentWorkerParams,
    file_path: &'a Path,
    file_index: u32,
    file_len: u64,
    unselected_paths: &'a [PathBuf],
    output_dir: &'a Path,
    applied_pause: bool,
    applied_limits: (u32, u32),
    last_vpn: Instant,
    rates: RateTracker,
    completed: bool,
}

#[cfg(feature = "embedded-torrent")]
fn monitor_torrent(
    shared: &DownloadShared,
    runtime: tokio::runtime::Runtime,
    session: Arc<librqbit::Session>,
    spec: TorrentMonitorSpec,
    session_dir: &Path,
) {
    let TorrentMonitorSpec { setup, params } = spec;
    let crate::embedded::DownloadSetup {
        torrent,
        file_path,
        file_index,
        file_len,
        unselected_paths,
        ..
    } = setup;
    let output_dir = params.output_dir.as_path();
    let mut state = TorrentMonitorState {
        shared,
        params: &params,
        file_path: &file_path,
        file_index,
        file_len,
        unselected_paths: &unselected_paths,
        output_dir,
        applied_pause: false,
        applied_limits: shared.limit_values(),
        last_vpn: Instant::now(),
        rates: RateTracker::new(),
        completed: false,
    };
    shared.update_while_active(|progress| {
        progress.state = DownloadState::Downloading;
    });
    let exit = run_torrent_monitor(&mut state, &runtime, &session, &torrent);
    match exit {
        TorrentMonitorExit::Cancelled => {
            if state.completed {
                stop_and_release(runtime, session, Some(torrent), session_dir, false);
                shared.complete(file_path);
            } else {
                cancel_with_torrent(
                    shared,
                    runtime,
                    session,
                    torrent,
                    &TorrentDirs {
                        output_dir,
                        session_dir,
                    },
                );
            }
        }
        TorrentMonitorExit::Stopped => {
            stop_preserving_data(shared, runtime, session, torrent, session_dir);
        }
        TorrentMonitorExit::Failed(detail) => {
            stop_and_release(runtime, session, Some(torrent), session_dir, false);
            shared.fail(detail);
        }
        TorrentMonitorExit::Completed => {
            stop_and_release(runtime, session, Some(torrent), session_dir, false);
            shared.complete(file_path);
        }
    }
}

#[cfg(feature = "embedded-torrent")]
fn run_torrent_monitor(
    state: &mut TorrentMonitorState<'_>,
    runtime: &tokio::runtime::Runtime,
    session: &Arc<librqbit::Session>,
    torrent: &Arc<librqbit::ManagedTorrent>,
) -> TorrentMonitorExit {
    loop {
        if state.shared.is_cancelled() {
            return TorrentMonitorExit::Cancelled;
        }
        if state.shared.is_stopped() {
            return TorrentMonitorExit::Stopped;
        }
        if let Some(error) = recheck_torrent_vpn(state.params, &mut state.last_vpn) {
            return TorrentMonitorExit::Failed(error.to_string());
        }
        let limits = state.shared.limit_values();
        if limits != state.applied_limits {
            apply_session_limits(session, limits);
            state.applied_limits = limits;
        }
        let want_pause = state.shared.pause_requested();
        if want_pause != state.applied_pause {
            if let Err(detail) = pause_transition(runtime, session, torrent, want_pause) {
                return TorrentMonitorExit::Failed(detail);
            }
            state.applied_pause = want_pause;
            state.rates.reset_time();
        }
        let torrent_stats = torrent.stats();
        if let Some(detail) = torrent_state_error(&torrent_stats) {
            return TorrentMonitorExit::Failed(detail);
        }
        if matches!(
            torrent_stats.state,
            librqbit::TorrentStatsState::Initializing { .. }
        ) {
            state.shared.update_checking(
                torrent_stats.progress_bytes,
                torrent_stats.total_bytes.max(state.file_len),
            );
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let finished = torrent_stats.finished;
        update_torrent_progress(state, &torrent_stats);
        if finished {
            if !state.completed {
                if let Err(detail) = verify_completed_file(&torrent_stats, state) {
                    return TorrentMonitorExit::Failed(detail);
                }
                cleanup_unselected_placeholders(state.output_dir, state.unselected_paths);
                state.completed = true;
            }
            if !state.shared.seed_after_complete() || state.shared.stop_seeding_requested() {
                return TorrentMonitorExit::Completed;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(feature = "embedded-torrent")]
fn recheck_torrent_vpn(params: &TorrentWorkerParams, last_vpn: &mut Instant) -> Option<Error> {
    if matches!(params.vpn_policy, VpnPolicy::AllowAbsent)
        || last_vpn.elapsed() < crate::embedded::SERVED_VPN_RECHECK_INTERVAL
    {
        return None;
    }
    *last_vpn = Instant::now();
    crate::embedded::ensure_vpn(params.vpn_iface.as_deref(), params.vpn_policy).err()
}

#[cfg(feature = "embedded-torrent")]
fn torrent_state_error(torrent_stats: &librqbit::TorrentStats) -> Option<String> {
    matches!(torrent_stats.state, librqbit::TorrentStatsState::Error).then(|| {
        let detail = torrent_stats
            .error
            .as_deref()
            .unwrap_or("torrent engine reported an error");
        format!("torrent failed: {detail}")
    })
}

#[cfg(feature = "embedded-torrent")]
fn verify_completed_file(
    torrent_stats: &librqbit::TorrentStats,
    state: &TorrentMonitorState<'_>,
) -> Result<(), String> {
    let reported_have = usize::try_from(state.file_index)
        .ok()
        .and_then(|index| torrent_stats.file_progress.get(index))
        .copied();
    if let Some(detail) = completion_error(state.file_path, state.file_len, reported_have) {
        return Err(format!(
            "torrent completed but the video file failed verification: {detail}"
        ));
    }
    Ok(())
}

#[cfg(feature = "embedded-torrent")]
fn update_torrent_progress(
    state: &mut TorrentMonitorState<'_>,
    torrent_stats: &librqbit::TorrentStats,
) {
    let applied_pause = state.applied_pause;
    let (download_bps, upload_bps) = state.rates.sample(torrent_stats, applied_pause);
    let peers = if applied_pause {
        None
    } else {
        torrent_stats
            .live
            .as_ref()
            .map(|live| usize::try_from(live.snapshot.peer_stats.live).unwrap_or(usize::MAX))
    };
    let total_bytes = if torrent_stats.total_bytes == 0 {
        state.file_len
    } else {
        torrent_stats.total_bytes
    };
    let finished = torrent_stats.finished;
    let download_state = if applied_pause {
        DownloadState::Paused
    } else if finished {
        DownloadState::Seeding
    } else {
        DownloadState::Downloading
    };
    state.shared.update_while_active(|progress| {
        progress.state = download_state;
        progress.progress_bytes = torrent_stats.progress_bytes;
        progress.total_bytes = total_bytes;
        progress.download_bps = if finished { 0 } else { download_bps };
        progress.upload_bps = upload_bps;
        progress.uploaded_bytes = torrent_stats.uploaded_bytes;
        progress.peers = peers;
        progress.file_index = Some(state.file_index);
        progress.file_len = Some(state.file_len);
        progress.file_path = finished.then(|| state.file_path.to_path_buf());
        progress.error = None;
    });
}

#[cfg(feature = "embedded-torrent")]
fn pause_transition(
    runtime: &tokio::runtime::Runtime,
    session: &Arc<librqbit::Session>,
    torrent: &Arc<librqbit::ManagedTorrent>,
    want_pause: bool,
) -> std::result::Result<(), String> {
    if want_pause {
        match runtime.handle().block_on(session.pause(torrent)) {
            Ok(()) => Ok(()),
            Err(_) if torrent.is_paused() => Ok(()),
            Err(error) => Err(format!("could not pause torrent download: {error:#}")),
        }
    } else {
        match runtime.handle().block_on(session.unpause(torrent)) {
            Ok(()) => Ok(()),
            Err(_) if matches!(torrent.stats().state, librqbit::TorrentStatsState::Live) => Ok(()),
            Err(error) => Err(format!("could not resume torrent download: {error:#}")),
        }
    }
}

#[cfg(feature = "embedded-torrent")]
fn delta_bps(delta_bytes: u64, elapsed: Duration) -> u64 {
    if delta_bytes == 0 {
        return 0;
    }
    let nanos = elapsed.as_nanos().max(1);
    let bps = u128::from(delta_bytes).saturating_mul(1_000_000_000) / nanos;
    u64::try_from(bps).unwrap_or(u64::MAX)
}

#[cfg(feature = "embedded-torrent")]
pub(super) fn completion_error(
    path: &Path,
    expected_len: u64,
    reported_have: Option<u64>,
) -> Option<String> {
    if let Some(have) = reported_have
        && have < expected_len
    {
        return Some(format!(
            "torrent reported {have} of {expected_len} bytes for the selected file"
        ));
    }
    if crate::download::verified_file_len(path, Some(expected_len)).is_some() {
        return None;
    }
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Some(format!(
            "expected {expected_len} bytes, found {} bytes",
            metadata.len()
        )),
        Ok(_) => Some("output path is not a regular file".to_string()),
        Err(error) => Some(format!("could not inspect output file: {error}")),
    }
}

#[cfg(feature = "embedded-torrent")]
fn stop_preserving_data(
    shared: &DownloadShared,
    runtime: tokio::runtime::Runtime,
    session: Arc<librqbit::Session>,
    torrent: Arc<librqbit::ManagedTorrent>,
    session_dir: &Path,
) {
    stop_and_release(runtime, session, Some(torrent), session_dir, false);
    shared.mark_stopped();
}

#[cfg(feature = "embedded-torrent")]
fn cancel_with_torrent(
    shared: &DownloadShared,
    runtime: tokio::runtime::Runtime,
    session: Arc<librqbit::Session>,
    torrent: Arc<librqbit::ManagedTorrent>,
    dirs: &TorrentDirs<'_>,
) {
    stop_and_release(runtime, session, Some(torrent), dirs.session_dir, true);
    let _ = std::fs::create_dir_all(dirs.output_dir);
    shared.finish_cancelled();
}

#[cfg(feature = "embedded-torrent")]
fn stop_and_release(
    runtime: tokio::runtime::Runtime,
    session: Arc<librqbit::Session>,
    torrent: Option<Arc<librqbit::ManagedTorrent>>,
    session_dir: &Path,
    delete_files: bool,
) {
    let handle = runtime.handle().clone();
    if delete_files && let Some(torrent) = &torrent {
        let _ = handle.block_on(session.delete(
            librqbit::api::TorrentIdOrHash::Hash(torrent.info_hash()),
            true,
        ));
    }
    crate::embedded::stop_torrent_session(&handle, &session);
    drop(torrent);
    drop(session);
    drop(handle);
    runtime.shutdown_background();
    let _ = std::fs::remove_dir_all(session_dir);
}

#[cfg(feature = "embedded-torrent")]
fn cleanup_unselected_placeholders(output_dir: &Path, paths: &[PathBuf]) {
    for path in paths {
        if !path.is_file() {
            continue;
        }
        if std::fs::remove_file(path).is_err() {
            continue;
        }
        let mut parent = path.parent();
        while let Some(dir) = parent {
            if dir == output_dir || !dir.starts_with(output_dir) {
                break;
            }
            if std::fs::remove_dir(dir).is_err() {
                break;
            }
            parent = dir.parent();
        }
    }
}
