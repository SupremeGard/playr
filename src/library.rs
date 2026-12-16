//! Find a film among files the user already owns.
//!
//! `playr "some film"` checks a local library before falling back to the
//! Internet Archive. Only filenames are matched, so nothing is downloaded or
//! indexed permanently; the scan is a walk over a few directories.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use tracing::debug;

/// How deep the walk descends; guards against symlink-heavy trees.
const MAX_DEPTH: usize = 8;

/// Extensions treated as playable films.
const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "ogv", "avi", "mov", "flv", "wmv", "ts", "m2ts", "mpg", "mpeg",
];

/// Directories to search, in priority order.
///
/// Explicit `--library` flags win; otherwise `PLAYR_LIBRARY` (colon-separated
/// paths); otherwise `~/Videos`, `~/Movies` and `~/Downloads` when they exist.
#[must_use]
pub(crate) fn directories(explicit: &[PathBuf]) -> Vec<PathBuf> {
    directories_with_missing(explicit).0
}

/// [`directories`] plus the configured-but-missing paths it filtered out.
///
/// Explicit and `PLAYR_LIBRARY` entries that are not existing directories
/// are reported as missing, so a caller can tell the user *which*
/// configured folder vanished instead of presenting an empty library.
/// The built-in home defaults are candidates, not configuration: ones
/// that do not exist are simply absent, exactly as before.
#[must_use]
pub(crate) fn directories_with_missing(explicit: &[PathBuf]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    if !explicit.is_empty() {
        return partition_directories(explicit.iter().cloned());
    }

    if let Some(list) = env::var_os("PLAYR_LIBRARY") {
        let dirs: Vec<PathBuf> = env::split_paths(&list).collect();
        if !dirs.is_empty() {
            return partition_directories(dirs.into_iter());
        }
    }

    let Some(home) = env::var_os("HOME") else {
        return (Vec::new(), Vec::new());
    };
    let home = PathBuf::from(home);
    (
        only_directories(
            ["Videos", "Movies", "Downloads"]
                .iter()
                .map(|name| home.join(name)),
        ),
        Vec::new(),
    )
}

fn only_directories(paths: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    paths.filter(|path| path.is_dir()).collect()
}

/// Split `paths` into the existing directories and everything else
/// (missing, or a non-directory), preserving order in both halves.
fn partition_directories(paths: impl Iterator<Item = PathBuf>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut existing = Vec::new();
    let mut missing = Vec::new();
    for path in paths {
        if path.is_dir() {
            existing.push(path);
        } else {
            missing.push(path);
        }
    }
    (existing, missing)
}

/// Cap on unreadable paths retained in a [`ScanReport`]: the count is
/// exact, but the names shown are only the first few, so a pathological
/// tree cannot grow the report without bound.
const MAX_SCAN_REPORT_PATHS: usize = 3;

/// What a library walk could not fully scan, in the order it was met.
///
/// `missing_dirs` holds top-level directories that are not existing
/// directories plus, when threaded in by the caller, configured folders
/// the resolver filtered out (see [`directories_with_missing`]).
/// `unreadable_paths` keeps at most [`MAX_SCAN_REPORT_PATHS`] names;
/// `unreadable_count` counts every unreadable directory/entry skipped.
/// `depth_capped` records that the `MAX_DEPTH` descent limit cut the
/// walk short somewhere.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) struct ScanReport {
    pub(crate) missing_dirs: Vec<PathBuf>,
    pub(crate) unreadable_paths: Vec<PathBuf>,
    pub(crate) unreadable_count: usize,
    pub(crate) depth_capped: bool,
}

impl ScanReport {
    fn note_unreadable(&mut self, path: PathBuf) {
        self.unreadable_count += 1;
        if self.unreadable_paths.len() < MAX_SCAN_REPORT_PATHS {
            self.unreadable_paths.push(path);
        }
    }
}

