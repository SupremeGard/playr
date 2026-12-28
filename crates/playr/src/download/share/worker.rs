//! Background seeding worker and upload telemetry sampling.

use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::download::delta_bps;
use crate::embedded::{TorrentDiscoveryConfig, VpnPolicy, VpnWatch};

use super::handle::{ShareProgress, ShareShared, ShareState};

pub(super) struct ShareWorkerParams {
    pub(super) name: String,
    pub(super) source: PathBuf,
    pub(super) info_hash: String,
    pub(super) magnet: String,
    pub(super) output_folder: PathBuf,
    pub(super) expected_files: Vec<(PathBuf, u64)>,
    pub(super) total_bytes: u64,
    pub(super) torrent_bytes: Vec<u8>,
    pub(super) discovery: TorrentDiscoveryConfig,
    pub(super) initial_peers: Vec<SocketAddr>,
    pub(super) vpn_iface: Option<String>,
    pub(super) vpn_policy: VpnPolicy,
}

struct ShareRuntime {
    runtime: tokio::runtime::Runtime,
    handle: tokio::runtime::Handle,
    session_dir: PathBuf,
}

struct ShareSession {
    runtime: ShareRuntime,
    session: Arc<librqbit::Session>,
}

struct ShareVpnGate {
    vpn: VpnWatch,
    last_recheck: Instant,
}

impl ShareVpnGate {
    fn new(vpn: VpnWatch) -> Self {
        Self {
            vpn,
            last_recheck: Instant::now(),
        }
    }

    fn recheck_due(&mut self) -> Option<String> {
        if self.last_recheck.elapsed() < crate::embedded::SERVED_VPN_RECHECK_INTERVAL {
            return None;
        }
        self.last_recheck = Instant::now();
        self.vpn
            .recheck()
            .err()
            .map(|error| format!("VPN gate failed: {error}"))
    }
}

struct ShareRateTracker {
    time: Instant,
    uploaded: u64,
}

impl ShareRateTracker {
    fn new() -> Self {
        Self {
            time: Instant::now(),
            uploaded: 0,
        }
    }

    fn reset_time(&mut self) {
        self.time = Instant::now();
    }

    fn sample(&mut self, uploaded: u64, paused: bool) -> u64 {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.time);
        let rate = if paused {
            0
        } else {
            let delta = uploaded.saturating_sub(self.uploaded);
            delta_bps(delta, elapsed)
        };
        if elapsed >= Duration::from_millis(100) {
            self.time = now;
            self.uploaded = uploaded;
        }
        rate
    }
}

fn apply_session_limits(
    session: &Arc<librqbit::Session>,
    limits: (Option<NonZeroU32>, Option<NonZeroU32>),
) {
    session.ratelimits.set_download_bps(limits.0);
    session.ratelimits.set_upload_bps(limits.1);
}

fn fail_and_cleanup(
    shared: &ShareShared,
    session_state: ShareSession,
    torrent: Option<Arc<librqbit::ManagedTorrent>>,
    detail: impl AsRef<str>,
) {
    let ShareSession { runtime, session } = session_state;
    let ShareRuntime {
        runtime,
        handle,
        session_dir,
    } = runtime;
    let detail = detail.as_ref();
    tracing::debug!(detail, "share worker failed");
    shared.fail(detail);
    crate::embedded::stop_torrent_session(&handle, &session);
    drop(torrent);
    drop(session);
    drop(handle);
    runtime.shutdown_background();
    if let Err(error) = std::fs::remove_dir_all(&session_dir) {
        tracing::debug!(path = %session_dir.display(), %error, "could not remove share session dir");
    }
}

fn stop_share_worker(
    shared: &ShareShared,
    session_state: ShareSession,
    torrent: Option<Arc<librqbit::ManagedTorrent>>,
) {
    let ShareSession { runtime, session } = session_state;
    let ShareRuntime {
        runtime,
        handle,
        session_dir,
    } = runtime;
    crate::embedded::stop_torrent_session(&handle, &session);
    drop(torrent);
    drop(session);
    drop(handle);
    runtime.shutdown_background();
    if let Err(error) = std::fs::remove_dir_all(&session_dir) {
        tracing::debug!(path = %session_dir.display(), %error, "could not remove share session dir");
    }
    shared.mark_stopped();
}

fn fail_before_session(shared: &ShareShared, runtime_state: ShareRuntime, detail: impl AsRef<str>) {
    let ShareRuntime {
        runtime,
        handle,
        session_dir,
    } = runtime_state;
    let detail = detail.as_ref();
    tracing::debug!(detail, "share worker failed before session start");
    shared.fail(detail);
    drop(handle);
    runtime.shutdown_background();
    if let Err(error) = std::fs::remove_dir_all(&session_dir) {
        tracing::debug!(path = %session_dir.display(), %error, "could not remove share session dir");
    }
}

