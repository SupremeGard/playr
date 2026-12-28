use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use crate::services::{MediaRef, ProfileContext};
use playr::backend::{library, media};

use super::directories::{directories_with, resolved_with};
use super::index::{self as library_index, CachedMedia, IndexEntry};
use super::media_ref::media_ref_for;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ScanReport {
    pub missing_dirs: Vec<PathBuf>,
    pub unreadable_paths: Vec<PathBuf>,
    pub unreadable_count: usize,
    pub depth_capped: bool,
}

impl ScanReport {
    #[must_use]
    #[cfg(test)]
    pub const fn is_clean(&self) -> bool {
        self.missing_dirs.is_empty() && self.unreadable_count == 0 && !self.depth_capped
    }

    #[must_use]
    pub fn summary_line(&self) -> Option<String> {
        let display_list = |paths: &[PathBuf]| -> String {
            paths
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut parts = Vec::new();
        if !self.missing_dirs.is_empty() {
            let label = if self.missing_dirs.len() == 1 {
                "Configured library folder not found"
            } else {
                "Configured library folders not found"
            };
            parts.push(format!("{label}: {}.", display_list(&self.missing_dirs)));
        }
        if self.unreadable_count > 0 {
            let noun = if self.unreadable_count == 1 {
                "entry"
            } else {
                "entries"
            };
            let more = self
                .unreadable_count
                .saturating_sub(self.unreadable_paths.len());
            let suffix = if more > 0 {
                format!(" (+{more} more)")
            } else {
                String::new()
            };
            parts.push(format!(
                "{} unreadable {noun} skipped: {}{suffix}.",
                self.unreadable_count,
                display_list(&self.unreadable_paths)
            ));
        }
        if self.depth_capped {
            parts.push("Folders deeper than 8 levels were not scanned.".to_string());
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" "))
        }
    }
}

#[must_use]
pub(crate) fn list_local_with(settings_dirs: &[String]) -> Vec<MediaRef> {
    library::list(&directories_with(settings_dirs))
        .iter()
        .map(|path| media_ref_for(path))
        .collect()
}

#[must_use]
#[cfg(test)]
pub(crate) fn list_local_with_report(settings_dirs: &[String]) -> (Vec<MediaRef>, ScanReport) {
    let (dirs, missing) = resolved_with(settings_dirs);
    let (files, walk_report) = library::list_with_report(&dirs);
    let items = files.iter().map(|path| media_ref_for(path)).collect();
    let mut missing_dirs = missing;
    missing_dirs.extend(walk_report.missing_dirs.iter().cloned());
    (
        items,
        ScanReport {
            missing_dirs,
            unreadable_paths: walk_report.unreadable_paths,
            unreadable_count: walk_report.unreadable_count,
            depth_capped: walk_report.depth_capped,
        },
    )
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, AtomicOrdering::Relaxed);
    }

    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(AtomicOrdering::Relaxed)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ScanProgress {
    pub files_seen: usize,
    pub dirs_seen: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum IndexedScanOutcome {
    Complete(Vec<MediaRef>, ScanReport, BTreeMap<String, u64>),
    Cancelled,
}

#[must_use]
pub(crate) fn list_local_indexed_with_report(
    ctx: &ProfileContext,
    settings_dirs: &[String],
    cancel: &CancelToken,
    on_progress: &(dyn Fn(ScanProgress) + Send + Sync),
) -> IndexedScanOutcome {
    list_local_indexed_at(
        settings_dirs,
        &library_index::index_path_for_profile(ctx.state_root(), ctx.slug()),
        cancel,
        on_progress,
    )
}

fn list_local_indexed_at(
    settings_dirs: &[String],
    index_path: &Path,
    cancel: &CancelToken,
    on_progress: &(dyn Fn(ScanProgress) + Send + Sync),
) -> IndexedScanOutcome {
    let (dirs, missing) = resolved_with(settings_dirs);
    let walk_token = cancel.clone();
    let Some((scanned, walk_report)) = library::list_scanned_with_progress(
        &dirs,
        &move || walk_token.is_cancelled(),
        &|progress| {
            on_progress(ScanProgress {
                files_seen: progress.files_seen,
                dirs_seen: progress.dirs_seen,
            });
        },
    ) else {
        return IndexedScanOutcome::Cancelled;
    };

    let index = library_index::load_guarded_from(index_path);
    let mut items = Vec::with_capacity(scanned.len());
    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    let mut entries: BTreeMap<String, IndexEntry> = BTreeMap::new();
    for file in &scanned {
        let key = file.key.display().to_string();
        let stamp = match (file.modified, file.size) {
            (Some(modified), Some(size)) => Some((library_index::stamp_of(modified), size)),
            _ => None,
        };
        let hit = stamp.and_then(|((secs, nanos), size)| {
            index
                .lookup(&key, secs, nanos, size)
                .map(|entry| (entry, secs, nanos, size))
        });
        if let Some((entry, secs, nanos, size)) = hit {
            let added_at = library_index::time_of(secs, nanos);
            sizes.insert(file.path.display().to_string(), size);
            items.push(entry.media.to_media_ref(&file.path, added_at));
            entries.insert(
                key,
                IndexEntry {
                    mtime_secs: secs,
                    mtime_nanos: nanos,
                    size,
                    media: entry.media.clone(),
                },
            );
        } else {
            let media = media_ref_for(&file.path);
            if let Some(size) = file.size {
                sizes.insert(file.path.display().to_string(), size);
            }
            if let Some(((secs, nanos), size)) = stamp {
                entries.insert(
                    key,
                    IndexEntry {
                        mtime_secs: secs,
                        mtime_nanos: nanos,
                        size,
                        media: CachedMedia::from_media_ref(&media),
                    },
                );
            }
            items.push(media);
        }
    }

    if entries != index.entries
        && let Err(error) = library_index::save_guarded_to(index_path, &entries)
    {
        tracing::warn!("library index could not be saved (serving uncached results): {error}");
    }

    let mut missing_dirs = missing;
    missing_dirs.extend(walk_report.missing_dirs.iter().cloned());
    IndexedScanOutcome::Complete(
        items,
        ScanReport {
            missing_dirs,
            unreadable_paths: walk_report.unreadable_paths,
            unreadable_count: walk_report.unreadable_count,
            depth_capped: walk_report.depth_capped,
        },
        sizes,
    )
}

#[must_use]
pub(crate) fn missing_local_file_reason(media: &MediaRef) -> Option<String> {
    let target = media.play_target.as_deref()?;
    if !is_local_file_target(media, target) {
        return None;
    }
    if Path::new(target).exists() {
        return None;
    }
    Some(format!(
        "“{}” is no longer available — {target} does not exist (the file may have been moved or deleted). Rescan the library to refresh.",
        media.title
    ))
}

const LOCAL_AUDIO_EXTENSIONS: &[&str] = &["mp3", "m4a", "aac", "flac", "ogg", "opus", "wav", "wma"];

fn is_local_file_target(media: &MediaRef, target: &str) -> bool {
    if media.source_label == "Local Library" && media.id == target {
        return true;
    }
    if target.contains("://") || media::is_magnet(target) {
        return false;
    }
    let path = Path::new(target);
    let path_shaped = path.is_absolute() || target.contains('/') || target.contains('\\');
    path_shaped
        && path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                media::is_video_extension(extension)
                    || LOCAL_AUDIO_EXTENSIONS
                        .iter()
                        .any(|known| extension.eq_ignore_ascii_case(known))
            })
}

#[cfg(test)]
mod tests;
