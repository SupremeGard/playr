use std::net::SocketAddr;
use std::sync::Arc;

use crate::embedded::pick::TorrentFile;
use crate::error::{Error, Result};

use super::helpers::await_metadata_cancellable;
use super::selection::TorrentDescription;
use super::setup::{SetupInput, torrent_rate_limits};

pub(super) fn add_options(input: &SetupInput<'_>) -> librqbit::AddTorrentOptions {
    librqbit::AddTorrentOptions {
        output_folder: Some(input.setup_dir.to_string_lossy().into_owned()),
        overwrite: true,
        initial_peers: input.initial_peers.map(<[SocketAddr]>::to_vec),
        ratelimits: torrent_rate_limits(input.download_limit_bps, input.upload_limit_bps),
        ..Default::default()
    }
}

pub(super) async fn probe_torrent(
    session: &Arc<librqbit::Session>,
    input: &SetupInput<'_>,
) -> Result<librqbit::ListOnlyResponse> {
    probe_torrent_with_cancel(session, input, || false).await
}

pub(super) async fn probe_torrent_with_cancel(
    session: &Arc<librqbit::Session>,
    input: &SetupInput<'_>,
    is_cancelled: impl Fn() -> bool,
) -> Result<librqbit::ListOnlyResponse> {
    let response = await_metadata_cancellable(
        input.metadata_deadline,
        session.add_torrent(
            librqbit::AddTorrent::from_url(input.magnet.clone()),
            Some(librqbit::AddTorrentOptions {
                list_only: true,
                ..add_options(input)
            }),
        ),
        |e| Error::TorrentFailed {
            detail: format!("could not add torrent: {e:#}"),
        },
        is_cancelled,
    )
    .await?;
    match response {
        librqbit::AddTorrentResponse::ListOnly(response) => Ok(response),
        librqbit::AddTorrentResponse::Added(..)
        | librqbit::AddTorrentResponse::AlreadyManaged(..) => Err(Error::TorrentFailed {
            detail: "torrent metadata probe did not return a file listing".to_string(),
        }),
    }
}

pub(super) fn describe_probe(
    input: &SetupInput<'_>,
    response: &librqbit::ListOnlyResponse,
) -> Result<TorrentDescription> {
    let files = response
        .info
        .iter_file_details()
        .map_err(|e| Error::TorrentFailed {
            detail: format!("could not list torrent files: {e:#}"),
        })?
        .enumerate()
        .map(|(id, details)| {
            let name = details
                .filename
                .to_pathbuf()
                .map_err(|e| Error::TorrentFailed {
                    detail: format!("could not read torrent file name: {e:#}"),
                })?
                .to_string_lossy()
                .into_owned();
            Ok(TorrentFile {
                id,
                name,
                len: details.len,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let internal_name = response
        .info
        .name
        .as_ref()
        .and_then(|name| std::str::from_utf8(name.as_ref()).ok())
        .map(str::to_owned);
    let mut trackers = librqbit::Magnet::parse(&input.magnet)
        .map_err(|e| Error::TorrentFailed {
            detail: format!("could not read magnet trackers: {e:#}"),
        })?
        .trackers;
    trackers.sort_unstable();
    trackers.dedup();
    Ok(TorrentDescription {
        files,
        internal_name,
        trackers,
    })
}
