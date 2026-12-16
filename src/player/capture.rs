//! Position capture for playback: the arguments that open a player's
//! capture channel, and the watcher threads that observe its final
//! position over that channel.
//!
//! mpv is captured over its `--input-ipc-server` endpoint (Unix socket,
//! or Windows named pipe); vlc by polling `get_time` over the oldrc
//! interface's Unix socket (Unix only, VLC 3.x). Capture is
//! best-effort everywhere: any failure yields `None` and playback is
//! unaffected. [`super::Player::play_from`] and the `--pipe` path in
//! `run` drive the watchers defined here.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

#[cfg(any(unix, windows))]
use tracing::debug;

use super::{Plan, Player, is_mpv_bin, is_vlc_bin};

/// Sentinel in the watcher's [`AtomicU64`] meaning "no position seen yet".
const IPC_POSITION_NONE: u64 = u64::MAX;

/// Process-wide sequence for unique IPC endpoint names (issue #119).
static IPC_ENDPOINT_COUNTER: AtomicUsize = AtomicUsize::new(0);
/// Prefix shared with the former socket name so logs stay readable.
const MPV_SOCKET_PREFIX: &str = "playr-mpv-";
/// Prefix for the private per-session directory holding the IPC socket.
#[cfg(not(windows))]
const IPC_SESSION_DIR_PREFIX: &str = "playr-ipc-";
/// Conservative bound below the Unix `sun_path` limit.
#[cfg(unix)]
const MAX_UNIX_SOCKET_PATH_BYTES: usize = 100;
/// Bounded retries when an unpredictable endpoint name collides.
#[cfg(unix)]
const IPC_PATH_ATTEMPTS: usize = 16;

/// Default IPC endpoint path for position capture (issue #119).
///
/// On Unix this is a unique `playr-mpv-<...>.sock` leaf inside a fresh
/// owner-only (`0700`) per-session directory under `$XDG_RUNTIME_DIR`
/// when that is an absolute, real, current-user-owned directory without
/// group/other permissions, or else under a fresh unique `0700`
/// directory in the system temp directory. On Windows it is a unique
/// `\\.\pipe\playr-mpv-<...>` named pipe with pid, nanos, sequence, and
/// OS-random entropy rather than a pid-only name.
#[must_use]
pub(super) fn default_ipc_socket_path() -> PathBuf {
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

/// Unix time in nanoseconds, used only in fallback uniqueness suffixes.
fn unix_nanos() -> u128 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos())
}

/// Hex-encoded OS-random suffix, or empty when the OS source fails.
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

