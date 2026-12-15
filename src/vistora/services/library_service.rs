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
use super::{ExternalIds, MediaKind, MediaRef, ProfileContext};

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
    resolved_with(settings_dirs).0
}

/// [`directories_with`] plus the configured folders the resolver
/// filtered out because they are not existing directories, in the
/// order configured. Built-in home-default candidates that do not
/// exist are *not* configuration and are never reported missing.
fn resolved_with(settings_dirs: &[String]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    if settings_dirs.is_empty() {
        return library::directories_with_missing(&[]);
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
pub fn list_local_indexed_with_report(
    ctx: &ProfileContext,
    settings_dirs: &[String],
    cancel: &CancelToken,
    on_progress: &(dyn Fn(ScanProgress) + Send + Sync),
) -> IndexedScanOutcome {
    list_local_indexed_at(
        settings_dirs,
        &library_index::index_path_for_profile(ctx.slug()),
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

/// Strip release-name noise ("Batman.1989.<quality...>") down to a title
/// TMDB can match: cut at the first year or quality/codec token.
///
/// Moved here from `app.rs` (issue #62, verbatim) so the poster
/// enrichment lookup and duplicate grouping share ONE title-cleaning
/// implementation instead of growing a parallel one. The release
/// parser's `clean_title` is deliberately not used here: it removes
/// season/episode spans, which would merge distinct episodes of one
/// series into a single candidate group, while this helper preserves
/// episode tokens (`Show.S01E01` stays distinct from `Show.S01E02`)
/// in raw titles. Since issue #63 local titles are already clean, the
/// duplicate key additionally appends the ref's `episode_label` (see
/// [`group_duplicates`]) to keep episodes distinct.
pub(crate) fn clean_title_for_lookup(title: &str) -> String {
    const STOP_TOKENS: &[&str] = &[
        "480p", "720p", "1080p", "2160p", "bluray", "brrip", "webrip", "hdrip", "bdrip", "x264",
        "x265", "hevc", "av1", "hdr", "dts", "aac", "proper", "repack", "amzn", "nf",
    ];
    let cleaned: String = title
        .chars()
        .map(|c| if c == '.' || c == '_' { ' ' } else { c })
        .collect();
    let mut kept: Vec<&str> = Vec::new();
    for token in cleaned.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let bare = lower.trim_matches(|c: char| !c.is_alphanumeric());
        let is_year = bare.len() == 4 && bare.bytes().all(|b| b.is_ascii_digit());
        if is_year || STOP_TOKENS.contains(&lower.as_str()) {
            break;
        }
        kept.push(token);
    }
    let joined = kept.join(" ");
    if joined.is_empty() {
        title.trim().to_string()
    } else {
        joined
    }
}

/// Coarse kind bucket for duplicate grouping (issue #62): the group
/// key uses the family, not the exact [`MediaKind`] — a `Movie`
/// catalog-shaped ref and a `LocalVideo` scan ref are the same
/// family, as are `Series`, `Season` and `Episode` refs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DuplicateKindFamily {
    /// Films (`Movie` / `LocalVideo` / `ExternalRef` kinds).
    Movie,
    /// Series-shaped refs (`Series` / `Season` / `Episode` kinds).
    Series,
    /// Audio refs (`LocalAudio` kind).
    Audio,
    /// `Generic` refs (no structured family).
    Other,
}

impl DuplicateKindFamily {
    /// The family of `media`, from its structured kind only. `Generic`
    /// refs are [`Other`](Self::Other) regardless of any legacy
    /// `kind_label` they carry.
    #[must_use]
    pub const fn from_media(media: &MediaRef) -> Self {
        match media.kind {
            MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef => Self::Movie,
            MediaKind::Series | MediaKind::Season | MediaKind::Episode => Self::Series,
            MediaKind::LocalAudio => Self::Audio,
            MediaKind::Generic => Self::Other,
        }
    }

    /// Short display label for the family.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "series",
            Self::Audio => "audio",
            Self::Other => "other",
        }
    }
}

/// How a duplicate group's members relate (issue #62). Grouping only:
/// nothing here ever deletes, moves, or modifies a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DuplicateClassification {
    /// At least two members share a validated content hash: exact
    /// content duplicates (verified, not guessed).
    ExactDuplicate,
    /// At least two members share (clean title, year, size) but no
    /// hash pair verifies them: likely duplicates.
    LikelyDuplicate,
    /// Same clean title/year/family, but no two members share a size:
    /// different rips/versions of the same title, shown as variants.
    Variants,
}

impl DuplicateClassification {
    /// Short display label for the classification.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ExactDuplicate => "Exact duplicates",
            Self::LikelyDuplicate => "Likely duplicates",
            Self::Variants => "Variants",
        }
    }
}

/// One member's content-hash state within its group (issue #62).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DuplicateHashState {
    /// No validated hash attached (hashing off, not run yet, the file
    /// was skipped, or its cached stamp went stale).
    NotHashed,
    /// Hash computed and validated against the scan stamp; no other
    /// member of the group shares it.
    Hashed(String),
    /// Hash computed and shared by at least one other member.
    ExactMatch(String),
}

impl DuplicateHashState {
    /// The validated SHA-256 hex digest, when one is attached.
    #[must_use]
    pub fn sha256(&self) -> Option<&str> {
        match self {
            Self::NotHashed => None,
            Self::Hashed(hash) | Self::ExactMatch(hash) => Some(hash),
        }
    }
}

/// One file inside a [`DuplicateGroup`] (issue #62).
#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateMember {
    /// The local library ref this member was grouped from (cloned;
    /// grouping never mutates the caller's refs).
    pub media: MediaRef,
    /// File size from the scan/index stamp, when known.
    pub size: Option<u64>,
    /// Validated content-hash state within the group.
    pub hash_state: DuplicateHashState,
}

impl DuplicateMember {
    /// The member's file path (play target, falling back to the id —
    /// for local refs both are the path).
    #[must_use]
    pub fn path(&self) -> &str {
        local_path(&self.media)
    }
}

/// A group of same-title local files (issue #62): candidate
/// duplicates/variants for manual cleanup. The app never deletes,
/// moves, or modifies grouped files.
#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateGroup {
    /// Normalized clean title (the group key's title component).
    pub normalized_title: String,
    /// Human-readable title for the group heading (the cleaned title
    /// of the lexicographically first member path).
    pub display_title: String,
    /// Effective year bucket: the members' known year, `None` when
    /// no member knows a year (or the known years are ambiguous —
    /// see [`group_duplicates`]).
    pub year: Option<i64>,
    /// Kind family component of the group key.
    pub kind_family: DuplicateKindFamily,
    /// How the members relate.
    pub classification: DuplicateClassification,
    /// Members sorted by size descending (unknown sizes last), then
    /// path ascending.
    pub members: Vec<DuplicateMember>,
}

