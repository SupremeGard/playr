use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(unix)]
use tracing::debug;

static IPC_ENDPOINT_COUNTER: AtomicUsize = AtomicUsize::new(0);
const MPV_SOCKET_PREFIX: &str = "playr-mpv-";
#[cfg(not(windows))]
const IPC_SESSION_DIR_PREFIX: &str = "playr-ipc-";
#[cfg(unix)]
const MAX_UNIX_SOCKET_PATH_BYTES: usize = 100;
#[cfg(unix)]
const IPC_PATH_ATTEMPTS: usize = 16;

#[must_use]
pub(in crate::player) fn default_ipc_socket_path() -> PathBuf {
    #[cfg(windows)]
    {
        let seq = IPC_ENDPOINT_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = unix_nanos();
        let entropy = random_hex();
        let suffix = if entropy.is_empty() {
            format!("{}-{nanos}-{seq:x}", std::process::id())
        } else {
            format!("{}-{nanos}-{seq:x}-{entropy}", std::process::id())
        };
        PathBuf::from(format!(r"\\.\pipe\{MPV_SOCKET_PREFIX}{suffix}"))
    }
    #[cfg(unix)]
    {
        unix_ipc_socket_path()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let token = ipc_token();
        std::env::temp_dir()
            .join(format!("{IPC_SESSION_DIR_PREFIX}{token}"))
            .join(format!("{MPV_SOCKET_PREFIX}{token}.sock"))
    }
}

fn unix_nanos() -> u128 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos())
}

fn random_hex() -> String {
    use std::fmt::Write as _;
    const IPC_RANDOM_BYTES: usize = 8;
    let mut bytes = [0u8; IPC_RANDOM_BYTES];
    if getrandom::fill(&mut bytes).is_err() {
        return String::new();
    }
    let mut hex = String::with_capacity(IPC_RANDOM_BYTES * 2);
    for byte in bytes {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(not(windows))]
fn ipc_token() -> String {
    let seq = IPC_ENDPOINT_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let entropy = random_hex();
    if entropy.is_empty() {
        format!("{pid}-{seq:x}-{:x}", unix_nanos())
    } else {
        format!("{pid}-{seq:x}-{entropy}")
    }
}

#[cfg(unix)]
fn unix_ipc_socket_path() -> PathBuf {
    let runtime = xdg_runtime_dir();
    let temp = std::env::temp_dir();
    let fallback = Path::new("/tmp");
    let mut last = temp.clone();
    for attempt in 0..IPC_PATH_ATTEMPTS {
        let token = ipc_token();
        if attempt == 0
            && let Some(base) = runtime.as_deref()
            && let Some(socket) = try_create_endpoint(base, &token)
        {
            return socket;
        }
        let bases: [Option<&Path>; 2] = [
            Some(temp.as_path()),
            (temp.as_path() != fallback).then_some(fallback),
        ];
        for base in bases.into_iter().flatten() {
            let dir = base.join(format!("{IPC_SESSION_DIR_PREFIX}{token}"));
            let socket = dir.join(format!("{MPV_SOCKET_PREFIX}{token}.sock"));
            if unix_socket_path_fits(&socket) && create_private_dir_exclusive(&dir).is_ok() {
                return socket;
            }
            last = socket;
        }
    }
    last
}

#[cfg(unix)]
fn try_create_endpoint(base: &Path, token: &str) -> Option<PathBuf> {
    let dir = base.join(format!("{IPC_SESSION_DIR_PREFIX}{token}"));
    let socket = dir.join(format!("{MPV_SOCKET_PREFIX}{token}.sock"));
    if !unix_socket_path_fits(&socket) {
        return None;
    }
    create_private_dir_exclusive(&dir).ok()?;
    Some(socket)
}

#[cfg(unix)]
fn unix_socket_path_fits(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;
    path.as_os_str().as_bytes().len() < MAX_UNIX_SOCKET_PATH_BYTES
}

#[cfg(unix)]
fn xdg_runtime_dir() -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt as _;
    let raw = std::env::var_os("XDG_RUNTIME_DIR")?;
    let path = PathBuf::from(raw);
    if !path.is_absolute() || path.as_os_str().is_empty() {
        return None;
    }
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if !metadata.file_type().is_dir()
        || metadata.uid() != current_uid()
        || metadata.mode() & 0o077 != 0
    {
        return None;
    }
    Some(path)
}

