use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use super::RemuxInput;
use crate::services::error::{Result, ServiceError};
use playr::backend::temp_names::remux_dir_name;

static REMUX_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

static TRACKED_REMUX_DIRS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

fn tracked_remux_dirs() -> &'static Mutex<HashSet<PathBuf>> {
    TRACKED_REMUX_DIRS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(crate) fn create_remux_dir() -> Result<PathBuf> {
    let mut last_error: Option<std::io::Error> = None;
    for _ in 0..16 {
        let seq = REMUX_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir = std::env::temp_dir().join(remux_dir_name(std::process::id(), nanos, seq));
        #[cfg(unix)]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        #[cfg(not(unix))]
        let builder = std::fs::DirBuilder::new();
        match builder.create(&dir) {
            Ok(()) => {
                tracked_remux_dirs()
                    .lock()
                    .expect("remux dir registry lock poisoned")
                    .insert(dir.clone());
                return Ok(dir);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
            }
            Err(error) => {
                return Err(ServiceError::io_with_context(
                    format!("could not create remux directory: {error}"),
                    &error,
                ));
            }
        }
    }
    let error = last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique remux directory",
        )
    });
    Err(ServiceError::io_with_context(
        format!("could not create remux directory: {error}"),
        &error,
    ))
}

#[must_use]
pub(crate) fn remux_output_path(input: &Path, dir: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or_else(|| "video".to_string());
    remux_output_path_for_stem(&stem, dir)
}

#[must_use]
pub(crate) fn remux_output_path_for_input(input: &RemuxInput, dir: &Path) -> PathBuf {
    if let RemuxInput::Local(path) = input {
        return remux_output_path(path, dir);
    }
    remux_output_path_for_stem(
        &input.output_stem().unwrap_or_else(|| "video".to_string()),
        dir,
    )
}

fn remux_output_path_for_stem(stem: &str, dir: &Path) -> PathBuf {
    let sanitised: String = stem
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    dir.join(format!("{sanitised}.mp4"))
}

#[must_use]
pub(crate) fn remux_subtitle_path(mp4: &Path) -> PathBuf {
    mp4.with_extension("vtt")
}

pub(crate) fn copy_remux_subtitle(mp4: &Path, subtitle: &Path) -> Result<PathBuf> {
    if !is_remux_output_path(mp4) {
        return Err(ServiceError::Validation(format!(
            "refusing to copy subtitle beside untracked output “{}”",
            mp4.display()
        )));
    }
    let destination = remux_subtitle_path(mp4);
    std::fs::copy(subtitle, &destination).map_err(|error| {
        ServiceError::io_with_context(
            format!(
                "could not copy subtitle {} to {}",
                subtitle.display(),
                destination.display()
            ),
            &error,
        )
    })?;
    Ok(destination)
}

#[must_use]
pub(crate) fn is_remux_output_path(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
    {
        return false;
    }
    tracked_remux_dirs()
        .lock()
        .expect("remux dir registry lock poisoned")
        .contains(parent)
}

pub(crate) fn cleanup_remux_output(path: &Path) {
    if !is_remux_output_path(path) {
        return;
    }
    let Some(parent) = path.parent() else {
        return;
    };
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(remux_subtitle_path(path));
    let removed = match std::fs::remove_dir(parent) {
        Ok(()) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(_) => false,
    };
    if removed {
        tracked_remux_dirs()
            .lock()
            .expect("remux dir registry lock poisoned")
            .remove(parent);
    }
}
