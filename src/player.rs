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

mod capture;

pub(crate) use capture::PositionWatcher;
use capture::{capture_args, capture_socket_path, ipc_capture_path};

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
        if bare && !crate::util::windows_program_on_path(bin) {
            if let Some(known) = crate::util::known_program_path(bin) {
                return known.to_string_lossy().into_owned();
            }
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
    fn exe_suffixed_paths_still_sniff_as_mpv_and_vlc() {
        assert!(Player::parse(r"C:\mpv\mpv.exe")
            .expect("valid spec")
            .is_mpv());
        assert!(Player::parse(r"C:\VideoLAN\VLC\vlc.exe")
            .expect("valid spec")
            .is_vlc());
        assert!(!Player::parse(r"C:\tools\other.exe")
            .expect("valid spec")
            .is_vlc());
    }

    #[test]
    fn audio_disables_mpv_video() {
        let player = Player::parse("mpv").expect("valid spec");
        let args = describe(&player.build("media.m4a", &["--fs".to_string()], true));
        assert!(args.contains("--no-video"));
        assert!(args.contains("--fs"));
    }
}
