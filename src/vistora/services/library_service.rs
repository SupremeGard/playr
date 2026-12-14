//! Local-library reads over `crate::library` (same configured folders).
//!
//! Directory resolution and walks are filesystem work: call from a
//! background executor, never from `render`.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::{library, media};

use super::library_index::{self, CachedMedia, IndexEntry};
use super::{ExternalIds, MediaKind, MediaRef};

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
        library::directories_with_missing(&[])
    } else {
        library::directories_with_missing(&paths)
    }
}

/// What a local-library scan could not fully cover, for the Library
/// page to state honestly instead of collapsing every failure into
/// the empty-library message. Threaded out of the background scan
/// (see [`list_local_with_report`]); never blocks rendering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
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

/// Every local video file in the default folders, as media references.
#[must_use]
pub fn list_local() -> Vec<MediaRef> {
    list_local_with(&[])
}

/// [`list_local`] with VISTORA settings folders applied.
#[must_use]
pub fn list_local_with(settings_dirs: &[String]) -> Vec<MediaRef> {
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
pub fn list_local_with_report(settings_dirs: &[String]) -> (Vec<MediaRef>, ScanReport) {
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
pub struct CancelToken {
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
pub struct ScanProgress {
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
pub enum IndexedScanOutcome {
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
///
/// The CLI never calls this: `list`/`search` semantics are unchanged
/// and do not depend on the index file.
#[must_use]
pub fn list_local_indexed_with_report(
    settings_dirs: &[String],
    cancel: &CancelToken,
    on_progress: &(dyn Fn(ScanProgress) + Send + Sync),
) -> IndexedScanOutcome {
    list_local_indexed_at(
        settings_dirs,
        &library_index::index_path(),
        cancel,
        on_progress,
    )
}

/// [`list_local_indexed_with_report`] against an explicit index path;
/// the seam tests drive over temp dirs. The env-profile and
/// containment guards still apply to `index_path` exactly as in
/// production (see `library_index::load_guarded_from`).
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
    if entries != index.entries {
        if let Err(error) = library_index::save_guarded_to(index_path, &entries) {
            tracing::warn!("library index could not be saved (serving uncached results): {error}");
        }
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
pub fn missing_local_file_reason(media: &MediaRef) -> Option<String> {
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

/// File modified time for `path`, when its metadata can be read.
/// Filesystem probe; call from a background executor only (as
/// [`media_ref_for`] already is), never from `render`.
fn modified_at(path: &Path) -> Option<SystemTime> {
    path.metadata().ok()?.modified().ok()
}

/// Items ordered for Home's "Recently added" row: most recent file
/// modified time first ([`MediaRef::added_at`], captured at scan time —
/// see that field's docs for the mtime-vs-indexed semantics), ties
/// broken by path ascending, items with no timestamp last (also by
/// path). Pure: reads only fields already captured by the background
/// scan, so it is safe (and cheap) on the render path, and it does not
/// mutate `items` — the caller's path-sorted order (Explore/Library)
/// is unchanged.
#[must_use]
pub fn recently_added(items: &[MediaRef]) -> Vec<&MediaRef> {
    fn path_key(media: &MediaRef) -> &str {
        // For local refs both the play target and the id are the file
        // path; prefer the play target, fall back to the id.
        media.play_target.as_deref().unwrap_or(&media.id)
    }
    let mut ordered: Vec<&MediaRef> = items.iter().collect();
    ordered.sort_by(|a, b| match (a.added_at, b.added_at) {
        (Some(a_time), Some(b_time)) => b_time
            .cmp(&a_time)
            .then_with(|| path_key(a).cmp(path_key(b))),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => path_key(a).cmp(path_key(b)),
    });
    ordered
}

/// Build the UI reference for one local video file, Jellyfin-style:
/// year parsed from the filename (or its folder), and poster artwork
/// resolved from sidecar images next to the file before any remote
/// lookup is attempted by the caller's enrichment pass.
///
/// Sibling `.nfo` precedence (the `.nfo` is user-owned metadata, MORE
/// authoritative than anything derived from the filename):
/// - title: non-blank NFO `<title>` > filename stem.
/// - year: NFO `<year>`, else the year of NFO `<premiered>`, >
///   filename/folder-parsed year.
/// - genres / overview (`<plot>`, else `<outline>`) / rating: filled
///   from the NFO (a fresh local ref starts empty/`None`, so this is
///   fill-only in practice); absent NFO fields leave them empty.
/// - poster: UNCHANGED — see `local_artwork_for_inner` (stem sidecar >
///   single-video folder art > NFO poster/thumb ref > remote).
/// - runtime / originaltitle: parsed by [`parse_nfo_metadata`] but not
///   threaded onto the ref — `MediaRef` has no such fields today.
/// - kind detection stays filename-based; episode `.nfo`s are not
///   interpreted differently.
///
/// A missing, unreadable, or malformed `.nfo` never fails the scan:
/// each field degrades independently to the filename-derived value.
fn media_ref_for(path: &Path) -> MediaRef {
    let filename_title = path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    let filename_year = parse_year(&filename_title).or_else(|| {
        path.parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| parse_year(&name.to_string_lossy()))
    });
    let kind = kind_for(path, &filename_title);
    let nfo = sibling_nfo_metadata(path);
    let mut title = filename_title;
    let mut year = filename_year;
    let mut overview = String::new();
    let mut rating = None;
    let mut genres = Vec::new();
    if let Some(meta) = &nfo {
        if let Some(nfo_title) = &meta.title {
            title.clone_from(nfo_title);
        }
        if let Some(nfo_year) = meta.year {
            year = Some(nfo_year);
        }
        if let Some(nfo_overview) = &meta.overview {
            overview.clone_from(nfo_overview);
        }
        rating = meta.rating;
        genres.clone_from(&meta.genres);
    }
    MediaRef {
        id: path.display().to_string(),
        title,
        year,
        kind,
        external_ids: ExternalIds::default(),
        kind_label: super::kind_label_for(kind).to_string(),
        source_label: "Local Library".to_string(),
        quality: None,
        seeds: 0,
        episode_label: None,
        play_target: Some(path.display().to_string()),
        poster_path: local_artwork_for_inner(path, nfo.as_ref()),
        backdrop_path: None,
        overview,
        rating,
        genres,
        cast: Vec::new(),
        added_at: modified_at(path),
    }
}

/// [`MediaKind::Episode`] when [`crate::release::parse`] finds an
/// episode in the file stem, falling back to the parent folder name
/// (the usual `Show.S01E02.mkv` / `Show Season 1/track.mkv` layouts);
/// [`MediaKind::Season`] when only a season is parsed there; otherwise
/// [`MediaKind::LocalVideo`]. This reuses the exact season/episode
/// detection that previously produced the `series`/`movie` labels (both
/// Episode and Season shim-label as `series`, LocalVideo as `movie`),
/// so catalog Movies/Series filters behave over the local library
/// exactly as before. Pure.
fn kind_for(path: &Path, title: &str) -> MediaKind {
    let from_stem = crate::release::parse(title);
    if from_stem.episode.is_some() {
        return MediaKind::Episode;
    }
    if from_stem.season.is_some() {
        return MediaKind::Season;
    }
    let from_parent = path
        .parent()
        .and_then(|dir| dir.file_name())
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    if !from_parent.is_empty() {
        let parsed = crate::release::parse(&from_parent);
        if parsed.episode.is_some() {
            return MediaKind::Episode;
        }
        if parsed.season.is_some() {
            return MediaKind::Season;
        }
    }
    MediaKind::LocalVideo
}

/// Extract a release year from a media filename/folder name:
/// `(2019)`, `[2019]`, or a trailing bare year token.
fn parse_year(name: &str) -> Option<i64> {
    let digits = |s: &str| -> Option<i64> {
        if s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) {
            s.parse().ok()
        } else {
            None
        }
    };
    for token in name.split(|c: char| !(c.is_alphanumeric())) {
        if let Some(year) = digits(token) {
            let year_in_range = (1900..=2100).contains(&year);
            if year_in_range {
                return Some(year);
            }
        }
    }
    None
}

/// Cap on `.nfo` bytes read per file (1 MiB): real Kodi/Jellyfin
/// `.nfo`s are a few KiB, so this only bounds pathological inputs.
const MAX_NFO_BYTES: usize = 1024 * 1024;

/// Metadata extracted from one Kodi/Jellyfin-style `.nfo`. Every field
/// is independently optional: malformed or partial XML degrades
/// per-field instead of failing the whole parse. `runtime_minutes`
/// and `original_title` are parsed (and tested) but not threaded onto
/// `MediaRef` — it has no such fields today.
#[derive(Debug, Clone, Default, PartialEq)]
struct NfoMetadata {
    /// `<title>` (never blank).
    title: Option<String>,
    /// `<originaltitle>` (never blank).
    original_title: Option<String>,
    /// `<year>`, else the leading year of `<premiered>` (validated to
    /// the same 1900..=2100 range as [`parse_year`]).
    year: Option<i64>,
    /// `<plot>`, else `<outline>` (never blank).
    overview: Option<String>,
    /// Plain-float `<rating>` payload only (e.g. `8.5`); forms like
    /// `85/100` or nested `<ratings><value>…` do not parse → `None`.
    rating: Option<f64>,
    /// Every non-blank `<genre>`, in document order.
    genres: Vec<String>,
    /// Plain-integer `<runtime>` in minutes.
    runtime_minutes: Option<i64>,
    /// First non-blank `<poster>`, else `<thumb>` payload.
    poster_ref: Option<String>,
}

/// Sidecar poster text from a Kodi/Jellyfin `.nfo`: the first
/// `<poster>…</poster>` or `<thumb …>…</thumb>` payload, trimmed. Pure.
fn parse_nfo_poster(text: &str) -> Option<String> {
    nfo_tag_values(text, "poster")
        .into_iter()
        .next()
        .or_else(|| nfo_tag_values(text, "thumb").into_iter().next())
}

/// Parse the fields this service threads from a Kodi/Jellyfin `.nfo`
/// document (see [`NfoMetadata`] and the precedence table on
/// [`media_ref_for`]). Hand-rolled tag scanning, like the poster
/// extraction that preceded it — no XML dependency. Pure and total:
/// empty/malformed input yields unset fields, never a panic/error.
fn parse_nfo_metadata(text: &str) -> NfoMetadata {
    let lower = text.to_ascii_lowercase();
    let values = |tag: &str| nfo_tag_values_lower(text, &lower, tag);
    let first = |tag: &str| values(tag).into_iter().next();
    let year = first("year")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|year| (1900..=2100).contains(year))
        .or_else(|| first("premiered").and_then(|value| year_prefix(&value)));
    NfoMetadata {
        title: first("title"),
        original_title: first("originaltitle"),
        year,
        overview: first("plot").or_else(|| first("outline")),
        rating: first("rating")
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|rating| rating.is_finite()),
        genres: values("genre"),
        runtime_minutes: first("runtime")
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|minutes| *minutes > 0),
        poster_ref: first("poster").or_else(|| first("thumb")),
    }
}

/// Leading `YYYY` of a `<premiered>` value (`1999-03-04` → `1999`),
/// range-validated like [`parse_year`]; `None` for anything else.
fn year_prefix(value: &str) -> Option<i64> {
    let prefix = value.trim().get(..4)?;
    if prefix.bytes().all(|b| b.is_ascii_digit()) {
        prefix
            .parse::<i64>()
            .ok()
            .filter(|year| (1900..=2100).contains(year))
    } else {
        None
    }
}

/// All non-blank payloads of `<tag>…</tag>` in `text`, entity-decoded
/// and trimmed, in document order. Tag matching is ASCII
/// case-insensitive and boundary-checked (`<titles>` is not
/// `<title>`); attributes on the opening tag are skipped. An
/// unclosed tag ends the scan (that field is simply absent), and
/// `<!-- … -->` comments are skipped. Pure.
fn nfo_tag_values(text: &str, tag: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    nfo_tag_values_lower(text, &lower, tag)
}

/// [`nfo_tag_values`] over a pre-lowercased copy: `to_ascii_lowercase`
/// preserves byte lengths, so offsets into `lower` index `text` too.
fn nfo_tag_values_lower(text: &str, lower: &str, tag: &str) -> Vec<String> {
    let bytes = lower.as_bytes();
    let mut values = Vec::new();
    let mut pos = 0_usize;
    while let Some(rel) = lower[pos..].find('<') {
        let start = pos + rel;
        if lower[start..].starts_with("<!--") {
            match lower[start + 4..].find("-->") {
                Some(end) => {
                    pos = start + 4 + end + 3;
                    continue;
                }
                None => break,
            }
        }
        let name_start = start + 1;
        let mut name_end = name_start;
        while bytes.get(name_end).is_some_and(u8::is_ascii_alphanumeric) {
            name_end += 1;
        }
        if name_end == name_start || &lower[name_start..name_end] != tag {
            pos = name_start;
            continue;
        }
        // Boundary: the byte after the name must be `>`, `/`
        // (self-closing), or whitespace before attributes — anything
        // else (e.g. `<title-x>`) is a different tag.
        if !matches!(
            bytes.get(name_end).copied(),
            Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
        ) {
            pos = name_end;
            continue;
        }
        let Some(gt_rel) = lower[name_end..].find('>') else {
            break;
        };
        if bytes[name_end + gt_rel - 1] == b'/' {
            // Self-closing `<tag/>`: no payload.
            pos = name_end + gt_rel + 1;
            continue;
        }
        let content_start = name_end + gt_rel + 1;
        let closing = format!("</{tag}>");
        let Some(end_rel) = lower[content_start..].find(&closing) else {
            // Unclosed tag: this field is absent, never an error.
            break;
        };
        if let Some(value) = clean_nfo_value(&text[content_start..content_start + end_rel]) {
            values.push(value);
        }
        pos = content_start + end_rel + closing.len();
    }
    values
}

/// Trim one raw tag payload; unwrap a whole-value `<![CDATA[…]]>`
/// verbatim (no entity decoding inside CDATA), otherwise decode XML
/// entities. Blank payloads are `None`.
fn clean_nfo_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let cleaned = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|rest| rest.strip_suffix("]]>"))
        .map_or_else(
            || decode_xml_entities(trimmed).trim().to_string(),
            |cdata| cdata.trim().to_string(),
        );
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Decode the basic XML entities in one left-to-right pass:
/// `&amp; &lt; &gt; &quot; &apos;`, decimal `&#39;`, hex `&#x27;`.
/// Single-pass means `&amp;lt;` decodes to the literal `&lt;`.
/// Unknown, unterminated, or invalid (e.g. surrogate/out-of-range)
/// entities are preserved verbatim. Pure.
fn decode_xml_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let decoded = after
            .find(';')
            .filter(|semi| *semi <= 10)
            .and_then(|semi| decode_entity(&after[..semi]).map(|value| (value, semi)));
        if let Some((value, semi)) = decoded {
            out.push_str(&value);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// One entity body (between `&` and `;`) → its replacement, if known
/// and valid. Numeric references must be a nonzero scalar value.
fn decode_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            u32::from_str_radix(&entity[2..], 16)
                .ok()
                .filter(|value| *value != 0)
                .and_then(char::from_u32)
                .map(|ch| ch.to_string())
        }
        _ if entity.starts_with('#') => entity[1..]
            .parse::<u32>()
            .ok()
            .filter(|value| *value != 0)
            .and_then(char::from_u32)
            .map(|ch| ch.to_string()),
        _ => None,
    }
}