/// Counts over a set of duplicate groups (issue #62), for the
/// Duplicates view headline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuplicateSummary {
    /// Total groups.
    pub groups: usize,
    /// Groups classified [`DuplicateClassification::LikelyDuplicate`].
    pub likely_duplicates: usize,
    /// Groups classified [`DuplicateClassification::ExactDuplicate`].
    pub exact_duplicates: usize,
    /// Groups classified [`DuplicateClassification::Variants`].
    pub variants: usize,
    /// Total member files across all groups.
    pub files: usize,
}

impl DuplicateSummary {
    /// One headline line, e.g. `2 groups · 1 likely duplicate · 1
    /// variant` (variants are omitted at zero; an exact-by-hash
    /// count is appended when any group verified).
    #[must_use]
    pub fn line(&self) -> String {
        const fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
            if count == 1 {
                one
            } else {
                many
            }
        }
        let likely_total = self.likely_duplicates + self.exact_duplicates;
        let mut parts = vec![
            format!("{} {}", self.groups, plural(self.groups, "group", "groups")),
            format!(
                "{} likely {}",
                likely_total,
                plural(likely_total, "duplicate", "duplicates")
            ),
        ];
        if self.variants > 0 {
            parts.push(format!(
                "{} {}",
                self.variants,
                plural(self.variants, "variant", "variants")
            ));
        }
        if self.exact_duplicates > 0 {
            parts.push(format!("{} exact by hash", self.exact_duplicates));
        }
        parts.join(" \u{b7} ")
    }
}

/// Count groups by classification (issue #62). Pure.
#[must_use]
pub fn duplicate_summary(groups: &[DuplicateGroup]) -> DuplicateSummary {
    let mut summary = DuplicateSummary {
        groups: groups.len(),
        ..DuplicateSummary::default()
    };
    for group in groups {
        match group.classification {
            DuplicateClassification::LikelyDuplicate => summary.likely_duplicates += 1,
            DuplicateClassification::ExactDuplicate => summary.exact_duplicates += 1,
            DuplicateClassification::Variants => summary.variants += 1,
        }
        summary.files += group.members.len();
    }
    summary
}

/// One validated content hash (issue #62): the SHA-256 of a file plus
/// the `(size, mtime)` scan stamp it was validated against. A hash is
/// only ever attached to a group member while both stamp fields still
/// match that member's scan stamp exactly; a touched/resized file
/// makes the entry stale and it is ignored (and pruned).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHash {
    /// File path the hash was computed for (the member's path string).
    pub path: String,
    /// Lowercase hex SHA-256 of the full file contents.
    pub sha256: String,
    /// File size when the hash was computed.
    pub size: Option<u64>,
    /// File modified time when the hash was computed.
    pub modified: Option<SystemTime>,
}

/// In-memory hash cache (issue #62): member path → validated hash.
/// Deliberately NOT persisted in the library index for this slice —
/// hashes recompute on demand after a restart, and stale entries are
/// dropped by [`prune_stale_hashes`] whenever a scan completes.
pub type HashCache = BTreeMap<String, FileHash>;

/// The path identifying a local ref: its play target, else its id
/// (for scan refs both are the file path). Pure.
fn local_path(media: &MediaRef) -> &str {
    media.play_target.as_deref().unwrap_or(&media.id)
}

/// Normalized grouping key for one title (issue #62):
/// [`clean_title_for_lookup`] strips the trailing year/quality tail
/// local refs still carry, then [`crate::util::normalize`] folds
/// case/punctuation/whitespace. Pure.
fn duplicate_title_key(title: &str) -> String {
    let cleaned = clean_title_for_lookup(title);
    let normalized = crate::util::normalize(&cleaned);
    if normalized.is_empty() {
        crate::util::normalize(title)
    } else {
        normalized
    }
}

/// Whether `media` may enter duplicate grouping (issue #62): it must
/// look like a local file ref — a `Local Library` ref, or a
/// path-as-id-and-target ref (a watchlist snapshot of a local file).
/// Catalog/stream/title-shaped refs never group, whatever the caller
/// passes in. Pure.
fn is_duplicate_candidate(media: &MediaRef) -> bool {
    if local_path(media).is_empty() {
        return false;
    }
    media.source_label == "Local Library"
        || media
            .play_target
            .as_deref()
            .is_some_and(|target| target == media.id)
}

/// Size for `media` from the scan-supplied map (issue #62), trying its
/// path then its id (the scan keys the map by id, which for local
/// refs is the same string). Pure.
fn size_for(media: &MediaRef, sizes: &BTreeMap<String, u64>) -> Option<u64> {
    sizes
        .get(local_path(media))
        .or_else(|| sizes.get(&media.id))
        .copied()
}

/// The cached hash for `media` when its stamp still matches the
/// member's scan stamp exactly (size and mtime), else `None`
/// (issue #62). Pure.
fn validated_hash(media: &MediaRef, size: Option<u64>, hashes: &HashCache) -> Option<String> {
    for key in [local_path(media), media.id.as_str()] {
        if let Some(entry) = hashes.get(key) {
            if entry.size == size && entry.modified == media.added_at {
                return Some(entry.sha256.clone());
            }
        }
    }
    None
}

/// Working record for one grouping candidate (issue #62).
struct MemberDraft {
    media: MediaRef,
    normalized_title: String,
    year: Option<i64>,
    family: DuplicateKindFamily,
    size: Option<u64>,
    sha256: Option<String>,
}

