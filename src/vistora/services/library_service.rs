//! Local-library reads over `crate::library` (same configured folders).
//!
//! Directory resolution and walks are filesystem work: call from a
//! background executor, never from `render`.

use std::path::PathBuf;

use crate::{library, media};

use super::MediaRef;

/// Default library folders (explicit flags > `PLAYR_LIBRARY` > defaults),
/// resolved exactly as the CLI resolves them.
#[must_use]
pub fn directories() -> Vec<PathBuf> {
    library::directories(&[])
}

/// Library folders with VISTORA settings applied: non-empty settings dirs
/// win (filtered to existing directories by the backend resolver);
/// otherwise the CLI resolution (env/defaults) applies.
#[must_use]
pub fn directories_with(settings_dirs: &[String]) -> Vec<PathBuf> {
    if settings_dirs.is_empty() {
        return directories();
    }
    let paths: Vec<PathBuf> = settings_dirs
        .iter()
        .map(|dir| PathBuf::from(dir.trim()))
        .filter(|path| !path.as_os_str().is_empty())
        .collect();
    if paths.is_empty() {
        directories()
    } else {
        library::directories(&paths)
    }
}

/// Every local video file in the default folders, as media references.
#[must_use]
pub fn list_local() -> Vec<MediaRef> {
    list_local_with(&[])
}

/// [`list_local`] with VISTORA settings folders applied.
#[must_use]
pub fn list_local_with(settings_dirs: &[String]) -> Vec<MediaRef> {
    library::list(&directories_with(settings_dirs))
        .into_iter()
        .map(|path| {
            let title = path.file_stem().map_or_else(
                || path.display().to_string(),
                |stem| stem.to_string_lossy().into_owned(),
            );
            MediaRef {
                id: path.display().to_string(),
                title,
                year: None,
                kind_label: "movie".to_string(),
                source_label: "Local Library".to_string(),
                quality: None,
                seeds: 0,
                episode_label: None,
                play_target: Some(path.display().to_string()),
                poster_path: None,
                backdrop_path: None,
                overview: String::new(),
                rating: None,
                genres: Vec::new(),
                cast: Vec::new(),
            }
        })
        .collect()
}

/// Best local copy for a title query, per `library::search` scoring.
#[must_use]
pub fn find_local(query: &str) -> Option<MediaRef> {
    find_local_with(&[], query)
}

/// [`find_local`] with VISTORA settings folders applied.
#[must_use]
pub fn find_local_with(settings_dirs: &[String], query: &str) -> Option<MediaRef> {
    let path = library::search(&directories_with(settings_dirs), query)?;
    Some(MediaRef {
        id: path.display().to_string(),
        title: path.file_stem().map_or_else(
            || path.display().to_string(),
            |stem| stem.to_string_lossy().into_owned(),
        ),
        year: None,
        kind_label: "movie".to_string(),
        source_label: "Local Library".to_string(),
        quality: None,
        seeds: 0,
        episode_label: None,
        play_target: Some(path.display().to_string()),
        poster_path: None,
        backdrop_path: None,
        overview: String::new(),
        rating: None,
        genres: Vec::new(),
        cast: Vec::new(),
    })
}

/// Classify a raw search-box target the way the CLI would classify it.
/// Pure except for one path-existence probe; safe on the UI thread.
#[must_use]
pub fn classify(target: &str) -> TargetKind {
    if media::is_magnet(target) {
        TargetKind::Magnet
    } else if media::is_existing_path(target) {
        TargetKind::LocalFile
    } else if media::is_direct_media(target) || media::is_local_host(target) {
        TargetKind::DirectMedia
    } else if media::is_url(target) {
        TargetKind::WebPage
    } else {
        TargetKind::Title
    }
}

/// What a search-box string means, mirroring `run.rs`'s decision order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// A `magnet:` URI (embedded engine, behind the VPN gate).
    Magnet,
    /// An existing local file.
    LocalFile,
    /// A direct media URL or localhost stream (player opens it as-is).
    DirectMedia,
    /// Any other URL (resolved through yt-dlp by the backend).
    WebPage,
    /// A bare title (local library first, then catalog engines).
    Title,
}
