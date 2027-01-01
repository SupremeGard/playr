use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
#[cfg(any(feature = "frontend-api", test))]
use std::time::SystemTime;

use tracing::debug;

#[cfg(any(feature = "frontend-api", test))]
use crate::release::is_preview_stem;

const MAX_DEPTH: usize = 8;

#[cfg(any(feature = "frontend-api", test))]
const MAX_SCAN_REPORT_PATHS: usize = 3;

/// Issues reported by a library scan.
#[cfg(any(feature = "frontend-api", test))]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Configured directories that do not exist.
    pub missing_dirs: Vec<PathBuf>,
    /// Paths that could not be read, bounded for display.
    pub unreadable_paths: Vec<PathBuf>,
    /// Total number of unreadable entries encountered.
    pub unreadable_count: usize,
    /// Whether traversal stopped at the depth limit.
    pub depth_capped: bool,
}

#[cfg(any(feature = "frontend-api", test))]
impl ScanReport {
    fn note_unreadable(&mut self, path: PathBuf) {
        self.unreadable_count += 1;
        if self.unreadable_paths.len() < MAX_SCAN_REPORT_PATHS {
            self.unreadable_paths.push(path);
        }
    }
}

/// Find the best matching library file for `query` across `dirs`.
#[must_use]
pub fn search(dirs: &[PathBuf], query: &str) -> Option<PathBuf> {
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

/// All matching library files for `query`, best match first.
#[must_use]
#[cfg(any(feature = "frontend-api", test))]
pub fn search_all(dirs: &[PathBuf], query: &str) -> Vec<PathBuf> {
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

/// All non-preview video files under `dirs`.
#[must_use]
#[cfg(any(feature = "frontend-api", test))]
pub fn list(dirs: &[PathBuf]) -> Vec<PathBuf> {
    list_with_report(dirs).0
}

/// All non-preview video files under `dirs` plus a scan report.
#[must_use]
#[cfg(any(feature = "frontend-api", test))]
pub fn list_with_report(dirs: &[PathBuf]) -> (Vec<PathBuf>, ScanReport) {
    let (files, report) = collect_with_report(dirs);
    (
        finish_listed(files, |path| dedup_key(path), PathBuf::as_path),
        report,
    )
}

/// Progress counters reported during a cancellable library scan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg(any(feature = "frontend-api", test))]
pub struct ScanProgress {
    /// Video files discovered so far.
    pub files_seen: usize,
    /// Directories visited so far.
    pub dirs_seen: usize,
}

/// A video file discovered by a cancellable library scan.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(any(feature = "frontend-api", test))]
pub struct ScannedFile {
    /// File path.
    pub path: PathBuf,
    /// Canonical key used to deduplicate the file.
    pub key: PathBuf,
    /// Modification time, when available.
    pub modified: Option<SystemTime>,
    /// File size in bytes, when available.
    pub size: Option<u64>,
}

/// Scan `dirs` for video files, reporting progress and supporting cancellation.
#[must_use]
#[cfg(any(feature = "frontend-api", test))]
pub fn list_scanned_with_progress(
    dirs: &[PathBuf],
    should_cancel: &dyn Fn() -> bool,
    on_progress: &dyn Fn(ScanProgress),
) -> Option<(Vec<ScannedFile>, ScanReport)> {
    let mut files = Vec::new();
    let mut report = ScanReport::default();
    let mut progress = ScanProgress::default();
    let mut collector = ScannedCollector {
        files: &mut files,
        report: &mut report,
        progress: &mut progress,
        should_cancel,
        on_progress,
    };
    if !walk_dirs(dirs, &mut collector) {
        return None;
    }
    let files = finish_listed(files, |file| file.key.clone(), |file| file.path.as_path());
    Some((files, report))
}

#[cfg(any(feature = "frontend-api", test))]
struct ScannedCollector<'a> {
    files: &'a mut Vec<ScannedFile>,
    report: &'a mut ScanReport,
    progress: &'a mut ScanProgress,
    should_cancel: &'a dyn Fn() -> bool,
    on_progress: &'a dyn Fn(ScanProgress),
}

#[cfg(any(feature = "frontend-api", test))]
impl WalkVisitor for ScannedCollector<'_> {
    fn should_cancel(&self) -> bool {
        (self.should_cancel)()
    }

    fn missing_dir(&mut self, dir: &Path) {
        self.report.missing_dirs.push(dir.to_path_buf());
    }

    fn directory_entered(&mut self) {
        self.progress.dirs_seen += 1;
        (self.on_progress)(*self.progress);
    }

    fn depth_capped(&mut self) {
        self.report.depth_capped = true;
    }

    fn unreadable(&mut self, path: &Path) {
        self.report.note_unreadable(path.to_path_buf());
    }

    fn file(&mut self, path: &Path) {
        let metadata = fs::metadata(path).ok();
        let modified = metadata.as_ref().and_then(|meta| meta.modified().ok());
        let size = metadata.map(|meta| meta.len());
        self.files.push(ScannedFile {
            key: dedup_key(path),
            path: path.to_path_buf(),
            modified,
            size,
        });
        self.progress.files_seen += 1;
        (self.on_progress)(*self.progress);
    }
}