/// Group local library refs into duplicate candidates (issue #62).
///
/// Group key: `(normalized clean title, effective year, kind
/// family)`. The clean title is `duplicate_title_key` over the ref
/// title plus its `episode_label` when present (issue #63 made local
/// titles release-clean, which strips episode spans; the label keeps
/// distinct episodes distinct). The year is the ref's year (or the year parsed
/// from its title): members with an unknown year join the bucket of
/// the title/family partition's single known year when there is
/// exactly one; with zero known years they form the `None` bucket,
/// and with several (e.g. a remake pair) unknown-year members stay
/// in their own `None` bucket rather than being guessed into one.
///
/// Only partitions with at least two distinct paths are returned, so
/// distinct titles/years/kinds never merge. Within a group,
/// [`DuplicateClassification::ExactDuplicate`] requires a shared
/// validated content hash, [`DuplicateClassification::LikelyDuplicate`]
/// a shared known size, and everything else is
/// [`DuplicateClassification::Variants`]. Groups sort by
/// `(title, year, family)`; members by size descending (unknown
/// last), then path. Pure: reads only the refs, sizes, and hashes
/// passed in (no filesystem access), so it is safe on the render
/// path over the already moderation-filtered library vec. Grouping
/// only — no file is ever modified.
#[must_use]
pub fn group_duplicates(
    items: &[MediaRef],
    sizes: &BTreeMap<String, u64>,
    hashes: &HashCache,
) -> Vec<DuplicateGroup> {
    // Drafts, deduplicated by path (the scan already dedups, but a
    // repeated ref must never manufacture a "duplicate" of itself).
    let mut seen_paths: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut drafts: Vec<MemberDraft> = Vec::new();
    for media in items {
        if !is_duplicate_candidate(media) {
            continue;
        }
        let mut normalized_title = duplicate_title_key(&media.title);
        // Issue #63: local titles are now release-clean (episode spans
        // stripped), so keep distinct episodes distinct via the label.
        if let Some(label) = &media.episode_label {
            normalized_title.push(' ');
            normalized_title.push_str(&crate::util::normalize(label));
        }
        if normalized_title.is_empty() {
            continue;
        }
        let path = local_path(media).to_string();
        if !seen_paths.insert(path) {
            continue;
        }
        let size = size_for(media, sizes);
        drafts.push(MemberDraft {
            sha256: validated_hash(media, size, hashes),
            year: media.year.or_else(|| parse_year(&media.title)),
            family: DuplicateKindFamily::from_media(media),
            media: media.clone(),
            normalized_title,
            size,
        });
    }

    // Partition by (title, family), resolve unknown years inside the
    // partition, then sub-partition by effective year.
    let mut partitions: BTreeMap<(String, DuplicateKindFamily), Vec<MemberDraft>> = BTreeMap::new();
    for draft in drafts {
        partitions
            .entry((draft.normalized_title.clone(), draft.family))
            .or_default()
            .push(draft);
    }
    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for ((normalized_title, family), members) in partitions {
        let mut known_years: Vec<i64> = members.iter().filter_map(|draft| draft.year).collect();
        known_years.sort_unstable();
        known_years.dedup();
        let only_known_year = (known_years.len() == 1).then(|| known_years[0]);
        let mut buckets: BTreeMap<Option<i64>, Vec<MemberDraft>> = BTreeMap::new();
        for draft in members {
            let effective_year = draft.year.map_or(only_known_year, Some);
            buckets.entry(effective_year).or_default().push(draft);
        }
        for (year, bucket) in buckets {
            if bucket.len() < 2 {
                continue;
            }
            groups.push(build_duplicate_group(
                normalized_title.clone(),
                family,
                year,
                bucket,
            ));
        }
    }
    groups.sort_by(|a, b| {
        (a.normalized_title.as_str(), a.year, a.kind_family).cmp(&(
            b.normalized_title.as_str(),
            b.year,
            b.kind_family,
        ))
    });
    groups
}

/// Assemble one [`DuplicateGroup`] from a same-key bucket of drafts:
/// hash-match states, classification, display title, member order
/// (issue #62). Pure.
fn build_duplicate_group(
    normalized_title: String,
    family: DuplicateKindFamily,
    year: Option<i64>,
    bucket: Vec<MemberDraft>,
) -> DuplicateGroup {
    let display_title = bucket
        .iter()
        .min_by_key(|draft| local_path(&draft.media))
        .map_or_else(String::new, |draft| {
            let cleaned = clean_title_for_lookup(&draft.media.title);
            if cleaned.trim().is_empty() {
                draft.media.title.clone()
            } else {
                cleaned
            }
        });

    let mut hash_counts: BTreeMap<String, usize> = BTreeMap::new();
    for draft in &bucket {
        if let Some(hash) = &draft.sha256 {
            *hash_counts.entry(hash.clone()).or_default() += 1;
        }
    }
    let mut size_counts: BTreeMap<u64, usize> = BTreeMap::new();
    for draft in &bucket {
        if let Some(size) = draft.size {
            *size_counts.entry(size).or_default() += 1;
        }
    }

    let mut members: Vec<DuplicateMember> = bucket
        .into_iter()
        .map(|draft| {
            let hash_state = match &draft.sha256 {
                Some(hash) if hash_counts.get(hash).copied().unwrap_or(0) >= 2 => {
                    DuplicateHashState::ExactMatch(hash.clone())
                }
                Some(hash) => DuplicateHashState::Hashed(hash.clone()),
                None => DuplicateHashState::NotHashed,
            };
            DuplicateMember {
                media: draft.media,
                size: draft.size,
                hash_state,
            }
        })
        .collect();
    members.sort_by(|a, b| {
        let by_size = match (a.size, b.size) {
            (Some(a_size), Some(b_size)) => b_size.cmp(&a_size),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        by_size.then_with(|| a.path().cmp(b.path()))
    });

    let classification = if members
        .iter()
        .any(|member| matches!(member.hash_state, DuplicateHashState::ExactMatch(_)))
    {
        DuplicateClassification::ExactDuplicate
    } else if size_counts.values().any(|count| *count >= 2) {
        DuplicateClassification::LikelyDuplicate
    } else {
        DuplicateClassification::Variants
    };

    DuplicateGroup {
        normalized_title,
        display_title,
        year,
        kind_family: family,
        classification,
        members,
    }
}

/// Drop every hash-cache entry whose `(size, mtime)` stamp no longer
/// matches a current library member, or whose file is gone from the
/// library (issue #62). Called when a scan completes so the
/// in-memory cache stays bounded by the live library. Pure.
pub fn prune_stale_hashes(
    hashes: &mut HashCache,
    items: &[MediaRef],
    sizes: &BTreeMap<String, u64>,
) {
    let mut stamps: BTreeMap<String, (Option<u64>, Option<SystemTime>)> = BTreeMap::new();
    for media in items {
        let stamp = (size_for(media, sizes), media.added_at);
        stamps.insert(local_path(media).to_string(), stamp);
        stamps.insert(media.id.clone(), stamp);
    }
    hashes.retain(|path, entry| {
        stamps
            .get(path)
            .is_some_and(|(size, modified)| entry.size == *size && entry.modified == *modified)
    });
}

/// One episode inside a [`LocalSeriesGroup`] (issue #63): the local
/// ref plus its parsed coordinates and watched mark.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalEpisodeRef {
    /// The local library ref for this episode file (cloned; grouping
    /// never mutates the caller's refs).
    pub media: MediaRef,
    /// Season number (0 is specials, sorting first like
    /// `episode_service::group_episodes`).
    pub season: u32,
    /// Episode number within the season.
    pub episode: u32,
    /// Whether history marks this exact `(season, episode)` of the
    /// series completed (see [`group_local_library`]).
    pub watched: bool,
}

/// All local episodes of one season, ascending by episode number.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalSeasonGroup {
    /// Season number. Season `0` is specials and sorts first.
    pub season: u32,
    /// Episodes of this season, ascending by episode number.
    pub episodes: Vec<LocalEpisodeRef>,
}

/// A local series found by grouping (issue #63): one series title's
/// episode files, seasons ascending, episodes ascending within.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalSeriesGroup {
    /// Display series title (filename clean title, season-folder
    /// series folder, or the first member's ref title — see
    /// `series_display_title`).
    pub title: String,
    /// Seasons in ascending order (season `0`, specials, first).
    pub seasons: Vec<LocalSeasonGroup>,
    /// Total episode files in the group.
    pub episode_count: usize,
    /// Episodes marked watched.
    pub watched_count: usize,
}

/// One row of the grouped local library (issue #63): either a single
/// ref rendered flat (movies, season packs, lone episodes) or a whole
/// local series rendered as seasons of episodes.
#[derive(Debug, Clone, PartialEq)]
pub enum LocalLibraryEntry {
    /// A ref that stays flat, exactly as the ungrouped grid showed it
    /// (boxed: refs are large, see the Series arm).
    Single(Box<MediaRef>),
    /// Two or more episode files of one series, grouped (boxed: the
    /// group is far larger than a single ref).
    Series(Box<LocalSeriesGroup>),
}

