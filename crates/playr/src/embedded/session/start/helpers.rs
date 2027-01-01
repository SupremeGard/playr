use crate::embedded::pick::FileChoiceError;
use crate::error::{Error, Result};

use super::super::{METADATA_TIMEOUT_SECS, remove_session_dir};

pub(super) fn requested_coordinates_label(season: Option<u32>, episode: Option<u32>) -> String {
    match (season, episode) {
        (Some(season), Some(episode)) => format!("S{season:02}E{episode:02}"),
        (Some(season), None) => format!("S{season:02}"),
        (None, Some(episode)) => format!("E{episode:02}"),
        (None, None) => String::new(),
    }
}

pub(super) fn file_choice_error(
    error: FileChoiceError,
    season: Option<u32>,
    episode: Option<u32>,
    file_hint: Option<&str>,
) -> Error {
    match error {
        FileChoiceError::HintNotFound => Error::TorrentFileNotFound {
            hint: file_hint.unwrap_or_default().to_string(),
        },
        FileChoiceError::RequestedEpisodeNotFound => Error::TorrentFileNotFound {
            hint: requested_coordinates_label(season, episode),
        },
        FileChoiceError::NoPlayableFile => Error::TorrentNoPlayableFile,
        FileChoiceError::TooLarge { name, bytes } => Error::RemoteVideoTooLarge {
            file: name,
            bytes,
            limit_bytes: crate::media_limit::remote_video_limit(),
        },
    }
}

#[cfg(not(test))]
pub(super) const fn metadata_timeout() -> std::time::Duration {
    std::time::Duration::from_secs(METADATA_TIMEOUT_SECS)
}

#[cfg(test)]
pub(super) fn metadata_timeout() -> std::time::Duration {
    if let Some(ms) = TEST_METADATA_TIMEOUT_MS.with(std::cell::Cell::get) {
        return std::time::Duration::from_millis(ms);
    }
    std::time::Duration::from_secs(METADATA_TIMEOUT_SECS)
}

#[cfg(test)]
std::thread_local! {
    static TEST_METADATA_TIMEOUT_MS: std::cell::Cell<Option<u64>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(super) struct TestMetadataTimeout(Option<u64>);

#[cfg(test)]
impl TestMetadataTimeout {
    pub(super) fn set(ms: u64) -> Self {
        Self(TEST_METADATA_TIMEOUT_MS.replace(Some(ms)))
    }
}

#[cfg(test)]
impl Drop for TestMetadataTimeout {
    fn drop(&mut self) {
        TEST_METADATA_TIMEOUT_MS.set(self.0);
    }
}

#[cfg(test)]
std::thread_local! {
    static TEST_SERVER_SETUP_FAILURE: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(super) struct TestServerSetupFailure(bool);

#[cfg(test)]
impl TestServerSetupFailure {
    pub(super) fn set() -> Self {
        Self(TEST_SERVER_SETUP_FAILURE.replace(true))
    }
}

#[cfg(test)]
impl Drop for TestServerSetupFailure {
    fn drop(&mut self) {
        TEST_SERVER_SETUP_FAILURE.set(self.0);
    }
}

#[cfg(test)]
pub(super) fn test_server_setup_failure() -> bool {
    TEST_SERVER_SETUP_FAILURE.with(std::cell::Cell::get)
}

pub(super) async fn await_metadata<T, E>(
    deadline: std::time::Instant,
    future: impl std::future::Future<Output = std::result::Result<T, E>>,
    map_error: impl FnOnce(E) -> Error,
) -> Result<T> {
    await_metadata_cancellable(deadline, future, map_error, || false).await
}

pub(super) const METADATA_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(25);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MetadataPoll {
    Cancelled,
    TimedOut,
    Wait(std::time::Duration),
}

pub(super) fn metadata_poll(
    now: std::time::Instant,
    deadline: std::time::Instant,
    cancelled: bool,
) -> MetadataPoll {
    if cancelled {
        return MetadataPoll::Cancelled;
    }
    if now >= deadline {
        return MetadataPoll::TimedOut;
    }
    MetadataPoll::Wait(
        deadline
            .saturating_duration_since(now)
            .min(METADATA_POLL_INTERVAL),
    )
}

pub(super) async fn await_metadata_cancellable<T, E>(
    deadline: std::time::Instant,
    future: impl std::future::Future<Output = std::result::Result<T, E>>,
    map_error: impl FnOnce(E) -> Error,
    is_cancelled: impl Fn() -> bool,
) -> Result<T> {
    await_metadata_cancellable_with_tick(deadline, future, map_error, is_cancelled, || Ok(())).await
}

pub(super) async fn await_metadata_cancellable_with_tick<T, E>(
    deadline: std::time::Instant,
    future: impl std::future::Future<Output = std::result::Result<T, E>>,
    map_error: impl FnOnce(E) -> Error,
    is_cancelled: impl Fn() -> bool,
    mut on_tick: impl FnMut() -> Result<()>,
) -> Result<T> {
    if is_cancelled() {
        return Err(cancelled_error());
    }
    let mut future = std::pin::pin!(future);
    loop {
        on_tick()?;
        let chunk = match metadata_poll(std::time::Instant::now(), deadline, is_cancelled()) {
            MetadataPoll::Cancelled => return Err(cancelled_error()),
            MetadataPoll::TimedOut => return Err(Error::TorrentMetadataTimeout),
            MetadataPoll::Wait(chunk) => chunk,
        };
        match tokio::time::timeout(chunk, future.as_mut()).await {
            Ok(Ok(value)) => return Ok(value),
            Ok(Err(error)) => {
                if is_cancelled() {
                    return Err(cancelled_error());
                }
                return Err(map_error(error));
            }
            Err(_) => {}
        }
    }
}

pub(super) fn cancelled_error() -> Error {
    Error::TorrentFailed {
        detail: "torrent download cancelled".to_string(),
    }
}

pub(super) fn cleanup_failed_setup(
    runtime: tokio::runtime::Runtime,
    handle: tokio::runtime::Handle,
    dir: &std::path::Path,
    keep: bool,
    error: Error,
) -> Error {
    drop(handle);
    drop(runtime);
    remove_session_dir(dir, keep);
    error
}