/// Best local file whose name or folder matches `query`.
///
/// Higher scores win: exact name, then prefix, then substring, then all words
/// present in any order. Ties are broken by path so the result is stable.
/// Preview-named files (see [`is_preview_stem`]) are demoted by one point
/// (clamped at 0): a `Movie.Trailer.mkv` loses to the film itself, yet a
/// preview remains the answer when it is the only match (`--library`
/// searches by name, and `playr "some trailer"` may mean exactly that).
#[must_use]
pub(crate) fn search(dirs: &[PathBuf], query: &str) -> Option<PathBuf> {
    let needle = crate::util::normalize(query);
    if needle.is_empty() {
        return None;
    }

    let files = collect(dirs);

    let mut best: Option<(u8, PathBuf)> = None;
    for path in files {
        let Some(score) = score(&path, &needle) else {
            continue;
        };
        let better = match &best {
            Some((best_score, best_path)) => {
                score > *best_score || (score == *best_score && path < *best_path)
            }
            None => true,
        };
        if better {
            best = Some((score, path));
        }
    }

    best.map(|(score, path)| {
        debug!(path = %path.display(), score, "library match");
        path
    })
}

/// Every local file matching `query`, best first (issue #64).
///
/// The all-matches counterpart of [`search`]: same walk, same
/// [`score`] (preview demotion included, weaker previews last), ordered
/// by score descending then path ascending — exactly the order
/// [`search`]'s best-pick tie-breaks by, extended to the whole ranked
/// list. An empty normalized query matches nothing.
#[must_use]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) fn search_all(dirs: &[PathBuf], query: &str) -> Vec<PathBuf> {
    let needle = crate::util::normalize(query);
    if needle.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u8, PathBuf)> = collect(dirs)
        .into_iter()
        .filter_map(|path| score(&path, &needle).map(|value| (value, path)))
        .collect();
    scored.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    scored.into_iter().map(|(_, path)| path).collect()
}

/// Every video file under `dirs`, sorted by path.
///
/// The listing counterpart of [`search`]: same walk, same extension filter,
/// no scoring. Added for the VISTORA library page; the CLI search path is
/// unchanged. Overlapping or symlinked roots are deduplicated by
/// canonical path (see [`collect`]). Preview-named files (stem tokens
/// sample/trailer/teaser/proof/preview — see [`is_preview_stem`]) are
/// skipped: a downloaded
/// `Movie.Trailer.mkv` is not the film and must not appear as a library
/// row. Hidden and non-video skips from the walk are unchanged.
#[must_use]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) fn list(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = collect(dirs);
    files.retain(|path| !is_preview_path(path));
    files.sort();
    files
}

/// [`list`] plus a [`ScanReport`] of everything the walk could not scan.
///
/// The files are exactly [`list`]'s; the report is additive. Top-level
/// entries of `dirs` that are not existing directories land in
/// `missing_dirs` (pass the unfiltered configured folders — see
/// [`directories_with_missing`] — to surface resolver-filtered ones).
#[must_use]
#[cfg_attr(
    not(all(feature = "vistora", test)),
    allow(
        dead_code,
        reason = "only vistora unit tests reach it after issue #104"
    )
)]
pub(crate) fn list_with_report(dirs: &[PathBuf]) -> (Vec<PathBuf>, ScanReport) {
    let (mut files, report) = collect_with_report(dirs);
    files.retain(|path| !is_preview_path(path));
    files.sort();
    (files, report)
}

/// File counts reported while a scan walk runs (issue #60): video
/// files encountered so far and directories entered so far. Totals
/// are unknowable before the walk ends (the tree size is the thing
/// being measured), so consumers must present these as running
/// counts, never as a percentage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) struct ScanProgress {
    /// Video files encountered so far, before preview filtering and
    /// deduplication (it is a walk-activity count, not a result count).
    pub(crate) files_seen: usize,
    /// Directories successfully opened so far.
    pub(crate) dirs_seen: usize,
}

