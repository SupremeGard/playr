use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// Reason a deletion plan or execution was refused.
#[derive(Debug, thiserror::Error)]
pub enum DeleteError {
    /// The download root or download folder was missing.
    #[error("deletion path does not exist: {path}")]
    Missing {
        /// Missing path.
        path: PathBuf,
    },
    /// The root, folder, a parent directory, or a listed file is a symbolic link.
    #[error("refusing to delete through symbolic link: {path}")]
    Symlink {
        /// Symlink path.
        path: PathBuf,
    },
    /// A listed path is not a regular file.
    #[error("refusing to delete non-regular file: {path}")]
    NotRegular {
        /// Non-regular path.
        path: PathBuf,
    },
    /// A listed path is a directory.
    #[error("refusing to delete directory: {path}")]
    Directory {
        /// Directory path.
        path: PathBuf,
    },
    /// A listed path is outside the dedicated download folder.
    #[error("refusing to delete path outside the download folder: {path}")]
    OutsideFolder {
        /// Path outside the download folder.
        path: PathBuf,
    },
    /// A listed path is relative, contains `..`, or has no file name.
    #[error("refusing untrusted deletion path: {path}")]
    UnsafePath {
        /// Rejected path.
        path: PathBuf,
    },
    /// A listed path belongs to an active share source.
    #[error("refusing to delete a shared source: {path}")]
    Protected {
        /// Protected path.
        path: PathBuf,
    },
    /// A listed file was replaced or changed after the confirmation list was made.
    #[error("file changed after confirmation: {path}")]
    Replaced {
        /// Changed path.
        path: PathBuf,
    },
    /// The filesystem operation failed.
    #[error("could not delete {path}: {source}")]
    Io {
        /// Path being operated on.
        path: PathBuf,
        /// Underlying I/O failure.
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileSignature {
    len: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
}

impl FileSignature {
    fn from_metadata(metadata: &fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            #[cfg(unix)]
            dev: metadata.dev(),
            #[cfg(unix)]
            ino: metadata.ino(),
        }
    }
}

/// One validated file in a deletion plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletionFile {
    path: PathBuf,
    signature: FileSignature,
}

impl DeletionFile {
    /// Original path of the listed file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// A validated list of regular files to delete.
///
/// The plan keeps the canonical root and folder identities so execution can
/// refuse a folder or file replaced after confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletionPlan {
    folder_display: PathBuf,
    folder_canonical: PathBuf,
    root_canonical: PathBuf,
    protected_canonical: Vec<PathBuf>,
    files: Vec<DeletionFile>,
}

impl DeletionPlan {
    /// Files that will be deleted, in confirmation order.
    #[must_use]
    pub fn files(&self) -> &[DeletionFile] {
        &self.files
    }

    /// Display paths for the explicit confirmation list.
    #[must_use]
    pub fn listed_paths(&self) -> Vec<&Path> {
        self.files.iter().map(|file| file.path.as_path()).collect()
    }

