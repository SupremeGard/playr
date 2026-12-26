use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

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

    #[cfg(test)]
    pub(super) fn request_cancel_for_test(&self) {
        self.shared.request_cancel();
    }

    #[cfg(test)]
    pub(super) fn request_stop_for_test(&self) {
        self.shared.request_stop();
    }

    /// Resume a paused torrent transfer.
    pub fn resume(&self) {
        self.shared.set_paused(false);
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
        handle.block_on(crate::embedded::prepare_download(
            &session,
            &options,
            || shared.is_cancelled(),
            || shared.is_stopped(),
        ))
    };
    let setup = match setup {
        Ok(setup) => setup,
        Err(error) => {
            stop_and_release(runtime, session, None, &session_dir, false);
            if shared.is_cancelled() {
                let _ = std::fs::create_dir_all(&params.output_dir);
                shared.finish_cancelled();
            } else if !shared.is_stopped() {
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
        stop_preserving_data(runtime, session, setup.torrent, &session_dir);
        return;
    }
    monitor_torrent(
        shared,
        runtime,
        session,
        TorrentMonitorSpec { setup, params },
        &session_dir,
    );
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
    } = setup;
    let output_dir = params.output_dir;
    let mut applied_pause = false;
    let mut last_vpn = Instant::now();
    let mut rates = RateTracker::new();
    shared.update_while_active(|progress| {
        progress.state = DownloadState::Downloading;
    });
    loop {
        if shared.is_cancelled() {
            cancel_with_torrent(
                shared,
                runtime,
                session,
                torrent,
                &TorrentDirs {
                    output_dir: &output_dir,
                    session_dir,
                },
            );
            return;
        }
        if shared.is_stopped() {
            stop_preserving_data(runtime, session, torrent, session_dir);
            return;
        }
        if !matches!(params.vpn_policy, VpnPolicy::AllowAbsent)
            && last_vpn.elapsed() >= crate::embedded::SERVED_VPN_RECHECK_INTERVAL
        {
            last_vpn = Instant::now();
            if let Err(error) =
                crate::embedded::ensure_vpn(params.vpn_iface.as_deref(), params.vpn_policy)
            {
                stop_and_release(runtime, session, Some(torrent), session_dir, false);
                shared.fail_error(&error);
                return;
            }
        }
        let want_pause = shared.pause_requested();
        if want_pause != applied_pause {
            match pause_transition(&runtime, &session, &torrent, want_pause) {
                Ok(()) => {
                    applied_pause = want_pause;
                    rates.reset_time();
                }
                Err(detail) => {
                    stop_and_release(runtime, session, Some(torrent), session_dir, false);
                    shared.fail(detail);
                    return;
                }
            }
        }
        let stats = torrent.stats();
        if matches!(stats.state, librqbit::TorrentStatsState::Error) {
            let detail = stats
                .error
                .unwrap_or_else(|| "torrent engine reported an error".to_string());
            stop_and_release(runtime, session, Some(torrent), session_dir, false);
            shared.fail(format!("torrent failed: {detail}"));
            return;
        }
        update_torrent_progress(
            shared,
            &stats,
            file_index,
            file_len,
            applied_pause,
            &mut rates,
        );
        if stats.finished {
            let reported_have = usize::try_from(file_index)
                .ok()
                .and_then(|index| stats.file_progress.get(index))
                .copied();
            stop_and_release(runtime, session, Some(torrent), session_dir, false);
            match completion_error(&file_path, file_len, reported_have) {
                None => {
                    cleanup_unselected_placeholders(&output_dir, &unselected_paths);
                    shared.complete(file_path);
                }
                Some(detail) => shared.fail(format!(
                    "torrent completed but the video file failed verification: {detail}"
                )),
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(feature = "embedded-torrent")]
fn update_torrent_progress(
    shared: &DownloadShared,
    stats: &librqbit::TorrentStats,
    file_index: u32,
    file_len: u64,
    applied_pause: bool,
    rates: &mut RateTracker,
) {
    let (download_bps, upload_bps) = rates.sample(stats, applied_pause);
    let peers = if applied_pause {
        None
    } else {
        stats
            .live
            .as_ref()
            .map(|live| usize::try_from(live.snapshot.peer_stats.live).unwrap_or(usize::MAX))
    };
    let total_bytes = if stats.total_bytes == 0 {
        file_len
    } else {
        stats.total_bytes
    };
    let download_state = if applied_pause {
        DownloadState::Paused
    } else {
        DownloadState::Downloading
    };
    shared.update_while_active(|progress| {
        progress.state = download_state;
        progress.progress_bytes = stats.progress_bytes;
        progress.total_bytes = total_bytes;
        progress.download_bps = download_bps;
        progress.upload_bps = upload_bps;
        progress.peers = peers;
        progress.file_index = Some(file_index);
        progress.file_len = Some(file_len);
        progress.file_path = None;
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
    runtime: tokio::runtime::Runtime,
    session: Arc<librqbit::Session>,
    torrent: Arc<librqbit::ManagedTorrent>,
    session_dir: &Path,
) {
    stop_and_release(runtime, session, Some(torrent), session_dir, false);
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