/// The series display title for one local ref (issue #63): the
/// release clean title of the file stem when the stem itself parses
/// an episode/season (`Show.S01E02.mkv` → `Show` — this is what keeps
/// files whose NFO `<title>` is an episode name grouping under their
/// series); else the grandparent folder's clean title when the parent
/// folder is a season folder (`Show/Season 1/01.mkv` → `Show`); else
/// the ref's own title. A clean title that merely echoes the stem
/// (e.g. a file named only `S01E02.mkv`) is not a series name. Pure.
fn series_display_title(media: &MediaRef) -> String {
    let path = Path::new(local_path(media));
    let stem = path
        .file_stem()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let meaningful = |cleaned: &str, source: &str| -> Option<String> {
        let cleaned = cleaned.trim();
        if cleaned.is_empty() || crate::util::normalize(cleaned) == crate::util::normalize(source) {
            None
        } else {
            Some(cleaned.to_string())
        }
    };
    let parsed = crate::release::parse(&stem);
    if parsed.episode.is_some() || parsed.season.is_some() {
        if let Some(title) = meaningful(&parsed.clean_title, &stem) {
            return title;
        }
    }
    if let Some(parent) = path.parent() {
        let parent_name = parent
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let parent_parsed = crate::release::parse(&parent_name);
        if parent_parsed.season.is_some() && parent_parsed.episode.is_none() {
            if let Some(grandparent_name) = parent
                .parent()
                .and_then(|dir| dir.file_name())
                .map(|name| name.to_string_lossy().into_owned())
            {
                let cleaned = crate::release::parse(&grandparent_name).clean_title;
                if let Some(title) = meaningful(&cleaned, &grandparent_name) {
                    return title;
                }
            }
        }
    }
    media.title.clone()
}

/// Group local episode refs into series → seasons → episodes for the
/// Library view (issue #63), mirroring `episode_service::group_episodes`
/// ordering: seasons ascending (season `0` specials first), episodes
/// ascending within a season, duplicate coordinates keeping their
/// relative (stable-sort) input order.
///
/// Only refs whose `episode_label` parses to both a season and an
/// episode are candidates, and a candidate set becomes a
/// [`LocalLibraryEntry::Series`] only with at least two episode
/// files — lone episodes, season packs (`Sxx` label only) and movies
/// stay [`LocalLibraryEntry::Single`] in their original position, so
/// filename-only libraries keep their flat membership/order. The
/// series key is the normalized `series_display_title`, so
/// `Show.S01E01.mkv` files group together even when an episode NFO
/// `<title>` names each episode instead of the series.
///
/// `watched_episodes` maps `util::normalize`d series title → completed
/// `(season, episode)` coordinates (build it from history with
/// `history_service::completed_episode_coords`); an episode also
/// counts as watched when its own ref title's normalized form carries
/// the coordinate (episode-title history rows). Entries emit in
/// first-appearance order: a series appears where its first member
/// sat in `items`. Pure: reads only the refs and map passed in.
#[must_use]
pub fn group_local_library(
    items: &[MediaRef],
    watched_episodes: &BTreeMap<String, BTreeSet<(u32, u32)>>,
) -> Vec<LocalLibraryEntry> {
    let mut drafts: Vec<LocalEpisodeDraft> = Vec::new();
    let mut by_key: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for media in items {
        let Some(info) = media.episode_label.as_deref().map(crate::release::parse) else {
            continue;
        };
        let (Some(season), Some(episode)) = (info.season, info.episode) else {
            continue;
        };
        let display = series_display_title(media);
        let key = crate::util::normalize(&display);
        if key.is_empty() {
            continue;
        }
        by_key.entry(key.clone()).or_default().push(drafts.len());
        drafts.push(LocalEpisodeDraft {
            season,
            episode,
            display,
            media: media.clone(),
        });
    }

    // Only keys with at least two episode files form a series.
    let mut series_by_key: BTreeMap<String, LocalSeriesGroup> = BTreeMap::new();
    for (key, indices) in &by_key {
        if indices.len() >= 2 {
            series_by_key.insert(
                key.clone(),
                build_local_series(key, indices, &drafts, watched_episodes),
            );
        }
    }

    // Emit in first-appearance order: a series takes its first
    // member's slot; later members are absorbed into it.
    let mut emitted: BTreeSet<String> = BTreeSet::new();
    let mut entries = Vec::with_capacity(items.len());
    for media in items {
        let key = media
            .episode_label
            .as_deref()
            .map(crate::release::parse)
            .and_then(|info| match (info.season, info.episode) {
                (Some(_), Some(_)) => Some(crate::util::normalize(&series_display_title(media))),
                _ => None,
            });
        if let Some(key) = key {
            if let Some(series) = series_by_key.get(&key) {
                if emitted.insert(key) {
                    entries.push(LocalLibraryEntry::Series(Box::new(series.clone())));
                }
                continue;
            }
        }
        entries.push(LocalLibraryEntry::Single(Box::new(media.clone())));
    }
    entries
}

/// Working record for one grouping candidate (issue #63).
struct LocalEpisodeDraft {
    season: u32,
    episode: u32,
    display: String,
    media: MediaRef,
}

/// Assemble one [`LocalSeriesGroup`] from a key's candidate drafts
/// (issue #63): stable coordinate sort (mirroring
/// `episode_service::group_episodes`), season bucketing, watched
/// marks from `watched_episodes` by series key or the episode ref's
/// own normalized title. Pure.
fn build_local_series(
    key: &str,
    indices: &[usize],
    drafts: &[LocalEpisodeDraft],
    watched_episodes: &BTreeMap<String, BTreeSet<(u32, u32)>>,
) -> LocalSeriesGroup {
    let mut members: Vec<&LocalEpisodeDraft> =
        indices.iter().map(|index| &drafts[*index]).collect();
    members.sort_by_key(|draft| (draft.season, draft.episode));
    let display = members
        .iter()
        .map(|draft| draft.display.clone())
        .find(|title| !title.is_empty())
        .unwrap_or_default();
    let mut seasons: Vec<LocalSeasonGroup> = Vec::new();
    let mut watched_count = 0_usize;
    for draft in members {
        let watched = watched_episodes
            .get(key)
            .is_some_and(|coords| coords.contains(&(draft.season, draft.episode)))
            || watched_episodes
                .get(&crate::util::normalize(&draft.media.title))
                .is_some_and(|coords| coords.contains(&(draft.season, draft.episode)));
        if watched {
            watched_count += 1;
        }
        let episode_ref = LocalEpisodeRef {
            media: draft.media.clone(),
            season: draft.season,
            episode: draft.episode,
            watched,
        };
        match seasons.last_mut() {
            Some(current) if current.season == draft.season => {
                current.episodes.push(episode_ref);
            }
            _ => seasons.push(LocalSeasonGroup {
                season: draft.season,
                episodes: vec![episode_ref],
            }),
        }
    }
    LocalSeriesGroup {
        title: display,
        seasons,
        episode_count: indices.len(),
        watched_count,
    }
}

