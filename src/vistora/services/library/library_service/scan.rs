//! Library scans: reports, cancellation, incremental index reuse, and local file probes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

use crate::vistora::services::{MediaRef, ProfileContext};
use crate::{library, media};

use super::directories::{directories_with, resolved_with};
use super::index::{self as library_index, CachedMedia, IndexEntry};
use super::media_ref::media_ref_for;

/// What a local-library scan could not fully cover, for the Library
/// page to state honestly instead of collapsing every failure into
/// the empty-library message. Threaded out of the background scan
/// (see [`list_local_with_report`]); never blocks rendering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ScanReport {
    /// Configured folders that are not existing directories.
    pub missing_dirs: Vec<PathBuf>,
    /// First few unreadable directories/entries skipped, in walk order
    /// (capped by the backend; the total is `unreadable_count`).
    pub unreadable_paths: Vec<PathBuf>,
    /// Every unreadable directory/entry skipped during the walk.
    pub unreadable_count: usize,
    /// The walk's depth cap cut off at least one subtree.
    pub depth_capped: bool,
}

impl ScanReport {
    /// Whether the scan covered everything it was asked to.
    #[must_use]
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used only by this module's unit tests")
    )]
    pub const fn is_clean(&self) -> bool {
        self.missing_dirs.is_empty() && self.unreadable_count == 0 && !self.depth_capped
    }

    /// One line naming every gap, or `None` for a clean scan. Paths
    /// are shown verbatim (they are the user's own configured folders,
    /// already displayed on the page) so the message stays specific:
    /// a missing folder names itself instead of reading as "empty".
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
            // 8 mirrors MAX_DEPTH in crate::library, where the walk stops.
            parts.push("Folders deeper than 8 levels were not scanned.".to_string());
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" "))
        }
    }
}

/// [`list_local`] with VISTORA settings folders applied.
#[must_use]
pub(crate) fn list_local_with(settings_dirs: &[String]) -> Vec<MediaRef> {
    library::list(&directories_with(settings_dirs))
        .iter()
        .map(|path| media_ref_for(path))
        .collect()
}

/// [`list_local_with`] with VISTORA settings folders applied, plus a
/// [`ScanReport`] of every configured folder or entry the scan could
/// not cover. The items are exactly [`list_local_with`]'s; the report
/// is additive. Filesystem work (resolution + walk): call from a
/// background executor, never from `render`.
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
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

/// Cooperative cancellation token for a library scan (issue #60):
/// clones share one flag, the walk polls it before every entry, and
/// cancelling stops the walk promptly with no partial results.
/// Cheap and lock-free; safe to call from the UI thread.
#[derive(Debug, Clone, Default)]
pub(crate) struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// A fresh, uncancelled token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Request cancellation of the scan holding a clone of this token.
    pub fn cancel(&self) {
        self.cancelled.store(true, AtomicOrdering::Relaxed);
    }

    /// Whether cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(AtomicOrdering::Relaxed)
    }
}

/// Running counts from a scan walk in progress (issue #60), mirrored
/// from `crate::library::ScanProgress`. Totals are unknowable
/// mid-walk, so the UI presents these as counts seen, never a
/// percentage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ScanProgress {
    /// Video files encountered so far (before preview/dedup filters).
    pub files_seen: usize,
    /// Directories entered so far.
    pub dirs_seen: usize,
}

/// Outcome of [`list_local_indexed_with_report`]: either the complete
/// scan (exactly what [`list_local_with_report`] would return, plus
/// index reuse) or a cancellation. A cancelled scan carries no items
/// on purpose — the caller keeps its previous library contents.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum IndexedScanOutcome {
    /// The walk completed; items, the gap report and the per-file
    /// sizes (issue #62) are final. Sizes are keyed by the same string
    /// as each item's `id` (the walk spelling of its path), captured
    /// during the walk/index hit — files whose metadata could not be
    /// read are absent from the map.
    Complete(Vec<MediaRef>, ScanReport, BTreeMap<String, u64>),
    /// The walk was cancelled; nothing was partially replaced and the
    /// previous index is untouched.
    Cancelled,
}