/// Read a `.nfo` file lossily as UTF-8, capped at [`MAX_NFO_BYTES`].
/// Any I/O failure is `None` — a bad sidecar must never fail a scan.
fn read_nfo_text(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    let cap = u64::try_from(MAX_NFO_BYTES).unwrap_or(u64::MAX);
    file.take(cap).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Parsed sibling `{stem}.nfo` for `video`, when that sidecar exists
/// and can be read. Fields beyond the read cap are simply absent.
fn sibling_nfo_metadata(video: &Path) -> Option<NfoMetadata> {
    let dir = video.parent()?;
    let stem = video.file_stem()?.to_string_lossy();
    let nfo = dir.join(format!("{stem}.nfo"));
    if !nfo.is_file() {
        return None;
    }
    let text = read_nfo_text(&nfo)?;
    Some(parse_nfo_metadata(&text))
}

/// How many video files sit directly in `dir` (non-recursive). Used to
/// decide whether folder-level art belongs to a single movie.
fn count_video_files(dir: &Path) -> usize {
    const VIDEO_EXTS: &[&str] = &[
        "mp4", "m4v", "mkv", "webm", "ogv", "avi", "mov", "flv", "wmv", "ts", "m2ts", "mpg", "mpeg",
    ];
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| VIDEO_EXTS.contains(&ext.to_ascii_lowercase().as_str()))
            })
            .count()
    })
}

