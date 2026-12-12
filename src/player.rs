//! Subprocess wrapper around the player (VLC by default).
//!
//! Resume: [`Player::play_from`] takes an optional start position
//! (mpv `--start=`, vlc `--start-time=`, others none) and, with an
//! explicit capture socket, captures the final position for watch
//! history: mpv over its `--input-ipc-server` socket (Unix socket, or
//! Windows named pipe), vlc by polling `get_time` over the oldrc
//! interface's Unix socket (Unix only, VLC 3.x). `--pipe` mode
//! captures the same way (see [`Player::build_stdin_from`]). Capture
//! is best-effort everywhere: any failure yields `None` and playback
//! is unaffected.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

#[cfg(any(unix, windows))]
use tracing::debug;

use crate::error::{Error, Result};
use crate::util::{command_exists, describe};

/// A player command line: executable plus any fixed arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    bin: String,
    args: Vec<String>,
}

impl Player {
    /// Parse a `--player` value such as `vlc` or `"mpv --fs --vo=gpu"`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::EmptyPlayer`] when `spec` contains no executable name.
    ///
    /// # Examples
    ///
    /// ```
    /// use playr::player::Player;
    ///
    /// let player = Player::parse("mpv --fs")?;
    /// assert_eq!(player.bin(), "mpv");
    /// # Ok::<(), playr::Error>(())
    /// ```
    pub fn parse(spec: &str) -> Result<Self> {
        spec.parse()
    }

    /// Executable name, for messages.
    #[must_use]
    pub fn bin(&self) -> &str {
        &self.bin
    }

    /// Whether this player is mpv-like (binary name ends in `mpv`, the
    /// suffix sniff used everywhere in this module), so its position
    /// can be captured over the IPC socket/named pipe.
    #[must_use]
    pub(crate) fn is_mpv(&self) -> bool {
        is_mpv_bin(&self.bin)
    }

    /// Whether this player is vlc-like (binary name ends in `vlc`).
    #[must_use]
    pub(crate) fn is_vlc(&self) -> bool {
        is_vlc_bin(&self.bin)
    }

    /// Fail early with a helpful message when the player is not on `PATH`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable is not resolvable.
    pub fn ensure_installed(&self) -> Result<()> {
        if command_exists(&self.bin) {
            Ok(())
        } else {
            Err(Error::PlayerMissing(self.bin.clone()))
        }
    }

    /// Build the command for a concrete target.
    #[must_use]
    pub fn build(&self, target: &str, extra: &[String], audio: bool) -> Command {
        self.build_with_subtitle(target, extra, audio, None)
    }

    /// Build the command for a concrete target, optionally with an
    /// external subtitle passed as `--sub-file` (supported by vlc
    /// and mpv).
    #[must_use]
    pub fn build_with_subtitle(
        &self,
        target: &str,
        extra: &[String],
        audio: bool,
        subtitle: Option<&Path>,
    ) -> Command {
        let mut command = self.base(audio, subtitle);
        command.args(extra).arg(target);
        command
    }

    /// Build the command for a concrete target, optionally resuming at
    /// `start_secs` (seconds). Resume argument rules by player binary
    /// (suffix sniff, as elsewhere): `mpv` gets `--start=<secs>`, `vlc`
    /// gets `--start-time=<secs>`, any other player gets no resume
    /// argument. `Some(0)` and `None` both mean "from the beginning".
    #[must_use]
    pub fn build_from(
        &self,
        target: &str,
        extra: &[String],
        audio: bool,
        subtitle: Option<&Path>,
        start_secs: Option<u64>,
    ) -> Command {
        self.build_full(target, extra, audio, subtitle, start_secs, None)
    }

    /// The default capture socket path: `playr-mpv-<pid>.sock` in the
    /// system temp directory on Unix (mpv IPC socket, or the vlc RC
    /// socket — the same path semantics apply per player), and the
    /// named pipe `\\.\pipe\playr-mpv-<pid>` on Windows (mpv's
    /// `--input-ipc-server` transport there). Callers pass it as
    /// `ipc_socket` to [`Player::play_from`] to capture the playback
    /// position.
    #[must_use]
    pub fn default_ipc_socket_path() -> PathBuf {
        #[cfg(windows)]
        {
            PathBuf::from(format!(r"\\.\pipe\playr-mpv-{}", std::process::id()))
        }
        #[cfg(not(windows))]
        {
            std::env::temp_dir().join(format!("playr-mpv-{}.sock", std::process::id()))
        }
    }

