use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::embedded::{TorrentDiscoveryConfig, VpnWatch};
use crate::error::{Error, Result};

use super::helpers::await_metadata_cancellable_with_tick;
use super::probe::{add_options, describe_probe, probe_torrent_with_cancel_and_tick};
use super::selection::select_media;
use super::setup::{SetupInput, create_engine_session, create_runtime_and_dir, ensure_disk_space};

pub(crate) struct DownloadSetupOptions<'a> {
    pub(crate) magnet: &'a str,
    pub(crate) output_dir: &'a Path,
    pub(crate) season: Option<u32>,
    pub(crate) episode: Option<u32>,
    pub(crate) file_hint: Option<&'a str>,
    pub(crate) initial_peers: Option<&'a [SocketAddr]>,
    pub(crate) discovery: TorrentDiscoveryConfig,
    pub(crate) download_limit_bps: Option<u32>,
    pub(crate) upload_limit_bps: Option<u32>,
    pub(crate) vpn: &'a VpnWatch,
}

pub(crate) struct DownloadSetup {
    pub(crate) torrent: Arc<librqbit::ManagedTorrent>,
    pub(crate) file_path: PathBuf,
    pub(crate) file_index: u32,
    pub(crate) file_len: u64,
    pub(crate) unselected_paths: Vec<PathBuf>,
    pub(crate) torrent_bytes: Vec<u8>,
}

pub(crate) fn create_download_runtime(
    infohash: &str,
) -> Result<(tokio::runtime::Runtime, tokio::runtime::Handle, PathBuf)> {
    create_runtime_and_dir(infohash)
}

pub(crate) async fn create_download_session(
    setup_dir: &Path,
    discovery: &TorrentDiscoveryConfig,
    magnet: &str,
) -> Result<Arc<librqbit::Session>> {
    create_engine_session(setup_dir, discovery, magnet).await
}

struct AddTorrentRequest<'a, C, I, T> {
    probe: librqbit::ListOnlyResponse,
    chosen_id: usize,
    is_cancelled: &'a C,
    is_interrupted: &'a I,
    on_checking: &'a mut T,
    vpn: &'a VpnWatch,
    last_vpn_recheck: &'a mut Instant,
}

fn vpn_check_due(vpn: &VpnWatch, last_recheck: &mut Instant) -> Result<()> {
    vpn.recheck_due(last_recheck).map_or(Ok(()), Err)
}

pub(crate) async fn prepare_download_with_progress(
    session: &Arc<librqbit::Session>,
    opts: &DownloadSetupOptions<'_>,
    is_cancelled: impl Fn() -> bool,
    is_stopped: impl Fn() -> bool,
    mut on_checking: impl FnMut(u64, u64),
) -> Result<DownloadSetup> {
    let input = SetupInput::new_download(opts);
    let interrupted = || is_cancelled() || is_stopped();
    let mut last_vpn_recheck = Instant::now();
    opts.vpn.recheck()?;
    let probe = probe_torrent_with_cancel_and_tick(session, &input, &interrupted, || {
        vpn_check_due(opts.vpn, &mut last_vpn_recheck)
    })
    .await?;
    opts.vpn.recheck()?;
    let description = describe_probe(&input, &probe)?;
    let media = select_media(&input, description)?;
    ensure_disk_space(&input.setup_dir, &media)?;
    let chosen_id = media.chosen.id;
    let file_index = u32::try_from(chosen_id).map_err(|_| Error::TorrentFailed {
        detail: "selected torrent file index exceeds the supported range".to_string(),
    })?;
    let file_len = media.chosen.len;
    let torrent_bytes = probe.torrent_bytes.to_vec();
    opts.vpn.recheck()?;
    let torrent = add_selected_torrent(
        session,
        &input,
        AddTorrentRequest {
            probe,
            chosen_id,
            is_cancelled: &is_cancelled,
            is_interrupted: &interrupted,
            on_checking: &mut on_checking,
            vpn: opts.vpn,
            last_vpn_recheck: &mut last_vpn_recheck,
        },
    )
    .await?;
    let (file_path, unselected_paths) = torrent
        .with_metadata(|metadata| {
            let file_path = metadata
                .file_infos
                .get(chosen_id)
                .map(|info| input.setup_dir.join(&info.relative_filename));
            let unselected_paths = metadata
                .file_infos
                .iter()
                .enumerate()
                .filter(|(id, info)| *id != chosen_id && !info.attrs.padding)
                .map(|(_, info)| input.setup_dir.join(&info.relative_filename))
                .collect::<Vec<_>>();
            (file_path, unselected_paths)
        })
        .map_err(|error| Error::TorrentFailed {
            detail: format!("could not read torrent metadata: {error:#}"),
        })?;
    let file_path = file_path.ok_or_else(|| Error::TorrentFailed {
        detail: "selected torrent file is missing from metadata".to_string(),
    })?;
    opts.vpn.recheck()?;
    Ok(DownloadSetup {
        torrent,
        file_path,
        file_index,
        file_len,
        unselected_paths,
        torrent_bytes,
    })
}