/// Local artwork for a video file, Jellyfin precedence — external images
/// placed alongside the media win over remote providers:
/// 1. `{stem}-poster|cover|folder.{jpg,png,webp}` next to the file,
/// 2. `poster|cover|folder.*` in the same folder — only when this is the
///    folder's sole video (per-movie folder convention),
/// 3. `{stem}.nfo` `<poster>`/`<thumb>` pointing at an existing local file
///    (absolute or relative to the media folder).
///
/// Filesystem probes only; call from a background executor.
#[cfg(test)]
fn local_artwork_for(video: &Path) -> Option<PathBuf> {
    local_artwork_for_inner(video, None)
}

/// Artwork resolution (see `local_artwork_for`) with the sibling
/// `.nfo` metadata already parsed by the caller (`Some` = reuse it,
/// so the `.nfo` is not read a second time; `None` = read it here,
/// on demand, only if the sidecar-image steps above miss).
fn local_artwork_for_inner(video: &Path, nfo: Option<&NfoMetadata>) -> Option<PathBuf> {
    const EXTS: &[&str] = &["jpg", "jpeg", "png", "webp"];
    let dir = video.parent()?;
    let stem = video.file_stem()?.to_string_lossy();
    for base in [
        format!("{stem}-poster"),
        format!("{stem}-cover"),
        format!("{stem}-folder"),
    ] {
        for ext in EXTS {
            let candidate = dir.join(format!("{base}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    // Folder-level art is per-movie-folder by convention (Jellyfin):
    // only apply it when this folder holds exactly one video, so a
    // cover.jpg in a shared downloads folder cannot stamp the same
    // poster onto every movie in it.
    if count_video_files(dir) == 1 {
        for base in ["poster", "cover", "folder"] {
            for ext in EXTS {
                let candidate = dir.join(format!("{base}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    let reference = nfo.map_or_else(
        || {
            let nfo_path = dir.join(format!("{stem}.nfo"));
            if nfo_path.is_file() {
                read_nfo_text(&nfo_path).and_then(|text| parse_nfo_poster(&text))
            } else {
                None
            }
        },
        |meta| meta.poster_ref.clone(),
    );
    if let Some(reference) = reference {
        let candidate = if Path::new(&reference).is_absolute() {
            PathBuf::from(&reference)
        } else {
            dir.join(&reference)
        };
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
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
    Some(media_ref_for(&path))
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{
        decode_xml_entities, kind_for, local_artwork_for, media_ref_for, parse_nfo_metadata,
        parse_nfo_poster, parse_year, read_nfo_text, recently_added, MAX_NFO_BYTES,
    };
    use crate::vistora::services::{MediaKind, MediaRef};

    fn ref_at(path: &str, added_at: Option<SystemTime>) -> MediaRef {
        MediaRef {
            id: path.to_string(),
            title: path.to_string(),
            play_target: Some(path.to_string()),
            added_at,
            ..MediaRef::default()
        }
    }

    fn at_secs(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn recently_added_sorts_by_mtime_desc_path_tiebreak_missing_last() {
        let items = vec![
            ref_at("/lib/A-old.mkv", Some(at_secs(100))),
            ref_at("/lib/Y-missing.mkv", None),
            ref_at("/lib/M-mid.mkv", Some(at_secs(200))),
            ref_at("/lib/Z-new.mkv", Some(at_secs(300))),
            ref_at("/lib/D-missing.mkv", None),
            ref_at("/lib/C-tie.mkv", Some(at_secs(200))),
            ref_at("/lib/B-tie.mkv", Some(at_secs(200))),
        ];
        let ordered: Vec<&str> = recently_added(&items)
            .iter()
            .map(|media| media.id.as_str())
            .collect();
        assert_eq!(
            ordered,
            [
                "/lib/Z-new.mkv",
                "/lib/B-tie.mkv",
                "/lib/C-tie.mkv",
                "/lib/M-mid.mkv",
                "/lib/A-old.mkv",
                "/lib/D-missing.mkv",
                "/lib/Y-missing.mkv",
            ]
        );
        // Input order is untouched (Explore keeps the path-sorted vec).
        assert_eq!(items[0].id, "/lib/A-old.mkv");
    }

    #[test]
    fn recently_added_handles_empty_input() {
        let items: Vec<MediaRef> = Vec::new();
        assert_eq!(recently_added(&items), Vec::<&MediaRef>::new());
    }

    #[test]
    fn media_ref_for_captures_file_mtime_and_recently_added_prefers_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Alphabetically-first file is the OLD one: path order (the old
        // `take(16)` behaviour) would wrongly surface it first.
        let old = dir.path().join("A-old.mkv");
        let new = dir.path().join("Z-new.mkv");
        std::fs::write(&old, b"x").expect("old file");
        std::fs::write(&new, b"x").expect("new file");
        let backdate = |path: &Path, secs: u64| {
            let file = std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .expect("open for set_times");
            file.set_times(
                std::fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(secs)),
            )
            .expect("set mtime");
        };
        backdate(&old, 1_000);
        backdate(&new, 2_000);

        let old_ref = media_ref_for(&old);
        let new_ref = media_ref_for(&new);
        assert_eq!(old_ref.added_at, Some(at_secs(1_000)));
        assert_eq!(new_ref.added_at, Some(at_secs(2_000)));

        let items = vec![old_ref, new_ref];
        let ordered: Vec<&str> = recently_added(&items)
            .iter()
            .map(|media| media.id.as_str())
            .collect();
        assert!(
            ordered[0].ends_with("Z-new.mkv"),
            "most recent mtime first, got {ordered:?}"
        );
    }

    #[test]
    fn media_ref_for_missing_file_has_no_added_at() {
        let media = media_ref_for(Path::new("/definitely/not/here-Nope.mkv"));
        assert_eq!(media.added_at, None);
    }

    #[test]
    fn parse_year_finds_parenthesised_bracketed_and_bare_years() {
        assert_eq!(parse_year("Sintel (2010)"), Some(2010));
        assert_eq!(parse_year("Movie [2019] 1080p"), Some(2019));
        assert_eq!(parse_year("Movie 2005"), Some(2005));
        assert_eq!(parse_year("No Year Here"), None);
        assert_eq!(parse_year("Studio 1899 Tales"), None);
    }

    #[test]
    fn kind_detects_episode_season_and_local_video_from_stem_or_parent() {
        assert_eq!(
            kind_for(Path::new("Show.S02E03.1080p.mkv"), "Show.S02E03.1080p"),
            MediaKind::Episode
        );
        assert_eq!(
            kind_for(Path::new("Sintel (2010).mkv"), "Sintel (2010)"),
            MediaKind::LocalVideo
        );
        // Generic file inside a series folder: the stem carries no
        // marker, the parent folder parses a season (no episode).
        assert_eq!(
            kind_for(Path::new("Breaking Bad S01/video.mkv"), "video"),
            MediaKind::Season
        );
        assert_eq!(
            kind_for(
                Path::new("Show Season 2 Episode 5.mkv"),
                "Show Season 2 Episode 5"
            ),
            MediaKind::Episode
        );
        assert_eq!(
            kind_for(Path::new("Movies/Sintel (2010).mkv"), "Sintel (2010)"),
            MediaKind::LocalVideo
        );
    }

    #[test]
    fn media_ref_for_labels_episode_files_as_series() {
        let media = media_ref_for(Path::new("Show.S01E01.mkv"));
        assert_eq!(media.kind_label, "series");
        let film = media_ref_for(Path::new("Sintel (2010).mkv"));
        assert_eq!(film.kind_label, "movie");
        assert_eq!(film.year, Some(2010));
    }

    #[test]
    fn media_ref_for_populates_kind_and_keeps_legacy_label() {
        use crate::vistora::services::{ExternalIds, MediaKind};

        let episode = media_ref_for(Path::new("Show.S01E01.mkv"));
        assert_eq!(episode.kind, MediaKind::Episode);
        assert_eq!(episode.kind_label, "series");
        assert_eq!(episode.external_ids, ExternalIds::default());

        let film = media_ref_for(Path::new("Sintel (2010).mkv"));
        assert_eq!(film.kind, MediaKind::LocalVideo);
        assert_eq!(film.kind_label, "movie");
        assert_eq!(film.external_ids, ExternalIds::default());

        // Season is parsed (from the parent folder) but no episode
        // number is: Season, still shim-labelled `series` as before.
        let in_season_folder = media_ref_for(Path::new("Breaking Bad S01/video.mkv"));
        assert_eq!(in_season_folder.kind, MediaKind::Season);
        assert_eq!(in_season_folder.kind_label, "series");
    }

    #[test]
    fn parse_nfo_poster_reads_poster_and_thumb_tags() {
        let nfo = "<movie><poster>art/poster.jpg</poster><thumb>http://x/t.jpg</thumb></movie>";
        assert_eq!(parse_nfo_poster(nfo).as_deref(), Some("art/poster.jpg"));
        let thumb_only = "<movie><thumb aspect=\"poster\">http://x/t.jpg</thumb></movie>";
        assert_eq!(
            parse_nfo_poster(thumb_only).as_deref(),
            Some("http://x/t.jpg")
        );
        assert_eq!(parse_nfo_poster("<movie><title>X</title></movie>"), None);
        assert_eq!(parse_nfo_poster("<movie><poster>  </poster></movie>"), None);
    }

    #[test]
    fn local_artwork_prefers_stem_specific_then_folder_cover_then_nfo() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("My Film (2020).mkv");
        std::fs::write(&video, b"").expect("video");
        assert_eq!(local_artwork_for(&video), None);

        std::fs::write(dir.path().join("cover.jpg"), b"x").expect("cover");
        assert_eq!(
            local_artwork_for(&video),
            Some(dir.path().join("cover.jpg"))
        );

        let stem_poster = dir.path().join("My Film (2020)-poster.png");
        std::fs::write(&stem_poster, b"x").expect("stem poster");
        assert_eq!(local_artwork_for(&video), Some(stem_poster.clone()));

        // Folder-level art must not leak onto other movies in a shared
        // folder: with a second video present, cover.jpg no longer applies
        // (stem-specific art still would).
        std::fs::remove_file(&stem_poster).expect("remove stem poster");
        std::fs::write(dir.path().join("Other Film (2021).mkv"), b"").expect("second video");
        assert_eq!(local_artwork_for(&video), None);

        let dir2 = tempfile::tempdir().expect("tempdir2");
        let video2 = dir2.path().join("Other (2021).mkv");
        std::fs::write(&video2, b"").expect("video2");
        std::fs::write(dir2.path().join("art.jpg"), b"x").expect("art");
        std::fs::write(
            dir2.path().join("Other (2021).nfo"),
            "<movie><poster>art.jpg</poster></movie>",
        )
        .expect("nfo");
        assert_eq!(
            local_artwork_for(&video2),
            Some(dir2.path().join("art.jpg"))
        );
    }

    #[test]
    fn parse_nfo_metadata_reads_full_movie_fields() {
        let nfo = "<movie>\
            <title>Pretty Title</title>\
            <originaltitle>Original Título</originaltitle>\
            <year>2005</year>\
            <premiered>2004-12-31</premiered>\
            <rating>8.5</rating>\
            <runtime>121</runtime>\
            <plot>A long plot.</plot>\
            <outline>A short outline.</outline>\
            <genre>Drama</genre><genre>Comedy</genre>\
            <poster>art/poster.jpg</poster>\
            </movie>";
        let meta = parse_nfo_metadata(nfo);
        assert_eq!(meta.title.as_deref(), Some("Pretty Title"));
        assert_eq!(meta.original_title.as_deref(), Some("Original Título"));
        // <year> wins over <premiered> when both are present.
        assert_eq!(meta.year, Some(2005));
        assert_eq!(meta.rating, Some(8.5));
        assert_eq!(meta.runtime_minutes, Some(121));
        // <plot> wins over <outline>.
        assert_eq!(meta.overview.as_deref(), Some("A long plot."));
        assert_eq!(meta.genres, ["Drama", "Comedy"]);
        assert_eq!(meta.poster_ref.as_deref(), Some("art/poster.jpg"));
    }

    #[test]
    fn parse_nfo_metadata_decodes_xml_entities() {
        let nfo = "<movie>\
            <title>Tom &amp; Jerry &lt;3 &#39;toons&#39; &#65;&#x42; &quot;q&quot; &apos;a&apos;</title>\
            <plot>Fish &amp;lt; chips &bogus; & bare</plot>\
            </movie>";
        let meta = parse_nfo_metadata(nfo);
        assert_eq!(
            meta.title.as_deref(),
            Some("Tom & Jerry <3 'toons' AB \"q\" 'a'")
        );
        // Single-pass decoding: &amp;lt; stays literal "&lt;", unknown
        // or unterminated entities are preserved verbatim.
        assert_eq!(
            meta.overview.as_deref(),
            Some("Fish &lt; chips &bogus; & bare")
        );
        assert_eq!(decode_xml_entities("&gt;"), ">");
        assert_eq!(decode_xml_entities("&#x1F600;"), "\u{1F600}");
        assert_eq!(decode_xml_entities("&#xD800;"), "&#xD800;");
        assert_eq!(decode_xml_entities("plain"), "plain");
    }

    #[test]
    fn parse_nfo_metadata_handles_missing_and_blank_fields() {
        let meta = parse_nfo_metadata("<movie><title>Only Title</title></movie>");
        assert_eq!(meta.title.as_deref(), Some("Only Title"));
        assert_eq!(meta.original_title, None);
        assert_eq!(meta.year, None);
        assert_eq!(meta.rating, None);
        assert_eq!(meta.runtime_minutes, None);
        assert_eq!(meta.overview, None);
        assert_eq!(meta.genres, Vec::<String>::new());
        assert_eq!(meta.poster_ref, None);

        let blank = parse_nfo_metadata(
            "<movie><title>  </title><plot></plot><genre> </genre><genre>Drama</genre></movie>",
        );
        assert_eq!(blank.title, None);
        assert_eq!(blank.overview, None);
        assert_eq!(blank.genres, ["Drama"]);
    }

    #[test]
    fn parse_nfo_metadata_degrades_per_field_on_malformed_xml() {
        assert_eq!(parse_nfo_metadata(""), parse_nfo_metadata("not xml at all"));
        let meta = parse_nfo_metadata("<movie><title>Good</title><genre>Drama<rating>8.0</movie>");
        // Complete fields survive; unclosed ones are dropped, no panic.
        assert_eq!(meta.title.as_deref(), Some("Good"));
        assert_eq!(meta.genres, Vec::<String>::new());
        assert_eq!(meta.rating, None);
    }

    #[test]
    fn parse_nfo_metadata_year_falls_back_to_premiered_and_validates_range() {
        let from_premiered = parse_nfo_metadata("<movie><premiered>1999-03-04</premiered></movie>");
        assert_eq!(from_premiered.year, Some(1999));
        // Out-of-range <year> is ignored, then <premiered> applies.
        let invalid_year =
            parse_nfo_metadata("<movie><year>1899</year><premiered>2001-01-01</premiered></movie>");
        assert_eq!(invalid_year.year, Some(2001));
        let junk_year = parse_nfo_metadata("<movie><year>soon</year></movie>");
        assert_eq!(junk_year.year, None);
        let junk_premiered = parse_nfo_metadata("<movie><premiered>unknown</premiered></movie>");
        assert_eq!(junk_premiered.year, None);
    }

    #[test]
    fn parse_nfo_metadata_rating_accepts_plain_floats_only() {
        let rating_of = |text: &str| {
            parse_nfo_metadata(&format!("<movie><rating>{text}</rating></movie>")).rating
        };
        assert_eq!(rating_of("8.5"), Some(8.5));
        assert_eq!(rating_of(" 7 "), Some(7.0));
        assert_eq!(rating_of("85/100"), None);
        assert_eq!(rating_of("N/A"), None);
        assert_eq!(rating_of(""), None);
    }

    #[test]
    fn parse_nfo_metadata_outline_fallback_runtime_and_tag_boundaries() {
        let meta = parse_nfo_metadata(
            "<movie><outline>Short.</outline><runtime> 90 </runtime><titles>Wrong</titles></movie>",
        );
        assert_eq!(meta.overview.as_deref(), Some("Short."));
        assert_eq!(meta.runtime_minutes, Some(90));
        // <titles> must not be read as <title>.
        assert_eq!(meta.title, None);

        let junk_runtime = parse_nfo_metadata("<movie><runtime>90 min</runtime></movie>");
        assert_eq!(junk_runtime.runtime_minutes, None);
    }

    #[test]
    fn parse_nfo_metadata_unwraps_cdata_in_plot() {
        let meta =
            parse_nfo_metadata("<movie><plot><![CDATA[A <b>raw</b> &amp; plot]]></plot></movie>");
        assert_eq!(meta.overview.as_deref(), Some("A <b>raw</b> &amp; plot"));
    }

    #[test]
    fn media_ref_for_nfo_fields_beat_filename_title_and_year() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Ugly-Filename-1999.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Ugly-Filename-1999.nfo"),
            "<movie><title>Pretty Title</title><year>2005</year>\
             <rating>7.25</rating><plot>From the .nfo.</plot>\
             <genre>Drama</genre><genre>Thriller</genre></movie>",
        )
        .expect("nfo");

        let media = media_ref_for(&video);
        assert_eq!(media.title, "Pretty Title");
        assert_eq!(media.year, Some(2005));
        assert_eq!(media.rating, Some(7.25));
        assert_eq!(media.overview, "From the .nfo.");
        assert_eq!(media.genres, ["Drama", "Thriller"]);
    }

    #[test]
    fn media_ref_for_blank_or_malformed_nfo_keeps_filename_values() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Real Name (2010).mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Real Name (2010).nfo"),
            "<movie><title>   </title><year>junk</movie>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        // Issue #63: the filename fallback is the release clean title
        // (year stripped), still carrying the parsed year separately.
        assert_eq!(media.title, "Real Name");
        assert_eq!(media.year, Some(2010));
        assert_eq!(media.year, Some(2010));
        assert_eq!(media.rating, None);
        assert_eq!(media.genres, Vec::<String>::new());
        assert_eq!(media.overview, "");
    }

    // ---- Issue #63 Wave A: parsed release facts threaded onto refs ----

    #[test]
    fn issue63_media_ref_carries_clean_title_quality_and_episode_label() {
        let dir = tempfile::tempdir().expect("tempdir");
        let episode = dir.path().join("Breaking Bad.S01E02.1080p.WEB-DL.mkv");
        std::fs::write(&episode, b"x").expect("episode");
        let media = media_ref_for(&episode);
        assert_eq!(
            media.title, "Breaking Bad",
            "release clean title, not raw stem"
        );
        assert_eq!(media.quality, Some(1080));
        assert_eq!(media.episode_label.as_deref(), Some("S01E02"));
        assert_eq!(media.kind, MediaKind::Episode);

        let movie = dir.path().join("Sintel.2010.1080p.mkv");
        std::fs::write(&movie, b"x").expect("movie");
        let media = media_ref_for(&movie);
        assert_eq!(media.title, "Sintel");
        assert_eq!(media.quality, Some(1080));
        assert_eq!(media.year, Some(2010));
        assert_eq!(media.episode_label, None);
        assert_eq!(media.kind, MediaKind::LocalVideo);
    }

    #[test]
    fn issue63_episode_nfo_threads_cast_and_season_episode() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Pilot.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Pilot.nfo"),
            "<episodedetails><title>Pilot</title><season>2</season><episode>5</episode>\
             <actor><name>Jane Doe</name><role>Lead</role></actor>\
             <actor>Tom &amp; Co</actor></episodedetails>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.title, "Pilot");
        assert_eq!(media.cast, ["Jane Doe", "Tom & Co"]);
        assert_eq!(media.episode_label.as_deref(), Some("S02E05"));
        assert_eq!(media.kind, MediaKind::Episode);
    }

    #[test]
    fn issue63_nfo_season_episode_override_filename_per_field() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Show.S01E01.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Show.S01E01.nfo"),
            "<episodedetails><season>3</season><episode>4</episode></episodedetails>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.episode_label.as_deref(), Some("S03E04"));
        assert_eq!(media.title, "Show");
    }

    #[test]
    fn issue63_originaltitle_is_title_fallback_when_title_absent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Ugly-1999.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Ugly-1999.nfo"),
            "<movie><originaltitle>Original Name</originaltitle></movie>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.title, "Original Name");
    }

    #[test]
    fn issue63_media_ref_threads_director_runtime_and_subtitle_sidecars() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Film (2020).mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Film (2020).nfo"),
            "<movie><title>Film</title><runtime>121</runtime>\
             <director>Dir One</director><director><name>Dir Two</name></director>\
             <actor><name>Jane Doe</name></actor></movie>",
        )
        .expect("nfo");
        for name in [
            "Film (2020).srt",
            "Film (2020).en.vtt",
            "Other.srt",
            "notes.txt",
        ] {
            std::fs::write(dir.path().join(name), b"x").expect("sidecar");
        }
        let media = media_ref_for(&video);
        assert_eq!(media.director, ["Dir One", "Dir Two"]);
        assert_eq!(media.runtime_secs, Some(121 * 60));
        assert_eq!(media.cast, ["Jane Doe"]);
        assert_eq!(
            media.subtitle_sidecars,
            [
                dir.path().join("Film (2020).en.vtt"),
                dir.path().join("Film (2020).srt"),
            ],
            "same-stem subtitle sidecars only, sorted"
        );
    }

    #[test]
    fn issue63_malformed_episode_nfo_degrades_per_field_and_scan_survives() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Show.S01E02.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Show.S01E02.nfo"),
            "<episodedetails><title>Good</title><season>junk</season>\
             <actor><name>Unclosed</episodedetails>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.title, "Good");
        assert_eq!(media.cast, Vec::<String>::new(), "unclosed actor dropped");
        assert_eq!(media.director, Vec::<String>::new());
        assert_eq!(
            media.episode_label.as_deref(),
            Some("S01E02"),
            "junk NFO season degrades to the filename parse"
        );
    }

    #[test]
    fn issue63_oversized_nfo_beyond_cap_falls_back_to_clean_title() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Real.2020.mkv");
        std::fs::write(&video, b"x").expect("video");
        let mut content = "<movie><!--".to_string();
        content.push_str(&"x".repeat(MAX_NFO_BYTES));
        content.push_str("--><title>Late Title</title></movie>");
        std::fs::write(dir.path().join("Real.2020.nfo"), content).expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.title, "Real", "fields past the 1 MiB cap are absent");
        assert_eq!(media.year, Some(2020));
    }

    fn local_episode_ref(path: &str, title: &str, label: &str) -> MediaRef {
        MediaRef {
            id: path.to_string(),
            title: title.to_string(),
            kind: MediaKind::Episode,
            kind_label: "series".to_string(),
            source_label: "Local Library".to_string(),
            episode_label: Some(label.to_string()),
            play_target: Some(path.to_string()),
            ..MediaRef::default()
        }
    }

    #[test]
    fn issue63_grouping_orders_seasons_episodes_and_specials_first() {
        use std::collections::{BTreeMap, BTreeSet};
        let items = vec![
            local_episode_ref("/lib/Show.S02E01.mkv", "Show", "S02E01"),
            local_episode_ref("/lib/Show.S01E02.mkv", "Show", "S01E02"),
            local_episode_ref("/lib/Show.S01E01.mkv", "Show", "S01E01"),
            local_episode_ref("/lib/Show.S00E01.mkv", "Show", "S00E01"),
            dup_ref(
                "/lib/Solo (2020).mkv",
                "Solo",
                Some(2020),
                MediaKind::LocalVideo,
                None,
            ),
            local_episode_ref("/lib/One S05E01.mkv", "One", "S05E01"),
        ];
        let watched: BTreeMap<String, BTreeSet<(u32, u32)>> = BTreeMap::from([(
            crate::util::normalize("Show"),
            BTreeSet::from([(1_u32, 1_u32)]),
        )]);
        let entries = group_local_library(&items, &watched);
        assert_eq!(entries.len(), 3, "series + movie + lone episode");
        let LocalLibraryEntry::Series(series) = &entries[0] else {
            panic!("first entry groups the Show files");
        };
        assert_eq!(series.title, "Show");
        assert_eq!(series.episode_count, 4);
        assert_eq!(series.watched_count, 1);
        let coords: Vec<Vec<(u32, u32, bool)>> = series
            .seasons
            .iter()
            .map(|season| {
                season
                    .episodes
                    .iter()
                    .map(|ep| (ep.season, ep.episode, ep.watched))
                    .collect()
            })
            .collect();
        assert_eq!(
            coords,
            [
                vec![(0, 1, false)],
                vec![(1, 1, true), (1, 2, false)],
                vec![(2, 1, false)],
            ],
            "season 0 specials first, then ascending (mirrors episode_service)"
        );
        assert!(matches!(&entries[1], LocalLibraryEntry::Single(m) if m.title == "Solo"));
        assert!(matches!(&entries[2], LocalLibraryEntry::Single(m) if m.title == "One"));
    }

    #[test]
    fn issue63_grouping_keys_series_by_filename_when_nfo_titles_are_episode_names() {
        let items = vec![
            local_episode_ref("/lib/Show.S01E02.mkv", "The Fire", "S01E02"),
            local_episode_ref("/lib/Show.S01E01.mkv", "Pilot", "S01E01"),
        ];
        let entries = group_local_library(&items, &std::collections::BTreeMap::new());
        assert_eq!(
            entries.len(),
            1,
            "episode-name titles still group by series"
        );
        let LocalLibraryEntry::Series(series) = &entries[0] else {
            panic!("expected one series group");
        };
        assert_eq!(
            series.title, "Show",
            "display title from the filename parse"
        );
        let titles: Vec<&str> = series.seasons[0]
            .episodes
            .iter()
            .map(|ep| ep.media.title.as_str())
            .collect();
        assert_eq!(titles, ["Pilot", "The Fire"], "episode order, titles kept");
    }

    #[test]
    fn issue63_grouping_leaves_season_packs_and_lone_episodes_flat() {
        let mut pack = local_episode_ref("/lib/Show.S01.mkv", "Show", "S01");
        pack.kind = MediaKind::Season;
        let items = vec![
            pack,
            local_episode_ref("/lib/Show.S01E01.mkv", "Show", "S01E01"),
        ];
        let entries = group_local_library(&items, &std::collections::BTreeMap::new());
        assert_eq!(
            entries.len(),
            2,
            "a season-only pack plus one episode never manufacture a series"
        );
        assert!(entries
            .iter()
            .all(|entry| matches!(entry, LocalLibraryEntry::Single(_))));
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
    fn read_nfo_text_caps_oversized_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let nfo = dir.path().join("big.nfo");
        let mut content = "<movie><!--".to_string();
        content.push_str(&"x".repeat(MAX_NFO_BYTES));
        content.push_str("--><title>Late Title</title></movie>");
        std::fs::write(&nfo, content).expect("nfo");
        let text = read_nfo_text(&nfo).expect("capped read");
        assert!(text.len() <= MAX_NFO_BYTES, "read must be capped");
        // Fields beyond the cap are simply absent, never a failure.
        assert_eq!(parse_nfo_metadata(&text).title, None);
    }

    // ---- Issue #62: duplicate grouping (grouping only) ----

    fn dup_ref(
        path: &str,
        title: &str,
        year: Option<i64>,
        kind: MediaKind,
        added_at: Option<SystemTime>,
    ) -> MediaRef {
        MediaRef {
            id: path.to_string(),
            title: title.to_string(),
            year,
            kind,
            kind_label: kind_label_for(kind).to_string(),
            source_label: "Local Library".to_string(),
            play_target: Some(path.to_string()),
            added_at,
            ..MediaRef::default()
        }
    }

    fn sizes_of(pairs: &[(&str, u64)]) -> std::collections::BTreeMap<String, u64> {
        pairs
            .iter()
            .map(|(path, size)| ((*path).to_string(), *size))
            .collect()
    }

    fn empty_hashes() -> HashCache {
        HashCache::new()
    }

    #[test]
    fn issue62_clean_title_for_lookup_cuts_at_year_and_quality() {
        // Moved from app.rs verbatim for reuse by duplicate grouping.
        assert_eq!(
            clean_title_for_lookup("Batman.1989.AIUP.2160p.BluRay.60FPS"),
            "Batman"
        );
        assert_eq!(clean_title_for_lookup("Sintel"), "Sintel");
        assert_eq!(
            clean_title_for_lookup("Sintel.2010.1080p.WEBRip.x264-GROUP"),
            "Sintel"
        );
    }

    #[test]
    fn issue62_exact_same_size_group_is_likely_duplicate_and_ordered() {
        let items = vec![
            dup_ref(
                "/lib/b/Sintel (2010).mkv",
                "Sintel (2010)",
                Some(2010),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/c/Sintel 2010 720p.mkv",
                "Sintel 2010 720p",
                Some(2010),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/a/Sintel.2010.1080p.BluRay.x264.mkv",
                "Sintel.2010.1080p.BluRay.x264",
                Some(2010),
                MediaKind::LocalVideo,
                None,
            ),
        ];
        let sizes = sizes_of(&[
            ("/lib/a/Sintel.2010.1080p.BluRay.x264.mkv", 100),
            ("/lib/b/Sintel (2010).mkv", 100),
            ("/lib/c/Sintel 2010 720p.mkv", 50),
        ]);
        let groups = group_duplicates(&items, &sizes, &empty_hashes());
        assert_eq!(groups.len(), 1, "release-name variants of one film group");
        let group = &groups[0];
        assert_eq!(group.normalized_title, "sintel");
        assert_eq!(group.display_title, "Sintel");
        assert_eq!(group.year, Some(2010));
        assert_eq!(
            group.classification,
            DuplicateClassification::LikelyDuplicate,
            "shared (title, year, size) pair flags likely duplicate"
        );
        let paths: Vec<&str> = group.members.iter().map(DuplicateMember::path).collect();
        assert_eq!(
            paths,
            [
                "/lib/a/Sintel.2010.1080p.BluRay.x264.mkv",
                "/lib/b/Sintel (2010).mkv",
                "/lib/c/Sintel 2010 720p.mkv",
            ],
            "size desc, then path asc"
        );
        assert_eq!(group.members[0].size, Some(100));
        assert_eq!(group.members[2].size, Some(50));
    }

    #[test]
    fn issue62_distinct_titles_years_and_kinds_never_merge() {
        let items = vec![
            dup_ref(
                "/lib/a/Sintel (2010).mkv",
                "Sintel (2010)",
                Some(2010),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/b/Sintel (2010) copy.mkv",
                "Sintel (2010)",
                Some(2010),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/c/Other (2010).mkv",
                "Other (2010)",
                Some(2010),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/d/Sintel (2022).mkv",
                "Sintel (2022)",
                Some(2022),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/e/Sintel (2010).mkv",
                "Sintel (2010)",
                Some(2010),
                MediaKind::Episode,
                None,
            ),
        ];
        let sizes = sizes_of(&[
            ("/lib/a/Sintel (2010).mkv", 100),
            ("/lib/b/Sintel (2010) copy.mkv", 100),
            ("/lib/c/Other (2010).mkv", 100),
            ("/lib/d/Sintel (2022).mkv", 100),
            ("/lib/e/Sintel (2010).mkv", 100),
        ]);
        let groups = group_duplicates(&items, &sizes, &empty_hashes());
        assert_eq!(
            groups.len(),
            1,
            "only the same title+year+family pair groups"
        );
        assert_eq!(groups[0].members.len(), 2);
        assert_eq!(groups[0].year, Some(2010));
    }

    #[test]
    fn issue62_episode_codes_keep_distinct_episodes_apart() {
        let items = vec![
            dup_ref(
                "/lib/a/Show.S01E01.1080p.mkv",
                "Show.S01E01.1080p",
                None,
                MediaKind::Episode,
                None,
            ),
            dup_ref(
                "/lib/b/Show.S01E01.720p.mkv",
                "Show.S01E01.720p",
                None,
                MediaKind::Episode,
                None,
            ),
            dup_ref(
                "/lib/c/Show.S01E02.1080p.mkv",
                "Show.S01E02.1080p",
                None,
                MediaKind::Episode,
                None,
            ),
        ];
        let sizes = sizes_of(&[
            ("/lib/a/Show.S01E01.1080p.mkv", 10),
            ("/lib/b/Show.S01E01.720p.mkv", 10),
            ("/lib/c/Show.S01E02.1080p.mkv", 10),
        ]);
        let groups = group_duplicates(&items, &sizes, &empty_hashes());
        assert_eq!(groups.len(), 1, "only the E01 copies group");
        assert_eq!(groups[0].normalized_title, "show s01e01");
        assert_eq!(groups[0].members.len(), 2);
    }

    #[test]
    fn issue62_year_none_joins_single_known_year_but_not_ambiguous_years() {
        // Exactly one known year for the title: unknown-year copies
        // join that bucket.
        let items = vec![
            dup_ref(
                "/lib/a/Alpha (2001).mkv",
                "Alpha (2001)",
                Some(2001),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/b/Alpha.mkv",
                "Alpha",
                None,
                MediaKind::LocalVideo,
                None,
            ),
        ];
        let sizes = sizes_of(&[("/lib/a/Alpha (2001).mkv", 10), ("/lib/b/Alpha.mkv", 10)]);
        let groups = group_duplicates(&items, &sizes, &empty_hashes());
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].year, Some(2001));
        assert_eq!(groups[0].members.len(), 2);

        // Two known years: unknown-year copies stay in their own
        // None bucket (never merged into a guessed year).
        let items = vec![
            dup_ref(
                "/lib/a/Alpha (2001).mkv",
                "Alpha (2001)",
                Some(2001),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/b/Alpha (2003).mkv",
                "Alpha (2003)",
                Some(2003),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/c/Alpha.mkv",
                "Alpha",
                None,
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/d/Alpha copy.mkv",
                "Alpha",
                None,
                MediaKind::LocalVideo,
                None,
            ),
        ];
        let sizes = sizes_of(&[
            ("/lib/a/Alpha (2001).mkv", 10),
            ("/lib/b/Alpha (2003).mkv", 10),
            ("/lib/c/Alpha.mkv", 10),
            ("/lib/d/Alpha copy.mkv", 10),
        ]);
        let groups = group_duplicates(&items, &sizes, &empty_hashes());
        assert_eq!(groups.len(), 1, "only the unknown-year pair groups");
        assert_eq!(groups[0].year, None);
        assert_eq!(groups[0].members.len(), 2);
        assert!(groups[0]
            .members
            .iter()
            .all(|member| member.path().starts_with("/lib/c/")
                || member.path().starts_with("/lib/d/")));
    }

    #[test]
    fn issue62_same_title_different_sizes_are_variants_and_groups_sort() {
        let items = vec![
            dup_ref(
                "/lib/z/Bravo (2002).mkv",
                "Bravo (2002)",
                Some(2002),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/y/Bravo.2002.720p.mkv",
                "Bravo.2002.720p",
                Some(2002),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/b/Alpha (2001).mkv",
                "Alpha (2001)",
                Some(2001),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/a/Alpha (2001).mkv",
                "Alpha (2001)",
                Some(2001),
                MediaKind::LocalVideo,
                None,
            ),
        ];
        // Bravo's second copy has no known size (absent from the map).
        let sizes = sizes_of(&[
            ("/lib/z/Bravo (2002).mkv", 100),
            ("/lib/b/Alpha (2001).mkv", 10),
            ("/lib/a/Alpha (2001).mkv", 10),
        ]);
        let groups = group_duplicates(&items, &sizes, &empty_hashes());
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].normalized_title, "alpha", "groups sorted by key");
        assert_eq!(groups[1].normalized_title, "bravo");
        assert_eq!(
            groups[1].classification,
            DuplicateClassification::Variants,
            "no shared size => variants, never likely"
        );
        assert_eq!(groups[1].members[1].size, None, "unknown sizes sort last");

        let summary = duplicate_summary(&groups);
        assert_eq!(summary.groups, 2);
        assert_eq!(summary.likely_duplicates, 1);
        assert_eq!(summary.variants, 1);
        assert_eq!(summary.files, 4);
        assert_eq!(
            summary.line(),
            "2 groups \u{b7} 1 likely duplicate \u{b7} 1 variant"
        );
        assert_eq!(
            duplicate_summary(&[]).line(),
            "0 groups \u{b7} 0 likely duplicates"
        );
    }

    #[test]
    fn issue62_same_path_twice_is_not_a_duplicate_group() {
        let one = dup_ref(
            "/lib/a/Solo (2000).mkv",
            "Solo (2000)",
            Some(2000),
            MediaKind::LocalVideo,
            None,
        );
        let items = vec![one.clone(), one];
        let sizes = sizes_of(&[("/lib/a/Solo (2000).mkv", 10)]);
        assert_eq!(
            group_duplicates(&items, &sizes, &empty_hashes()),
            [] as [DuplicateGroup; 0]
        );
    }

    #[test]
    fn issue62_equal_hashes_upgrade_to_exact_and_mark_members() {
        let stamp = at_secs(1_700_000_000);
        let items = vec![
            dup_ref(
                "/lib/a/Film (2005).mkv",
                "Film (2005)",
                Some(2005),
                MediaKind::LocalVideo,
                Some(stamp),
            ),
            dup_ref(
                "/lib/b/Film (2005).mkv",
                "Film (2005)",
                Some(2005),
                MediaKind::LocalVideo,
                Some(stamp),
            ),
            dup_ref(
                "/lib/c/Film (2005).mkv",
                "Film (2005)",
                Some(2005),
                MediaKind::LocalVideo,
                Some(stamp),
            ),
        ];
        let sizes = sizes_of(&[
            ("/lib/a/Film (2005).mkv", 100),
            ("/lib/b/Film (2005).mkv", 100),
            ("/lib/c/Film (2005).mkv", 100),
        ]);
        let mut hashes = HashCache::new();
        for (path, hash) in [
            ("/lib/a/Film (2005).mkv", "aa".repeat(32)),
            ("/lib/b/Film (2005).mkv", "aa".repeat(32)),
            ("/lib/c/Film (2005).mkv", "bb".repeat(32)),
        ] {
            hashes.insert(
                path.to_string(),
                FileHash {
                    path: path.to_string(),
                    sha256: hash,
                    size: Some(100),
                    modified: Some(stamp),
                },
            );
        }
        let groups = group_duplicates(&items, &sizes, &hashes);
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0].classification,
            DuplicateClassification::ExactDuplicate
        );
        assert!(matches!(
            groups[0].members[0].hash_state,
            DuplicateHashState::ExactMatch(_)
        ));
        assert!(matches!(
            groups[0].members[1].hash_state,
            DuplicateHashState::ExactMatch(_)
        ));
        assert!(matches!(
            groups[0].members[2].hash_state,
            DuplicateHashState::Hashed(_)
        ));
        let summary = duplicate_summary(&groups);
        assert_eq!(summary.exact_duplicates, 1);
        assert_eq!(
            summary.line(),
            "1 group \u{b7} 1 likely duplicate \u{b7} 1 exact by hash"
        );

        // Hash targets: only same-size members of groups, skipping
        // members whose hash is already validated. Groups built
        // without hashes target all three; the hashed groups target
        // none (their members already carry validated states).
        let unhashed_groups = group_duplicates(&items, &sizes, &empty_hashes());
        let targets = duplicate_hash_targets(&unhashed_groups, &HashCache::new());
        assert_eq!(targets.len(), 3);
        let targets = duplicate_hash_targets(&groups, &hashes);
        assert_eq!(targets.len(), 0, "already-validated hashes are not redone");
    }

    #[test]
    fn issue62_hash_targets_only_cover_shared_sizes() {
        let items = vec![
            dup_ref(
                "/lib/a/Film (2005).mkv",
                "Film (2005)",
                Some(2005),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/b/Film (2005).mkv",
                "Film (2005)",
                Some(2005),
                MediaKind::LocalVideo,
                None,
            ),
            dup_ref(
                "/lib/c/Film (2005).mkv",
                "Film (2005)",
                Some(2005),
                MediaKind::LocalVideo,
                None,
            ),
        ];
        let sizes = sizes_of(&[
            ("/lib/a/Film (2005).mkv", 100),
            ("/lib/b/Film (2005).mkv", 100),
            ("/lib/c/Film (2005).mkv", 50),
        ]);
        let groups = group_duplicates(&items, &sizes, &empty_hashes());
        let targets = duplicate_hash_targets(&groups, &empty_hashes());
        let paths: Vec<&str> = targets.iter().map(|target| target.path.as_str()).collect();
        assert_eq!(
            paths,
            ["/lib/a/Film (2005).mkv", "/lib/b/Film (2005).mkv"],
            "identical content requires identical size; the 50-byte variant is never read"
        );
    }

    #[test]
    fn issue62_stale_hashes_are_ignored_and_pruned_on_stamp_change() {
        let hashed_at = at_secs(1_700_000_000);
        let touched_at = at_secs(1_700_000_500);
        // File was touched after hashing: its scan stamp no longer
        // matches the cached hash stamp.
        let items = vec![
            dup_ref(
                "/lib/a/Film (2005).mkv",
                "Film (2005)",
                Some(2005),
                MediaKind::LocalVideo,
                Some(touched_at),
            ),
            dup_ref(
                "/lib/b/Film (2005).mkv",
                "Film (2005)",
                Some(2005),
                MediaKind::LocalVideo,
                Some(hashed_at),
            ),
        ];
        let sizes = sizes_of(&[
            ("/lib/a/Film (2005).mkv", 100),
            ("/lib/b/Film (2005).mkv", 100),
        ]);
        let mut hashes = HashCache::new();
        hashes.insert(
            "/lib/a/Film (2005).mkv".to_string(),
            FileHash {
                path: "/lib/a/Film (2005).mkv".to_string(),
                sha256: "aa".repeat(32),
                size: Some(100),
                modified: Some(hashed_at),
            },
        );
        hashes.insert(
            "/lib/b/Film (2005).mkv".to_string(),
            FileHash {
                path: "/lib/b/Film (2005).mkv".to_string(),
                sha256: "aa".repeat(32),
                size: Some(100),
                modified: Some(hashed_at),
            },
        );
        hashes.insert(
            "/lib/gone/Film (2005).mkv".to_string(),
            FileHash {
                path: "/lib/gone/Film (2005).mkv".to_string(),
                sha256: "cc".repeat(32),
                size: Some(100),
                modified: Some(hashed_at),
            },
        );
        let groups = group_duplicates(&items, &sizes, &hashes);
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0].classification,
            DuplicateClassification::LikelyDuplicate,
            "a stale hash must not upgrade the group to exact"
        );
        assert_eq!(
            groups[0].members[0].hash_state,
            DuplicateHashState::NotHashed
        );
        assert!(matches!(
            groups[0].members[1].hash_state,
            DuplicateHashState::Hashed(_)
        ));

        prune_stale_hashes(&mut hashes, &items, &sizes);
        assert_eq!(hashes.len(), 1, "stale and vanished entries dropped");
        assert!(hashes.contains_key("/lib/b/Film (2005).mkv"));
    }

    fn hash_target_for(path: &Path) -> HashTarget {
        let meta = std::fs::metadata(path).expect("fixture metadata");
        HashTarget {
            path: path.display().to_string(),
            size: Some(meta.len()),
            modified: meta.modified().ok(),
        }
    }

    #[test]
    fn issue62_hashing_matches_known_sha256_vectors_in_chunks() {
        use sha2::{Digest, Sha256};

        let dir = tempfile::tempdir().expect("tempdir");
        let empty = dir.path().join("empty.mkv");
        let abc = dir.path().join("abc.mkv");
        let big = dir.path().join("big.mkv");
        std::fs::write(&empty, b"").expect("empty");
        std::fs::write(&abc, b"abc").expect("abc");
        let big_bytes = vec![b'x'; 200_000];
        std::fs::write(&big, &big_bytes).expect("big");
        let targets = vec![
            hash_target_for(&empty),
            hash_target_for(&abc),
            hash_target_for(&big),
        ];
        let progress = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = std::sync::Arc::clone(&progress);
        let outcome =
            hash_candidate_files(&targets, &CancelToken::new(), &|| false, &move |step| {
                seen.lock().expect("progress lock").push(step);
            });
        assert!(!outcome.cancelled);
        assert!(!outcome.aborted_for_playback);
        assert_eq!(outcome.failed_files, 0);
        assert_eq!(outcome.hashes.len(), 3);
        assert_eq!(
            outcome.hashes[0].sha256,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            outcome.hashes[1].sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let mut hasher = Sha256::new();
        hasher.update(&big_bytes);
        assert_eq!(outcome.hashes[2].sha256, format!("{:x}", hasher.finalize()));
        let progress = progress.lock().expect("progress lock");
        assert_eq!(progress.len(), 3);
        assert_eq!(progress[2].completed, 3);
        assert_eq!(progress[2].total, 3);
    }

    #[test]
    fn issue62_hashing_cancellation_stops_mid_job_keeping_partial_results() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut targets = Vec::new();
        for index in 0..3 {
            let file = dir.path().join(format!("film{index}.mkv"));
            std::fs::write(&file, b"data").expect("fixture");
            targets.push(hash_target_for(&file));
        }
        let token = CancelToken::new();
        let canceller = token.clone();
        let outcome = hash_candidate_files(&targets, &token, &|| false, &move |step| {
            if step.completed >= 1 {
                canceller.cancel();
            }
        });
        assert!(outcome.cancelled);
        assert_eq!(outcome.hashes.len(), 1, "the finished file keeps its hash");
        assert_eq!(outcome.completed_files, 1);

        // A token cancelled before the job starts hashes nothing.
        let token = CancelToken::new();
        token.cancel();
        let outcome = hash_candidate_files(&targets, &token, &|| false, &|_| {});
        assert!(outcome.cancelled);
        assert_eq!(outcome.hashes, [] as [FileHash; 0]);
        assert_eq!(outcome.completed_files, 0);
    }

    #[test]
    fn issue62_hashing_aborts_when_playback_starts_and_skips_unreadable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut targets = Vec::new();
        for index in 0..3 {
            let file = dir.path().join(format!("film{index}.mkv"));
            std::fs::write(&file, b"data").expect("fixture");
            targets.push(hash_target_for(&file));
        }
        let blocked = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let shared = std::sync::Arc::clone(&blocked);
        let outcome = hash_candidate_files(
            &targets,
            &CancelToken::new(),
            &move || shared.load(std::sync::atomic::Ordering::Relaxed),
            &move |step| {
                if step.completed >= 1 {
                    blocked.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            },
        );
        assert!(outcome.aborted_for_playback);
        assert!(!outcome.cancelled);
        assert_eq!(outcome.hashes.len(), 1);

        // An unreadable candidate is skipped and counted, not fatal.
        let mut targets = vec![hash_target_for(&dir.path().join("film0.mkv"))];
        targets.push(HashTarget {
            path: dir.path().join("missing.mkv").display().to_string(),
            size: Some(4),
            modified: Some(at_secs(1_700_000_000)),
        });
        targets.push(hash_target_for(&dir.path().join("film1.mkv")));
        let outcome = hash_candidate_files(&targets, &CancelToken::new(), &|| false, &|_| {});
        assert_eq!(outcome.failed_files, 1);
        assert_eq!(outcome.hashes.len(), 2);
        assert_eq!(outcome.completed_files, 3);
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
        assert!(groups[0]
            .members
            .iter()
            .all(|member| member.size == Some(10)));
    }
}