/// Compact unique token for one Unix watcher/session path: pid, sequence,
/// and OS-random entropy (with nanos fallback if entropy is unavailable).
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
    let mut last = temp.clone();
    for attempt in 0..IPC_PATH_ATTEMPTS {
        let token = ipc_token();
        if attempt == 0
            && let Some(base) = runtime.as_deref()
            && let Some(socket) = try_create_endpoint(base, &token)
        {
            return socket;
        }
        let dir = temp.join(format!("{IPC_SESSION_DIR_PREFIX}{token}"));
        let socket = dir.join(format!("{MPV_SOCKET_PREFIX}{token}.sock"));
        if unix_socket_path_fits(&socket) && create_private_dir_exclusive(&dir).is_ok() {
            return socket;
        }
        last = socket;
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
    // Low six mode bits cover group/other rwx; they must all be clear.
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

/// Remove a stale IPC socket and its empty private session directory.
///
/// Only a real Unix socket owned by the current user is removed; symlinks
/// and other entries are left untouched. The private session directory is
/// removed only when it is an empty, owned, non-symlink directory with our
/// prefix directly under the runtime/temp base.
pub(crate) fn cleanup_ipc_socket(path: &Path) {
    remove_stale_socket(path);
    #[cfg(unix)]
    remove_empty_session_dir(path);
    #[cfg(not(unix))]
    let _ = path;
}

/// Remove the empty private session directory for `path`, leaving any
/// socket/entry untouched (used after dry-run output).
pub(crate) fn cleanup_ipc_session_dir(path: &Path) {
    #[cfg(unix)]
    remove_empty_session_dir(path);
    #[cfg(not(unix))]
    let _ = path;
}

fn remove_stale_socket(path: &Path) {
    #[cfg(unix)]
    {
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
    #[cfg(not(unix))]
    {
        let _ = path;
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

/// Validate that `path` is a real socket owned by us before connecting,
/// and best-effort tighten its mode to `0600`. Refuses symlinks and other
/// file types so a raced/pre-planted path is never followed.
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

/// Retry connecting until the spawned player creates its listening socket,
/// the stop flag is set, or the 5s deadline elapses. Refuses symlink and
/// non-socket paths on every attempt via [`prepare_socket_for_connect`].
#[cfg(unix)]
fn connect_unix_socket(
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

/// The player arguments that open its position-capture channel at
/// `socket`, when the player/platform supports one:
///
/// - mpv (Unix socket, or Windows named pipe): `--input-ipc-server=`
/// - vlc (Unix only): `--extraintf oldrc --rc-fake-tty --rc-unix=`
///
/// VLC evidence (live-verified on this host, VLC 3.0.24): oldrc's
/// `--rc-host` is a *TCP* `host:port` input, not a Unix socket path
/// (passing a path there creates no socket); the Unix-socket option
/// is `--rc-unix=<path>`. `--rc-fake-tty` is required whenever vlc's
/// stdin is not a TTY — always true in `--pipe` mode, where stdin is
/// the media stream — otherwise oldrc refuses to initialize
/// ("no suitable interface module"). With both, `get_time` over the
/// socket replies with the position in plain integer seconds (see
/// [`parse_rc_time`]), in direct and `--pipe` (`-`) playback alike.
/// oldrc is a VLC 3.x interface (removed in VLC 4), hence capture is
/// best-effort: on a vlc without it the watcher simply never
/// connects and the position stays `None`.
pub(super) fn capture_args(bin: &str, socket: &Path) -> Vec<String> {
    #[cfg(unix)]
    if is_vlc_bin(bin) {
        return vec![
            "--extraintf".to_string(),
            "oldrc".to_string(),
            "--rc-fake-tty".to_string(),
            format!("--rc-unix={}", socket.display()),
        ];
    }
    #[cfg(any(unix, windows))]
    if is_mpv_bin(bin) {
        return vec![format!("--input-ipc-server={}", socket.display())];
    }
    let _ = socket;
    Vec::new()
}

/// The socket path capture is supported at for `bin`, when an
/// explicit socket is given: mpv on Unix/Windows, vlc on Unix only
/// (its RC socket transport here is a Unix socket; Windows vlc
/// capture is deferred — see [`VlcRcWatcher`]).
pub(super) fn capture_socket_path(bin: &str, ipc_socket: Option<&Path>) -> Option<PathBuf> {
    let supported =
        (is_mpv_bin(bin) && cfg!(any(unix, windows))) || (is_vlc_bin(bin) && cfg!(unix));
    if supported {
        ipc_socket.map(Path::to_path_buf)
    } else {
        None
    }
}

/// The socket path to capture from on a real run: as
/// [`capture_socket_path`], but dry runs start no watcher (the
/// capture arguments still print; see [`Player::play_from`]).
pub(super) fn ipc_capture_path(
    bin: &str,
    plan: Plan,
    ipc_socket: Option<&Path>,
) -> Option<PathBuf> {
    if matches!(plan, Plan::Print) {
        None
    } else {
        capture_socket_path(bin, ipc_socket)
    }
}

/// Parse one mpv IPC JSON line into a `time-pos` position in whole
/// seconds (floored). Only `property-change` events for `time-pos`
/// with a non-negative numeric `data` count; everything else (other
/// events/properties, replies, malformed lines) is `None`.
#[cfg_attr(
    not(any(unix, windows, test)),
    expect(
        dead_code,
        reason = "mpv IPC parser: used by the Unix/Windows watcher and by tests on every platform"
    )
)]
pub(crate) fn parse_time_pos_event(line: &str) -> Option<u64> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let object = value.as_object()?;
    if object.get("event")?.as_str()? != "property-change" {
        return None;
    }
    if object.get("name")?.as_str()? != "time-pos" {
        return None;
    }
    let data = object.get("data")?.as_f64()?;
    if !data.is_finite() || data < 0.0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "guarded above: data is finite and >= 0.0, so no sign loss; the fractional part is floored by design (whole-second time-pos), and an oversized finite value saturates to u64::MAX instead of wrapping"
    )]
    Some(data as u64)
}