fn create_share_runtime(shared: &ShareShared, params: &ShareWorkerParams) -> Option<ShareRuntime> {
    match crate::embedded::create_download_runtime(&params.info_hash) {
        Ok((runtime, handle, session_dir)) => Some(ShareRuntime {
            runtime,
            handle,
            session_dir,
        }),
        Err(error) => {
            shared.fail(error.to_string());
            None
        }
    }
}

fn verify_share_sources(expected_files: &[(PathBuf, u64)]) -> Result<(), String> {
    for (path, expected_len) in expected_files {
        let metadata = std::fs::symlink_metadata(path)
            .map_err(|error| format!("could not inspect source {}: {error}", path.display()))?;
        if metadata.file_type().is_symlink() {
            return Err(format!("refusing to seed symbolic link {}", path.display()));
        }
        if !metadata.is_file() || metadata.len() != *expected_len {
            return Err(format!(
                "source file changed before seeding: {}",
                path.display()
            ));
        }
    }
    Ok(())
}

fn create_share_session(
    shared: &ShareShared,
    runtime_state: ShareRuntime,
    params: &ShareWorkerParams,
) -> Option<ShareSession> {
    let session = runtime_state
        .handle
        .block_on(crate::embedded::create_download_session(
            &runtime_state.session_dir,
            &params.discovery,
            &params.magnet,
        ));
    match session {
        Ok(session) => Some(ShareSession {
            runtime: runtime_state,
            session,
        }),
        Err(error) => {
            fail_before_session(shared, runtime_state, error.to_string());
            None
        }
    }
}

fn add_share_torrent(
    shared: &ShareShared,
    session_state: ShareSession,
    params: &ShareWorkerParams,
) -> Option<(ShareSession, Arc<librqbit::ManagedTorrent>)> {
    use librqbit::{AddTorrent, AddTorrentOptions};

    if let Some(addr) = session_state.session.listen_addr() {
        shared.set_listen_addr(addr);
    }
    apply_session_limits(&session_state.session, shared.limits());
    let initial_peers =
        crate::embedded::filter_initial_peers(params.discovery.mode(), &params.initial_peers);
    let options = AddTorrentOptions {
        paused: true,
        overwrite: true,
        output_folder: Some(params.output_folder.to_string_lossy().into_owned()),
        initial_peers: (!initial_peers.is_empty()).then_some(initial_peers),
        ..Default::default()
    };
    let added = session_state
        .runtime
        .handle
        .block_on(session_state.session.add_torrent(
            AddTorrent::from_bytes(params.torrent_bytes.clone()),
            Some(options),
        ));
    let torrent = match added {
        Ok(response) => {
            let Some(torrent) = response.into_handle() else {
                fail_and_cleanup(
                    shared,
                    session_state,
                    None,
                    "torrent engine did not return a managed torrent",
                );
                return None;
            };
            torrent
        }
        Err(error) => {
            fail_and_cleanup(
                shared,
                session_state,
                None,
                format!("could not add share torrent: {error:#}"),
            );
            return None;
        }
    };
    Some((session_state, torrent))
}

#[derive(Clone, Copy)]
struct VerifiedShare {
    total: u64,
    applied_pause: bool,
}

enum VerifyOutcome {
    Verified(VerifiedShare),
    Stopped,
    Failed(String),
}

fn verify_share_torrent(
    shared: &ShareShared,
    session_state: &ShareSession,
    torrent: &Arc<librqbit::ManagedTorrent>,
    params: &ShareWorkerParams,
    vpn: &mut ShareVpnGate,
) -> VerifyOutcome {
    loop {
        if shared.is_stopped() {
            return VerifyOutcome::Stopped;
        }
        if let Some(detail) = vpn.recheck_due() {
            return VerifyOutcome::Failed(detail);
        }
        let stats = torrent.stats();
        match stats.state {
            librqbit::TorrentStatsState::Initializing { .. } => {
                let total = if stats.total_bytes == 0 {
                    params.total_bytes
                } else {
                    stats.total_bytes
                };
                shared.set_checking(stats.progress_bytes, total);
                std::thread::sleep(Duration::from_millis(25));
            }
            librqbit::TorrentStatsState::Error => {
                let detail = stats
                    .error
                    .unwrap_or_else(|| "torrent engine reported an error".to_string());
                return VerifyOutcome::Failed(format!("verification failed: {detail}"));
            }
            librqbit::TorrentStatsState::Paused | librqbit::TorrentStatsState::Live => break,
        }
    }
    let stats = torrent.stats();
    let total = stats.total_bytes.max(params.total_bytes);
    let verified = stats.progress_bytes;
    if total == 0 || verified < total || !stats.finished {
        return VerifyOutcome::Failed(format!(
            "source contents did not verify ({verified} of {total} bytes); refusing to announce"
        ));
    }
    shared.set_verified_total(total);
    let applied_pause = shared.pause_requested();
    if !applied_pause
        && let Err(error) = session_state
            .runtime
            .handle
            .block_on(session_state.session.unpause(torrent))
        && !matches!(torrent.stats().state, librqbit::TorrentStatsState::Live)
    {
        return VerifyOutcome::Failed(format!("could not start seeding: {error:#}"));
    }
    VerifyOutcome::Verified(VerifiedShare {
        total,
        applied_pause,
    })
}

