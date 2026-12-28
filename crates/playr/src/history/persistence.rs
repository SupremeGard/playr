use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tracing::debug;

use super::containment::{ensure_profile_containment, validate_profile_containment};
use super::data::FORMAT_VERSION;
use super::store::History;
use crate::error::{Error, Result};

/// Move a corrupt state file aside to a `.corrupt-*.bak` sibling.
///
/// Returns whether the file was quarantined.
pub fn quarantine_corrupt(path: &Path) -> bool {
    if validate_profile_containment(path).is_err() {
        debug!(path = %path.display(), "refusing to quarantine outside profile containment");
        return false;
    }
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Ok(_) => {
            debug!(path = %path.display(), "refusing to quarantine non-regular file");
            return false;
        }
        Err(_) => return false,
    }
    let Some(file_name) = path.file_name() else {
        return false;
    };
    let file_name = file_name.to_string_lossy();
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = elapsed.as_secs();
    let nanos = elapsed.as_nanos();
    let pid = std::process::id();
    let candidates = [
        format!("{file_name}.corrupt-{secs}.bak"),
        format!("{file_name}.corrupt-{secs}-{pid}-{nanos}.bak"),
        format!("{file_name}.corrupt-{secs}-{pid}-{nanos}-1.bak"),
        format!("{file_name}.corrupt-{secs}-{pid}-{nanos}-2.bak"),
    ];
    for candidate in candidates {
        let target = path.with_file_name(candidate);
        if target.exists() {
            continue;
        }
        match fs::rename(path, &target) {
            Ok(()) => {
                debug!(path = %path.display(), backup = %target.display(), "quarantined corrupt file");
                return true;
            }
            Err(error) => {
                debug!(path = %path.display(), %error, "could not quarantine corrupt file");
            }
        }
    }
    false
}

pub(crate) fn has_supported_shape(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object.get("version").and_then(Value::as_u64) == Some(FORMAT_VERSION)
        && object.get("entries").is_some_and(Value::is_array)
}

#[cfg(unix)]
fn read_history_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read as _;
    use std::os::unix::fs::OpenOptionsExt as _;

    let mut options = fs::OpenOptions::new();
    options.read(true).custom_flags(libc::O_NOFOLLOW);
    let mut file = options.open(path).map_err(|error| {
        if error.raw_os_error() == Some(libc::ELOOP) {
            std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("refusing to read symlinked history file {}", path.display()),
            )
        } else {
            error
        }
    })?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(windows)]
fn read_history_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read as _;
    use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt as _};

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

    let mut options = fs::OpenOptions::new();
    options
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    let mut file = options.open(path)?;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("refusing to read symlinked history file {}", path.display()),
        ));
    }
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(all(not(unix), not(windows)))]
fn read_history_file(path: &Path) -> std::io::Result<String> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("refusing to read symlinked history file {}", path.display()),
        ));
    }
    fs::read_to_string(path)
}

/// Load watch history from `path`, quarantining corrupt files.
#[must_use]
pub fn load(path: &Path) -> History {
    if validate_profile_containment(path).is_err() {
        debug!(path = %path.display(), "history: outside profile containment; starting empty");
        return History::default();
    }
    match read_history_file(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if has_supported_shape(&value) => History::from_json_value(&value),
            Ok(_) => {
                debug!(path = %path.display(), "history: unsupported shape; quarantining and starting empty");
                quarantine_corrupt(path);
                History::default()
            }
            Err(error) => {
                debug!(path = %path.display(), %error, "history: unparseable JSON; quarantining and starting empty");
                quarantine_corrupt(path);
                History::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            debug!(path = %path.display(), %error, "history: invalid UTF-8; quarantining and starting empty");
            quarantine_corrupt(path);
            History::default()
        }
        Err(error) => {
            debug!(path = %path.display(), %error, "history: not readable; starting empty");
            History::default()
        }
    }
}

/// Save watch history to `path` atomically.
///
/// # Errors
///
/// Returns an [`Error`] when containment checks, serialization, or the
/// atomic write fail.
pub fn save(path: &Path, history: &History) -> Result<()> {
    let text = serde_json::to_string_pretty(&history.to_json_value()).map_err(|source| {
        Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, source))
    })?;
    let text = format!("{text}\n");

    ensure_profile_containment(path).map_err(|message| {
        Error::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            message,
        ))
    })?;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| Error::Directory {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    crate::util::atomic_write_unique(path, text.as_bytes(), crate::util::FileMode::User)
        .map_err(Error::Io)
}