/// Reusable mpv IPC position watcher, shared by [`Player::play_from`]
/// and the `--pipe` path in `run`.
///
/// [`IpcWatcher::start`] spawns a thread that retries connecting for
/// up to 5s (mpv creates the IPC endpoint shortly after spawn),
/// sends `observe_property` for `time-pos`, then reads JSON
/// lines storing each parsed position into a shared atomic. On Unix
/// the endpoint is a socket file and reads carry a 200ms timeout, so
/// [`IpcWatcher::finish`] (called once playback ends) stops and joins
/// the thread promptly. On Windows the endpoint is a named pipe and
/// std `File` reads have no timeout: `finish` sets the stop flag and
/// detaches instead of joining (the thread ends when the exited
/// player's pipe closes, and at process exit regardless). All
/// failures are `debug!`-logged; capture is best-effort and never
/// fails playback. On other platforms the watcher is inert.
pub(crate) struct IpcWatcher {
    position: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    handle: std::thread::JoinHandle<()>,
}

impl IpcWatcher {
    /// Start watching `socket_path` for mpv `time-pos` events.
    ///
    /// A stale socket file from an earlier crashed run would make mpv
    /// refuse to create its IPC server, so it is removed best-effort
    /// first.
    pub(crate) fn start(socket_path: &Path) -> Self {
        #[cfg(unix)]
        {
            // A stale socket file would make mpv refuse to create its
            // IPC server; only a real owned socket is removed (symlinks
            // and other entries are refused). Windows named pipes live
            // in the pipe namespace and vanish with their name.
            remove_stale_socket(socket_path);
            Self::start_unix(socket_path.to_path_buf())
        }
        #[cfg(windows)]
        {
            Self::start_windows(socket_path.to_path_buf())
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = socket_path;
            Self {
                position: Arc::new(AtomicU64::new(IPC_POSITION_NONE)),
                stop: Arc::new(AtomicBool::new(false)),
                handle: std::thread::spawn(|| {}),
            }
        }
    }

