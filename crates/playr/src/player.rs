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

use crate::error::{Error, Result};
use crate::util::{command_exists, describe};

#[cfg(feature = "embedded-torrent")]
const WATCH_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

mod capture;

pub(crate) use capture::{PositionWatcher, cleanup_ipc_session_dir, cleanup_ipc_socket};
use capture::{capture_args, capture_socket_path, ipc_capture_path};

/// Audio handling for a built player command: normal playback, or
/// audio-only (`mpv` gets `--no-video`; every other player is
/// unchanged). Replaces a bare boolean flag so call sites read as
/// intentions at the CLI boundary (`--audio` maps to [`Audio::Only`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Audio {
    /// Play with video (the default).
    #[default]
    WithVideo,
    /// Play only the audio track.
    Only,
}

/// Whether a play run launches the player or only prints the command
/// it would launch: the semantic replacement for a dry-run boolean.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Plan {
    /// Print the command and do not launch the player.
    Print,
    /// Launch the player (the default).
    #[default]
    Execute,
}

/// Options for [`Player::build_from`]: the target plus the optional
/// subtitle, resume position, and position-capture socket.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BuildOptions<'a> {
    /// Media target passed last on the command line.
    pub target: &'a str,
    /// Extra player arguments, before the target.
    pub extra: &'a [String],
    /// Audio handling (see [`Audio`]).
    pub audio: Audio,
    /// External subtitle file for `--sub-file`, when given.
    pub subtitle: Option<&'a Path>,
    /// Resume position in seconds, when given.
    pub start_secs: Option<u64>,
    /// Position-capture socket path, when capturing.
    pub ipc_socket: Option<&'a Path>,
}

/// Options for [`Player::play_from`]: the build options plus whether
/// to print or execute ([`Plan`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayOptions<'a> {
    /// Media target passed last on the command line.
    pub target: &'a str,
    /// Extra player arguments, before the target.
    pub extra: &'a [String],
    /// Audio handling (see [`Audio`]).
    pub audio: Audio,
    /// Print ([`Plan::Print`]) or launch ([`Plan::Execute`]).
    pub plan: Plan,
    /// External subtitle file for `--sub-file`, when given.
    pub subtitle: Option<&'a Path>,
    /// Resume position in seconds, when given.
    pub start_secs: Option<u64>,
    /// Position-capture socket path, when capturing.
    pub ipc_socket: Option<&'a Path>,
}