/// [`list_local_with_report`] backed by the persistent incremental
/// index ([`super::library_index`], issue #60): unchanged files
/// (matching canonical path + mtime + size) reuse their cached
/// snapshot with no `.nfo` reparse and no local-artwork
/// re-resolution; changed/new files parse fresh; vanished files are
/// dropped from both the results and the rewritten index. A corrupt
/// index is quarantined and rebuilt; an index write failure logs a
/// warning and serves the uncached results — it never fails the scan.
///
/// `cancel` is polled throughout the walk (see [`CancelToken`]);
/// `on_progress` receives running counts. Filesystem work: call from
/// a background executor, never from `render`. The caller must
/// respect the profile PIN gate before calling (the shell's
/// `load_library` does): this function reads/writes the index file.
/// The profile is threaded explicitly via `ctx` (valid by
/// construction at boot/unlock); the index path is derived from it
/// (`library_index::index_path_for_profile(ctx.slug())`, exactly
/// the `ctx.path(..)` spelling for the index file name, which is
/// private to `library_index`), so no process-env profile
/// resolution happens here.
///
/// The CLI never calls this: `list`/`search` semantics are unchanged
/// and do not depend on the index file.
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

/// [`list_local_indexed_with_report`] against an explicit index path;
/// the seam tests drive over temp dirs. The containment guard still
/// applies to `index_path` exactly as in production (see
/// `library_index::load_guarded_from`); production paths are
/// `ctx`-derived and valid by construction, so no env-profile
/// guard applies here.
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
        // Cancelled mid-walk: no index read/write happened, so the
        // previous index (and the caller's previous items) stand.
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
            // added_at is reassembled from the validated stamp (the
            // same value the walk measured this scan).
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

    // Persist only on change: a full-hit scan rewrites nothing, a
    // scan with vanished files drops them from the stored index too.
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

/// Why a play attempt must refuse a local file (issue #60), or `None`
/// when the target may play. A single existence stat at press time —
/// the same class of small filesystem probe other handlers already do
/// on the action path — so a file deleted after the scan explains
/// itself instead of reaching a player launch. Non-local targets
/// (titles, URLs, magnets) are never existence-checked as paths.
///
/// A target counts as a local file when it is path-shaped media (a
/// separator-bearing path with a media extension, not a URL/magnet)
/// — whatever surface produced it (library scan, watchlist snapshot,
/// direct search) — or when it is a `Local Library` ref still
/// carrying its own path as both id and target (the scan/direct
/// shapes, for any extension). Title-shaped derived targets (episode
/// rows carry `"<title> s01e02"`) deliberately do not qualify: the
/// backend resolves those by title and reports its own errors.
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

