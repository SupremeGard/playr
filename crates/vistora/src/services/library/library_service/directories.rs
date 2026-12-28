use std::path::{Path, PathBuf};

use playr::backend::library;

use super::super::super::downloads_service;

#[must_use]
pub(crate) fn directories_with(settings_dirs: &[String]) -> Vec<PathBuf> {
    resolved_with(settings_dirs).0
}

pub(super) fn resolved_with(settings_dirs: &[String]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let extra = downloads_service::existing_download_root();
    resolved_with_extra_root(settings_dirs, extra.as_deref())
}

fn resolved_with_extra_root(
    settings_dirs: &[String],
    extra_root: Option<&Path>,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (mut existing, missing) = resolve_settings_dirs(settings_dirs);
    if let Some(root) = extra_root
        && root.is_dir()
        && !existing.iter().any(|path| path == root)
    {
        existing.push(root.to_path_buf());
    }
    (existing, missing)
}

fn resolve_settings_dirs(settings_dirs: &[String]) -> (Vec<PathBuf>, Vec<PathBuf>) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_with_extra_root_appends_existing_download_root_once() {
        let library_dir = tempfile::tempdir().expect("library dir");
        let downloads = tempfile::tempdir().expect("downloads dir");
        let settings = vec![library_dir.path().display().to_string()];

        let (dirs, missing) = resolved_with_extra_root(&settings, Some(downloads.path()));
        assert_eq!(missing, Vec::<PathBuf>::new());
        assert_eq!(
            dirs,
            vec![
                library_dir.path().to_path_buf(),
                downloads.path().to_path_buf()
            ],
            "existing download root is appended after configured directories"
        );

        let already_included = vec![
            library_dir.path().display().to_string(),
            downloads.path().display().to_string(),
        ];
        let (deduped, _) = resolved_with_extra_root(&already_included, Some(downloads.path()));
        assert_eq!(deduped.len(), 2, "duplicate download root is not appended");
    }

    #[test]
    fn resolved_with_extra_root_ignores_missing_or_non_directory_roots() {
        let library_dir = tempfile::tempdir().expect("library dir");
        let settings = vec![library_dir.path().display().to_string()];
        let missing_root = library_dir.path().join("missing-downloads");
        let (dirs, missing) = resolved_with_extra_root(&settings, Some(&missing_root));
        assert_eq!(dirs, vec![library_dir.path().to_path_buf()]);
        assert!(
            missing.is_empty(),
            "missing download root must not produce missing-folder warnings"
        );
        let file_root = library_dir.path().join("not-a-dir");
        std::fs::write(&file_root, b"x").expect("write file");
        let (dirs, _) = resolved_with_extra_root(&settings, Some(&file_root));
        assert_eq!(dirs, vec![library_dir.path().to_path_buf()]);
    }
}
