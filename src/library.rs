//! Find a film among files the user already owns.
//!
//! `playr "some film"` checks a local library before falling back to the
//! Internet Archive. Only filenames are matched, so nothing is downloaded or
//! indexed permanently; the scan is a walk over a few directories.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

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
    if !explicit.is_empty() {
        return only_directories(explicit.iter().cloned());
    }

    if let Some(list) = env::var_os("PLAYR_LIBRARY") {
        let dirs: Vec<PathBuf> = env::split_paths(&list).collect();
        if !dirs.is_empty() {
            return only_directories(dirs.into_iter());
        }
    }

    let Some(home) = env::var_os("HOME") else {
        return Vec::new();
    };
    let home = PathBuf::from(home);
    only_directories(
        ["Videos", "Movies", "Downloads"]
            .iter()
            .map(|name| home.join(name)),
    )
}

fn only_directories(paths: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    paths.filter(|path| path.is_dir()).collect()
}

/// Best local file whose name or folder matches `query`.
///
/// Higher scores win: exact name, then prefix, then substring, then all words
/// present in any order. Ties are broken by path so the result is stable.
#[must_use]
pub(crate) fn search(dirs: &[PathBuf], query: &str) -> Option<PathBuf> {
    let needle = crate::util::normalize(query);
    if needle.is_empty() {
        return None;
    }

    let mut files = Vec::new();
    for dir in dirs {
        walk(dir, 0, &mut files);
    }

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

/// Every video file under `dirs`, sorted by path.
///
/// The listing counterpart of [`search`]: same walk, same extension filter,
/// no scoring. Added for the VISTORA library page; the CLI search path is
/// unchanged.
#[must_use]
pub(crate) fn list(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in dirs {
        walk(dir, 0, &mut files);
    }
    files.sort();
    files
}

fn walk(dir: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        debug!(path = %dir.display(), "library directory not readable; skipping");
        return;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            debug!(path = %dir.display(), "unreadable library entry; skipping");
            continue;
        };
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(kind) = entry.file_type() else {
            debug!(path = %entry.path().display(), "unreadable library file type; skipping");
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            walk(&path, depth + 1, files);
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

fn score(path: &Path, needle: &str) -> Option<u8> {
    let stem = path.file_stem()?.to_string_lossy();
    let parent = path
        .parent()
        .and_then(Path::file_name)
        .map_or_default(|name| name.to_string_lossy());

    let score = rank(&crate::util::normalize(&stem), needle)
        .max(rank(&crate::util::normalize(&parent), needle));
    (score > 0).then_some(score)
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
    fn skips_hidden_and_non_video_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        touch(dir.path(), ".hidden/Sintel.mkv");
        touch(dir.path(), "Sintel.srt");

        let dirs = vec![dir.path().to_path_buf()];
        assert_eq!(search(&dirs, "sintel"), None);
    }
}