/// One video file found by [`list_scanned_with_progress`], with the
/// metadata an incremental index needs captured during the same walk
/// (no second stat pass per file at the call site).
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) struct ScannedFile {
    /// First-seen spelling, exactly as the walk yielded it (the same
    /// path [`list`] returns).
    pub(crate) path: PathBuf,
    /// Deduplication/index identity: the canonical path (see
    /// [`dedup_key`]).
    pub(crate) key: PathBuf,
    /// File modified time, when its metadata could be read.
    pub(crate) modified: Option<SystemTime>,
    /// File size in bytes, when its metadata could be read.
    pub(crate) size: Option<u64>,
}

/// [`list_with_report`] plus per-file metadata, live progress, and
/// cooperative cancellation (issue #60; additive — `list`,
/// `list_with_report` and `search` are unchanged).
///
/// `should_cancel` is polled before every directory and every entry;
/// when it returns `true` the walk stops promptly and the whole scan
/// returns `None`, so a cancelled scan yields no partial results for
/// a caller to mistake for a complete library. `on_progress` fires
/// after each directory is opened and each video file is found, with
/// running counts (see [`ScanProgress`]).
///
/// The files are exactly [`list`]'s (same walk, extension filter,
/// preview filter, dedup, and sort); each additionally carries its
/// canonical dedup key, mtime, and size.
#[must_use]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) fn list_scanned_with_progress(
    dirs: &[PathBuf],
    should_cancel: &dyn Fn() -> bool,
    on_progress: &dyn Fn(ScanProgress),
) -> Option<(Vec<ScannedFile>, ScanReport)> {
    let mut files = Vec::new();
    let mut report = ScanReport::default();
    let mut progress = ScanProgress::default();
    for dir in dirs {
        if should_cancel() {
            return None;
        }
        if dir.is_dir() {
            if !walk_scanned(
                dir,
                0,
                &mut files,
                &mut report,
                &mut progress,
                should_cancel,
                on_progress,
            ) {
                return None;
            }
        } else {
            report.missing_dirs.push(dir.clone());
        }
    }
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut unique = Vec::with_capacity(files.len());
    for file in files {
        if seen.insert(file.key.clone()) {
            unique.push(file);
        }
    }
    unique.retain(|file| !is_preview_path(&file.path));
    unique.sort_by(|a, b| a.path.cmp(&b.path));
    Some((unique, report))
}

/// Recursive core of [`list_scanned_with_progress`]; `false` means
/// cancellation was requested and the caller must abandon the scan.
/// Mirrors [`walk`]'s rules exactly (hidden/depth/unreadable handling
/// and report notes) and additionally captures per-file metadata.
fn walk_scanned(
    dir: &Path,
    depth: usize,
    files: &mut Vec<ScannedFile>,
    report: &mut ScanReport,
    progress: &mut ScanProgress,
    should_cancel: &dyn Fn() -> bool,
    on_progress: &dyn Fn(ScanProgress),
) -> bool {
    if should_cancel() {
        return false;
    }
    if depth > MAX_DEPTH {
        report.depth_capped = true;
        return true;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        debug!(path = %dir.display(), "library directory not readable; skipping");
        report.note_unreadable(dir.to_path_buf());
        return true;
    };
    progress.dirs_seen += 1;
    on_progress(*progress);
    for entry in entries {
        if should_cancel() {
            return false;
        }
        let Ok(entry) = entry else {
            debug!(path = %dir.display(), "unreadable library entry; skipping");
            report.note_unreadable(dir.to_path_buf());
            continue;
        };
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            debug!(path = %entry.path().display(), "unreadable library file type; skipping");
            report.note_unreadable(entry.path());
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if !walk_scanned(
                &path,
                depth + 1,
                files,
                report,
                progress,
                should_cancel,
                on_progress,
            ) {
                return false;
            }
        } else if kind.is_file() && is_video(&path) {
            let metadata = fs::metadata(&path).ok();
            let modified = metadata.as_ref().and_then(|meta| meta.modified().ok());
            let size = metadata.map(|meta| meta.len());
            files.push(ScannedFile {
                key: dedup_key(&path),
                path,
                modified,
                size,
            });
            progress.files_seen += 1;
            on_progress(*progress);
        }
    }
    true
}

