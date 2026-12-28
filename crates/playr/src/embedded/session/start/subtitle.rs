use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tracing::debug;

use crate::embedded::pick::TorrentFile;
use crate::embedded::range::CHUNK_BYTES;
use crate::embedded::subtitle;

use super::super::{MAX_SUBTITLE_BYTES, SUBTITLE_TIMEOUT_SECS};

pub(super) async fn fetch_chosen_subtitle(
    torrent: Arc<librqbit::ManagedTorrent>,
    subtitle: Option<TorrentFile>,
    setup_dir: &Path,
) -> (Option<PathBuf>, Option<String>) {
    let Some(subtitle) = subtitle else {
        return (None, None);
    };
    debug!(file = %subtitle.name, bytes = subtitle.len, "torrent subtitle chosen");
    match tokio::time::timeout(
        Duration::from_secs(SUBTITLE_TIMEOUT_SECS),
        download_subtitle(torrent, &subtitle, setup_dir),
    )
    .await
    {
        Ok(Some(path)) => (Some(path), None),
        Ok(None) => (
            None,
            Some(format!(
                "subtitle {} could not be downloaded; playing without it",
                subtitle.name
            )),
        ),
        Err(_) => {
            debug!(file = %subtitle.name, secs = SUBTITLE_TIMEOUT_SECS, "subtitle download timed out; playing without it");
            (
                None,
                Some(format!(
                    "subtitle {} timed out after {SUBTITLE_TIMEOUT_SECS}s; playing without it",
                    subtitle.name
                )),
            )
        }
    }
}

async fn download_subtitle(
    torrent: std::sync::Arc<librqbit::ManagedTorrent>,
    subtitle: &TorrentFile,
    dir: &std::path::Path,
) -> Option<PathBuf> {
    use tokio::io::AsyncReadExt as _;

    if subtitle.len > MAX_SUBTITLE_BYTES {
        debug!(
            file = %subtitle.name,
            bytes = subtitle.len,
            cap = MAX_SUBTITLE_BYTES,
            "subtitle exceeds size cap; playing without it"
        );
        return None;
    }
    let mut stream = match torrent.stream(subtitle.id).await {
        Ok(stream) => stream,
        Err(error) => {
            debug!(%error, file = %subtitle.name, "could not open subtitle stream; playing without it");
            return None;
        }
    };
    let mut bytes: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; CHUNK_BYTES];
    loop {
        let budget = (MAX_SUBTITLE_BYTES + 1).saturating_sub(bytes.len() as u64);
        if budget == 0 {
            break;
        }
        let want = usize::try_from(budget.min(chunk.len() as u64)).unwrap_or(chunk.len());
        match stream.read(&mut chunk[..want]).await {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(error) => {
                debug!(%error, file = %subtitle.name, "subtitle download failed; playing without it");
                return None;
            }
        }
    }
    if bytes.len() as u64 > MAX_SUBTITLE_BYTES {
        debug!(
            file = %subtitle.name,
            bytes = bytes.len(),
            cap = MAX_SUBTITLE_BYTES,
            "subtitle exceeds size cap; playing without it"
        );
        return None;
    }
    let path = dir.join(format!(
        "subtitle.{}",
        subtitle::subtitle_extension(&subtitle.name)
    ));
    match tokio::fs::write(&path, &bytes).await {
        Ok(()) => {
            debug!(path = %path.display(), bytes = bytes.len(), "subtitle downloaded");
            Some(path)
        }
        Err(error) => {
            debug!(%error, path = %path.display(), "could not write subtitle; playing without it");
            None
        }
    }
}
