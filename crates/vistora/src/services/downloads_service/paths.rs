use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(all(test, feature = "vistora-tests"))]
use super::test_support::{BlockingOp, observe};
use super::{DOWNLOAD_DIR_ENV, MAX_FOLDER_TITLE_CHARS};

const MAX_FOLDER_NAME_ATTEMPTS: u32 = 100;

static FALLBACK_COUNTER: AtomicU64 = AtomicU64::new(1);

#[must_use]
pub(crate) fn resolve_download_root(
    override_dir: Option<&Path>,
    home: Option<&Path>,
    temp_dir: &Path,
) -> PathBuf {
    if let Some(dir) = override_dir.filter(|path| !path.as_os_str().is_empty()) {
        return dir.to_path_buf();
    }
    if let Some(home) = home.filter(|path| !path.as_os_str().is_empty()) {
        return home.join("Downloads").join("Vistora");
    }
    temp_dir.join("vistora-downloads")
}

#[must_use]
pub(crate) fn expand_input_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = std::env::var_os("HOME")?;
        PathBuf::from(home).join(rest)
    } else if trimmed == "~" {
        PathBuf::from(std::env::var_os("HOME")?)
    } else {
        PathBuf::from(trimmed)
    };
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return None;
    }
    Some(path)
}

#[must_use]
pub(crate) fn download_root() -> PathBuf {
    let override_dir = std::env::var_os(DOWNLOAD_DIR_ENV).map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    resolve_download_root(
        override_dir.as_deref(),
        home.as_deref(),
        &std::env::temp_dir(),
    )
}

#[must_use]
pub(crate) fn shorten_home(root: &Path, home: Option<&Path>) -> String {
    let Some(home) = home.filter(|path| !path.as_os_str().is_empty()) else {
        return root.display().to_string();
    };
    let Ok(rest) = root.strip_prefix(home) else {
        return root.display().to_string();
    };
    if rest.as_os_str().is_empty() {
        "~".to_string()
    } else {
        format!("~/{}", rest.display())
    }
}

#[must_use]
pub(crate) fn download_dir_label(root: &Path) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    shorten_home(root, home.as_deref())
}

#[must_use]
pub(crate) fn download_root_and_label() -> (PathBuf, String) {
    let root = download_root();
    let label = download_dir_label(&root);
    (root, label)
}

#[must_use]
pub(crate) fn existing_download_root() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os(DOWNLOAD_DIR_ENV)?);
    if root.as_os_str().is_empty() {
        return None;
    }
    std::fs::metadata(&root)
        .is_ok_and(|metadata| metadata.is_dir())
        .then_some(root)
}

#[must_use]
pub(crate) fn sanitize_folder_component(title: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    let mut count = 0usize;
    for ch in title.trim().chars() {
        if ch.is_alphanumeric() {
            if count >= MAX_FOLDER_TITLE_CHARS {
                break;
            }
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            out.push(ch);
            count += 1;
            pending_dash = false;
        } else if !out.is_empty() {
            pending_dash = true;
        }
    }
    if out.is_empty() {
        "Download".to_string()
    } else {
        out
    }
}

#[must_use]
pub(crate) fn planned_download_folder(root: &Path, title: &str, id: &str) -> PathBuf {
    root.join(format!("{}-{id}", sanitize_folder_component(title)))
}

#[must_use]
pub(crate) fn new_download_id() -> String {
    let mut bytes = [0u8; 4];
    if getrandom::fill(&mut bytes).is_ok() {
        return hex_bytes(&bytes);
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
        });
    let mixed = nanos.wrapping_add(FALLBACK_COUNTER.fetch_add(1, Ordering::Relaxed));
    hex_bytes(&mixed.to_le_bytes()[..4])
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn create_dedicated_folder(
    root: &Path,
    title: &str,
    id: &str,
) -> std::result::Result<PathBuf, String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::CreateFolder, &root.to_string_lossy());
    std::fs::create_dir_all(root).map_err(|error| {
        format!(
            "Could not create downloads folder {}: {error}",
            root.display()
        )
    })?;
    let base = format!("{}-{id}", sanitize_folder_component(title));
    for attempt in 0..MAX_FOLDER_NAME_ATTEMPTS {
        let name = if attempt == 0 {
            base.clone()
        } else {
            format!("{base}-{}", attempt.saturating_add(1))
        };
        let path = root.join(name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(format!(
                    "Could not create download folder {}: {error}",
                    path.display()
                ));
            }
        }
    }
    Err(format!(
        "Could not allocate a unique download folder for {title}"
    ))
}

pub(crate) fn ensure_download_folder(folder: &Path) -> std::result::Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|error| {
        format!(
            "Could not create download folder {}: {error}",
            folder.display()
        )
    })
}

#[must_use]
pub(crate) fn folder_is_dir(path: &Path) -> bool {
    path.is_dir()
}

pub(crate) fn cleanup_empty_folder(folder: &Path) {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::CleanupEmptyFolder, &folder.to_string_lossy());
    let Ok(mut entries) = std::fs::read_dir(folder) else {
        return;
    };
    if entries.next().is_none() {
        let _ = std::fs::remove_dir(folder);
    }
}

pub(crate) fn remove_download_folder(
    root: &Path,
    folder: &Path,
) -> std::result::Result<(), String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::RemoveDownloadFolder, &folder.to_string_lossy());
    if folder == root
        || !folder.starts_with(root)
        || folder
            .components()
            .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "Refusing to remove download folder outside {}",
            root.display()
        ));
    }
    match std::fs::symlink_metadata(folder) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "Could not inspect download folder {}: {error}",
                folder.display()
            ));
        }
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            return Err(format!(
                "Refusing to remove non-folder {}",
                folder.display()
            ));
        }
        Ok(_) => {}
    }
    match std::fs::remove_dir_all(folder) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "Could not remove download folder {}: {error}",
            folder.display()
        )),
    }
}
