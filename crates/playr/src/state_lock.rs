//! Cross-process exclusive lock for the playr state directory.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const LOCK_FILE_NAME: &str = "playr-state.lock";
const STATE_SUBDIR: &str = "playr";

/// Error returned when the process state lock cannot be acquired.
#[derive(Debug)]
pub enum StateLockError {
    /// Another process currently holds the state lock.
    Busy {
        /// Canonical path of the lock file.
        path: PathBuf,
    },
    /// The lock file or its parent directory could not be opened or locked.
    Io {
        /// Lock file or directory involved in the failure.
        path: PathBuf,
        /// Underlying operating-system error.
        source: io::Error,
    },
}

impl std::fmt::Display for StateLockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy { path } => write!(f, "state lock busy at {}", path.display()),
            Self::Io { path, source } => {
                write!(f, "state lock failed at {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for StateLockError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Busy { .. } => None,
            Self::Io { source, .. } => Some(source),
        }
    }
}

struct LockEntry {
    file: File,
    count: usize,
}

type Registry = Mutex<HashMap<PathBuf, LockEntry>>;

fn registry() -> &'static Registry {
    static REGISTRY: OnceLock<Registry> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Exclusive state lock guard; dropping it releases this process's hold.
///
/// Same-process acquisitions for the same state root are reentrant, and the
/// operating-system lock is released when the last guard for that lock file
/// drops. The lock file itself stays on disk.
#[must_use = "dropping the guard releases the state lock"]
#[derive(Debug)]
pub struct StateLockGuard {
    path: PathBuf,
}

impl StateLockGuard {
    /// Try to acquire the exclusive state lock without blocking.
    ///
    /// The lock file lives at `state_root/playr/playr-state.lock`, falling
    /// back to the relative `playr/playr-state.lock` when `state_root` is
    /// `None`.
    ///
    /// # Errors
    ///
    /// Returns [`StateLockError::Busy`] when another process holds the lock,
    /// or [`StateLockError::Io`] when the directory or lock file cannot be
    /// created, opened, or locked.
    ///
    /// # Panics
    ///
    /// Panics if the process-local lock registry mutex is poisoned.
    pub fn try_acquire(state_root: Option<&Path>) -> Result<Self, StateLockError> {
        let state_dir = state_root.unwrap_or(Path::new("")).join(STATE_SUBDIR);
        fs::create_dir_all(&state_dir).map_err(|source| StateLockError::Io {
            path: state_dir.clone(),
            source,
        })?;
        let canonical_dir = fs::canonicalize(&state_dir).map_err(|source| StateLockError::Io {
            path: state_dir,
            source,
        })?;
        let lock_path = canonical_dir.join(LOCK_FILE_NAME);
        let mut registry = registry().lock().expect("state lock registry poisoned");
        if let Some(entry) = registry.get_mut(&lock_path) {
            entry.count += 1;
            drop(registry);
            return Ok(Self { path: lock_path });
        }
        let file = open_lock_file(&lock_path).map_err(|source| StateLockError::Io {
            path: lock_path.clone(),
            source,
        })?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                drop(registry);
                return Err(StateLockError::Busy { path: lock_path });
            }
            Err(TryLockError::Error(source)) => {
                drop(registry);
                return Err(StateLockError::Io {
                    path: lock_path,
                    source,
                });
            }
        }
        registry.insert(lock_path.clone(), LockEntry { file, count: 1 });
        drop(registry);
        Ok(Self { path: lock_path })
    }
}

impl Drop for StateLockGuard {
    fn drop(&mut self) {
        let mut registry = registry().lock().expect("state lock registry poisoned");
        let remove = registry.get_mut(&self.path).is_some_and(|entry| {
            entry.count -= 1;
            entry.count == 0
        });
        if remove && let Some(entry) = registry.remove(&self.path) {
            let _ = entry.file.unlock();
        }
    }
}

fn reject_symlink_lock(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(symlink_lock_error(path)),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn symlink_lock_error(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "refusing to use symlinked state lock file {}",
            path.display()
        ),
    )
}

#[cfg(unix)]
fn open_lock_file(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt as _;

    reject_symlink_lock(path)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    options.mode(0o600);
    options.custom_flags(libc::O_NOFOLLOW);
    options.open(path).map_err(|error| {
        if error.raw_os_error() == Some(libc::ELOOP) {
            symlink_lock_error(path)
        } else {
            error
        }
    })
}

