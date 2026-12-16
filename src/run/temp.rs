//! Per-process temporary directory helpers for merged streams.

use crate::error::{Error, Result};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Process-wide sequence for merged-download temp dirs: every call
/// claims the next value (mirrors `artwork_service::TEMP_COUNTER`), so
/// successive calls never share a leaf even within one clock tick.
pub(super) static TEMP_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);
/// Pure leaf-name construction behind [`temp_dir`]:
/// `playr-<pid>-<nanos>-<seq>`. The `playr-<pid>-` prefix shape is
/// preserved from the former `playr-<pid>` name (issue #17).
pub(super) fn temp_leaf_name(pid: u32, nanos: u128, seq: usize) -> String {
    format!("playr-{pid}-{nanos}-{seq}")
}
/// Unpredictable merged-download temp dir (issue #17, audit §15):
/// `temp_dir()/playr-<pid>-<nanos>-<seq>`. The pid-only name was
/// predictable on a shared multi-user `/tmp`, letting another local
/// user pre-plant a symlink at the predicted path that `create_dir_all`
/// and the download writes would follow. Pid + `SystemTime` nanos +
/// [`TEMP_DIR_COUNTER`] mirrors the remux output naming
/// (`remux_service::remux_output_path`); callers keep their existing
/// `create_dir_all` + `remove_dir_all` (unless `--keep`) lifecycle.
pub(super) fn temp_dir() -> PathBuf {
    let seq = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(temp_leaf_name(std::process::id(), nanos, seq))
}
/// Create a [`temp_dir`] leaf and best-effort tighten it to `0700` on
/// Unix. `create_dir_all` cannot set the mode atomically, so the chmod
/// runs right after creation: with the unpredictable leaf name the
/// symlink pre-plant window this defends against is negligible (this
/// assumes a sticky-bit `/tmp` as usual, which stops other users
/// deleting/renaming our entries; the mode stops them reading inside).
///
/// # Errors
///
/// Propagates the `create_dir_all` failure as [`Error::TempDir`]; the
/// best-effort chmod failure is ignored.
pub(super) fn create_temp_dir(dir: &std::path::Path) -> Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