#[cfg(unix)]
fn create_private_dir_exclusive(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
    let mut builder = std::fs::DirBuilder::new();
    builder.mode(0o700);
    builder.create(dir)?;
    let metadata = match std::fs::symlink_metadata(dir) {
        Ok(metadata) => metadata,
        Err(error) => {
            let _ = std::fs::remove_dir(dir);
            return Err(error);
        }
    };
    let valid = metadata.file_type().is_dir()
        && metadata.uid() == current_uid()
        && metadata.mode().trailing_zeros() >= 6;
    if !valid {
        let _ = std::fs::remove_dir(dir);
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "private IPC directory failed ownership/permission validation",
        ));
    }
    if metadata.permissions().mode() & 0o777 != 0o700
        && let Err(error) = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
    {
        let _ = std::fs::remove_dir(dir);
        return Err(error);
    }
    Ok(())
}

#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "libc::geteuid is the portable Unix way to obtain the effective uid for socket/directory ownership checks; it has no preconditions"
)]
fn current_uid() -> u32 {
    // SAFETY: geteuid takes no arguments, dereferences no pointers, and cannot fail.
    unsafe { libc::geteuid() }
}

#[cfg(unix)]
pub(crate) fn cleanup_ipc_socket(path: &Path) {
    remove_stale_socket(path);
    remove_empty_session_dir(path);
}

#[cfg(not(unix))]
pub(crate) const fn cleanup_ipc_socket(_path: &Path) {}

#[cfg(unix)]
pub(crate) fn cleanup_ipc_session_dir(path: &Path) {
    remove_empty_session_dir(path);
}

#[cfg(not(unix))]
pub(crate) const fn cleanup_ipc_session_dir(_path: &Path) {}

#[cfg(unix)]
pub(super) fn remove_stale_socket(path: &Path) {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _};
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            debug!(path = %path.display(), "ipc: refusing to remove socket symlink");
        }
        Ok(metadata) if metadata.file_type().is_socket() => {
            if metadata.uid() != current_uid() {
                debug!(
                    path = %path.display(),
                    "ipc: refusing to remove socket owned by another user"
                );
                return;
            }
            if let Err(error) = std::fs::remove_file(path) {
                debug!(path = %path.display(), %error, "ipc: could not remove stale socket");
            }
        }
        Ok(_) => {
            debug!(path = %path.display(), "ipc: refusing to remove non-socket path");
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            debug!(path = %path.display(), %error, "ipc: could not inspect stale socket");
        }
    }
}

#[cfg(unix)]
fn remove_empty_session_dir(path: &Path) {
    use std::os::unix::fs::MetadataExt as _;
    let Some(parent) = path.parent() else {
        return;
    };
    let Some(name) = parent.file_name().and_then(std::ffi::OsStr::to_str) else {
        return;
    };
    if !name.starts_with(IPC_SESSION_DIR_PREFIX) {
        return;
    }
    let Some(base) = parent.parent() else {
        return;
    };
    let allowed_base = base == std::env::temp_dir().as_path()
        || base == Path::new("/tmp")
        || xdg_runtime_dir().is_some_and(|runtime| runtime.as_path() == base);
    if !allowed_base {
        return;
    }
    let Ok(metadata) = std::fs::symlink_metadata(parent) else {
        return;
    };
    if !metadata.file_type().is_dir() || metadata.uid() != current_uid() {
        return;
    }
    if let Err(error) = std::fs::remove_dir(parent)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        debug!(path = %parent.display(), %error, "ipc: could not remove private session directory");
    }
}

#[cfg(unix)]
fn prepare_socket_for_connect(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{FileTypeExt as _, MetadataExt as _, PermissionsExt as _};
    let metadata = std::fs::symlink_metadata(path)?;
    let file_type = metadata.file_type();
    if file_type.is_symlink() || !file_type.is_socket() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "IPC path is not a Unix socket",
        ));
    }
    if metadata.uid() != current_uid() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "IPC socket is not owned by the current user",
        ));
    }
    if metadata.mode() & 0o777 != 0o600 {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn connect_unix_socket(
    socket_path: &Path,
    stop: &AtomicBool,
    context: &str,
) -> Option<std::os::unix::net::UnixStream> {
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let result =
            prepare_socket_for_connect(socket_path).and_then(|()| UnixStream::connect(socket_path));
        match result {
            Ok(stream) => return Some(stream),
            Err(error) => {
                if Instant::now() >= deadline {
                    debug!(path = %socket_path.display(), %error, "{context}: connect failed; no position capture");
                    return None;
                }
                if stop.load(Ordering::Relaxed) {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