    #[cfg(unix)]
    fn start_unix(socket_path: PathBuf) -> Self {
        use std::io::{BufRead, BufReader, Write};
        use std::time::Duration;

        let position = Arc::new(AtomicU64::new(IPC_POSITION_NONE));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_position = Arc::clone(&position);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            // Retry until a real owned socket appears: a socket file can
            // exist before its owner starts listening, so a single connect
            // after an exists-poll can still lose the ECONNREFUSED race.
            let Some(mut stream) = connect_unix_socket(&socket_path, &thread_stop, "mpv IPC")
            else {
                return;
            };
            if let Err(error) = stream.set_read_timeout(Some(Duration::from_millis(200))) {
                debug!(path = %socket_path.display(), %error, "mpv IPC: set_read_timeout failed; no position capture");
                return;
            }
            if let Err(error) = stream.set_write_timeout(Some(Duration::from_secs(2))) {
                debug!(path = %socket_path.display(), %error, "mpv IPC: set_write_timeout failed; no position capture");
                return;
            }
            if let Err(error) = writeln!(
                stream,
                "{{\"command\":[\"observe_property\",1,\"time-pos\"]}}"
            ) {
                debug!(path = %socket_path.display(), %error, "mpv IPC: could not observe time-pos");
                return;
            }
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            loop {
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break, // mpv closed the socket (player exiting)
                    Ok(_) => {
                        if let Some(secs) = parse_time_pos_event(&line) {
                            thread_position.store(secs, Ordering::Relaxed);
                        }
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(error) => {
                        debug!(path = %socket_path.display(), %error, "mpv IPC: read failed; stopping capture");
                        break;
                    }
                }
            }
        });
        Self {
            position,
            stop,
            handle,
        }
    }

    /// Windows watcher: mpv's `--input-ipc-server` names a unique pipe
    /// (`\\.\pipe\playr-mpv-<pid>-<nanos>-<seq>-<entropy>`), opened
    /// read+write like any file once mpv has created it. std has no read timeout for `File`,
    /// so the read loop blocks until mpv (the pipe server) closes
    /// the pipe — which happens when playback ends; `finish` detaches
    /// rather than joining (see the struct doc). Unverified on a
    /// real Windows host here (a cross-check was attempted but the
    /// `ring` dependency's build needs a mingw C compiler that is
    /// not installed): the windows-latest CI job compiles and
    /// link-checks this path, and any runtime failure degrades to
    /// `None` via the `debug!` logs.
    #[cfg(windows)]
    fn start_windows(socket_path: PathBuf) -> Self {
        use std::io::{BufRead, BufReader, Write};
        use std::time::{Duration, Instant};

        let position = Arc::new(AtomicU64::new(IPC_POSITION_NONE));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_position = Arc::clone(&position);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut last_error: Option<std::io::Error> = None;
            let mut file = loop {
                if thread_stop.load(Ordering::Relaxed) {
                    return;
                }
                if Instant::now() >= deadline {
                    debug!(path = %socket_path.display(), error = ?last_error, "mpv IPC (windows): open failed; no position capture");
                    return;
                }
                match std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&socket_path)
                {
                    Ok(file) => break file,
                    Err(error) => {
                        last_error = Some(error);
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            };
            if let Err(error) = writeln!(
                file,
                "{{\"command\":[\"observe_property\",1,\"time-pos\"]}}"
            ) {
                debug!(path = %socket_path.display(), %error, "mpv IPC (windows): could not observe time-pos");
                return;
            }
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                line.clear();
                match reader.read_line(&mut line) {
                    // mpv closed the pipe (player exiting).
                    Ok(0) => break,
                    Ok(_) => {
                        if let Some(secs) = parse_time_pos_event(&line) {
                            thread_position.store(secs, Ordering::Relaxed);
                        }
                    }
                    Err(error) => {
                        debug!(path = %socket_path.display(), %error, "mpv IPC (windows): read failed; stopping capture");
                        break;
                    }
                }
            }
        });
        Self {
            position,
            stop,
            handle,
        }
    }

    /// Stop the watcher thread and return the last captured position,
    /// if any. On Unix the join is bounded (a few hundred ms at
    /// worst): socket reads carry a short timeout and every loop
    /// checks the stop flag, so this never blocks on a dead player's
    /// socket. Elsewhere the handle is dropped without joining: on
    /// Windows the thread may be blocked in a pipe read with no
    /// timeout available, and joining could hang forever; the thread
    /// ends when the exited player closes the pipe, and at process
    /// exit regardless.
    pub(crate) fn finish(self) -> Option<u64> {
        self.stop.store(true, Ordering::Relaxed);
        #[cfg(unix)]
        let _ = self.handle.join();
        #[cfg(not(unix))]
        let _ = self.handle;
        let value = self.position.load(Ordering::Relaxed);
        if value == IPC_POSITION_NONE {
            None
        } else {
            Some(value)
        }
    }
}

/// Parse one vlc oldrc reply line into a position in whole seconds.
///
/// Live-verified against VLC 3.0.24 (see [`capture_args`]): a
/// `get_time` reply is the bare integer second count on its own line
/// (`"12\r\n"`), possibly preceded/intermixed with unsolicited
/// `status change: ...` lines, which are not positions. Anything
/// else — negative, fractional, textual, empty — is `None`.
#[cfg_attr(
    not(any(unix, test)),
    expect(
        dead_code,
        reason = "vlc RC parser: used by the Unix watcher and by tests on every platform"
    )
)]
pub(crate) fn parse_rc_time(line: &str) -> Option<u64> {
    line.trim().parse::<u64>().ok()
}

