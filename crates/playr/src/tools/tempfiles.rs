use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Error, Result};
use crate::util::unique_temp_path;

use super::types::Tool;

static PROVISION_TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn next_provision_temp_path(target: &Path) -> PathBuf {
    let seq = PROVISION_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    unique_temp_path(target, std::process::id(), nanos, seq)
}

pub(super) fn create_unique_temp_file(target: &Path) -> std::io::Result<(PathBuf, fs::File)> {
    let mut last_error: Option<std::io::Error> = None;
    for _ in 0..16 {
        let path = next_provision_temp_path(target);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique provisioning temp file",
        )
    }))
}

pub(super) fn create_unique_temp_dir(target: &Path) -> std::io::Result<PathBuf> {
    let mut last_error: Option<std::io::Error> = None;
    for _ in 0..16 {
        let path = next_provision_temp_path(target);
        #[cfg(unix)]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        #[cfg(not(unix))]
        let builder = fs::DirBuilder::new();
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique provisioning temp directory",
        )
    }))
}

pub(super) fn copy_installed_file(tool: Tool, src: &Path, dest: &Path) -> Result<PathBuf> {
    let dir = dest
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = dest.file_name().map_or_else(
        || tool.name().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let staging_target = dir.join(format!("{file_name}.installing"));
    let (staging, mut output) = create_unique_temp_file(&staging_target)?;
    let copy_result = (|| -> std::io::Result<()> {
        let mut input = fs::File::open(src)?;
        std::io::copy(&mut input, &mut output)?;
        output.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            output.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })();
    if let Err(error) = copy_result {
        drop(output);
        let _ = fs::remove_file(&staging);
        return Err(Error::Io(error));
    }
    drop(output);
    if let Err(error) = fs::rename(&staging, dest) {
        let _ = fs::remove_file(&staging);
        return Err(Error::Io(error));
    }
    Ok(dest.to_path_buf())
}