/// One file an opt-in hashing job should read (issue #62): a group
/// member plus the scan stamp its hash must validate against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HashTarget {
    /// File path to read.
    pub path: String,
    /// Expected size from the scan/index stamp, when known.
    pub size: Option<u64>,
    /// Expected modified time from the scan stamp, when known.
    pub modified: Option<SystemTime>,
}

/// The files worth hashing for `groups` (issue #62): members of a
/// shared-size subgroup only (identical content implies identical
/// size, so reading a different-size variant can never prove an
/// exact duplicate), with a known scan size, and without an already
/// validated hash. Deterministic path order; pure.
#[must_use]
pub fn duplicate_hash_targets(groups: &[DuplicateGroup], hashes: &HashCache) -> Vec<HashTarget> {
    let mut targets: Vec<HashTarget> = Vec::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for group in groups {
        let mut size_counts: BTreeMap<u64, usize> = BTreeMap::new();
        for member in &group.members {
            if let Some(size) = member.size {
                *size_counts.entry(size).or_default() += 1;
            }
        }
        for member in &group.members {
            let Some(size) = member.size else {
                continue;
            };
            if size_counts.get(&size).copied().unwrap_or(0) < 2 {
                continue;
            }
            if member.hash_state.sha256().is_some()
                || validated_hash(&member.media, member.size, hashes).is_some()
            {
                continue;
            }
            let path = member.path().to_string();
            if seen.insert(path.clone()) {
                targets.push(HashTarget {
                    path,
                    size: member.size,
                    modified: member.media.added_at,
                });
            }
        }
    }
    targets.sort_by(|a, b| a.path.cmp(&b.path));
    targets
}

/// Running counts from a hashing job (issue #62): files finished (or
/// failed) so far, and the job's total. Totals are known upfront
/// here (the candidate list is fixed at job start), unlike a scan
/// walk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HashProgress {
    /// Targets processed so far (hashed, skipped, or failed).
    pub completed: usize,
    /// Targets in this job.
    pub total: usize,
}

/// Outcome of [`hash_candidate_files`] (issue #62). Partial hashes
/// are kept on cancellation/abort: each finished file's digest is
/// valid for the stamp it was read under, and grouping revalidates
/// before attaching any of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HashJobOutcome {
    /// Validated hashes for the files finished before the job ended.
    pub hashes: Vec<FileHash>,
    /// Targets processed (hashed or failed) before the job ended.
    pub completed_files: usize,
    /// Targets that could not be hashed (unreadable, or their
    /// on-disk stamp no longer matched the scan stamp).
    pub failed_files: usize,
    /// The job stopped early because its cancel token fired.
    pub cancelled: bool,
    /// The job stopped early because `should_abort` fired (playback
    /// started; see [`hash_candidate_files`]).
    pub aborted_for_playback: bool,
}

/// Why a single-file hash stopped (issue #62, internal).
enum HashInterrupt {
    /// The cancel token fired.
    Cancelled,
    /// The abort predicate fired (playback started).
    AbortedForPlayback,
}

/// Hash one target file: stream it through SHA-256 in chunks,
/// polling cancellation/abort before every chunk. Returns `Ok(None)`
/// for a file that cannot be hashed (unreadable, or its current
/// `(size, mtime)` no longer matches the expected scan stamp — the
/// file changed since the scan, so a digest computed now could not
/// be validated against the member later). Read-only: the file is
/// opened for reading only and never modified. Filesystem work:
/// call from a background executor only.
fn hash_one_file(
    target: &HashTarget,
    cancel: &CancelToken,
    should_abort: &(dyn Fn() -> bool + Send + Sync),
) -> Result<Option<FileHash>, HashInterrupt> {
    const CHUNK_BYTES: usize = 64 * 1024;

    if cancel.is_cancelled() {
        return Err(HashInterrupt::Cancelled);
    }
    if should_abort() {
        return Err(HashInterrupt::AbortedForPlayback);
    }
    let Ok(mut file) = std::fs::File::open(&target.path) else {
        return Ok(None);
    };
    let metadata = file.metadata().ok();
    let actual_size = metadata.as_ref().map(std::fs::Metadata::len);
    let actual_modified = metadata.and_then(|meta| meta.modified().ok());
    if target.size.is_some() && actual_size != target.size {
        return Ok(None);
    }
    if target.modified.is_some() && actual_modified != target.modified {
        return Ok(None);
    }

    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    loop {
        if cancel.is_cancelled() {
            return Err(HashInterrupt::Cancelled);
        }
        if should_abort() {
            return Err(HashInterrupt::AbortedForPlayback);
        }
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(_) => return Ok(None),
        }
    }
    Ok(Some(FileHash {
        path: target.path.clone(),
        sha256: format!("{:x}", hasher.finalize()),
        size: actual_size,
        modified: actual_modified,
    }))
}

/// Hash every target's full contents with streaming SHA-256
/// (issue #62): each file is read in 64 KiB chunks on the caller's
/// (background) thread, polling `cancel` and `should_abort` before
/// every file and every chunk, so cancellation is prompt even
/// mid-file. `should_abort` is the never-during-playback guard: the
/// shell refuses to START a job while a player session is active and
/// then flips a shared flag the moment one starts, and this job
/// aborts (keeping finished hashes) as soon as it observes it.
/// `on_progress` fires after each processed target. Read-only —
/// target files are opened for reading only, never modified.
/// Filesystem work: call from a background executor only.
#[must_use]
pub fn hash_candidate_files(
    targets: &[HashTarget],
    cancel: &CancelToken,
    should_abort: &(dyn Fn() -> bool + Send + Sync),
    on_progress: &(dyn Fn(HashProgress) + Send + Sync),
) -> HashJobOutcome {
    let mut outcome = HashJobOutcome::default();
    for target in targets {
        if cancel.is_cancelled() {
            outcome.cancelled = true;
            break;
        }
        if should_abort() {
            outcome.aborted_for_playback = true;
            break;
        }
        match hash_one_file(target, cancel, should_abort) {
            Ok(Some(hash)) => outcome.hashes.push(hash),
            Ok(None) => outcome.failed_files += 1,
            Err(HashInterrupt::Cancelled) => {
                outcome.cancelled = true;
                break;
            }
            Err(HashInterrupt::AbortedForPlayback) => {
                outcome.aborted_for_playback = true;
                break;
            }
        }
        outcome.completed_files += 1;
        on_progress(HashProgress {
            completed: outcome.completed_files,
            total: targets.len(),
        });
    }
    outcome
}

/// Parsed release facts for one path: the stem parse plus the parent
/// folder-name parse (issue #63). Season/episode/quality combine
/// per-field (stem wins, parent fills) so the usual layouts —
/// `Show.S01E02.mkv`, `Show Season 1/track.mkv`,
/// `Show/Season 1/01.mkv` — all yield their numbers; kind detection
/// keeps the historical stem-first order in [`kind_from_facts`].
struct FilenameFacts {
    stem: crate::release::ReleaseInfo,
    parent: crate::release::ReleaseInfo,
    parent_name: String,
}