fn run_seeding_loop(
    shared: &ShareShared,
    session_state: &ShareSession,
    torrent: &Arc<librqbit::ManagedTorrent>,
    verified: VerifiedShare,
    vpn: &mut ShareVpnGate,
) -> Result<(), String> {
    let VerifiedShare {
        total,
        mut applied_pause,
    } = verified;
    let mut applied_limits = shared.limits();
    let mut rates = ShareRateTracker::new();
    loop {
        if shared.is_stopped() {
            break;
        }
        if let Some(detail) = vpn.recheck_due() {
            return Err(detail);
        }
        let want_pause = shared.pause_requested();
        if want_pause != applied_pause {
            let transition = if want_pause {
                session_state
                    .runtime
                    .handle
                    .block_on(session_state.session.pause(torrent))
            } else {
                session_state
                    .runtime
                    .handle
                    .block_on(session_state.session.unpause(torrent))
            };
            match transition {
                Ok(()) => {
                    applied_pause = want_pause;
                    rates.reset_time();
                }
                Err(error) => {
                    let already_ok = if want_pause {
                        matches!(torrent.stats().state, librqbit::TorrentStatsState::Paused)
                    } else {
                        matches!(torrent.stats().state, librqbit::TorrentStatsState::Live)
                    };
                    if !already_ok {
                        return Err(format!("could not change seeding pause state: {error:#}"));
                    }
                    applied_pause = want_pause;
                    rates.reset_time();
                }
            }
        }
        let limits = shared.limits();
        if limits != applied_limits {
            apply_session_limits(&session_state.session, limits);
            applied_limits = limits;
        }
        let stats = torrent.stats();
        if matches!(stats.state, librqbit::TorrentStatsState::Error) {
            let detail = stats
                .error
                .unwrap_or_else(|| "torrent engine reported an error".to_string());
            return Err(format!("seeding failed: {detail}"));
        }
        let upload_bps = rates.sample(stats.uploaded_bytes, applied_pause);
        let peers = if applied_pause {
            None
        } else {
            stats
                .live
                .as_ref()
                .map(|live| usize::try_from(live.snapshot.peer_stats.live).unwrap_or(usize::MAX))
        };
        shared.set_progress(ShareProgress {
            state: if applied_pause {
                ShareState::Paused
            } else {
                ShareState::Seeding
            },
            total_bytes: total,
            verified_bytes: total,
            uploaded_bytes: stats.uploaded_bytes,
            upload_bps,
            peers,
            error: None,
        });
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

pub(super) fn run_share_worker(shared: &ShareShared, params: &ShareWorkerParams) {
    let mut vpn = ShareVpnGate::new(VpnWatch::new(
        params.vpn_iface.as_deref(),
        params.vpn_policy,
    ));
    let Some(runtime) = create_share_runtime(shared, params) else {
        return;
    };
    if let Err(detail) = verify_share_sources(&params.expected_files) {
        fail_before_session(shared, runtime, detail);
        return;
    }
    let Some(session_state) = create_share_session(shared, runtime, params) else {
        return;
    };
    let Some((session_state, torrent)) = add_share_torrent(shared, session_state, params) else {
        return;
    };
    let verified = match verify_share_torrent(shared, &session_state, &torrent, params, &mut vpn) {
        VerifyOutcome::Verified(verified) => verified,
        VerifyOutcome::Stopped => {
            stop_share_worker(shared, session_state, Some(torrent));
            return;
        }
        VerifyOutcome::Failed(detail) => {
            fail_and_cleanup(shared, session_state, Some(torrent), detail);
            return;
        }
    };
    if let Err(detail) = run_seeding_loop(shared, &session_state, &torrent, verified, &mut vpn) {
        fail_and_cleanup(shared, session_state, Some(torrent), detail);
        return;
    }
    stop_share_worker(shared, session_state, Some(torrent));
}
