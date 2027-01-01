use std::sync::Arc;

use crate::embedded::pick::TorrentFile;
use crate::error::{Error, Result};

use crate::embedded::{effective_trackers, filter_initial_peers};

use super::helpers::await_metadata_cancellable_with_tick;
use super::selection::TorrentDescription;
use super::setup::{SetupInput, torrent_rate_limits};

pub(super) fn add_options(input: &SetupInput<'_>) -> librqbit::AddTorrentOptions {
    let mode = input.discovery.mode();
    let trackers = effective_trackers(mode, &input.magnet);
    let initial_peers = filter_initial_peers(mode, input.initial_peers.unwrap_or(&[]));
    librqbit::AddTorrentOptions {
        output_folder: Some(input.setup_dir.to_string_lossy().into_owned()),
        overwrite: true,
        initial_peers: (!initial_peers.is_empty()).then_some(initial_peers),
        ratelimits: torrent_rate_limits(input.download_limit_bps, input.upload_limit_bps),
        trackers: (!trackers.is_empty()).then_some(trackers),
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
    probe_torrent_with_cancel_and_tick(session, input, is_cancelled, || Ok(())).await
}

pub(super) async fn probe_torrent_with_cancel_and_tick(
    session: &Arc<librqbit::Session>,
    input: &SetupInput<'_>,
    is_cancelled: impl Fn() -> bool,
    on_tick: impl FnMut() -> Result<()>,
) -> Result<librqbit::ListOnlyResponse> {
    let response = await_metadata_cancellable_with_tick(
        input.metadata_deadline,
        session.add_torrent(
            librqbit::AddTorrent::from_url(input.probe_magnet.clone()),
            Some(librqbit::AddTorrentOptions {
                list_only: true,
                ..add_options(input)
            }),
        ),
        |e| Error::TorrentFailed {
            detail: format!("could not add torrent: {e:#}"),
        },
        is_cancelled,
        on_tick,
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
        .enumerate()
        .map(|(id, details)| TorrentFile {
            id,
            name: details.filename.to_pathbuf().to_string_lossy().into_owned(),
            len: details.len,
        })
        .collect::<Vec<_>>();
    let internal_name = response.info.name().map(std::borrow::Cow::into_owned);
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