/// Walk every directory and return each distinct video file once.
///
/// Overlapping configured directories (e.g. `~/Videos` and
/// `~/Videos/Movies`, or the same directory twice) make the walk yield
/// the same file repeatedly, and a symlinked directory passed as a
/// library root yields its files under the alias spelling too. Files
/// are deduplicated by canonical path (see [`dedup_key`]), keeping the
/// first-seen spelling — so `list` output and `search` candidates are
/// unique for every consumer. Symlinked entries *inside* a walked
/// tree are still skipped by [`walk`] (`file_type` reports the link,
/// neither dir nor file), as are unreadable entries.
fn collect(dirs: &[PathBuf]) -> Vec<PathBuf> {
    collect_with_report(dirs).0
}

/// [`collect`] plus the [`ScanReport`] accumulated during the walk.
fn collect_with_report(dirs: &[PathBuf]) -> (Vec<PathBuf>, ScanReport) {
    let mut files = Vec::new();
    let mut report = ScanReport::default();
    for dir in dirs {
        if dir.is_dir() {
            walk(dir, 0, &mut files, &mut report);
        } else {
            report.missing_dirs.push(dir.clone());
        }
    }
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut unique = Vec::with_capacity(files.len());
    for path in files {
        if seen.insert(dedup_key(&path)) {
            unique.push(path);
        }
    }
    (unique, report)
}

/// Identity of a walked file for deduplication: its canonical path,
/// so spellings arriving via different roots or a symlinked root
/// collapse to one key. Falls back to a lexically normalised absolute
/// path when canonicalisation fails (e.g. the file vanished between
/// the walk and this call), which still collapses `.`/`..`/relative
/// spellings of the same path.
fn dedup_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| normalized_absolute(path))
}

/// Lexically normalise `path` to an absolute path: join the current
/// directory when relative, drop `.` components, and resolve `..`
/// components without touching the filesystem.
fn normalized_absolute(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::RootDir => normalized.push(Path::new("/")),
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::Normal(name) => normalized.push(name),
        }
    }
    normalized
}

fn walk(dir: &Path, depth: usize, files: &mut Vec<PathBuf>, report: &mut ScanReport) {
    if depth > MAX_DEPTH {
        report.depth_capped = true;
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        debug!(path = %dir.display(), "library directory not readable; skipping");
        report.note_unreadable(dir.to_path_buf());
        return;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            debug!(path = %dir.display(), "unreadable library entry; skipping");
            report.note_unreadable(dir.to_path_buf());
            continue;
        };
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            debug!(path = %entry.path().display(), "unreadable library file type; skipping");
            report.note_unreadable(entry.path());
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            walk(&path, depth + 1, files, report);
        } else if kind.is_file() && is_video(&path) {
            files.push(path);
        }
    }
}

fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            VIDEO_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// File-stem tokens advertising a trailer/sample/teaser/proof/preview
/// rather than the film itself. A downloaded `Movie.Trailer.mkv` is not
/// the film, so [`list`] hides it and [`search`] demotes it.
const PREVIEW_TOKENS: &[&str] = &[
    "sample", "samples", "trailer", "trailers", "teaser", "teasers", "proof", "proofs", "preview",
    "previews",
];

/// Whether `token` (already normalised) is release junk with no title
/// meaning (year, resolution, codec, episode code). Used only by
/// [`is_preview_stem`]'s title-start guard.
fn is_release_junk_token(token: &str) -> bool {
    if token.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }
    if token.len() > 1
        && token.ends_with('p')
        && token[..token.len() - 1]
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        return true;
    }
    if let Some(rest) = token.strip_prefix('s') {
        let all_digits =
            |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
        if all_digits(rest) {
            return true;
        }
        if let Some((season_digits, episode_digits)) = rest.split_once('e') {
            return all_digits(season_digits) && all_digits(episode_digits);
        }
    }
    token
        .strip_prefix('e')
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
        || matches!(
            token,
            "4k" | "uhd"
                | "bluray"
                | "brrip"
                | "bdrip"
                | "dvdrip"
                | "webrip"
                | "web"
                | "hdtv"
                | "x264"
                | "x265"
                | "h264"
                | "h265"
                | "hevc"
                | "aac"
                | "ac3"
                | "dts"
                | "proper"
                | "repack"
        )
}

