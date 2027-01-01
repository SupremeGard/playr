use std::env;
use std::path::PathBuf;

#[must_use]
pub(crate) fn directories(explicit: &[PathBuf]) -> Vec<PathBuf> {
    directories_with_missing(explicit).0
}

/// Resolve library directories, returning existing directories and missing ones.
#[must_use]
pub fn directories_with_missing(explicit: &[PathBuf]) -> (Vec<PathBuf>, Vec<PathBuf>) {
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