async fn add_selected_torrent<C, I, T>(
    session: &Arc<librqbit::Session>,
    input: &SetupInput<'_>,
    request: AddTorrentRequest<'_, C, I, T>,
) -> Result<Arc<librqbit::ManagedTorrent>>
where
    C: Fn() -> bool,
    I: Fn() -> bool,
    T: FnMut(u64, u64),
{
    let AddTorrentRequest {
        probe,
        chosen_id,
        is_cancelled,
        is_interrupted,
        on_checking,
        vpn,
        last_vpn_recheck,
    } = request;
    let mut options = add_options(input);
    options.only_files = Some(vec![chosen_id]);
    // Live limits are applied on the session so they can change while the
    // transfer runs; per-torrent limits are fixed when the torrent is added.
    options.ratelimits = librqbit::limits::LimitsConfig::default();
    let added = await_metadata_cancellable_with_tick(
        input.metadata_deadline,
        session.add_torrent(
            librqbit::AddTorrent::from_bytes(probe.torrent_bytes),
            Some(options),
        ),
        |e| Error::TorrentFailed {
            detail: format!("could not add torrent: {e:#}"),
        },
        is_interrupted,
        || vpn_check_due(vpn, last_vpn_recheck),
    )
    .await?;
    let torrent = added.into_handle().ok_or_else(|| Error::TorrentFailed {
        detail: "torrent was not added as a managed torrent".to_string(),
    })?;
    vpn.recheck()?;
    #[cfg(test)]
    if let Some(hook) = test_hook::take(&input.setup_dir) {
        hook();
    }
    vpn.recheck()?;
    if let Err(error) = await_metadata_cancellable_with_tick(
        input.metadata_deadline,
        torrent.wait_until_initialized(),
        |e| Error::TorrentFailed {
            detail: format!("torrent metadata failed: {e:#}"),
        },
        is_interrupted,
        || {
            vpn_check_due(vpn, last_vpn_recheck)?;
            let stats = torrent.stats();
            on_checking(stats.progress_bytes, stats.total_bytes);
            Ok(())
        },
    )
    .await
    {
        if is_cancelled() {
            let _ = session
                .delete(
                    librqbit::api::TorrentIdOrHash::Hash(torrent.info_hash()),
                    true,
                )
                .await;
        }
        return Err(error);
    }
    Ok(torrent)
}

#[cfg(test)]
pub(crate) mod test_hook {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};

    type Hook = Box<dyn FnOnce() + Send + 'static>;

    static AFTER_ADDED: OnceLock<Mutex<HashMap<PathBuf, Hook>>> = OnceLock::new();

    fn hooks() -> &'static Mutex<HashMap<PathBuf, Hook>> {
        AFTER_ADDED.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub(crate) fn set(setup_dir: &Path, hook: impl FnOnce() + Send + 'static) {
        hooks()
            .lock()
            .expect("test hook lock poisoned")
            .insert(setup_dir.to_path_buf(), Box::new(hook));
    }

    pub(crate) fn take(setup_dir: &Path) -> Option<Hook> {
        hooks()
            .lock()
            .expect("test hook lock poisoned")
            .remove(setup_dir)
    }
}