    fn build_full(
        &self,
        target: &str,
        extra: &[String],
        audio: bool,
        subtitle: Option<&Path>,
        start_secs: Option<u64>,
        ipc_socket: Option<&Path>,
    ) -> Command {
        let mut command = self.base(audio, subtitle);
        if let Some(arg) = start_arg(&self.bin, start_secs) {
            command.arg(arg);
        }
        if let Some(socket) = ipc_socket {
            command.args(capture_args(&self.bin, socket));
        }
        command.args(extra).arg(target);
        command
    }

    /// Build the command that reads the media from stdin, for `--pipe`.
    #[must_use]
    pub fn build_stdin(&self, extra: &[String], audio: bool) -> Command {
        self.build_stdin_from(extra, audio, None, None)
    }

    /// Build the stdin (`--pipe`) command, optionally resuming at
    /// `start_secs` and, for a capturable player, telling it to open
    /// its capture channel at `ipc_socket` so the position can be
    /// captured.
    ///
    /// Argument rules mirror the direct-play builder: mpv gets
    /// `--start=<secs>` (when `start_secs` is `Some` and > 0) and
    /// `--input-ipc-server=<path>` (Unix socket, or Windows named
    /// pipe); vlc gets `--start-time=<secs>` and, on Unix, the oldrc
    /// capture arguments (`--extraintf oldrc --rc-fake-tty
    /// --rc-unix=<path>`); any other player gets
    /// no resume or capture argument. The media source is `-`.
    #[must_use]
    pub fn build_stdin_from(
        &self,
        extra: &[String],
        audio: bool,
        start_secs: Option<u64>,
        ipc_socket: Option<&Path>,
    ) -> Command {
        let mut command = self.base(audio, None);
        if let Some(arg) = start_arg(&self.bin, start_secs) {
            command.arg(arg);
        }
        if let Some(socket) = ipc_socket {
            command.args(capture_args(&self.bin, socket));
        }
        command.args(extra).arg("-");
        command
    }

    /// Run the player and wait for it to finish.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable cannot be spawned
    /// and [`Error::PlayerFailed`] when it exits non-zero; other spawn
    /// failures surface as [`Error::Io`].
    pub fn play(&self, target: &str, extra: &[String], audio: bool, dry_run: bool) -> Result<()> {
        self.play_with_subtitle(target, extra, audio, dry_run, None)
    }

    /// Run the player, resuming at `start_secs` when given (see
    /// [`Player::build_from`] for the per-player argument rules), and
    /// return the final playback position in seconds when the player
    /// reported one.
    ///
    /// Position capture uses the player's own channel: mpv over its
    /// IPC socket (Unix; a Windows named pipe there), vlc by polling
    /// `get_time` on the oldrc RC socket (Unix, VLC 3.x). Pass
    /// `ipc_socket: Some(path)` (see
    /// [`Player::default_ipc_socket_path`]) with such a player and a
    /// watcher thread observes the position while it plays. The
    /// capture arguments are shown even in a dry run (so the printed
    /// command is what a real run would do, as in `run::pipe`), but
    /// no watcher starts there. Any other player, no socket, a dry
    /// run, or an unsupported platform (vlc capture off Unix) yields
    /// `Ok(None)` for the position. Playback failures are errors as
    /// usual (the position is then discarded).
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable cannot be spawned
    /// and [`Error::PlayerFailed`] when it exits non-zero; other spawn
    /// failures surface as [`Error::Io`].
    #[allow(
        clippy::too_many_arguments,
        reason = "mirrors the existing play_* signatures plus resume/IPC options; grouping would hide the simple call sites"
    )]
    pub fn play_from(
        &self,
        target: &str,
        extra: &[String],
        audio: bool,
        dry_run: bool,
        subtitle: Option<&Path>,
        start_secs: Option<u64>,
        ipc_socket: Option<&Path>,
    ) -> Result<Option<u64>> {
        let ipc_path = ipc_capture_path(&self.bin, dry_run, ipc_socket);
        // The printed (dry-run) command shows the capture arguments a
        // real run would pass; the watcher path stays dry-run-gated.
        let display_path = capture_socket_path(&self.bin, ipc_socket);
        let mut command = self.build_full(
            target,
            extra,
            audio,
            subtitle,
            start_secs,
            display_path.as_deref(),
        );
        self.run(&mut command, dry_run, ipc_path.as_deref())
    }

    /// Run the player and wait for it to finish, optionally showing
    /// an external subtitle file via `--sub-file`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable cannot be spawned
    /// and [`Error::PlayerFailed`] when it exits non-zero; other spawn
    /// failures surface as [`Error::Io`].
    pub fn play_with_subtitle(
        &self,
        target: &str,
        extra: &[String],
        audio: bool,
        dry_run: bool,
        subtitle: Option<&Path>,
    ) -> Result<()> {
        self.play_from(target, extra, audio, dry_run, subtitle, None, None)
            .map(|_position| ())
    }

    fn base(&self, audio: bool, subtitle: Option<&Path>) -> Command {
        let mut command = Command::new(&self.bin);
        command.args(&self.args);

        // VLC should exit when playback ends so temporary files can be
        // cleaned up. cvlc and vlc both match.
        if self.is_vlc() {
            command.arg("--play-and-exit");
        }
        if self.is_mpv() && audio {
            command.arg("--no-video");
        }
        if let Some(subtitle) = subtitle {
            command.arg("--sub-file").arg(subtitle);
        }
        command
    }

    fn run(
        &self,
        command: &mut Command,
        dry_run: bool,
        ipc_path: Option<&Path>,
    ) -> Result<Option<u64>> {
        if dry_run {
            println!("{}", describe(command));
            return Ok(None);
        }

        // A stale socket from an earlier crashed run would make mpv
        // refuse to create its IPC server; the watcher start removes
        // it best-effort before spawning the watcher thread.
        let watcher = ipc_path.map(|path| PositionWatcher::start(self, path));

        let outcome = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::PlayerMissing(self.bin.clone())
            } else {
                Error::Io(error)
            }
        });

        let position = watcher.map(PositionWatcher::finish);

        if let Some(socket) = ipc_path {
            let _ = std::fs::remove_file(socket);
        }

        match outcome {
            Err(error) => Err(error),
            Ok(status) if status.success() => Ok(position.flatten()),
            Ok(status) => Err(Error::PlayerFailed {
                player: self.bin.clone(),
                status: status.to_string(),
            }),
        }
    }
}

