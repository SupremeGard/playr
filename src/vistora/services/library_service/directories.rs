//! Library folder resolution: default and Vistora-configured folders.

use std::path::PathBuf;

use crate::library;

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
pub(super) fn resolved_with(settings_dirs: &[String]) -> (Vec<PathBuf>, Vec<PathBuf>) {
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
