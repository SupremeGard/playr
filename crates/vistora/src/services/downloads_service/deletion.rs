use std::path::{Path, PathBuf};

use playr::backend::download::{DeleteError, DeletionPlan, execute_deletion, plan_deletion};

#[cfg(all(test, feature = "vistora-tests"))]
use super::test_support::{BlockingOp, observe};
use super::{DownloadEntry, DownloadStatus};

#[must_use]
pub(crate) fn collect_regular_files(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if metadata.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[must_use]
pub(crate) fn deletion_candidates(entry: &DownloadEntry) -> Vec<PathBuf> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(
        BlockingOp::DeletionCandidates,
        &entry.folder.to_string_lossy(),
    );
    if let Some(path) = entry.completed_file() {
        return vec![path.to_path_buf()];
    }
    matches!(
        entry.status,
        DownloadStatus::Paused { .. } | DownloadStatus::Failed { .. }
    )
    .then(|| collect_regular_files(&entry.folder))
    .unwrap_or_default()
}

pub(crate) fn plan_entry_deletion(
    root: &Path,
    entry: &DownloadEntry,
    protected: &[PathBuf],
) -> std::result::Result<DeletionPlan, DeleteError> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(
        BlockingOp::PlanEntryDeletion,
        &entry.folder.to_string_lossy(),
    );
    let candidates = deletion_candidates(entry);
    plan_deletion(root, &entry.folder, &candidates, protected)
}

pub(crate) fn plan_listed_deletion(
    root: &Path,
    folder: &Path,
    listed: &[PathBuf],
    protected: &[PathBuf],
) -> std::result::Result<DeletionPlan, DeleteError> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::PlanListedDeletion, &folder.to_string_lossy());
    plan_deletion(root, folder, listed, protected)
}

pub(crate) fn execute_entry_deletion(
    plan: &DeletionPlan,
) -> std::result::Result<usize, DeleteError> {
    #[cfg(all(test, feature = "vistora-tests"))]
    {
        let key = plan
            .listed_paths()
            .first()
            .map_or_else(String::new, |path| path.to_string_lossy().into_owned());
        observe(BlockingOp::ExecuteEntryDeletion, &key);
    }
    execute_deletion(plan)
}
