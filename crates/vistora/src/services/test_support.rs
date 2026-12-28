use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    static STATE_HOME_OVERRIDE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn state_home_override() -> Option<PathBuf> {
    STATE_HOME_OVERRIDE.with(|slot| slot.borrow().clone())
}

#[cfg(test)]
pub(crate) struct StateHomeGuard {
    previous: Option<PathBuf>,
}

#[cfg(test)]
impl StateHomeGuard {
    pub(crate) fn set(dir: &Path) -> Self {
        let previous = STATE_HOME_OVERRIDE.with(|slot| slot.replace(Some(dir.to_path_buf())));
        Self { previous }
    }
}

#[cfg(test)]
impl Drop for StateHomeGuard {
    fn drop(&mut self) {
        STATE_HOME_OVERRIDE.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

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
