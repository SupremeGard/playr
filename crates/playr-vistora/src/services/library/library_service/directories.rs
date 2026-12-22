use std::path::PathBuf;

use playr::backend::library;

#[must_use]
pub(crate) fn directories_with(settings_dirs: &[String]) -> Vec<PathBuf> {
    resolved_with(settings_dirs).0
}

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