#[cfg(not(unix))]
fn open_lock_file(path: &Path) -> io::Result<File> {
    reject_symlink_lock(path)?;
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lock_path(root: &Path) -> PathBuf {
        fs::canonicalize(root.join(STATE_SUBDIR))
            .expect("canonical state dir")
            .join(LOCK_FILE_NAME)
    }

    fn open_raw(path: &Path) -> File {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .expect("open raw lock file")
    }

    #[test]
    fn try_acquire_creates_parent_and_keeps_lock_file_after_drop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("state");
        let lock = root.join(STATE_SUBDIR).join(LOCK_FILE_NAME);
        assert!(!lock.exists());

        {
            let _guard = StateLockGuard::try_acquire(Some(&root)).expect("acquire");
            assert!(lock.is_file(), "lock file created under playr/");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let mode = fs::metadata(&lock).expect("metadata").permissions().mode() & 0o777;
                assert_eq!(mode, 0o600, "fresh lock file is owner-only");
            }
        }

        assert!(lock.is_file(), "lock file must remain after drop");
        let _again = StateLockGuard::try_acquire(Some(&root)).expect("reacquire after drop");
    }

    #[test]
    fn try_acquire_reports_busy_when_another_process_holds_os_lock() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::create_dir_all(root.join(STATE_SUBDIR)).expect("state dir");
        let expected = root.join(STATE_SUBDIR).join(LOCK_FILE_NAME);
        let held = open_raw(&expected);
        held.try_lock().expect("hold raw OS lock");

        let error = StateLockGuard::try_acquire(Some(root)).expect_err("busy while OS locked");
        match error {
            StateLockError::Busy { path } => {
                assert_eq!(path, expected, "busy error reports the canonical lock file");
            }
            other @ StateLockError::Io { .. } => panic!("expected Busy, got {other:?}"),
        }

        held.unlock().expect("release raw OS lock");
        drop(held);
        let _guard = StateLockGuard::try_acquire(Some(root)).expect("acquire after release");
    }

    #[test]
    fn nested_same_process_acquire_is_reentrant_and_os_lock_lasts_until_last_drop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let outer = StateLockGuard::try_acquire(Some(root)).expect("outer acquire");
        let path = lock_path(root);

        let probe = open_raw(&path);
        assert!(
            probe.try_lock().is_err(),
            "outer guard holds the OS lock against another file handle"
        );

        let inner = StateLockGuard::try_acquire(Some(root)).expect("nested acquire");
        drop(inner);
        let probe_after_inner = open_raw(&path);
        assert!(
            probe_after_inner.try_lock().is_err(),
            "OS lock stays held while outer guard remains"
        );

        drop(outer);
        let probe_after_outer = open_raw(&path);
        probe_after_outer
            .try_lock()
            .expect("OS lock released when last same-process guard drops");
    }

    #[cfg(unix)]
    #[test]
    fn try_acquire_refuses_symlinked_lock_file_without_touching_target() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let state_dir = root.join(STATE_SUBDIR);
        fs::create_dir_all(&state_dir).expect("state dir");
        let victim = root.join("victim.txt");
        fs::write(&victim, "untouched").expect("write victim");
        let lock = state_dir.join(LOCK_FILE_NAME);
        std::os::unix::fs::symlink(&victim, &lock).expect("plant symlink");

        let error = StateLockGuard::try_acquire(Some(root)).expect_err("symlinked lock refused");
        match error {
            StateLockError::Io { path, source } => {
                assert_eq!(path, lock);
                assert_eq!(source.kind(), io::ErrorKind::PermissionDenied);
                assert!(source.to_string().contains("symlink"), "{source}");
            }
            other @ StateLockError::Busy { .. } => panic!("expected Io, got {other:?}"),
        }
        assert_eq!(
            fs::read_to_string(&victim).expect("read victim"),
            "untouched",
            "refused lock must not write the symlink target"
        );
        let probe = open_raw(&victim);
        probe
            .try_lock()
            .expect("refused lock must not lock the stale target");
        assert_eq!(
            fs::read_to_string(&victim).expect("read victim after lock probe"),
            "untouched"
        );
    }

    #[test]
    fn try_acquire_reports_io_error_when_state_dir_is_blocked() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let blocked = root.join(STATE_SUBDIR);
        fs::write(&blocked, "not a directory").expect("block state dir");

        let error = StateLockGuard::try_acquire(Some(root)).expect_err("blocked directory");
        match error {
            StateLockError::Io { path, source } => {
                assert_eq!(path, blocked);
                assert_ne!(source.to_string(), "");
            }
            other @ StateLockError::Busy { .. } => panic!("expected Io, got {other:?}"),
        }
    }

    #[test]
    fn error_display_and_source_cover_busy_and_io() {
        use std::error::Error as _;

        let busy = StateLockError::Busy {
            path: PathBuf::from("/tmp/playr/playr-state.lock"),
        };
        assert_eq!(
            busy.to_string(),
            "state lock busy at /tmp/playr/playr-state.lock"
        );
        assert!(busy.source().is_none());

        let io = StateLockError::Io {
            path: PathBuf::from("/tmp/playr/playr-state.lock"),
            source: io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        };
        assert_eq!(
            io.to_string(),
            "state lock failed at /tmp/playr/playr-state.lock: denied"
        );
        assert!(io.source().is_some());
    }
}
