//! Find a film among files the user already owns.
//!
//! `playr "some film"` checks a local library before falling back to the
//! Internet Archive. Only filenames are matched, so nothing is downloaded or
//! indexed permanently; the scan is a walk over a few directories.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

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
#[cfg_attr(not(feature = "vistora"), allow(dead_code))]
pub(crate) fn list(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = collect(dirs);
    files.retain(|path| !is_preview_path(path));
    files.sort();
    files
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
    let mut files = Vec::new();
    for dir in dirs {
        walk(dir, 0, &mut files);
    }
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut unique = Vec::with_capacity(files.len());
    for path in files {
        if seen.insert(dedup_key(&path)) {
            unique.push(path);
        }
    }
    unique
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
#[cfg_attr(not(feature = "vistora"), allow(dead_code))]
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
}
