use crate::error::{Error, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::debug;

pub(super) static TEMP_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);
pub(super) fn temp_dir() -> PathBuf {
    temp_dir_in(&std::env::temp_dir())
}
fn temp_dir_in(base: &Path) -> PathBuf {
    let seq = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    base.join(crate::temp_names::temp_leaf_name(
        std::process::id(),
        nanos,
        seq,
    ))
}
pub(super) fn create_temp_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).map_err(|source| Error::TempDir {
        path: dir.to_path_buf(),
        source,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

#[must_use = "the temporary directory is removed when the guard is dropped"]
#[derive(Debug)]
pub(super) struct TempDirGuard {
    path: PathBuf,
    keep: bool,
}

impl TempDirGuard {
    pub(super) fn create(keep: bool) -> Result<Self> {
        Self::from_path(temp_dir(), keep)
    }

    #[cfg(test)]
    fn create_in(base: &Path, keep: bool) -> Result<Self> {
        Self::from_path(temp_dir_in(base), keep)
    }

    fn from_path(path: PathBuf, keep: bool) -> Result<Self> {
        create_temp_dir(&path)?;
        Ok(Self { path, keep })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        if let Err(error) = fs::remove_dir_all(&self.path) {
            debug!(
                path = %self.path.display(),
                %error,
                "could not remove temporary directory"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp_names::temp_leaf_name;

    #[test]
    fn temp_dir_is_per_process() {
        let dir = temp_dir();
        assert!(
            dir.to_string_lossy()
                .contains(&std::process::id().to_string())
        );
    }

    #[test]
    fn temp_dir_is_unique_per_call() {
        assert_ne!(temp_dir(), temp_dir());
    }

    #[test]
    fn temp_leaf_name_carries_pid_nanos_and_seq() {
        assert_eq!(temp_leaf_name(7, 42, 3), "playr-7-42-3");
        let leaf = temp_dir()
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        assert!(
            leaf.starts_with(&format!("playr-{}-", std::process::id())),
            "{leaf}"
        );
    }

    #[test]
    fn guard_removes_directory_and_contents_on_drop() {
        let base = tempfile::tempdir().expect("temp base");
        let path = {
            let guard = TempDirGuard::create_in(base.path(), false).expect("create guard");
            let path = guard.path().to_path_buf();
            assert!(path.is_dir(), "guard must create {}", path.display());
            fs::write(path.join("media.mkv"), b"x").expect("write media");
            path
        };
        assert!(
            !path.exists(),
            "guard must remove {} on drop",
            path.display()
        );
    }

    #[test]
    fn guard_keeps_directory_when_keep_is_true() {
        let base = tempfile::tempdir().expect("temp base");
        let path = {
            let guard = TempDirGuard::create_in(base.path(), true).expect("create guard");
            let path = guard.path().to_path_buf();
            assert!(path.is_dir(), "guard must create {}", path.display());
            path
        };
        assert!(
            path.is_dir(),
            "kept guard must preserve {} on drop",
            path.display()
        );
        fs::remove_dir_all(&path).expect("remove kept directory");
    }

    #[test]
    fn guard_removes_directory_on_early_error_return() {
        fn fail_after_create(base: &Path) -> Result<()> {
            let guard = TempDirGuard::create_in(base, false)?;
            assert!(guard.path().is_dir(), "guard must create its directory");
            Err(Error::YtDlpDownloadFailed)
        }
        let base = tempfile::tempdir().expect("temp base");
        let error = fail_after_create(base.path()).expect_err("error must propagate");
        assert!(matches!(error, Error::YtDlpDownloadFailed), "{error:?}");
        assert_eq!(
            fs::read_dir(base.path()).expect("read temp base").count(),
            0,
            "early error return must drop the guard and remove its directory"
        );
    }
}
