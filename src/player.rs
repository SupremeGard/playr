//! Subprocess wrapper around the player (VLC by default).
//!
//! Resume: [`Player::play_from`] takes an optional start position
//! (mpv `--start=`, vlc `--start-time=`, others none) and, on Unix
//! with an mpv player and an explicit IPC socket, captures the final
//! `time-pos` over mpv's `--input-ipc-server` socket for watch
//! history; `--pipe` mode captures the same way (see
//! [`Player::build_stdin_from`]). VLC position capture is not
//! implemented (see the note in `run::pipe`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

#[cfg(unix)]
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
    /// can be captured over the IPC socket.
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

    /// The default mpv IPC socket path: `playr-mpv-<pid>.sock` in the
    /// system temp directory. Callers pass it as `ipc_socket` to
    /// [`Player::play_from`] to capture the playback position.
    #[must_use]
    pub fn default_ipc_socket_path() -> PathBuf {
        std::env::temp_dir().join(format!("playr-mpv-{}.sock", std::process::id()))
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
        #[cfg(unix)]
        if self.is_mpv() {
            if let Some(socket) = ipc_socket {
                command.arg(format!("--input-ipc-server={}", socket.display()));
            }
        }
        #[cfg(not(unix))]
        let _ = ipc_socket;
        command.args(extra).arg(target);
        command
    }

    /// Build the command that reads the media from stdin, for `--pipe`.
    #[must_use]
    pub fn build_stdin(&self, extra: &[String], audio: bool) -> Command {
        self.build_stdin_from(extra, audio, None, None)
    }

    /// Build the stdin (`--pipe`) command, optionally resuming at
    /// `start_secs` and, for an mpv-like player, telling mpv to open
    /// its IPC server at `ipc_socket` so the position can be captured.
    ///
    /// Argument rules mirror the direct-play builder: mpv gets
    /// `--start=<secs>` (when `start_secs` is `Some` and > 0) and
    /// `--input-ipc-server=<path>` (when a socket is given, Unix
    /// only); vlc gets `--start-time=<secs>`; any other player gets
    /// no resume or IPC argument. The media source is `-`.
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
        #[cfg(unix)]
        if self.is_mpv() {
            if let Some(socket) = ipc_socket {
                command.arg(format!("--input-ipc-server={}", socket.display()));
            }
        }
        #[cfg(not(unix))]
        let _ = ipc_socket;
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
    /// Position capture is mpv-only, over its IPC socket (Unix only):
    /// pass `ipc_socket: Some(path)` (see
    /// [`Player::default_ipc_socket_path`]) with an mpv player and a
    /// non-dry run, and the player is spawned with
    /// `--input-ipc-server=<path>` while a watcher thread observes
    /// `time-pos`. Any other player, no socket, a dry run, or a
    /// non-Unix build yields `Ok(None)` for the position. Playback
    /// failures are errors as usual (the position is then discarded).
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
        let mut command = self.build_full(
            target,
            extra,
            audio,
            subtitle,
            start_secs,
            ipc_path.as_deref(),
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
        // refuse to create its IPC server; `IpcWatcher::start` removes
        // it best-effort before spawning the watcher thread.
        let watcher = ipc_path.map(IpcWatcher::start);

        let outcome = command.status().map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::PlayerMissing(self.bin.clone())
            } else {
                Error::Io(error)
            }
        });

        let position = watcher.map(IpcWatcher::finish);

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

/// The socket path to capture from, when capture is enabled: an mpv
/// binary, an explicit socket argument, and a real (non-dry) run, on
/// Unix (mpv's `--input-ipc-server` transport here is a Unix socket).
#[cfg_attr(
    not(unix),
    expect(
        clippy::missing_const_for_fn,
        reason = "non-Unix body is a trivial None stub; the Unix body clones a PathBuf"
    )
)]
fn ipc_capture_path(bin: &str, dry_run: bool, ipc_socket: Option<&Path>) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        if !dry_run && is_mpv_bin(bin) {
            return ipc_socket.map(Path::to_path_buf);
        }
        None
    }
    #[cfg(not(unix))]
    {
        let _ = (bin, dry_run, ipc_socket);
        None
    }
}

/// Parse one mpv IPC JSON line into a `time-pos` position in whole
/// seconds (floored). Only `property-change` events for `time-pos`
/// with a non-negative numeric `data` count; everything else (other
/// events/properties, replies, malformed lines) is `None`.
#[cfg_attr(
    not(any(unix, test)),
    expect(
        dead_code,
        reason = "mpv IPC parser: used by the Unix watcher and by tests on every platform"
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
/// socket file to appear (mpv creates it shortly after spawn),
/// connects, sends `observe_property` for `time-pos`, then reads JSON
/// lines storing each parsed position into a shared atomic. Socket
/// reads carry a 200ms timeout and every loop checks the stop flag,
/// so [`IpcWatcher::finish`] (called once playback ends) stops and
/// joins the thread promptly. All failures are `debug!`-logged;
/// capture is best-effort and never fails playback. On non-Unix the
/// watcher is inert and `finish` always yields `None`.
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
        let _ = std::fs::remove_file(socket_path);
        #[cfg(unix)]
        {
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

    /// Stop the watcher thread and return the last captured position,
    /// if any. The join is bounded (a few hundred ms at worst): socket
    /// reads carry a short timeout and every loop checks the stop
    /// flag, so this never blocks on a dead player's socket.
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
            // The IPC server argument is Unix-only (mpv IPC is a Unix
            // socket); on other platforms the arg is omitted by design.
            assert_eq!(
                with_ipc.contains(&ipc_arg),
                cfg!(unix),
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

        // vlc (and cvlc by suffix): resume via --start-time, never IPC.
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