trait WalkVisitor {
    fn should_cancel(&self) -> bool {
        false
    }

    fn missing_dir(&mut self, _: &Path) {}

    fn directory_entered(&mut self) {}

    fn depth_capped(&mut self) {}

    fn unreadable(&mut self, _: &Path) {}

    fn file(&mut self, path: &Path);
}

struct PathCollector<'a> {
    files: &'a mut Vec<PathBuf>,
    #[cfg(any(feature = "frontend-api", test))]
    report: &'a mut ScanReport,
}

impl WalkVisitor for PathCollector<'_> {
    fn file(&mut self, path: &Path) {
        self.files.push(path.to_path_buf());
    }

    #[cfg(any(feature = "frontend-api", test))]
    fn missing_dir(&mut self, dir: &Path) {
        self.report.missing_dirs.push(dir.to_path_buf());
    }

    #[cfg(any(feature = "frontend-api", test))]
    fn depth_capped(&mut self) {
        self.report.depth_capped = true;
    }

    #[cfg(any(feature = "frontend-api", test))]
    fn unreadable(&mut self, path: &Path) {
        self.report.note_unreadable(path.to_path_buf());
    }
}

fn walk_dirs<V: WalkVisitor>(dirs: &[PathBuf], visitor: &mut V) -> bool {
    for dir in dirs {
        if visitor.should_cancel() {
            return false;
        }
        if dir.is_dir() {
            if !walk_dir(dir, 0, visitor) {
                return false;
            }
        } else {
            visitor.missing_dir(dir);
        }
    }
    true
}

fn walk_dir<V: WalkVisitor>(dir: &Path, depth: usize, visitor: &mut V) -> bool {
    if visitor.should_cancel() {
        return false;
    }
    if depth > MAX_DEPTH {
        visitor.depth_capped();
        return true;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        debug!(path = %dir.display(), "library directory not readable; skipping");
        visitor.unreadable(dir);
        return true;
    };
    visitor.directory_entered();
    for entry in entries {
        if visitor.should_cancel() {
            return false;
        }
        let Ok(entry) = entry else {
            debug!(path = %dir.display(), "unreadable library entry; skipping");
            visitor.unreadable(dir);
            continue;
        };
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            debug!(path = %entry.path().display(), "unreadable library file type; skipping");
            visitor.unreadable(&entry.path());
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            if !walk_dir(&path, depth + 1, visitor) {
                return false;
            }
        } else if kind.is_file() && is_video(&path) {
            visitor.file(&path);
        }
    }
    true
}

fn collect(dirs: &[PathBuf]) -> Vec<PathBuf> {
    #[cfg(any(feature = "frontend-api", test))]
    {
        unique_paths(collect_with_report(dirs).0)
    }
    #[cfg(not(any(feature = "frontend-api", test)))]
    {
        let mut files = Vec::new();
        let mut collector = PathCollector { files: &mut files };
        walk_dirs(dirs, &mut collector);
        unique_paths(files)
    }
}

#[cfg(any(feature = "frontend-api", test))]
fn collect_with_report(dirs: &[PathBuf]) -> (Vec<PathBuf>, ScanReport) {
    let mut files = Vec::new();
    let mut report = ScanReport::default();
    let mut collector = PathCollector {
        files: &mut files,
        report: &mut report,
    };
    walk_dirs(dirs, &mut collector);
    (files, report)
}

fn dedup_keep_first<T>(files: Vec<T>, key: impl Fn(&T) -> PathBuf) -> Vec<T> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut unique = Vec::with_capacity(files.len());
    for file in files {
        if seen.insert(key(&file)) {
            unique.push(file);
        }
    }
    unique
}

fn unique_paths(files: Vec<PathBuf>) -> Vec<PathBuf> {
    dedup_keep_first(files, |path| dedup_key(path))
}

#[cfg(any(feature = "frontend-api", test))]
fn finish_listed<T>(
    files: Vec<T>,
    key: impl Fn(&T) -> PathBuf,
    path: impl Fn(&T) -> &Path,
) -> Vec<T> {
    let mut unique = dedup_keep_first(files, key);
    unique.retain(|file| !is_preview_path(path(file)));
    unique.sort_by(|left, right| path(left).cmp(path(right)));
    unique
}

fn dedup_key(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| normalized_absolute(path))
}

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

fn is_video(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(crate::media::is_video_extension)
}

#[cfg(any(feature = "frontend-api", test))]
fn is_preview_path(path: &Path) -> bool {
    path.file_stem()
        .is_some_and(|stem| is_preview_stem(&stem.to_string_lossy()))
}

mod dirs;
pub(crate) use dirs::directories;
#[cfg(any(feature = "frontend-api", test))]
pub use dirs::directories_with_missing;

mod matching;
#[cfg(test)]
use matching::rank;
use matching::score;

#[cfg(test)]
mod tests;