/// Whether a file stem advertises a preview. Whole tokens only.
/// Title-start guard: a sole marker in first position followed by at
/// least two further title tokens reads as part of the title itself, so
/// `Trailer Park Boys S01E01.mkv` stays a real episode while
/// `Movie.Trailer.mkv`, `Sample.mkv` and `Trailer.2024.1080p.mkv` are
/// previews. A genuine film literally titled e.g. `Sample People`
/// (marker + one title token) is still classified as a preview — a
/// deliberate, documented trade-off.
fn is_preview_stem(stem: &str) -> bool {
    let normalized = crate::util::normalize(stem);
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    let markers: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| PREVIEW_TOKENS.contains(token))
        .map(|(index, _)| index)
        .collect();
    if markers.is_empty() {
        return false;
    }
    if markers == [0] {
        let title_tokens_after = tokens[1..]
            .iter()
            .filter(|token| !is_release_junk_token(token))
            .count();
        if title_tokens_after >= 2 {
            return false;
        }
    }
    true
}

/// Whether `path`'s stem advertises a preview (see [`is_preview_stem`]).
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
fn is_preview_path(path: &Path) -> bool {
    path.file_stem()
        .is_some_and(|stem| is_preview_stem(&stem.to_string_lossy()))
}

fn score(path: &Path, needle: &str) -> Option<u8> {
    let stem = path.file_stem()?.to_string_lossy();
    let parent = path
        .parent()
        .and_then(Path::file_name)
        .map_or_default(|name| name.to_string_lossy());

    let score = rank(&crate::util::normalize(&stem), needle)
        .max(rank(&crate::util::normalize(&parent), needle));
    if score == 0 {
        return None;
    }
    // Demote previews by one point (clamped at 0, and still returned as a
    // candidate: it can only win when nothing scores higher). Note the
    // title-start guard in `is_preview_stem` keeps e.g. a "Trailer Park
    // Boys" episode at full score.
    Some(if is_preview_stem(&stem) {
        score.saturating_sub(1)
    } else {
        score
    })
}

