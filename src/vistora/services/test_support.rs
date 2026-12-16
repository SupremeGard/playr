//! Test-only helpers shared by service unit tests (issue #105).

use std::path::{Path, PathBuf};

/// Serializes tests that temporarily point `$XDG_STATE_HOME` at a
/// tempdir (the state home is process-global env; concurrent tests
/// must not flip it under each other).
#[cfg(test)]
pub(crate) static STATE_HOME_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Sets `$XDG_STATE_HOME` to `dir` under [`STATE_HOME_ENV_LOCK`] and
/// restores the previous value on drop (shared test helper).
#[cfg(test)]
pub(crate) struct StateHomeGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
    previous: Option<std::ffi::OsString>,
}

#[cfg(test)]
impl StateHomeGuard {
    #[expect(
        unsafe_code,
        reason = "edition 2024 makes env::set_var unsafe; STATE_HOME_ENV_LOCK serializes the mutation"
    )]
    pub(crate) fn set(dir: &Path) -> Self {
        let lock = STATE_HOME_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = std::env::var_os("XDG_STATE_HOME");
        // SAFETY: `lock` is stored in the guard and held until drop,
        // serializing every test that mutates `$XDG_STATE_HOME`; drop
        // restores the previous value while still holding it.
        unsafe { std::env::set_var("XDG_STATE_HOME", dir) };
        Self {
            _lock: lock,
            previous,
        }
    }
}

#[cfg(test)]
#[expect(
    unsafe_code,
    reason = "edition 2024 makes env::set_var/remove_var unsafe; Drop runs while STATE_HOME_ENV_LOCK is held"
)]
impl Drop for StateHomeGuard {
    fn drop(&mut self) {
        // SAFETY: `drop` runs before the guard's `_lock` field is
        // dropped, so STATE_HOME_ENV_LOCK is still held here and no
        // other test mutates `$XDG_STATE_HOME` concurrently.
        match &self.previous {
            Some(value) => unsafe { std::env::set_var("XDG_STATE_HOME", value) },
            None => unsafe { std::env::remove_var("XDG_STATE_HOME") },
        }
    }
}

/// Sibling `.corrupt-*.bak` files for `file_name` inside `dir`, sorted
/// (shared quarantine-test helper).
#[cfg(test)]
pub(crate) fn corrupt_backups(dir: &Path, file_name: &str) -> Vec<PathBuf> {
    let prefix = format!("{file_name}.corrupt-");
    let mut backups: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("read dir")
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with(&prefix)
                        && Path::new(name).extension().is_some_and(|ext| ext == "bak")
                })
        })
        .collect();
    backups.sort();
    backups
}