/// Player-kind position watcher shared by [`Player::play_from`] and
/// the `--pipe` path in `run`: dispatches to the mpv IPC watcher or
/// the vlc RC watcher by the player's binary sniff.
pub(crate) enum PositionWatcher {
    Mpv(IpcWatcher),
    Vlc(VlcRcWatcher),
}

impl PositionWatcher {
    /// Start watching `socket_path` with the channel `player` declares
    /// (mpv IPC endpoint, or vlc RC socket).
    pub(crate) fn start(player: &Player, socket_path: &Path) -> Self {
        if player.is_vlc() {
            Self::Vlc(VlcRcWatcher::start(socket_path))
        } else {
            Self::Mpv(IpcWatcher::start(socket_path))
        }
    }

    /// Stop the watcher and return the last captured position, if any.
    pub(crate) fn finish(self) -> Option<u64> {
        match self {
            Self::Mpv(watcher) => watcher.finish(),
            Self::Vlc(watcher) => watcher.finish(),
        }
    }
}

/// VLC oldrc position watcher (Unix only): polls `get_time` on the
/// RC socket vlc opens via `--rc-unix` (see [`capture_args`]) about
/// once a second and stores each parsed reply. Unlike mpv there are
/// no push events — this is request/response polling, which is why
/// the thread both writes and reads. All failures are `debug!`-logged
/// and yield `None`; capture never fails playback. On non-Unix the
/// watcher is inert (Windows vlc capture is deferred: std offers no
/// Unix sockets there, and oldrc's TCP `--rc-host` would mean port
/// allocation/collision handling for a VLC 3-only interface).
pub(crate) struct VlcRcWatcher {
    position: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    handle: std::thread::JoinHandle<()>,
}

impl VlcRcWatcher {
    /// Start watching `socket_path` for vlc `get_time` replies.
    pub(crate) fn start(socket_path: &Path) -> Self {
        #[cfg(unix)]
        {
            // A stale socket file would make vlc refuse to bind its
            // RC socket; only a real owned socket is removed, as for mpv IPC.
            remove_stale_socket(socket_path);
            Self::start_unix(socket_path.to_path_buf())
        }
        #[cfg(not(unix))]
        {
            let _ = socket_path;
            Self {
                position: Arc::new(AtomicU64::new(IPC_POSITION_NONE)),
                stop: Arc::new(AtomicBool::new(false)),
                handle: std::thread::spawn(|| {}),
            }
        }
    }

    #[cfg(unix)]
    fn start_unix(socket_path: PathBuf) -> Self {
        use std::io::{BufRead, BufReader, Write};
        use std::time::{Duration, Instant};

        let position = Arc::new(AtomicU64::new(IPC_POSITION_NONE));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_position = Arc::clone(&position);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            // Retry until a real owned socket appears: a socket file can
            // exist before its owner starts listening, so a single connect
            // after an exists-poll can still lose the ECONNREFUSED race.
            let Some(stream) = connect_unix_socket(&socket_path, &thread_stop, "vlc RC") else {
                return;
            };
            if let Err(error) = stream.set_read_timeout(Some(Duration::from_millis(200))) {
                debug!(path = %socket_path.display(), %error, "vlc RC: set_read_timeout failed; no position capture");
                return;
            }
            if let Err(error) = stream.set_write_timeout(Some(Duration::from_secs(2))) {
                debug!(path = %socket_path.display(), %error, "vlc RC: set_write_timeout failed; no position capture");
                return;
            }
            let mut writer = match stream.try_clone() {
                Ok(writer) => writer,
                Err(error) => {
                    debug!(path = %socket_path.display(), %error, "vlc RC: could not clone socket; no position capture");
                    return;
                }
            };
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            // Poll `get_time` roughly once a second. A reply may be
            // preceded by unsolicited status lines, so each poll reads
            // until its first parseable integer or ~900ms elapse; the
            // 200ms read timeout keeps the stop flag responsive.
            'poll: loop {
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                let poll_start = Instant::now();
                if let Err(error) = writeln!(writer, "get_time") {
                    debug!(path = %socket_path.display(), %error, "vlc RC: get_time write failed; stopping capture");
                    break;
                }
                let reply_deadline = poll_start + Duration::from_millis(900);
                while !thread_stop.load(Ordering::Relaxed) && Instant::now() < reply_deadline {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => break 'poll, // vlc closed the socket (exiting)
                        Ok(_) => {
                            if let Some(secs) = parse_rc_time(&line) {
                                thread_position.store(secs, Ordering::Relaxed);
                                break;
                            }
                        }
                        Err(error)
                            if matches!(
                                error.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(error) => {
                            debug!(path = %socket_path.display(), %error, "vlc RC: read failed; stopping capture");
                            break 'poll;
                        }
                    }
                }
                // Pace polls to ~1s, sleeping in stop-checkable slices.
                while !thread_stop.load(Ordering::Relaxed)
                    && poll_start.elapsed() < Duration::from_secs(1)
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
        Self {
            position,
            stop,
            handle,
        }
    }