/// Options for [`Player::play_with_subtitle`]: target, extra arguments,
/// audio mode, plan, and an optional external subtitle file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubtitlePlayOptions<'a> {
    /// Media target passed last on the command line.
    pub target: &'a str,
    /// Extra player arguments, before the target.
    pub extra: &'a [String],
    /// Audio handling (see [`Audio`]).
    pub audio: Audio,
    /// Print ([`Plan::Print`]) or launch ([`Plan::Execute`]).
    pub plan: Plan,
    /// External subtitle file for `--sub-file`, when given.
    pub subtitle: Option<&'a Path>,
}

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
    pub fn build(&self, target: &str, extra: &[String], audio: Audio) -> Command {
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
        audio: Audio,
        subtitle: Option<&Path>,
    ) -> Command {
        let mut command = self.base(audio, subtitle);
        command.args(extra);
        push_target(&mut command, &self.bin, target);
        command
    }

    /// Build the command for a concrete target, optionally resuming at
    /// `start_secs` (seconds) and/or capturing the playback position
    /// at `ipc_socket` (see [`BuildOptions`]). Resume argument rules
    /// by player binary (suffix sniff, as elsewhere): `mpv` gets
    /// `--start=<secs>`, `vlc` gets `--start-time=<secs>`, any other
    /// player gets no resume argument. `Some(0)` and `None` both mean
    /// "from the beginning".
    #[must_use]
    pub fn build_from(&self, options: BuildOptions<'_>) -> Command {
        self.build_full(options)
    }

    /// The default capture socket path (issue #119): a unique
    /// `playr-mpv-<pid>-<seq>-<entropy>.sock` leaf inside a fresh private
    /// `0700` per-session directory under `$XDG_RUNTIME_DIR` when valid,
    /// otherwise under a fresh unique `0700` directory in the system temp
    /// directory (Unix, mpv IPC socket or vlc RC socket — the same path
    /// semantics apply per player); and a unique named pipe
    /// `\\.\pipe\playr-mpv-<pid>-<nanos>-<seq>-<entropy>` on Windows
    /// (mpv's `--input-ipc-server` transport there). Callers pass it as
    /// `ipc_socket` to [`Player::play_from`] to capture the playback
    /// position.
    #[must_use]
    pub fn default_ipc_socket_path() -> PathBuf {
        capture::default_ipc_socket_path()
    }

    fn build_full(&self, options: BuildOptions<'_>) -> Command {
        let mut command = self.base(options.audio, options.subtitle);
        if let Some(arg) = start_arg(&self.bin, options.start_secs) {
            command.arg(arg);
        }
        if let Some(socket) = options.ipc_socket {
            command.args(capture_args(&self.bin, socket));
        }
        command.args(options.extra);
        push_target(&mut command, &self.bin, options.target);
        command
    }

    /// Build the command that reads the media from stdin, for `--pipe`.
    #[must_use]
    pub fn build_stdin(&self, extra: &[String], audio: Audio) -> Command {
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
        audio: Audio,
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

    /// Run the player and wait for it to finish, or only print the
    /// command when `plan` is [`Plan::Print`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable cannot be spawned
    /// and [`Error::PlayerFailed`] when it exits non-zero; other spawn
    /// failures surface as [`Error::Io`].
    pub fn play(&self, target: &str, extra: &[String], audio: Audio, plan: Plan) -> Result<()> {
        self.play_with_subtitle(SubtitlePlayOptions {
            target,
            extra,
            audio,
            plan,
            subtitle: None,
        })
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
    /// capture arguments are shown even for [`Plan::Print`] (so the
    /// printed command is what a real run would do, as in `run::pipe`),
    /// but no watcher starts there. Any other player, no socket,
    /// a print plan, or an unsupported platform (vlc capture off
    /// Unix) yields `Ok(None)` for the position. Playback failures
    /// are errors as usual (the position is then discarded).
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable cannot be spawned
    /// and [`Error::PlayerFailed`] when it exits non-zero; other spawn
    /// failures surface as [`Error::Io`].
    pub fn play_from(&self, options: PlayOptions<'_>) -> Result<Option<u64>> {
        let ipc_path = ipc_capture_path(&self.bin, options.plan, options.ipc_socket);
        let display_path = capture_socket_path(&self.bin, options.ipc_socket);
        let mut command = self.build_full(BuildOptions {
            target: options.target,
            extra: options.extra,
            audio: options.audio,
            subtitle: options.subtitle,
            start_secs: options.start_secs,
            ipc_socket: display_path.as_deref(),
        });
        let result = self.run(&mut command, options.plan, ipc_path.as_deref());
        if (display_path.is_none() || matches!(options.plan, Plan::Print))
            && let Some(socket) = options.ipc_socket
        {
            cleanup_ipc_session_dir(socket);
        }
        result
    }

    /// Run the player and poll `guard` while waiting for it to finish.
    ///
    /// When `guard` returns an error, the player process is killed and reaped
    /// and that error is returned. [`Plan::Print`] neither spawns the player
    /// nor runs `guard`.
    ///
    /// # Errors
    ///
    /// Returns the `guard` error on guard failure, [`Error::PlayerMissing`]
    /// when the executable cannot be spawned, [`Error::PlayerFailed`] when it
    /// exits non-zero, or [`Error::Io`] for other spawn or wait failures.
    #[cfg(feature = "embedded-torrent")]
    pub(crate) fn play_from_guarded(
        &self,
        options: PlayOptions<'_>,
        mut guard: impl FnMut() -> Result<()>,
    ) -> Result<Option<u64>> {
        let ipc_path = ipc_capture_path(&self.bin, options.plan, options.ipc_socket);
        let display_path = capture_socket_path(&self.bin, options.ipc_socket);
        let mut command = self.build_full(BuildOptions {
            target: options.target,
            extra: options.extra,
            audio: options.audio,
            subtitle: options.subtitle,
            start_secs: options.start_secs,
            ipc_socket: display_path.as_deref(),
        });
        let result = self.run_guarded(&mut command, options.plan, ipc_path.as_deref(), &mut guard);
        if (display_path.is_none() || matches!(options.plan, Plan::Print))
            && let Some(socket) = options.ipc_socket
        {
            cleanup_ipc_session_dir(socket);
        }
        result
    }

    /// Run the player and wait for it to finish, optionally showing
    /// an external subtitle file via `--sub-file`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::PlayerMissing`] when the executable cannot be spawned
    /// and [`Error::PlayerFailed`] when it exits non-zero; other spawn
    /// failures surface as [`Error::Io`].
    pub fn play_with_subtitle(&self, options: SubtitlePlayOptions<'_>) -> Result<()> {
        self.play_from(PlayOptions {
            target: options.target,
            extra: options.extra,
            audio: options.audio,
            plan: options.plan,
            subtitle: options.subtitle,
            start_secs: None,
            ipc_socket: None,
        })
        .map(|_position| ())
    }

    fn base(&self, audio: Audio, subtitle: Option<&Path>) -> Command {
        let mut command = Command::new(&self.bin);
        command.args(&self.args);

        if self.is_vlc() {
            command.arg("--play-and-exit");
        }
        if self.is_mpv() && matches!(audio, Audio::Only) {
            command.arg("--no-video");
        }
        if let Some(subtitle) = subtitle {
            command.arg("--sub-file").arg(subtitle);
        }
        command
    }

    #[cfg(feature = "embedded-torrent")]
    fn run_guarded(
        &self,
        command: &mut Command,
        plan: Plan,
        ipc_path: Option<&Path>,
        guard: &mut impl FnMut() -> Result<()>,
    ) -> Result<Option<u64>> {
        if matches!(plan, Plan::Print) {
            println!("{}", describe(command));
            return Ok(None);
        }

        let watcher = ipc_path.map(|path| PositionWatcher::start(self, path));
        let outcome = self.wait_guarded_child(command, guard);
        let position = watcher.map(PositionWatcher::finish);
        if let Some(socket) = ipc_path {
            cleanup_ipc_socket(socket);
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

    #[cfg(feature = "embedded-torrent")]
    fn wait_guarded_child(
        &self,
        command: &mut Command,
        guard: &mut impl FnMut() -> Result<()>,
    ) -> Result<std::process::ExitStatus> {
        let mut child = command.spawn().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::PlayerMissing(self.bin.clone())
            } else {
                Error::Io(error)
            }
        })?;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status),
                Ok(None) => {}
                Err(error) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Error::Io(error));
                }
            }
            if let Err(error) = guard() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
            std::thread::sleep(WATCH_POLL_INTERVAL);
        }
    }

    fn run(
        &self,
        command: &mut Command,
        plan: Plan,
        ipc_path: Option<&Path>,
    ) -> Result<Option<u64>> {
        if matches!(plan, Plan::Print) {
            println!("{}", describe(command));
            return Ok(None);
        }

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
            cleanup_ipc_socket(socket);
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

/// Append the media target without letting a leading `-` be parsed as a
/// player option. mpv and VLC accept `--` as end-of-options (verified
/// mpv 0.42 and VLC 3.0.24); other players have no verified convention,
/// so an option-like target is normalized to an absolute path.
fn push_target(command: &mut Command, bin: &str, target: &str) {
    if is_mpv_bin(bin) || is_vlc_bin(bin) {
        command.arg("--").arg(target);
    } else if target.starts_with('-') && target != "-" {
        command.arg(normalized_target(target));
    } else {
        command.arg(target);
    }
}

/// Make an option-like target non-option-like without touching the
/// filesystem: an absolute path when possible, else a `./` prefix.
fn normalized_target(target: &str) -> String {
    std::path::absolute(target).map_or_else(
        |_| format!("./{target}"),
        |path| path.to_string_lossy().into_owned(),
    )
}

/// Whether a binary name is mpv-like (suffix sniff used module-wide).
fn is_mpv_bin(bin: &str) -> bool {
    strip_exe_suffix(bin).ends_with("mpv")
}

/// Whether a binary name is vlc-like (suffix sniff used module-wide;
/// `cvlc` matches too).
fn is_vlc_bin(bin: &str) -> bool {
    strip_exe_suffix(bin).ends_with("vlc")
}

/// `bin` without a trailing `.exe` (case-insensitive), so full Windows
/// paths like `…\vlc.exe` still sniff as vlc-like.
fn strip_exe_suffix(bin: &str) -> &str {
    match bin.len().checked_sub(4).and_then(|at| bin.get(at..)) {
        Some(suffix) if suffix.eq_ignore_ascii_case(".exe") => &bin[..bin.len() - 4],
        _ => bin,
    }
}

/// Resolve a bare player name to a known install location when it is
/// not on `PATH` (Windows VLC/mpv installers commonly leave `PATH`
/// untouched, so spawning the bare name would fail even though the
/// player is installed). On-path and explicit-path bins are unchanged.
fn resolve_player_bin(bin: &str) -> String {
    #[cfg(windows)]
    {
        let bare = !bin.contains(['\\', '/']);
        if bare
            && !crate::util::windows_program_on_path(bin)
            && let Some(known) = crate::util::known_program_path(bin)
        {
            return known.to_string_lossy().into_owned();
        }
    }
    bin.to_string()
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

impl FromStr for Player {
    type Err = Error;

    /// Parse a `--player` value; see [`Player::parse`].
    fn from_str(spec: &str) -> Result<Self> {
        let mut parts = spec.split_whitespace();
        let bin = parts.next().ok_or(Error::EmptyPlayer)?;
        Ok(Self {
            bin: resolve_player_bin(bin),
            args: parts.map(ToOwned::to_owned).collect(),
        })
    }
}

#[cfg(test)]
mod tests;