/// Sentinel in the watcher's [`AtomicU64`] meaning "no position seen yet".
const IPC_POSITION_NONE: u64 = u64::MAX;

/// Whether a binary name is mpv-like (suffix sniff used module-wide).
fn is_mpv_bin(bin: &str) -> bool {
    bin.ends_with("mpv")
}

/// Whether a binary name is vlc-like (suffix sniff used module-wide;
/// `cvlc` matches too).
fn is_vlc_bin(bin: &str) -> bool {
    bin.ends_with("vlc")
}

/// The resume argument for `bin` at `start_secs`, when the player
/// supports one: mpv `--start=<secs>`, vlc `--start-time=<secs>`;
/// `None`/zero and every other player get no argument.
fn start_arg(bin: &str, start_secs: Option<u64>) -> Option<String> {
    let secs = start_secs.filter(|secs| *secs > 0)?;
    if is_mpv_bin(bin) {
        Some(format!("--start={secs}"))
    } else if is_vlc_bin(bin) {
        Some(format!("--start-time={secs}"))
    } else {
        None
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
fn capture_args(bin: &str, socket: &Path) -> Vec<String> {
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
fn capture_socket_path(bin: &str, ipc_socket: Option<&Path>) -> Option<PathBuf> {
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
fn ipc_capture_path(bin: &str, dry_run: bool, ipc_socket: Option<&Path>) -> Option<PathBuf> {
    if dry_run {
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
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(data as u64)
}

/// Reusable mpv IPC position watcher, shared by [`Player::play_from`]
/// and the `--pipe` path in `run`.
///
/// [`IpcWatcher::start`] spawns a thread that polls up to 5s for the
/// IPC endpoint to appear (mpv creates it shortly after spawn),
/// connects, sends `observe_property` for `time-pos`, then reads JSON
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
            // IPC server; removed best-effort. (Windows named pipes
            // live in the pipe namespace and vanish with their name,
            // so there is nothing to remove there.)
            let _ = std::fs::remove_file(socket_path);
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
        use std::os::unix::net::UnixStream;
        use std::time::{Duration, Instant};

        let position = Arc::new(AtomicU64::new(IPC_POSITION_NONE));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_position = Arc::clone(&position);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !thread_stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                if socket_path.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            if thread_stop.load(Ordering::Relaxed) {
                return;
            }
            let mut stream = match UnixStream::connect(&socket_path) {
                Ok(stream) => stream,
                Err(error) => {
                    debug!(path = %socket_path.display(), %error, "mpv IPC: connect failed; no position capture");
                    return;
                }
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            if let Err(error) = writeln!(
                stream,
                "{{\"command\":[\"observe_property\",1,\"time-pos\"]}}"
            ) {
                debug!(%error, "mpv IPC: could not observe time-pos");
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
                        debug!(%error, "mpv IPC: read failed; stopping capture");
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

    /// Windows watcher: mpv's `--input-ipc-server` names a pipe
    /// (`\\.\pipe\playr-mpv-<pid>`), opened read+write like any file
    /// once mpv has created it. std has no read timeout for `File`,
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
            let mut file = loop {
                if thread_stop.load(Ordering::Relaxed) || Instant::now() >= deadline {
                    return;
                }
                match std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&socket_path)
                {
                    Ok(file) => break file,
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            };
            if let Err(error) = writeln!(
                file,
                "{{\"command\":[\"observe_property\",1,\"time-pos\"]}}"
            ) {
                debug!(%error, "mpv IPC (windows): could not observe time-pos");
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
                        debug!(%error, "mpv IPC (windows): read failed; stopping capture");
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
            // RC socket; removed best-effort, as for mpv IPC.
            let _ = std::fs::remove_file(socket_path);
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
        use std::os::unix::net::UnixStream;
        use std::time::{Duration, Instant};

        let position = Arc::new(AtomicU64::new(IPC_POSITION_NONE));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_position = Arc::clone(&position);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !thread_stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                if socket_path.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            if thread_stop.load(Ordering::Relaxed) {
                return;
            }
            let stream = match UnixStream::connect(&socket_path) {
                Ok(stream) => stream,
                Err(error) => {
                    debug!(path = %socket_path.display(), %error, "vlc RC: connect failed; no position capture");
                    return;
                }
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let mut writer = match stream.try_clone() {
                Ok(writer) => writer,
                Err(error) => {
                    debug!(%error, "vlc RC: could not clone socket; no position capture");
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
                    debug!(%error, "vlc RC: get_time write failed; stopping capture");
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
                            debug!(%error, "vlc RC: read failed; stopping capture");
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

impl FromStr for Player {
    type Err = Error;

    /// Parse a `--player` value; see [`Player::parse`].
    fn from_str(spec: &str) -> Result<Self> {
        let mut parts = spec.split_whitespace();
        let bin = parts.next().ok_or(Error::EmptyPlayer)?;
        Ok(Self {
            bin: bin.to_string(),
            args: parts.map(ToOwned::to_owned).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_player_with_arguments() {
        let player = Player::parse("mpv --vo=null --fs").expect("valid spec");
        assert_eq!(player.bin(), "mpv");
        assert_eq!(player.args, vec!["--vo=null", "--fs"]);
    }

    #[test]
    fn rejects_empty_player() {
        assert!(Player::parse("   ").is_err());
    }

    #[test]
    fn parses_via_from_str_too() {
        let player: Player = "mpv --fs".parse().expect("valid spec");
        assert_eq!(player, Player::parse("mpv --fs").expect("valid spec"));
        assert!("  ".parse::<Player>().is_err());
    }

    #[test]
    fn adds_vlc_play_and_exit() {
        let player = Player::parse("vlc").expect("valid spec");
        let args = describe(&player.build("media.mp4", &[], false));
        assert!(args.contains("--play-and-exit"));
        assert!(args.ends_with("media.mp4"));
    }

    #[test]
    fn build_with_subtitle_adds_sub_file_and_build_omits_it() {
        let subtitle = Path::new("/tmp/session/subtitle.srt");
        for spec in ["vlc", "mpv"] {
            let player = Player::parse(spec).expect("valid spec");
            let with_sub =
                describe(&player.build_with_subtitle("media.mkv", &[], false, Some(subtitle)));
            assert!(with_sub.contains("--sub-file"), "{spec}: {with_sub}");
            assert!(with_sub.contains("subtitle.srt"), "{spec}: {with_sub}");
            let without = describe(&player.build("media.mkv", &[], false));
            assert!(!without.contains("--sub-file"), "{spec}: {without}");
        }
    }

    #[test]
    fn resume_arg_differs_by_player() {
        let mpv = Player::parse("mpv").expect("valid spec");
        let args = describe(&mpv.build_from("media.mkv", &[], false, None, Some(3723)));
        assert!(args.contains("--start=3723"), "{args}");

        let vlc = Player::parse("vlc").expect("valid spec");
        let args = describe(&vlc.build_from("media.mkv", &[], false, None, Some(3723)));
        assert!(args.contains("--start-time=3723"), "{args}");

        // cvlc matches the vlc suffix sniff.
        let cvlc = Player::parse("cvlc").expect("valid spec");
        let args = describe(&cvlc.build_from("media.mkv", &[], false, None, Some(9)));
        assert!(args.contains("--start-time=9"), "{args}");

        // Other players: no resume argument at all.
        let other = Player::parse("totem").expect("valid spec");
        let args = describe(&other.build_from("media.mkv", &[], false, None, Some(3723)));
        assert!(!args.contains("--start"), "{args}");

        // None and zero both mean "from the beginning".
        for start in [None, Some(0)] {
            for spec in ["mpv", "vlc"] {
                let player = Player::parse(spec).expect("valid spec");
                let args = describe(&player.build_from("media.mkv", &[], false, None, start));
                assert!(!args.contains("--start"), "{spec} {start:?}: {args}");
            }
        }
    }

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
    fn ipc_watcher_captures_time_pos_from_a_fake_mpv_socket() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("mpv.sock");
        let watcher = IpcWatcher::start(&socket);
        let listener = UnixListener::bind(&socket).expect("bind fake mpv socket");
        let (stream, _) = listener.accept().expect("watcher connects");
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

    #[test]
    fn capture_args_by_player_and_platform() {
        // Direct-play builder: same capture arguments as --pipe.
        let socket = Path::new("/tmp/playr-test-capture.sock");
        let vlc = Player::parse("vlc").expect("valid spec");
        let args = describe(&vlc.build_full("media.mkv", &[], false, None, None, Some(socket)));
        assert_eq!(
            args.contains(&format!("--rc-unix={}", socket.display())),
            cfg!(unix),
            "vlc: {args}"
        );
        assert_eq!(
            args.contains("--extraintf oldrc"),
            cfg!(unix),
            "vlc: {args}"
        );
        assert!(!args.contains("--input-ipc-server"), "vlc: {args}");
        assert!(args.ends_with("media.mkv"), "vlc: {args}");

        let mpv = Player::parse("mpv").expect("valid spec");
        let args = describe(&mpv.build_full("media.mkv", &[], false, None, None, Some(socket)));
        assert_eq!(
            args.contains(&format!("--input-ipc-server={}", socket.display())),
            cfg!(any(unix, windows)),
            "mpv: {args}"
        );
        assert!(!args.contains("--rc-unix"), "mpv: {args}");

        // Other players never get capture arguments.
        let other = Player::parse("totem").expect("valid spec");
        let args = describe(&other.build_full("media.mkv", &[], false, None, None, Some(socket)));
        assert!(!args.contains("--rc-unix"), "totem: {args}");
        assert!(!args.contains("--input-ipc-server"), "totem: {args}");

        // No socket: no capture arguments for anyone.
        for spec in ["vlc", "mpv"] {
            let player = Player::parse(spec).expect("valid spec");
            let args = describe(&player.build_full("media.mkv", &[], false, None, None, None));
            assert!(!args.contains("--rc-unix"), "{spec}: {args}");
            assert!(!args.contains("--input-ipc-server"), "{spec}: {args}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn vlc_rc_watcher_captures_get_time_from_a_fake_vlc_socket() {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        let dir = tempfile::tempdir().expect("tempdir");
        let socket = dir.path().join("vlc.sock");
        let watcher = VlcRcWatcher::start(&socket);
        let listener = UnixListener::bind(&socket).expect("bind fake vlc socket");
        let (stream, _) = listener.accept().expect("watcher connects");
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

    #[cfg(unix)]
    #[test]
    fn default_capture_path_is_a_unix_socket_path() {
        let path = Player::default_ipc_socket_path();
        let name = path.file_name().expect("file name").to_string_lossy();
        assert!(name.starts_with("playr-mpv-"), "{name}");
        assert!(name.ends_with(".sock"), "{name}");
    }

    #[cfg(windows)]
    #[test]
    fn default_capture_path_is_a_windows_named_pipe() {
        let path = Player::default_ipc_socket_path();
        let text = path.to_string_lossy();
        assert!(text.starts_with(r"\\.\pipe\playr-mpv-"), "{text}");
    }

    #[test]
    fn build_stdin_from_arg_rules_by_player_and_start() {
        let socket = Path::new("/tmp/playr-test-mpv.sock");
        let ipc_arg = format!("--input-ipc-server={}", socket.display());

        // mpv: resume via --start, IPC arg whenever a socket is given
        // (even dry-run callers pass one so the printed command is
        // informative — see run::pipe), stdin target `-` always last.
        let mpv = Player::parse("mpv").expect("valid spec");
        for (start, expect_resume) in [(None, false), (Some(0), false), (Some(3723), true)] {
            let with_ipc = describe(&mpv.build_stdin_from(&[], false, start, Some(socket)));
            assert_eq!(
                with_ipc.contains("--start=3723"),
                expect_resume,
                "mpv {start:?} with ipc: {with_ipc}"
            );
            // The IPC server argument exists on Unix (socket) and
            // Windows (named pipe); elsewhere it is omitted by design.
            assert_eq!(
                with_ipc.contains(&ipc_arg),
                cfg!(any(unix, windows)),
                "mpv {start:?}: {with_ipc}"
            );
            assert!(with_ipc.ends_with('-'), "mpv {start:?}: {with_ipc}");

            let without_ipc = describe(&mpv.build_stdin_from(&[], false, start, None));
            assert_eq!(
                without_ipc.contains("--start=3723"),
                expect_resume,
                "mpv {start:?} no ipc: {without_ipc}"
            );
            assert!(
                !without_ipc.contains("--input-ipc-server"),
                "mpv {start:?} no ipc: {without_ipc}"
            );
        }

        // vlc (and cvlc by suffix): resume via --start-time, never the
        // mpv IPC argument; on Unix a socket instead enables the
        // oldrc capture arguments (--rc-unix, never --rc-host).
        let rc_arg = format!("--rc-unix={}", socket.display());
        for spec in ["vlc", "cvlc"] {
            let player = Player::parse(spec).expect("valid spec");
            for (start, expect_resume) in [(None, false), (Some(0), false), (Some(3723), true)] {
                for ipc in [Some(socket), None] {
                    let args = describe(&player.build_stdin_from(&[], false, start, ipc));
                    assert_eq!(
                        args.contains("--start-time=3723"),
                        expect_resume,
                        "{spec} {start:?} ipc={ipc:?}: {args}"
                    );
                    assert!(
                        !args.contains("--input-ipc-server"),
                        "{spec} {start:?}: {args}"
                    );
                    let expect_rc = ipc.is_some() && cfg!(unix);
                    assert_eq!(
                        args.contains(&rc_arg),
                        expect_rc,
                        "{spec} {start:?} ipc={ipc:?}: {args}"
                    );
                    assert_eq!(
                        args.contains("--extraintf oldrc"),
                        expect_rc,
                        "{spec} {start:?} ipc={ipc:?}: {args}"
                    );
                    assert_eq!(
                        args.contains("--rc-fake-tty"),
                        expect_rc,
                        "{spec} {start:?} ipc={ipc:?}: {args}"
                    );
                    assert!(!args.contains("--rc-host"), "{spec}: {args}");
                    assert!(args.ends_with('-'), "{spec} {start:?}: {args}");
                }
            }
        }

        // Other players: no resume and no IPC argument at all.
        let other = Player::parse("totem").expect("valid spec");
        for start in [None, Some(0), Some(3723)] {
            let args = describe(&other.build_stdin_from(&[], false, start, Some(socket)));
            assert!(!args.contains("--start"), "totem {start:?}: {args}");
            assert!(
                !args.contains("--input-ipc-server"),
                "totem {start:?}: {args}"
            );
            assert!(args.ends_with('-'), "totem {start:?}: {args}");
        }

        // build_stdin is exactly build_stdin_from with no resume/IPC.
        for spec in ["mpv", "vlc", "totem"] {
            let player = Player::parse(spec).expect("valid spec");
            assert_eq!(
                describe(&player.build_stdin(&[], false)),
                describe(&player.build_stdin_from(&[], false, None, None)),
                "{spec}"
            );
        }

        // is_mpv/is_vlc mirror the suffix sniff (fake-mpv paths count).
        let fake = Player::parse("/tmp/x/fake-mpv").expect("valid spec");
        assert!(fake.is_mpv());
        assert!(!fake.is_vlc());
        assert!(Player::parse("cvlc").expect("valid spec").is_vlc());
    }

    #[test]
    fn audio_disables_mpv_video() {
        let player = Player::parse("mpv").expect("valid spec");
        let args = describe(&player.build("media.m4a", &["--fs".to_string()], true));
        assert!(args.contains("--no-video"));
        assert!(args.contains("--fs"));
    }
}