fn rank(name: &str, needle: &str) -> u8 {
    if name == needle {
        4
    } else if name.starts_with(needle) {
        3
    } else if name.contains(needle) {
        2
    } else {
        u8::from(
            needle
                .split_whitespace()
                .all(|word| name.split_whitespace().any(|candidate| candidate == word)),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn touch(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&path, b"x").expect("write file");
        path
    }

    #[test]
    fn ranks_names_by_how_much_they_match() {
        assert_eq!(rank("sintel", "sintel"), 4);
        assert_eq!(rank("sintel 2010", "sintel"), 3);
        assert_eq!(rank("the sintel movie", "sintel"), 2);
        assert_eq!(
            rank("living dead night of the", "night of the living dead"),
            1
        );
        assert_eq!(rank("something else", "sintel"), 0);
    }

    #[test]
    fn finds_a_file_by_name_and_by_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        let by_name = touch(dir.path(), "Sintel (2010).mkv");
        let by_folder = touch(dir.path(), "DC League of Super-Pets (2022)/video.mkv");
        touch(dir.path(), "notes.txt");

        let dirs = vec![dir.path().to_path_buf()];
        assert_eq!(search(&dirs, "sintel"), Some(by_name));
        assert_eq!(search(&dirs, "DC League of Super-Pets"), Some(by_folder));
        assert_eq!(search(&dirs, "not here"), None);
    }

    #[test]
    fn list_skips_previews_but_keeps_title_start_series() {
        let dir = tempfile::tempdir().expect("tempdir");
        let film = touch(dir.path(), "Sintel (2010).mkv");
        touch(dir.path(), "Sintel.Trailer.mkv");
        touch(dir.path(), "Sintel.sample.mkv");
        touch(dir.path(), "Sintel.teaser.mkv");
        touch(dir.path(), "Sintel.proof.mkv");
        touch(dir.path(), "Sintel.preview.mp4");
        touch(dir.path(), "notes.txt");
        let episode = touch(dir.path(), "Trailer Park Boys S01E01.mkv");

        let dirs = vec![dir.path().to_path_buf()];
        let mut expected = vec![film, episode];
        expected.sort();
        assert_eq!(list(&dirs), expected);
    }

    #[test]
    fn search_demotes_previews_below_the_real_film() {
        let dir = tempfile::tempdir().expect("tempdir");
        let film = touch(dir.path(), "Sintel (2010).mkv");
        touch(dir.path(), "Sintel Trailer.mkv");

        let dirs = vec![dir.path().to_path_buf()];
        // Both prefix-match "sintel" (score 3); the trailer's demotion
        // hands the win to the film.
        assert_eq!(search(&dirs, "sintel"), Some(film));
    }

    #[test]
    fn search_still_finds_a_preview_when_it_is_the_only_match() {
        let dir = tempfile::tempdir().expect("tempdir");
        let trailer = touch(dir.path(), "Sintel Trailer.mkv");

        let dirs = vec![dir.path().to_path_buf()];
        assert_eq!(search(&dirs, "sintel"), Some(trailer.clone()));
        assert_eq!(search(&dirs, "sintel trailer"), Some(trailer));
    }

    #[test]
    fn search_clamps_a_weak_preview_match_to_zero_but_still_returns_it() {
        // "sintel the" only word-matches the trailer stem in the wrong
        // order (raw score 1); demotion clamps to 0, which must still
        // beat no match at all.
        let dir = tempfile::tempdir().expect("tempdir");
        let trailer = touch(dir.path(), "The Sintel Trailer Cut.mkv");

        let dirs = vec![dir.path().to_path_buf()];
        assert_eq!(search(&dirs, "sintel the"), Some(trailer));
    }

    #[test]
    fn is_preview_stem_handles_title_start_markers() {
        assert!(is_preview_stem("Movie Trailer"));
        assert!(is_preview_stem("Sample"));
        assert!(is_preview_stem("Trailer 2024 1080p"));
        assert!(!is_preview_stem("Trailer Park Boys S01E01"));
        assert!(!is_preview_stem("Trailer Park Boys"));
        assert!(!is_preview_stem("Sintel 2010"));
    }

    #[test]
    fn list_dedups_overlapping_directories_and_stays_sorted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root_film = touch(dir.path(), "Alpha (2001).mkv");
        let sub_film = touch(dir.path(), "sub/Bravo (2002).mkv");
        let nested_film = touch(dir.path(), "sub/deep/Charlie (2003).mkv");

        // Parent + child + the child again: the walk yields the nested
        // films from both spellings; the listing must contain each once.
        let dirs = vec![
            dir.path().to_path_buf(),
            dir.path().join("sub"),
            dir.path().join("sub"),
        ];
        let mut expected = vec![root_film, sub_film, nested_film];
        expected.sort();
        assert_eq!(list(&dirs), expected);
    }

    #[cfg(unix)]
    #[test]
    fn list_dedups_symlinked_dir_alias_and_skips_broken_symlink() {
        let dir = tempfile::tempdir().expect("tempdir");
        let film = touch(dir.path(), "sub/Sintel (2010).mkv");
        // Alias to the subdir itself, passed as a configured library dir.
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(dir.path().join("sub"), &alias).expect("symlink alias");
        // A broken symlink inside the tree: the walk reports a symlink
        // entry (not a file), so it is skipped as before.
        std::os::unix::fs::symlink(
            dir.path().join("missing.mkv"),
            dir.path().join("Broken.mkv"),
        )
        .expect("broken symlink");

        let dirs = vec![dir.path().to_path_buf(), alias];
        assert_eq!(list(&dirs), vec![film]);
    }

    #[test]
    fn search_all_ranks_every_match_best_first_then_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let film = touch(dir.path(), "Sintel (2010).mkv");
        let trailer = touch(dir.path(), "Sintel Trailer.mkv");
        touch(dir.path(), "Other Film (2020).mkv");

        let dirs = vec![dir.path().to_path_buf()];
        // Both Sintel files match (score 3, trailer demoted to 2), best
        // first — search_all returns the ranking search() picks from.
        assert_eq!(search_all(&dirs, "sintel"), vec![film.clone(), trailer]);
        assert_eq!(search(&dirs, "sintel"), Some(film));
        assert_eq!(search_all(&dirs, ""), Vec::<PathBuf>::new());
        assert_eq!(search_all(&dirs, "not here"), Vec::<PathBuf>::new());
    }

    #[test]
    fn search_over_overlapping_directories_still_finds_the_film_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let film = touch(dir.path(), "sub/Sintel (2010).mkv");

        let dirs = vec![dir.path().to_path_buf(), dir.path().join("sub")];
        assert_eq!(search(&dirs, "sintel"), Some(film));
    }

    #[test]
    fn skips_hidden_and_non_video_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        touch(dir.path(), ".hidden/Sintel.mkv");
        touch(dir.path(), "Sintel.srt");

        let dirs = vec![dir.path().to_path_buf()];
        assert_eq!(search(&dirs, "sintel"), None);
    }

    #[test]
    fn list_with_report_reports_missing_configured_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let film = touch(dir.path(), "Sintel (2010).mkv");
        let missing = dir.path().join("no-such-folder");

        let (files, report) = list_with_report(&[dir.path().to_path_buf(), missing.clone()]);
        assert_eq!(files, vec![film]);
        assert_eq!(report.missing_dirs, vec![missing]);
        assert_eq!(report.unreadable_count, 0);
        assert!(!report.depth_capped);
    }

    #[test]
    fn directories_with_missing_partitions_explicit_dirs_and_keeps_directories() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("gone");
        let explicit = vec![missing.clone(), dir.path().to_path_buf()];

        let (existing, missing_dirs) = directories_with_missing(&explicit);
        assert_eq!(existing, vec![dir.path().to_path_buf()]);
        assert_eq!(missing_dirs, vec![missing]);
        // The pre-existing resolver keeps its exact filtering behaviour.
        assert_eq!(directories(&explicit), existing);
    }

    #[cfg(unix)]
    #[test]
    fn list_with_report_reports_unreadable_subdirectory() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let film = touch(dir.path(), "Sintel (2010).mkv");
        let locked = dir.path().join("locked");
        touch(&locked, "Hidden Film (2020).mkv");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock dir");
        if fs::read_dir(&locked).is_ok() {
            // Running as root: permission bits do not block reads, so
            // the unreadable path cannot be exercised here.
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).expect("unlock dir");
            return;
        }

        let (files, report) = list_with_report(&[dir.path().to_path_buf()]);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).expect("unlock dir");
        assert_eq!(files, vec![film]);
        assert_eq!(report.unreadable_count, 1);
        assert_eq!(report.unreadable_paths, vec![locked]);
        assert_eq!(report.missing_dirs, Vec::<PathBuf>::new());
    }

    #[test]
    fn list_with_report_flags_depth_cap_and_truncates_the_walk() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut deep = dir.path().to_path_buf();
        for _ in 0..(MAX_DEPTH + 2) {
            deep = deep.join("nested");
        }
        touch(&deep, "Deep Film (2020).mkv");

        let (files, report) = list_with_report(&[dir.path().to_path_buf()]);
        assert!(files.is_empty(), "film past the depth cap must be skipped");
        assert!(report.depth_capped);
    }

    #[test]
    fn list_scanned_with_progress_reports_counts_and_matches_list() {
        use std::sync::{Arc, Mutex};

        let dir = tempfile::tempdir().expect("tempdir");
        let film = touch(dir.path(), "Alpha (2001).mkv");
        let nested = touch(dir.path(), "sub/Bravo (2002).mkv");
        let third = touch(dir.path(), "sub/Charlie (2003).mkv");
        touch(dir.path(), "Alpha.Trailer.mkv");
        touch(dir.path(), "notes.txt");

        let dirs = vec![dir.path().to_path_buf()];
        let progresses = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&progresses);
        let (scanned, report) = list_scanned_with_progress(&dirs, &|| false, &move |progress| {
            seen.lock().expect("lock").push(progress);
        })
        .expect("uncancelled scan completes");
        assert!(!report.depth_capped);

        let scanned_paths: Vec<PathBuf> = scanned.iter().map(|file| file.path.clone()).collect();
        assert_eq!(
            scanned_paths,
            list(&dirs),
            "scanned paths are exactly list()'s (previews filtered, sorted)"
        );
        assert_eq!(scanned_paths.len(), 3);
        for file in &scanned {
            assert_eq!(
                file.size,
                Some(1),
                "size captured for {}",
                file.path.display()
            );
            assert!(file.modified.is_some(), "mtime captured");
            assert_eq!(
                file.key,
                fs::canonicalize(&file.path).expect("canonicalize"),
                "index key is the canonical path"
            );
        }
        assert!(scanned_paths.contains(&film));
        assert!(scanned_paths.contains(&nested));
        assert!(scanned_paths.contains(&third));

        let progresses = progresses.lock().expect("lock");
        assert!(!progresses.is_empty(), "progress callback fired");
        let last = *progresses.last().expect("last progress");
        // files_seen counts video files encountered during the walk,
        // including the preview the listing later filters out.
        assert_eq!(last.files_seen, 4);
        assert!(
            last.dirs_seen >= 2,
            "root + sub scanned, got {}",
            last.dirs_seen
        );
        for window in progresses.windows(2) {
            assert!(
                window[1].files_seen >= window[0].files_seen,
                "files monotonic"
            );
            assert!(window[1].dirs_seen >= window[0].dirs_seen, "dirs monotonic");
        }
    }

    #[test]
    fn list_scanned_with_progress_cancel_stops_walk_and_returns_none() {
        use std::sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        };

        let dir = tempfile::tempdir().expect("tempdir");
        for index in 0..12 {
            touch(
                &dir.path().join("sub"),
                &format!("Film {index:02} (2020).mkv"),
            );
        }

        let cancelled = Arc::new(AtomicBool::new(false));
        let progresses = Arc::new(Mutex::new(Vec::new()));
        let poll_flag = Arc::clone(&cancelled);
        let set_flag = Arc::clone(&cancelled);
        let seen = Arc::clone(&progresses);
        let result = list_scanned_with_progress(
            &[dir.path().to_path_buf()],
            &move || poll_flag.load(Ordering::Relaxed),
            &move |progress| {
                seen.lock().expect("lock").push(progress);
                if progress.files_seen >= 2 {
                    set_flag.store(true, Ordering::Relaxed);
                }
            },
        );
        assert!(
            result.is_none(),
            "cancelled scan returns None (no partial results)"
        );
        assert!(cancelled.load(Ordering::Relaxed));
        let last = {
            let progresses = progresses.lock().expect("lock");
            *progresses.last().expect("progress fired before cancel")
        };
        assert!(
            last.files_seen < 12,
            "walk stopped promptly, saw {} of 12 files",
            last.files_seen
        );
    }

    #[test]
    fn scan_report_caps_stored_unreadable_paths_but_counts_every_one() {
        let mut report = ScanReport::default();
        for index in 0..5 {
            report.note_unreadable(PathBuf::from(format!("/lib/bad-{index}")));
        }
        assert_eq!(report.unreadable_count, 5);
        assert_eq!(report.unreadable_paths.len(), MAX_SCAN_REPORT_PATHS);
        assert_eq!(
            report.unreadable_paths[0],
            PathBuf::from("/lib/bad-0"),
            "first paths are kept, in walk order"
        );
    }
}