    /// Stop the watcher thread and return the last captured position,
    /// if any. Bounded like [`IpcWatcher::finish`]: reads time out
    /// every 200ms and every loop checks the stop flag (the 1s poll
    /// pacing sleeps in 50ms slices), so the join never blocks long.
    pub(crate) fn finish(self) -> Option<u64> {
        self.stop.store(true, Ordering::Relaxed);
        #[cfg(unix)]
        let _ = self.handle.join();
        #[cfg(not(unix))]
        let _ = self.handle;
        let value = self.position.load(Ordering::Relaxed);
        if value == IPC_POSITION_NONE {
            None
        } else {
            Some(value)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_time_pos_event_extracts_only_time_pos_changes() {
        let cases: [(&str, Option<u64>); 12] = [
            (
                r#"{"event":"property-change","name":"time-pos","data":3723.9}"#,
                Some(3723),
            ),
            (
                r#"{"event":"property-change","name":"time-pos","data":42}"#,
                Some(42),
            ),
            (
                r#"{"event":"property-change","name":"time-pos","data":0.5}"#,
                Some(0),
            ),
            (
                r#"{"event":"property-change","name":"duration","data":99}"#,
                None,
            ),
            (
                r#"{"event":"playback-restart","name":"time-pos","data":99}"#,
                None,
            ),
            (r#"{"event":"property-change","name":"time-pos"}"#, None),
            (
                r#"{"event":"property-change","name":"time-pos","data":null}"#,
                None,
            ),
            (
                r#"{"event":"property-change","name":"time-pos","data":-3}"#,
                None,
            ),
            (
                r#"{"event":"property-change","name":"time-pos","data":"12"}"#,
                None,
            ),
            (r#"{"data":12}"#, None),
            ("not json", None),
            ("", None),
        ];
        for (line, expected) in cases {
            assert_eq!(parse_time_pos_event(line), expected, "{line}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_refuses_symlink_and_non_socket_paths() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("tempdir");
        let victim = dir.path().join("victim.txt");
        std::fs::write(&victim, "keep").expect("write victim");
        let link = dir.path().join("mpv.sock");
        symlink(&victim, &link).expect("plant socket symlink");
        cleanup_ipc_socket(&link);
        assert_eq!(std::fs::read_to_string(&victim).expect("victim"), "keep");
        assert!(
            std::fs::symlink_metadata(&link)
                .expect("symlink metadata")
                .file_type()
                .is_symlink(),
            "cleanup must not follow or remove an attacker-planted symlink"
        );

        let regular = dir.path().join("regular.sock");
        std::fs::write(&regular, "not a socket").expect("write regular file");
        cleanup_ipc_socket(&regular);
        assert_eq!(
            std::fs::read_to_string(&regular).expect("regular file"),
            "not a socket"
        );
    }

    #[cfg(unix)]
    #[test]
    fn cleanup_removes_stale_owned_socket() {
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("stale.sock");
        {
            let _listener = UnixListener::bind(&socket).expect("bind stale socket");
        }
        cleanup_ipc_socket(&socket);
        assert!(
            std::fs::symlink_metadata(&socket).is_err(),
            "stale socket should be removed"
        );
    }

    #[cfg(unix)]
    #[test]
    fn watcher_refuses_symlink_socket_path() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().expect("tempdir");
        let victim = dir.path().join("victim.txt");
        std::fs::write(&victim, "keep").expect("write victim");
        let socket = dir.path().join("mpv.sock");
        symlink(&victim, &socket).expect("plant socket symlink");
        let watcher = IpcWatcher::start(&socket);
        assert_eq!(watcher.finish(), None);
        assert_eq!(std::fs::read_to_string(&victim).expect("victim"), "keep");
        assert!(
            std::fs::symlink_metadata(&socket)
                .expect("symlink metadata")
                .file_type()
                .is_symlink()
        );
    }

    #[cfg(unix)]
    #[test]
    fn ipc_watcher_captures_time_pos_from_a_fake_mpv_socket() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::fs::PermissionsExt as _;
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("mpv.sock");
        let watcher = IpcWatcher::start(&socket);
        let listener = UnixListener::bind(&socket).expect("bind fake mpv socket");
        let (stream, _) = listener.accept().expect("watcher connects");
        assert_eq!(
            std::fs::symlink_metadata(&socket)
                .expect("socket metadata")
                .permissions()
                .mode()
                & 0o777,
            0o600,
            "watcher tightens the socket to owner-only"
        );
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .expect("set read timeout");
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut request = String::new();
        reader.read_line(&mut request).expect("observe request");
        assert!(request.contains("observe_property"), "{request}");
        assert!(request.contains("time-pos"), "{request}");
        let mut writer = stream;
        writeln!(
            writer,
            "{{\"event\":\"property-change\",\"name\":\"time-pos\",\"data\":12.9}}"
        )
        .expect("write event");
        writeln!(
            writer,
            "{{\"event\":\"property-change\",\"name\":\"time-pos\",\"data\":3723.4}}"
        )
        .expect("write event");
        // Give the watcher a moment to read both lines, then finish it.
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(watcher.finish(), Some(3723));
    }

    #[test]
    fn parse_rc_time_extracts_only_plain_integer_replies() {
        // Live VLC 3.0.24 replies are bare integer seconds with CRLF;
        // unsolicited status lines intermixed must not parse.
        let cases: [(&str, Option<u64>); 11] = [
            ("3723\r\n", Some(3723)),
            ("42\n", Some(42)),
            ("0", Some(0)),
            (" 7 ", Some(7)),
            ("status change: ( play state: 3 )", None),
            ("status change: ( new input: file:///tmp/x.mp4 )", None),
            ("-1", None),
            ("12.5", None),
            ("get_time", None),
            ("12 seconds", None),
            ("", None),
        ];
        for (line, expected) in cases {
            assert_eq!(parse_rc_time(line), expected, "{line:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn vlc_rc_watcher_captures_get_time_from_a_fake_vlc_socket() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::fs::PermissionsExt as _;
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("vlc.sock");
        let watcher = VlcRcWatcher::start(&socket);
        let listener = UnixListener::bind(&socket).expect("bind fake vlc socket");
        let (stream, _) = listener.accept().expect("watcher connects");
        assert_eq!(
            std::fs::symlink_metadata(&socket)
                .expect("socket metadata")
                .permissions()
                .mode()
                & 0o777,
            0o600,
            "watcher tightens the RC socket to owner-only"
        );
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .expect("set read timeout");
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut writer = stream;
        // First poll: unsolicited status lines precede the integer.
        let mut request = String::new();
        reader.read_line(&mut request).expect("get_time request");
        assert_eq!(request.trim(), "get_time", "{request:?}");
        writeln!(writer, "status change: ( play state: 3 )").expect("write status");
        writeln!(writer, "12").expect("write reply");
        // Second poll (~1s later): a bare reply.
        let mut request = String::new();
        reader
            .read_line(&mut request)
            .expect("second get_time request");
        assert_eq!(request.trim(), "get_time", "{request:?}");
        writeln!(writer, "3723").expect("write reply");
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(watcher.finish(), Some(3723));
    }
}