    /// Whether the plan has no files to delete.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

fn metadata(path: &Path) -> Result<fs::Metadata, DeleteError> {
    fs::symlink_metadata(path).map_err(|source| {
        if source.kind() == std::io::ErrorKind::NotFound {
            DeleteError::Missing {
                path: path.to_path_buf(),
            }
        } else {
            DeleteError::Io {
                path: path.to_path_buf(),
                source,
            }
        }
    })
}

fn canonical_dir(path: &Path) -> Result<PathBuf, DeleteError> {
    let metadata = metadata(path)?;
    if metadata.file_type().is_symlink() {
        return Err(DeleteError::Symlink {
            path: path.to_path_buf(),
        });
    }
    if !metadata.is_dir() {
        return Err(DeleteError::NotRegular {
            path: path.to_path_buf(),
        });
    }
    fs::canonicalize(path).map_err(|source| DeleteError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn has_untrusted_component(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir | Component::CurDir))
        || path.file_name().is_none()
}

fn canonical_protected(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .map(|path| fs::canonicalize(path).unwrap_or_else(|_| path.clone()))
        .collect()
}

fn is_protected(candidate: &Path, candidate_canonical: &Path, protected: &[PathBuf]) -> bool {
    protected.iter().any(|protected_path| {
        candidate == protected_path
            || candidate_canonical == protected_path
            || candidate_canonical.starts_with(protected_path)
    })
}

fn resolve_candidate(
    folder_display: &Path,
    folder_canonical: &Path,
    candidate: &Path,
) -> Result<(PathBuf, PathBuf), DeleteError> {
    if has_untrusted_component(candidate) {
        return Err(DeleteError::UnsafePath {
            path: candidate.to_path_buf(),
        });
    }
    let display = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        folder_display.join(candidate)
    };
    if has_untrusted_component(&display) {
        return Err(DeleteError::UnsafePath {
            path: candidate.to_path_buf(),
        });
    }
    let relative = display
        .strip_prefix(folder_display)
        .map_err(|_| DeleteError::OutsideFolder {
            path: display.clone(),
        })?
        .to_path_buf();
    if relative.as_os_str().is_empty() {
        return Err(DeleteError::Directory { path: display });
    }
    let mut current = folder_display.to_path_buf();
    let components: Vec<_> = relative.components().collect();
    let Some((file_name, parents)) = components.split_last() else {
        return Err(DeleteError::Directory { path: display });
    };
    let Component::Normal(file_name) = file_name else {
        return Err(DeleteError::UnsafePath { path: display });
    };
    for component in parents {
        let Component::Normal(parent) = component else {
            return Err(DeleteError::UnsafePath { path: display });
        };
        current.push(parent);
        let parent_metadata = metadata(&current)?;
        if parent_metadata.file_type().is_symlink() {
            return Err(DeleteError::Symlink { path: current });
        }
        if !parent_metadata.is_dir() {
            return Err(DeleteError::NotRegular { path: current });
        }
    }
    let resolved = current.join(file_name);
    let resolved_metadata = metadata(&resolved)?;
    if resolved_metadata.file_type().is_symlink() {
        return Err(DeleteError::Symlink {
            path: resolved.clone(),
        });
    }
    if resolved_metadata.is_dir() {
        return Err(DeleteError::Directory { path: resolved });
    }
    if !resolved_metadata.is_file() {
        return Err(DeleteError::NotRegular { path: resolved });
    }
    let canonical = fs::canonicalize(&resolved).map_err(|source| DeleteError::Io {
        path: resolved.clone(),
        source,
    })?;
    if !canonical.starts_with(folder_canonical) || canonical == folder_canonical {
        return Err(DeleteError::OutsideFolder {
            path: folder_display.join(&relative),
        });
    }
    Ok((folder_display.join(&relative), canonical))
}

/// Build a validated deletion plan for an explicit list of paths.
///
/// Relative candidates are resolved under `folder`; absolute candidates must
/// also sit under `folder`. `protected` paths (active share sources) are
/// refused if a candidate equals them or sits inside them.
///
/// # Errors
///
/// Returns a [`DeleteError`] for missing paths, symlinks, non-regular files,
/// directories, paths outside the download folder, protected share sources,
/// untrusted path components, or filesystem failures.
pub fn plan_deletion(
    root: &Path,
    folder: &Path,
    candidates: &[PathBuf],
    protected: &[PathBuf],
) -> Result<DeletionPlan, DeleteError> {
    let root_canonical = canonical_dir(root)?;
    if has_untrusted_component(folder) {
        return Err(DeleteError::UnsafePath {
            path: folder.to_path_buf(),
        });
    }
    let folder_canonical = canonical_dir(folder)?;
    if !folder_canonical.starts_with(&root_canonical) || folder_canonical == root_canonical {
        return Err(DeleteError::OutsideFolder {
            path: folder.to_path_buf(),
        });
    }
    let protected_canonical = canonical_protected(protected);
    let mut files = Vec::with_capacity(candidates.len());
    let mut seen = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let (display, canonical) = resolve_candidate(folder, &folder_canonical, candidate)?;
        if is_protected(&display, &canonical, &protected_canonical) {
            return Err(DeleteError::Protected { path: display });
        }
        if seen.contains(&canonical) {
            continue;
        }
        let file_metadata = metadata(&display)?;
        files.push(DeletionFile {
            path: display,
            signature: FileSignature::from_metadata(&file_metadata),
        });
        seen.push(canonical);
    }
    Ok(DeletionPlan {
        folder_display: folder.to_path_buf(),
        folder_canonical,
        root_canonical,
        protected_canonical,
        files,
    })
}

