use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::error::{Error, Result};

use super::helpers::await_metadata_cancellable;
use super::probe::{add_options, describe_probe, probe_torrent_with_cancel};
use super::selection::select_media;
use super::setup::{SetupInput, create_engine_session, create_runtime_and_dir, ensure_disk_space};

pub(crate) struct DownloadSetupOptions<'a> {
    pub(crate) magnet: &'a str,
    pub(crate) output_dir: &'a Path,
    pub(crate) season: Option<u32>,
    pub(crate) episode: Option<u32>,
    pub(crate) file_hint: Option<&'a str>,
    pub(crate) initial_peers: Option<&'a [SocketAddr]>,
    pub(crate) disable_dht: bool,
    pub(crate) download_limit_bps: Option<u32>,
    pub(crate) upload_limit_bps: Option<u32>,
}

pub(crate) struct DownloadSetup {
    pub(crate) torrent: Arc<librqbit::ManagedTorrent>,
    pub(crate) file_path: PathBuf,
    pub(crate) file_len: u64,
    pub(crate) unselected_paths: Vec<PathBuf>,
}

pub(crate) fn create_download_runtime(
    infohash: &str,
) -> Result<(tokio::runtime::Runtime, tokio::runtime::Handle, PathBuf)> {
    create_runtime_and_dir(infohash)
}

pub(crate) async fn create_download_session(
    setup_dir: &Path,
    disable_dht: bool,
) -> Result<Arc<librqbit::Session>> {
    create_engine_session(setup_dir, disable_dht).await
}

pub(crate) async fn prepare_download(
    session: &Arc<librqbit::Session>,
    opts: &DownloadSetupOptions<'_>,
    is_cancelled: impl Fn() -> bool,
) -> Result<DownloadSetup> {
    let input = SetupInput::new_download(opts);
    let probe = probe_torrent_with_cancel(session, &input, &is_cancelled).await?;
    let description = describe_probe(&input, &probe)?;
    let media = select_media(&input, description)?;
    ensure_disk_space(&input.setup_dir, &media)?;
    let chosen_id = media.chosen.id;
    let file_len = media.chosen.len;
    let torrent = add_selected_torrent(session, &input, probe, chosen_id, &is_cancelled).await?;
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
    Ok(DownloadSetup {
        torrent,
        file_path,
        file_len,
        unselected_paths,
    })
}

async fn add_selected_torrent(
    session: &Arc<librqbit::Session>,
    input: &SetupInput<'_>,
    probe: librqbit::ListOnlyResponse,
    chosen_id: usize,
    is_cancelled: &impl Fn() -> bool,
) -> Result<Arc<librqbit::ManagedTorrent>> {
    let mut options = add_options(input);
    options.only_files = Some(vec![chosen_id]);
    let added = await_metadata_cancellable(
        input.metadata_deadline,
        session.add_torrent(
            librqbit::AddTorrent::from_bytes(probe.torrent_bytes),
            Some(options),
        ),
        |e| Error::TorrentFailed {
            detail: format!("could not add torrent: {e:#}"),
        },
        is_cancelled,
    )
    .await?;
    let torrent = added.into_handle().ok_or_else(|| Error::TorrentFailed {
        detail: "torrent was not added as a managed torrent".to_string(),
    })?;
    if let Err(error) = await_metadata_cancellable(
        input.metadata_deadline,
        torrent.wait_until_initialized(),
        |e| Error::TorrentFailed {
            detail: format!("torrent metadata failed: {e:#}"),
        },
        is_cancelled,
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