impl FilenameFacts {
    fn season(&self) -> Option<u32> {
        self.stem.season.or(self.parent.season)
    }

    fn episode(&self) -> Option<u32> {
        self.stem.episode.or(self.parent.episode)
    }

    fn quality(&self) -> Option<u32> {
        self.stem.quality.or(self.parent.quality)
    }
}

fn filename_facts(path: &Path, stem_title: &str) -> FilenameFacts {
    let parent_name = path
        .parent()
        .and_then(|dir| dir.file_name())
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let parent = if parent_name.is_empty() {
        crate::release::ReleaseInfo::default()
    } else {
        crate::release::parse(&parent_name)
    };
    FilenameFacts {
        stem: crate::release::parse(stem_title),
        parent,
        parent_name,
    }
}

/// Kind from effective coordinates (issue #63): an episode number
/// makes an episode, a season alone makes a season, else a plain
/// local video. This is the old `kind_for` order with the stem/parent
/// facts already combined per-field.
const fn kind_from_coords(season: Option<u32>, episode: Option<u32>) -> MediaKind {
    if episode.is_some() {
        MediaKind::Episode
    } else if season.is_some() {
        MediaKind::Season
    } else {
        MediaKind::LocalVideo
    }
}

/// `SxxExx` label in the HistoryItem spelling, `Sxx` for a bare
/// season, `None` without a season (issue #63; mirrors
/// `search_service`'s pack/episode labels).
fn episode_label_for(season: Option<u32>, episode: Option<u32>) -> Option<String> {
    match (season, episode) {
        (Some(season), Some(episode)) => Some(format!("S{season:02}E{episode:02}")),
        (Some(season), None) => Some(format!("S{season:02}")),
        _ => None,
    }
}

/// Same-stem subtitle sidecars for `video` (issue #63, store-only):
/// files in the same directory whose name is `{stem}` or
/// `{stem}.<tag>` plus `.srt`/`.vtt`/`.ass`/`.ssa` (the Jellyfin
/// `movie.en.srt` shape included), case-insensitive on the extension
/// and stem, sorted by path for determinism. A missing/unreadable
/// directory yields an empty list. Filesystem probe; call from a
/// background executor only (as [`media_ref_for`] already is).
fn subtitle_sidecars_for(video: &Path) -> Vec<PathBuf> {
    const SUBTITLE_EXTS: &[&str] = &["srt", "vtt", "ass", "ssa"];
    let Some(dir) = video.parent() else {
        return Vec::new();
    };
    let Some(stem) = video.file_stem() else {
        return Vec::new();
    };
    let stem_lower = stem.to_string_lossy().to_ascii_lowercase();
    let mut sidecars: Vec<PathBuf> = std::fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
                .map(|entry| entry.path())
                .filter(|candidate| {
                    let Some(ext) = candidate.extension().and_then(|ext| ext.to_str()) else {
                        return false;
                    };
                    if !SUBTITLE_EXTS
                        .iter()
                        .any(|known| ext.eq_ignore_ascii_case(known))
                    {
                        return false;
                    }
                    let candidate_stem = candidate
                        .file_stem()
                        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
                        .to_ascii_lowercase();
                    candidate_stem == stem_lower
                        || candidate_stem
                            .strip_prefix(&stem_lower)
                            .is_some_and(|rest| rest.starts_with('.'))
                })
                .collect()
        },
    );
    sidecars.sort();
    sidecars
}

/// Build the UI reference for one local video file, Jellyfin-style:
/// parsed release facts (clean title, year, quality, season/episode —
/// issue #63, via [`crate::release::parse`] on the stem plus the
/// parent folder) threaded onto the ref instead of discarded, and
/// poster artwork resolved from sidecar images next to the file
/// before any remote lookup is attempted by the caller's enrichment
/// pass.
///
/// Sibling `.nfo` precedence (the `.nfo` is user-owned metadata, MORE
/// authoritative than anything derived from the filename), per field:
/// - title: non-blank NFO `<title>`, else `<originaltitle>`, else the
///   release clean title, else the raw stem.
/// - year: NFO `<year>`, else the year of NFO `<premiered>`, >
///   filename/folder-parsed year.
/// - season/episode: NFO `<season>`/`<episode>` override the
///   filename-derived numbers per-field (mirroring title/year); the
///   filename parse fills whichever the NFO lacks. The effective
///   pair drives both `kind` and `episode_label`.
/// - genres / overview (`<plot>`, else `<outline>`) / rating / cast
///   (`<actor>` names) / director / runtime (`<runtime>` minutes →
///   `runtime_secs`): filled from the NFO; absent fields stay empty.
/// - quality: release-parser height from the stem (parent folder as
///   fallback); the NFO carries no quality signal.
/// - subtitle sidecars: same-stem subtitle files, stored for the
///   player slice (issue #63; no player wiring here).
/// - poster: UNCHANGED — see `local_artwork_for_inner` (stem sidecar >
///   single-video folder art > NFO poster/thumb ref > remote).
///
/// A missing, unreadable, or malformed `.nfo` never fails the scan:
/// each field degrades independently to the filename-derived value.
fn media_ref_for(path: &Path) -> MediaRef {
    let filename_title = path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    let facts = filename_facts(path, &filename_title);
    let filename_year = parse_year(&filename_title)
        .or(facts.stem.year)
        .or_else(|| parse_year(&facts.parent_name))
        .or(facts.parent.year);
    let nfo = sibling_nfo_metadata(path);
    let clean_title = {
        let cleaned = facts.stem.clean_title.trim();
        if cleaned.is_empty() {
            filename_title.clone()
        } else {
            cleaned.to_string()
        }
    };
    let mut title = clean_title;
    let mut year = filename_year;
    let mut season = facts.season();
    let mut episode = facts.episode();
    let mut overview = String::new();
    let mut rating = None;
    let mut genres = Vec::new();
    let mut cast = Vec::new();
    let mut director = Vec::new();
    let mut runtime_secs = None;
    if let Some(meta) = &nfo {
        if let Some(nfo_title) = meta.title.as_ref().or(meta.original_title.as_ref()) {
            title.clone_from(nfo_title);
        }
        if let Some(nfo_year) = meta.year {
            year = Some(nfo_year);
        }
        if let Some(nfo_season) = meta.season {
            season = Some(nfo_season);
        }
        if let Some(nfo_episode) = meta.episode {
            episode = Some(nfo_episode);
        }
        if let Some(nfo_overview) = &meta.overview {
            overview.clone_from(nfo_overview);
        }
        rating = meta.rating;
        genres.clone_from(&meta.genres);
        cast.clone_from(&meta.cast);
        director.clone_from(&meta.director);
        runtime_secs = meta
            .runtime_minutes
            .and_then(|minutes| u64::try_from(minutes).ok())
            .and_then(|minutes| minutes.checked_mul(60));
    }
    let kind = kind_from_coords(season, episode);
    MediaRef {
        id: path.display().to_string(),
        title,
        year,
        kind,
        external_ids: ExternalIds::default(),
        kind_label: super::kind_label_for(kind).to_string(),
        source_label: "Local Library".to_string(),
        quality: facts.quality(),
        seeds: 0,
        episode_label: episode_label_for(season, episode),
        play_target: Some(path.display().to_string()),
        poster_path: local_artwork_for_inner(path, nfo.as_ref()),
        backdrop_path: None,
        overview,
        rating,
        genres,
        cast,
        director,
        runtime_secs,
        subtitle_sidecars: subtitle_sidecars_for(path),
        added_at: modified_at(path),
        progress: None,
        resume_position_secs: None,
        // Built from a path the walk just yielded: present by
        // construction (issue #60). A later deletion is caught by the
        // play-time recheck, not here.
        available: true,
    }
}

