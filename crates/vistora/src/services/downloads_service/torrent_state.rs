use std::path::{Component, Path, PathBuf};

use playr::backend::download::{ExportError, export_torrent_bytes, validate_torrent_bytes};

use super::DownloadEntry;
use super::paths::{new_download_id, sanitize_folder_component};
#[cfg(all(test, feature = "vistora-tests"))]
use super::test_support::{BlockingOp, observe};
use crate::services::{ProfileContext, guarded_profile_path};

const TORRENT_STATE_PREFIX: &str = "vistora-torrent-";
const TORRENT_STATE_SUFFIX: &str = ".torrent";

fn torrent_state_file_name(entry_id: &str) -> String {
    let safe = entry_id
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
        .take(48)
        .collect::<String>();
    let safe = if safe.is_empty() {
        "entry".to_string()
    } else {
        safe
    };
    format!("{TORRENT_STATE_PREFIX}{safe}{TORRENT_STATE_SUFFIX}")
}

pub(crate) fn store_torrent_bytes(
    ctx: &ProfileContext,
    entry_id: &str,
    bytes: &[u8],
) -> std::result::Result<PathBuf, String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::StoreTorrentBytes, entry_id);
    validate_torrent_bytes(bytes).map_err(|error| format!("Invalid torrent data: {error}"))?;
    let path = guarded_profile_path(ctx, &torrent_state_file_name(entry_id))
        .map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create torrent state folder: {error}"))?;
    }
    playr::backend::util::atomic_write_unique(
        &path,
        bytes,
        playr::backend::util::FileMode::OwnerOnly,
    )
    .map_err(|error| format!("Could not store .torrent: {error}"))?;
    Ok(path)
}

fn validate_torrent_state_path(
    ctx: &ProfileContext,
    path: &Path,
) -> std::result::Result<(), String> {
    let state_dir = ctx.state_dir();
    let Some(parent) = path.parent() else {
        return Err("Refusing untrusted .torrent path".to_string());
    };
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return Err("Refusing untrusted .torrent path".to_string());
    };
    if parent != state_dir
        || !name.starts_with(TORRENT_STATE_PREFIX)
        || !name.ends_with(TORRENT_STATE_SUFFIX)
        || path
            .components()
            .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
    {
        return Err("Refusing untrusted .torrent path".to_string());
    }
    Ok(())
}

pub(crate) fn load_stored_torrent_bytes(
    ctx: &ProfileContext,
    path: &Path,
) -> std::result::Result<Vec<u8>, String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::LoadStoredTorrentBytes, &path.to_string_lossy());
    validate_torrent_state_path(ctx, path)?;
    let bytes = std::fs::read(path).map_err(|error| format!("Could not read .torrent: {error}"))?;
    validate_torrent_bytes(&bytes)
        .map_err(|error| format!("Stored .torrent is invalid: {error}"))?;
    Ok(bytes)
}

pub(crate) fn remove_stored_torrent_bytes(
    ctx: &ProfileContext,
    path: &Path,
) -> std::result::Result<(), String> {
    validate_torrent_state_path(ctx, path)?;
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not remove stored .torrent: {error}")),
    }
}

pub(crate) fn remove_stored_torrent_for_id(
    ctx: &ProfileContext,
    entry_id: &str,
) -> std::result::Result<(), String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::RemoveStoredTorrentForId, entry_id);
    let path = guarded_profile_path(ctx, &torrent_state_file_name(entry_id))
        .map_err(|error| error.to_string())?;
    remove_stored_torrent_bytes(ctx, &path)
}

pub(crate) fn cleanup_entry_torrent_state(ctx: &ProfileContext, entry: &DownloadEntry) {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(
        BlockingOp::CleanupEntryTorrentState,
        &entry.folder.to_string_lossy(),
    );
    let Some(path) = entry.session.torrent_path.as_deref() else {
        return;
    };
    if let Err(error) = remove_stored_torrent_bytes(ctx, path) {
        tracing::debug!(%error, download = %entry.id, "downloads: could not remove stored .torrent");
    }
}

pub(crate) fn cleanup_orphan_torrent_files(ctx: &ProfileContext, entries: &[DownloadEntry]) {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(
        BlockingOp::CleanupOrphanTorrentFiles,
        &ctx.state_dir().to_string_lossy(),
    );
    let state_dir = ctx.state_dir();
    let Ok(items) = std::fs::read_dir(&state_dir) else {
        return;
    };
    for item in items.flatten() {
        let file_name = item.file_name();
        let Some(name) = file_name.to_str() else {
            continue;
        };
        if !name.starts_with(TORRENT_STATE_PREFIX) || !name.ends_with(TORRENT_STATE_SUFFIX) {
            continue;
        }
        let referenced = entries.iter().any(|entry| {
            entry
                .session
                .torrent_path
                .as_deref()
                .and_then(Path::file_name)
                .is_some_and(|referenced| referenced == file_name)
        });
        if referenced {
            continue;
        }
        let path = item.path();
        if let Err(error) = remove_stored_torrent_bytes(ctx, &path) {
            tracing::debug!(%error, "downloads: could not remove orphan .torrent");
        }
    }
}

pub(crate) fn entry_torrent_bytes(
    ctx: &ProfileContext,
    entry: &DownloadEntry,
    active_bytes: Option<Vec<u8>>,
) -> std::result::Result<Vec<u8>, String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(
        BlockingOp::EntryTorrentBytes,
        &entry.folder.to_string_lossy(),
    );
    if let Some(path) = entry.session.torrent_path.as_deref() {
        return load_stored_torrent_bytes(ctx, path);
    }
    if let Some(bytes) = active_bytes {
        validate_torrent_bytes(&bytes)
            .map_err(|error| format!("Torrent data is invalid: {error}"))?;
        return Ok(bytes);
    }
    Err("No stored .torrent for this download yet".to_string())
}

pub(crate) fn export_torrent_file(
    destination: &Path,
    bytes: &[u8],
) -> std::result::Result<(), ExportError> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(
        BlockingOp::ExportTorrentFile,
        &destination.to_string_lossy(),
    );
    export_torrent_bytes(destination, bytes)
}

#[must_use]
pub(crate) fn default_export_path(root: &Path, title: &str) -> PathBuf {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::DefaultExportPath, &root.to_string_lossy());
    let stem = sanitize_folder_component(title);
    for attempt in 1..=100_u32 {
        let name = if attempt == 1 {
            format!("{stem}.torrent")
        } else {
            format!("{stem}-{attempt}.torrent")
        };
        let candidate = root.join(name);
        if std::fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
    }
    root.join(format!("{stem}-{}.torrent", new_download_id()))
}