/// Re-validate a plan and unlink only the listed regular files.
///
/// All files are validated before any unlink happens; directories and
/// unlisted entries are never removed.
///
/// # Errors
///
/// Returns a [`DeleteError`] when the folder or a listed file no longer
/// matches the confirmed plan or when unlinking fails.
pub fn execute_deletion(plan: &DeletionPlan) -> Result<usize, DeleteError> {
    let current_root = canonical_dir(&plan.root_canonical).map_err(|error| match error {
        DeleteError::Missing { .. } => DeleteError::Replaced {
            path: plan.root_canonical.clone(),
        },
        other => other,
    })?;
    if current_root != plan.root_canonical {
        return Err(DeleteError::Replaced {
            path: plan.root_canonical.clone(),
        });
    }
    let current_folder = canonical_dir(&plan.folder_display)?;
    if current_folder != plan.folder_canonical {
        return Err(DeleteError::Replaced {
            path: plan.folder_display.clone(),
        });
    }
    let mut validated = Vec::with_capacity(plan.files.len());
    for file in &plan.files {
        let (display, canonical) =
            resolve_candidate(&plan.folder_display, &plan.folder_canonical, &file.path)?;
        if is_protected(&display, &canonical, &plan.protected_canonical) {
            return Err(DeleteError::Protected { path: display });
        }
        let file_metadata = metadata(&display)?;
        if FileSignature::from_metadata(&file_metadata) != file.signature {
            return Err(DeleteError::Replaced { path: display });
        }
        validated.push(display);
    }
    for path in &validated {
        fs::remove_file(path).map_err(|source| DeleteError::Io {
            path: path.clone(),
            source,
        })?;
    }
    Ok(validated.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_file(dir: &Path, relative: &str, bytes: &[u8]) -> PathBuf {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(&path, bytes).expect("write fixture");
        path
    }

    #[test]
    fn plan_and_execute_delete_only_listed_regular_files_and_keep_directories() {
        let root = tempfile::tempdir().expect("root");
        let folder = root.path().join("Movie-1234");
        let listed = write_file(&folder, "Movie.mkv", b"video");
        let nested = write_file(&folder, "sub/extra.srt", b"subtitle");
        let unrelated = write_file(&folder, "notes.txt", b"keep me");
        let plan = plan_deletion(root.path(), &folder, std::slice::from_ref(&listed), &[])
            .expect("plan deletion");
        assert_eq!(plan.listed_paths(), vec![listed.as_path()]);
        assert_eq!(execute_deletion(&plan).expect("execute"), 1);
        assert!(!listed.exists());
        assert!(nested.exists(), "unlisted nested file must survive");
        assert!(unrelated.exists(), "unlisted file must survive");
        assert!(folder.is_dir(), "download folder stays");
        assert!(folder.join("sub").is_dir(), "parent directories stay");
    }

    #[test]
    fn plan_rejects_symlink_files_and_symlink_folders() {
        let root = tempfile::tempdir().expect("root");
        let folder = root.path().join("Movie-link");
        fs::create_dir_all(&folder).expect("folder");
        let outside = root.path().join("outside.txt");
        fs::write(&outside, b"secret").expect("outside");
        #[cfg(unix)]
        {
            let link = folder.join("link.mkv");
            std::os::unix::fs::symlink(&outside, &link).expect("symlink file");
            assert!(matches!(
                plan_deletion(root.path(), &folder, &[link], &[]),
                Err(DeleteError::Symlink { .. })
            ));
            let linked_folder = root.path().join("linked-folder");
            std::os::unix::fs::symlink(&folder, &linked_folder).expect("symlink folder");
            assert!(matches!(
                plan_deletion(root.path(), &linked_folder, &[linked_folder.join("x")], &[]),
                Err(DeleteError::Symlink { .. })
            ));
            assert!(outside.exists());
        }
    }

    #[test]
    fn plan_rejects_directories_outside_paths_and_untrusted_components() {
        let root = tempfile::tempdir().expect("root");
        let folder = root.path().join("Movie-bad");
        fs::create_dir_all(folder.join("nested")).expect("nested dir");
        let outside = root.path().join("outside.mkv");
        fs::write(&outside, b"outside").expect("outside");
        assert!(matches!(
            plan_deletion(root.path(), &folder, &[folder.join("nested")], &[]),
            Err(DeleteError::Directory { .. })
        ));
        assert!(matches!(
            plan_deletion(root.path(), &folder, std::slice::from_ref(&outside), &[]),
            Err(DeleteError::OutsideFolder { .. })
        ));
        assert!(matches!(
            plan_deletion(
                root.path(),
                &folder,
                &[PathBuf::from("nested/../escape.mkv")],
                &[]
            ),
            Err(DeleteError::UnsafePath { .. })
        ));
        assert!(matches!(
            plan_deletion(
                root.path(),
                root.path(),
                std::slice::from_ref(&outside),
                &[]
            ),
            Err(DeleteError::OutsideFolder { .. })
        ));
        assert!(outside.exists());
    }

    #[test]
    fn execute_rejects_replaced_or_changed_files_without_deleting_any() {
        let root = tempfile::tempdir().expect("root");
        let folder = root.path().join("Movie-replace");
        let first = write_file(&folder, "first.mkv", b"first");
        let second = write_file(&folder, "second.mkv", b"second");
        let plan = plan_deletion(root.path(), &folder, &[first.clone(), second.clone()], &[])
            .expect("plan");
        fs::write(&first, b"changed content").expect("change first");
        assert!(matches!(
            execute_deletion(&plan),
            Err(DeleteError::Replaced { .. })
        ));
        assert!(
            first.exists() && second.exists(),
            "nothing deleted on refusal"
        );
        fs::write(&first, b"first").expect("restore first");
        #[cfg(unix)]
        {
            fs::remove_file(&second).expect("remove second");
            std::os::unix::fs::symlink(&first, &second).expect("replace with symlink");
            assert!(matches!(
                execute_deletion(&plan),
                Err(DeleteError::Symlink { .. } | DeleteError::Replaced { .. })
            ));
            assert!(first.exists());
        }
    }

    #[test]
    fn plan_refuses_protected_share_sources() {
        let root = tempfile::tempdir().expect("root");
        let folder = root.path().join("Movie-shared");
        let listed = write_file(&folder, "shared.mkv", b"shared");
        assert!(matches!(
            plan_deletion(
                root.path(),
                &folder,
                std::slice::from_ref(&listed),
                std::slice::from_ref(&listed)
            ),
            Err(DeleteError::Protected { .. })
        ));
        assert!(matches!(
            plan_deletion(
                root.path(),
                &folder,
                std::slice::from_ref(&listed),
                std::slice::from_ref(&folder)
            ),
            Err(DeleteError::Protected { .. })
        ));
        assert!(listed.exists());
    }
}