/// [`MediaKind::Episode`] when [`crate::release::parse`] finds an
/// episode in the file stem, falling back to the parent folder name
/// (the usual `Show.S01E02.mkv` / `Show Season 1/track.mkv` layouts);
/// [`MediaKind::Season`] when only a season is parsed there; otherwise
/// [`MediaKind::LocalVideo`]. Both Episode and Season shim-label as
/// `series`, LocalVideo as `movie`, so catalog Movies/Series filters
/// behave over the local library exactly as before. Pure. (Issue #63:
/// now delegates to the shared [`filename_facts`] parse so the kind,
/// label, clean title and quality all read the same facts; the
/// stem/parent combine is per-field, which only differs from the old
/// whole-parse fallback when stem and parent each carry half a
/// coordinate — the combination the grouping needs.)
#[cfg(test)]
fn kind_for(path: &Path, title: &str) -> MediaKind {
    let facts = filename_facts(path, title);
    kind_from_coords(facts.season(), facts.episode())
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
/// per-field instead of failing the whole parse. Issue #63 threads
/// `original_title` (title fallback), `runtime_minutes`, cast,
/// director and episode season/episode onto the ref.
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
    /// Every `<actor>` person name (issue #63): the nested `<name>`
    /// when present, else the plain payload text.
    cast: Vec<String>,
    /// Every `<director>` person name (issue #63), same rule as cast.
    director: Vec<String>,
    /// `<season>` for episode NFOs (0..=99; 0 is specials).
    season: Option<u32>,
    /// `<episode>` for episode NFOs (0..=999).
    episode: Option<u32>,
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
        cast: values("actor")
            .iter()
            .filter_map(|value| nfo_person_name(value))
            .collect(),
        director: values("director")
            .iter()
            .filter_map(|value| nfo_person_name(value))
            .collect(),
        season: first("season")
            .and_then(|value| value.parse::<i64>().ok())
            .and_then(|season| u32::try_from(season).ok())
            .filter(|season| *season <= 99),
        episode: first("episode")
            .and_then(|value| value.parse::<i64>().ok())
            .and_then(|episode| u32::try_from(episode).ok())
            .filter(|episode| *episode <= 999),
    }
}