/// Whether `target` on `media` denotes a local media file (see
/// [`missing_local_file_reason`]). Pure.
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
                // Video extensions mirror crate::library's walk; the
                // audio spellings cover direct-path plays of audio.
                const MEDIA_EXTENSIONS: &[&str] = &[
                    "mp4", "m4v", "mkv", "webm", "ogv", "avi", "mov", "flv", "wmv", "ts", "m2ts",
                    "mpg", "mpeg", "mp3", "m4a", "aac", "flac", "ogg", "opus", "wav", "wma",
                ];
                MEDIA_EXTENSIONS
                    .iter()
                    .any(|known| extension.eq_ignore_ascii_case(known))
            })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, UNIX_EPOCH};

    use super::super::duplicate_types::DuplicateClassification;
    use super::super::duplicates::group_duplicates;
    use super::super::hashing::HashCache;
    use super::{
        CancelToken, IndexedScanOutcome, list_local_indexed_at, list_local_with_report,
        missing_local_file_reason,
    };
    use crate::vistora::services::MediaRef;

    fn empty_hashes() -> HashCache {
        HashCache::new()
    }

    #[test]
    fn list_local_with_report_surfaces_a_missing_settings_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("Sintel (2010).mkv"), b"x").expect("film");
        let missing = dir.path().join("no-such-folder");
        let settings = vec![
            dir.path().to_string_lossy().into_owned(),
            missing.to_string_lossy().into_owned(),
        ];

        let (items, report) = list_local_with_report(&settings);
        assert_eq!(items.len(), 1, "the reachable film is still listed");
        assert_eq!(report.missing_dirs, vec![missing.clone()]);
        let line = report
            .summary_line()
            .expect("a missing configured dir must produce a specific line");
        assert!(
            line.contains(&missing.display().to_string()),
            "line names the missing dir, got: {line}"
        );
        assert!(
            line.contains("not found"),
            "line says what happened: {line}"
        );
    }

    #[test]
    fn list_local_with_report_clean_scan_has_no_summary_line() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("Sintel (2010).mkv"), b"x").expect("film");
        let settings = vec![dir.path().to_string_lossy().into_owned()];

        let (items, report) = list_local_with_report(&settings);
        assert_eq!(items.len(), 1);
        assert!(report.is_clean());
        assert_eq!(report.summary_line(), None);
    }

    fn set_mtime(path: &Path, secs: u64) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open for set_times");
        file.set_times(
            std::fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(secs)),
        )
        .expect("set mtime");
    }

    fn complete_items(outcome: IndexedScanOutcome) -> Vec<MediaRef> {
        match outcome {
            IndexedScanOutcome::Complete(items, _report, _sizes) => items,
            IndexedScanOutcome::Cancelled => panic!("scan unexpectedly cancelled"),
        }
    }

    #[test]
    fn indexed_scan_reuses_cached_nfo_title_until_video_mtime_changes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let index_path = dir.path().join("state/vistora-library-index.json");
        let video = dir.path().join("Ugly-1999.mkv");
        std::fs::write(&video, b"video-bytes").expect("video");
        std::fs::write(
            dir.path().join("Ugly-1999.nfo"),
            "<movie><title>Pretty Title</title><year>2005</year></movie>",
        )
        .expect("nfo");
        let cover = dir.path().join("cover.jpg");
        std::fs::write(&cover, b"x").expect("cover");
        let settings = vec![dir.path().to_string_lossy().into_owned()];

        let first = complete_items(list_local_indexed_at(
            &settings,
            &index_path,
            &CancelToken::new(),
            &|_| {},
        ));
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].title, "Pretty Title");
        assert!(
            first[0].available,
            "files present in the walk are available"
        );
        assert_eq!(first[0].poster_path.as_deref(), Some(cover.as_path()));
        assert!(index_path.exists(), "index persisted beside the scan");

        // NFO and cover vanish, but the VIDEO file is untouched: the
        // (mtime, size) index hit must serve the cached snapshot with
        // no NFO reparse and no artwork re-resolution.
        std::fs::remove_file(dir.path().join("Ugly-1999.nfo")).expect("remove nfo");
        std::fs::remove_file(&cover).expect("remove cover");
        let second = complete_items(list_local_indexed_at(
            &settings,
            &index_path,
            &CancelToken::new(),
            &|_| {},
        ));
        assert_eq!(
            second[0].title, "Pretty Title",
            "cached title reused on stamp hit"
        );
        assert_eq!(
            second[0].poster_path.as_deref(),
            Some(cover.as_path()),
            "cached local artwork reused on stamp hit"
        );

        // Touching the video's mtime breaks the stamp: the scan must
        // reparse (now with no NFO, so the filename-derived title).
        set_mtime(&video, 1_700_000_000);
        let third = complete_items(list_local_indexed_at(
            &settings,
            &index_path,
            &CancelToken::new(),
            &|_| {},
        ));
        assert_eq!(
            third[0].title, "Ugly",
            "mtime change forces a fresh parse (issue #63 clean title)"
        );
    }

    #[test]
    fn indexed_scan_drops_vanished_files_from_items_and_index() {
        let dir = tempfile::tempdir().expect("tempdir");
        let index_path = dir.path().join("state/vistora-library-index.json");
        std::fs::write(dir.path().join("Alpha (2001).mkv"), b"a").expect("a");
        let bravo = dir.path().join("Bravo (2002).mkv");
        std::fs::write(&bravo, b"b").expect("b");
        let settings = vec![dir.path().to_string_lossy().into_owned()];

        let first = complete_items(list_local_indexed_at(
            &settings,
            &index_path,
            &CancelToken::new(),
            &|_| {},
        ));
        assert_eq!(first.len(), 2);

        std::fs::remove_file(&bravo).expect("remove bravo");
        let second = complete_items(list_local_indexed_at(
            &settings,
            &index_path,
            &CancelToken::new(),
            &|_| {},
        ));
        assert_eq!(
            second.len(),
            1,
            "vanished file is not listed after a fresh scan"
        );
        assert!(second[0].title.contains("Alpha"));

        let index = crate::vistora::services::library_index::load_from(&index_path);
        assert_eq!(
            index.entries.len(),
            1,
            "vanished entry dropped from the index"
        );
        let key = index.entries.keys().next().expect("one entry");
        assert!(
            key.ends_with("Alpha (2001).mkv"),
            "remaining entry is Alpha: {key}"
        );
    }

    #[test]
    fn indexed_scan_cancelled_leaves_previous_index_intact() {
        let dir = tempfile::tempdir().expect("tempdir");
        let index_path = dir.path().join("state/vistora-library-index.json");
        for index in 0..6 {
            std::fs::write(dir.path().join(format!("Film {index} (2020).mkv")), b"x")
                .expect("film");
        }
        let settings = vec![dir.path().to_string_lossy().into_owned()];

        let first = complete_items(list_local_indexed_at(
            &settings,
            &index_path,
            &CancelToken::new(),
            &|_| {},
        ));
        assert_eq!(first.len(), 6);
        let index_bytes = std::fs::read(&index_path).expect("read index bytes");

        // Cancel from inside the progress callback, mid-walk.
        let token = CancelToken::new();
        let canceller = token.clone();
        let outcome = list_local_indexed_at(&settings, &index_path, &token, &move |progress| {
            if progress.files_seen >= 1 {
                canceller.cancel();
            }
        });
        assert!(
            matches!(outcome, IndexedScanOutcome::Cancelled),
            "cancelled walk reports Cancelled, not partial results"
        );
        assert_eq!(
            std::fs::read(&index_path).expect("read index bytes after cancel"),
            index_bytes,
            "cancelled scan must not rewrite the previous index"
        );

        // A token cancelled before the walk starts writes no index at all.
        let fresh_index = dir.path().join("state2/vistora-library-index.json");
        let token = CancelToken::new();
        token.cancel();
        let outcome = list_local_indexed_at(&settings, &fresh_index, &token, &|_| {});
        assert!(matches!(outcome, IndexedScanOutcome::Cancelled));
        assert!(
            !fresh_index.exists(),
            "pre-cancelled scan creates no index file"
        );
    }

    #[test]
    fn indexed_scan_quarantines_corrupt_index_and_rebuilds() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).expect("mkdir state");
        let index_path = state.join("vistora-library-index.json");
        let garbage: &[u8] = b"\xff\xfe\x00 not json {";
        std::fs::write(&index_path, garbage).expect("write garbage index");
        let video = dir.path().join("Real Name (2010).mkv");
        std::fs::write(&video, b"x").expect("video");
        let settings = vec![dir.path().to_string_lossy().into_owned()];

        let items = complete_items(list_local_indexed_at(
            &settings,
            &index_path,
            &CancelToken::new(),
            &|_| {},
        ));
        assert_eq!(items.len(), 1, "corrupt index falls back to a full rebuild");
        assert!(
            video.exists(),
            "user media is never touched by index repair"
        );
        assert!(
            !index_path.exists() || {
                // The rebuilt index was written over the quarantined slot.
                crate::vistora::services::library_index::load_from(&index_path)
                    .entries
                    .len()
                    == 1
            }
        );

        let backups: Vec<PathBuf> = std::fs::read_dir(&state)
            .expect("read state dir")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("vistora-library-index.json.corrupt-"))
            })
            .collect();
        assert_eq!(backups.len(), 1, "exactly one quarantine backup");
        assert_eq!(
            std::fs::read(&backups[0]).expect("read backup"),
            garbage,
            "the only copy of the corrupt index is preserved"
        );
    }

    #[test]
    fn indexed_scan_write_failure_does_not_fail_the_scan() {
        let dir = tempfile::tempdir().expect("tempdir");
        // The index parent is a regular FILE: every index write fails.
        let blocker = dir.path().join("blocker");
        std::fs::write(&blocker, b"not a dir").expect("blocker file");
        let index_path = blocker.join("vistora-library-index.json");
        std::fs::write(dir.path().join("Sintel (2010).mkv"), b"x").expect("film");
        let settings = vec![dir.path().to_string_lossy().into_owned()];

        let items = complete_items(list_local_indexed_at(
            &settings,
            &index_path,
            &CancelToken::new(),
            &|_| {},
        ));
        assert_eq!(
            items.len(),
            1,
            "uncached results are served when the index unwritable"
        );
        assert_eq!(items[0].title, "Sintel", "issue #63 clean title");
    }

    #[test]
    fn missing_local_file_reason_only_fires_for_missing_local_targets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let present = dir.path().join("Present (2020).mkv");
        std::fs::write(&present, b"x").expect("present");
        let gone = dir.path().join("Gone (2021).mkv");

        let local = |path: &Path| MediaRef {
            id: path.display().to_string(),
            title: "Gone (2021)".to_string(),
            source_label: "Local Library".to_string(),
            play_target: Some(path.display().to_string()),
            ..MediaRef::default()
        };
        assert_eq!(missing_local_file_reason(&local(&present)), None);
        let reason = missing_local_file_reason(&local(&gone))
            .expect("deleted local file must explain itself at play time");
        assert!(
            reason.contains("Gone (2021)"),
            "reason names the title: {reason}"
        );
        assert!(
            reason.contains(&gone.display().to_string()),
            "reason names the missing path: {reason}"
        );

        // A watchlist-labelled snapshot of the same local file (its
        // stored play target IS the path) is checked too.
        let mut watchlist_ref = local(&gone);
        watchlist_ref.source_label = "Watchlist".to_string();
        assert!(
            missing_local_file_reason(&watchlist_ref).is_some(),
            "path-shaped targets are rechecked whatever the source label"
        );

        // Non-local targets are never existence-checked as files.
        let catalog = MediaRef {
            title: "Sintel".to_string(),
            source_label: "Catalog".to_string(),
            play_target: Some("Sintel".to_string()),
            ..MediaRef::default()
        };
        assert_eq!(missing_local_file_reason(&catalog), None);
        let magnet = MediaRef {
            title: "Sintel".to_string(),
            source_label: "Stream".to_string(),
            play_target: Some("magnet:?xt=urn:btih:abc".to_string()),
            ..MediaRef::default()
        };
        assert_eq!(missing_local_file_reason(&magnet), None);
        let metadata_only = MediaRef {
            title: "Sintel".to_string(),
            source_label: "Local Library".to_string(),
            play_target: None,
            ..MediaRef::default()
        };
        assert_eq!(missing_local_file_reason(&metadata_only), None);

        // Episode rows derived from a local ref carry a TITLE-shaped
        // target ("<title> s01e02"), which the backend resolves by
        // title: never existence-checked as a path.
        let mut episode_ref = local(&gone);
        episode_ref.play_target = Some("Gone (2021) s01e01".to_string());
        assert_eq!(missing_local_file_reason(&episode_ref), None);
    }

    #[test]
    fn issue62_indexed_scan_sizes_feed_grouping_across_release_names() {
        let dir = tempfile::tempdir().expect("tempdir");
        let index_path = dir.path().join("state/vistora-library-index.json");
        let a_dir = dir.path().join("a");
        let b_dir = dir.path().join("b");
        std::fs::create_dir_all(&a_dir).expect("mkdir a");
        std::fs::create_dir_all(&b_dir).expect("mkdir b");
        std::fs::write(
            a_dir.join("Sintel.2010.1080p.BluRay.x264.mkv"),
            b"0123456789",
        )
        .expect("a copy");
        std::fs::write(b_dir.join("Sintel (2010).mkv"), b"9876543210").expect("b copy");
        std::fs::write(dir.path().join("Other (2020).mkv"), b"short").expect("other");
        let settings = vec![dir.path().to_string_lossy().into_owned()];

        let (items, sizes) =
            match list_local_indexed_at(&settings, &index_path, &CancelToken::new(), &|_| {}) {
                IndexedScanOutcome::Complete(items, _report, sizes) => (items, sizes),
                IndexedScanOutcome::Cancelled => panic!("scan unexpectedly cancelled"),
            };
        assert_eq!(items.len(), 3);
        assert_eq!(sizes.len(), 3, "every scanned file carries its walk size");

        let groups = group_duplicates(&items, &sizes, &empty_hashes());
        assert_eq!(groups.len(), 1, "the two Sintel rips group, Other does not");
        assert_eq!(groups[0].normalized_title, "sintel");
        assert_eq!(
            groups[0].classification,
            DuplicateClassification::LikelyDuplicate
        );
        assert!(
            groups[0]
                .members
                .iter()
                .all(|member| member.size == Some(10))
        );
    }
}