/// One `<actor>`/`<director>` payload → the person name (issue #63):
/// the nested `<name>…</name>` when the payload carries one (the
/// Kodi `<actor><name>…<role>…` shape), else the payload with any
/// remaining tags stripped. Blank results are `None`. Pure.
fn nfo_person_name(payload: &str) -> Option<String> {
    if payload.contains('<') {
        if let Some(name) = nfo_tag_values(payload, "name").into_iter().next() {
            return Some(name);
        }
        let mut stripped = String::with_capacity(payload.len());
        let mut rest = payload;
        while let Some(open) = rest.find('<') {
            stripped.push_str(&rest[..open]);
            match rest[open..].find('>') {
                Some(close) => rest = &rest[open + close + 1..],
                None => break,
            }
        }
        let cleaned = stripped.trim().to_string();
        return (!cleaned.is_empty()).then_some(cleaned);
    }
    let trimmed = payload.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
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

/// ALL local matches for a structured query (issue #64), best scores
/// first — the all-matches counterpart of [`find_local_with`]'s single
/// best hit. Title terms score through `library::search_all` (the same
/// filename scoring `library::search` picks its best from); with no
/// terms, every local ref is a candidate. Person/genre/year/kind
/// constraints from the query then filter (`StructuredQuery::
/// local_passes`); episode requests tier-order instead of filtering.
/// Capped at 24 hits (see `LOCAL_SEARCH_LIMIT`).
#[must_use]
pub fn search_local_structured(
    settings_dirs: &[String],
    query: &super::query_translation::StructuredQuery,
    raw: &str,
) -> Vec<MediaRef> {
    let dirs = directories_with(settings_dirs);
    let mut candidates: Vec<MediaRef> = if !query.terms.is_empty() {
        library::search_all(&dirs, &query.terms)
            .iter()
            .map(|path| media_ref_for(path))
            .collect()
    } else if query.has_constraints() {
        // Terms-free structured query (person/genre/year/kind/episode
        // only): every local ref is a candidate and the query's own
        // predicates decide — the filename scoring has no text to
        // score against.
        list_local_with(settings_dirs)
    } else {
        library::search_all(&dirs, &query.search_text(raw))
            .iter()
            .map(|path| media_ref_for(path))
            .collect()
    };
    candidates.retain(|media| query.local_passes(media));
    // Episode requests tier-order (exact episode first) instead of
    // filtering, mirroring the CLI: every surviving ref stays, the
    // requested episode surfaces. Stable sort keeps the filename
    // scoring order inside each tier.
    candidates.sort_by_key(|media| local_episode_tier(media, query));
    candidates.truncate(LOCAL_SEARCH_LIMIT);
    candidates
}

/// Cap on structured local matches (issue #64), mirroring the catalog
/// search limit in `search_service`.
const LOCAL_SEARCH_LIMIT: usize = 24;

/// Episode tier of one local ref under a structured query, mirroring
/// the CLI tiers (`run::episode_tier`) over the ref's `episode_label`:
/// exact episode 0; with an episode requested, a matching-season
/// label without an episode (a season pack) 2; everything else 4.
/// Season-only queries tier every matching-season ref 0. No season
/// requested: 0 for all (the caller's order stands). Local labels
/// carry a single episode, so the CLI's range/covering-pack tiers
/// (1/3) cannot occur here. Pure.
#[must_use]
pub fn local_episode_tier(
    media: &MediaRef,
    query: &super::query_translation::StructuredQuery,
) -> u8 {
    let Some(season) = query.season else {
        return 0;
    };
    let info = media.episode_label.as_deref().map(crate::release::parse);
    let (ref_season, ref_episode) = info.map_or((None, None), |info| (info.season, info.episode));
    query.episode.map_or_else(
        || {
            if ref_season == Some(season) {
                0
            } else {
                4
            }
        },
        |wanted| {
            if ref_season == Some(season) && ref_episode == Some(wanted) {
                0
            } else if ref_season == Some(season) && ref_episode.is_none() {
                2
            } else {
                4
            }
        },
    )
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
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{
        clean_title_for_lookup, decode_xml_entities, duplicate_hash_targets, duplicate_summary,
        group_duplicates, group_local_library, hash_candidate_files, kind_for,
        list_local_indexed_at, list_local_with_report, local_artwork_for, local_episode_tier,
        media_ref_for, missing_local_file_reason, parse_nfo_metadata, parse_nfo_poster, parse_year,
        prune_stale_hashes, read_nfo_text, recently_added, search_local_structured, CancelToken,
        DuplicateClassification, DuplicateGroup, DuplicateHashState, DuplicateMember, FileHash,
        HashCache, HashTarget, IndexedScanOutcome, LocalLibraryEntry, MAX_NFO_BYTES,
    };
    use crate::vistora::services::{kind_label_for, MediaKind, MediaRef};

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
    fn local_episode_tier_mirrors_cli_exact_pack_rest() {
        use crate::vistora::services::query_translation::translate;

        let query = translate("Dark S01E02", &[]);
        let mut exact = ref_at("/lib/Dark.S01E02.mkv", None);
        exact.episode_label = Some("S01E02".to_string());
        let mut pack = ref_at("/lib/Dark.S01.mkv", None);
        pack.episode_label = Some("S01".to_string());
        let mut other_episode = ref_at("/lib/Dark.S01E03.mkv", None);
        other_episode.episode_label = Some("S01E03".to_string());
        let plain = ref_at("/lib/Dark (2020).mkv", None);

        assert_eq!(local_episode_tier(&exact, &query), 0);
        assert_eq!(local_episode_tier(&pack, &query), 2);
        assert_eq!(local_episode_tier(&other_episode, &query), 4);
        assert_eq!(local_episode_tier(&plain, &query), 4);

        // No season requested: every ref tiers 0 (stable order stands).
        let movie_query = translate("Dark", &[]);
        assert_eq!(local_episode_tier(&exact, &movie_query), 0);
        assert_eq!(local_episode_tier(&plain, &movie_query), 0);
    }

    #[test]
    fn search_local_structured_returns_all_matches_not_just_best() {
        use crate::vistora::services::query_translation::translate;

        let dir = tempfile::tempdir().expect("tempdir");
        for name in ["Dune (1984).mkv", "Dune (2021).mkv", "Other (2020).mkv"] {
            std::fs::write(dir.path().join(name), b"x").expect("video");
        }
        let dirs = vec![dir.path().to_string_lossy().into_owned()];

        // Both Dune files match the title terms (find_local_with would
        // return only the best one); the year clause then narrows.
        let query = translate("Dune", &[]);
        let hits = search_local_structured(&dirs, &query, "Dune");
        let ids: Vec<&str> = hits.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids.len(), 2, "hits: {ids:?}");
        assert!(ids.iter().any(|id| id.contains("1984")), "{ids:?}");
        assert!(ids.iter().any(|id| id.contains("2021")), "{ids:?}");

        let query = translate("Dune before 2020", &[]);
        let hits = search_local_structured(&dirs, &query, "Dune before 2020");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].id.contains("1984"), "{}", hits[0].id);
    }

    #[test]
    fn search_local_structured_matches_person_and_genre_from_nfo() {
        use crate::vistora::services::query_translation::{genre_vocab, translate};

        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("Ensemble (2020).mkv"), b"x").expect("video");
        std::fs::write(
            dir.path().join("Ensemble (2020).nfo"),
            "<movie><title>Ensemble</title><year>2020</year>\
             <genre>Drama</genre>\
             <actor><name>Jane Doe</name><role>Lead</role></actor>\
             <director>Dir One</director></movie>",
        )
        .expect("nfo");
        std::fs::write(dir.path().join("Other (2019).mkv"), b"x").expect("video");
        let dirs = vec![dir.path().to_string_lossy().into_owned()];
        let vocab = genre_vocab();

        // Person-only query: terms are empty, so every local ref is a
        // candidate and the cast/director constraint decides.
        let query = translate("with Jane Doe", &vocab);
        let hits = search_local_structured(&dirs, &query, "with Jane Doe");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].id.contains("Ensemble"), "{}", hits[0].id);

        let query = translate("directed by Dir One", &vocab);
        let hits = search_local_structured(&dirs, &query, "directed by Dir One");
        assert_eq!(hits.len(), 1, "{hits:?}");

        let query = translate("with Nobody Here", &vocab);
        assert_eq!(
            search_local_structured(&dirs, &query, "with Nobody Here"),
            Vec::<MediaRef>::new()
        );

        // Genre-only query over the NFO genre.
        let query = translate("Drama movies", &vocab);
        let hits = search_local_structured(&dirs, &query, "Drama movies");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].id.contains("Ensemble"), "{}", hits[0].id);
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
    fn issue62_duplicate_kind_family_from_media_uses_structured_kind_only() {
        use super::DuplicateKindFamily;

        fn with_label(kind: MediaKind, label: &str) -> MediaRef {
            let mut item = dup_ref("/lib/x", "X", None, kind, None);
            item.kind_label = label.to_string();
            item
        }

        // Every structured variant maps by kind alone (labels here are
        // the canonical `kind_label_for` spellings `dup_ref` sets).
        for (kind, expected) in [
            (MediaKind::Movie, DuplicateKindFamily::Movie),
            (MediaKind::LocalVideo, DuplicateKindFamily::Movie),
            (MediaKind::ExternalRef, DuplicateKindFamily::Movie),
            (MediaKind::Series, DuplicateKindFamily::Series),
            (MediaKind::Season, DuplicateKindFamily::Series),
            (MediaKind::Episode, DuplicateKindFamily::Series),
            (MediaKind::LocalAudio, DuplicateKindFamily::Audio),
            (MediaKind::Generic, DuplicateKindFamily::Other),
        ] {
            let item = dup_ref("/lib/x", "X", None, kind, None);
            assert_eq!(DuplicateKindFamily::from_media(&item), expected, "{kind:?}");
        }

        // Generic is Other regardless of the legacy label — including
        // labels that used to partition it into a family.
        for label in ["movie", "series", "audio", "episode", "", "podcast"] {
            let item = with_label(MediaKind::Generic, label);
            assert_eq!(
                DuplicateKindFamily::from_media(&item),
                DuplicateKindFamily::Other,
                "Generic + {label:?}"
            );
        }

        // Contradictory structured kind + label: the kind wins.
        for (kind, label, expected) in [
            (MediaKind::Movie, "series", DuplicateKindFamily::Movie),
            (MediaKind::Series, "movie", DuplicateKindFamily::Series),
            (MediaKind::LocalAudio, "movie", DuplicateKindFamily::Audio),
            (MediaKind::Episode, "movie", DuplicateKindFamily::Series),
            (MediaKind::LocalVideo, "series", DuplicateKindFamily::Movie),
        ] {
            let item = with_label(kind, label);
            assert_eq!(
                DuplicateKindFamily::from_media(&item),
                expected,
                "{kind:?} + {label:?}"
            );
        }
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
