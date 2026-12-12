//! `--pipe` mode: stream a target through yt-dlp into the player's stdin.
//!
//! Extracted from `run` orchestration: the producer/consumer piping,
//! position capture, and outdated-extractor heal-and-retry live here,
//! sharing only the parent module's heal decision via `super::`.

use std::fs;
use std::io::Read as _;
use std::process::Stdio;

use tracing::debug;

use super::heal_outdated;
use crate::cli::Cli;
use crate::error::{Error, Result};
use crate::media::FormatSpec;
use crate::player::{Player, PositionWatcher};
use crate::util::describe;
use crate::ytdlp::YtDlp;

/// Stream `target` through yt-dlp into the player's stdin (`--pipe`),
/// resuming at `start_secs` when given and returning the captured
/// final position when one is available.
///
/// Capture uses each player's own channel, exactly as in direct
/// playback: for an mpv-like player a real (non-dry) run passes
/// `--input-ipc-server=<default socket>` to the consumer and a
/// [`PositionWatcher`] observes `time-pos` while it plays; for a
/// vlc-like player it passes the oldrc RC arguments
/// (`--extraintf oldrc --rc-fake-tty --rc-unix=<default socket>`,
/// Unix only) and the watcher polls `get_time` about once a second.
/// The capture arguments are also included in the printed command
/// for a dry run (harmless and informative: it shows what a real run
/// would do), but no watcher is started there. Other players get the
/// resume argument only and report `None`.
///
/// Outdated-extractor heal: the producer's stderr is captured
/// (capped, see [`pipe_attempt`]) instead of inherited so a stale
/// yt-dlp can be detected. When the consumer (player) succeeded but
/// the producer failed with an outdated-extractor marker and healing
/// is allowed (bare-default or managed bin, never dry-run — dry runs
/// return above), the pinned managed copy is force-provisioned, the
/// bin swapped, and the whole pipe retried exactly once; the failed
/// attempt's stderr is suppressed in that case. Otherwise the
/// captured stderr is replayed to our stderr (preserving the old
/// inherited-stderr visibility) and the existing outcome semantics
/// hold: a consumer success is `Ok` even if the producer then failed
/// (e.g. SIGPIPE when the user quits early), and a consumer failure
/// is the player error (the outdated marker is only debug-logged).
///
/// VLC capture (above) is live-verified on this host's VLC 3.0.24:
/// `--rc-unix=<path>` (not `--rc-host`, which is oldrc's TCP
/// `host:port` input and creates no socket) plus `--rc-fake-tty`
/// — required because stdin is not a TTY here, above all in pipe
/// mode where stdin *is* the media stream — makes `get_time` over
/// the socket answer with plain integer seconds in both direct and
/// pipe playback. It remains best-effort by design: polling-only,
/// tied to the VLC 3 `oldrc` interface (gone in VLC 4), so any
/// failure simply reports no position rather than guessing one
/// from the wall clock. See `capture_args` in `player.rs`.
pub(super) fn pipe(
    cli: &Cli,
    player: &Player,
    ytdlp: &mut YtDlp,
    spec: &FormatSpec,
    target: &str,
    start_secs: Option<u64>,
) -> Result<Option<u64>> {
    if cli.dry_run {
        let producer = ytdlp.stream_command(target, spec);
        // Capturable consumers get the capture socket argument even
        // in dry-run prints (see above); the watcher itself only
        // starts on a real run.
        let ipc_socket = (player.is_mpv() || player.is_vlc()).then(Player::default_ipc_socket_path);
        let consumer = player.build_stdin_from(
            &cli.player_args,
            cli.audio,
            start_secs,
            ipc_socket.as_deref(),
        );
        println!("{} | {}", describe(&producer), describe(&consumer));
        return Ok(None);
    }

    let attempt = pipe_attempt(cli, player, ytdlp, spec, target, start_secs);

    // Heal-and-retry-once (see the doc above): only a consumer success
    // whose producer failed outdated retries; the failed attempt's
    // stderr is suppressed then, and the retry's own stderr is replayed.
    if attempt.result.is_ok() && attempt.producer_failed {
        let detail = String::from_utf8_lossy(&attempt.stderr).into_owned();
        if heal_outdated(cli, ytdlp, &detail)? {
            debug!("retrying --pipe once with a freshly provisioned yt-dlp");
            let retry = pipe_attempt(cli, player, ytdlp, spec, target, start_secs);
            replay_pipe_stderr(&retry.stderr);
            return retry.result;
        }
    }

    if attempt.result.is_err()
        && crate::ytdlp::is_outdated(&String::from_utf8_lossy(&attempt.stderr))
    {
        // Consumer failure wins (unchanged): the marker is logged only.
        debug!("yt-dlp stream failed outdated after the player failed; not retrying");
    }
    replay_pipe_stderr(&attempt.stderr);
    attempt.result
}

/// Outcome of one `--pipe` attempt: the consumer's result, whether the
/// producer exited non-successfully, and its captured stderr (capped).
struct PipeAttempt {
    result: Result<Option<u64>>,
    producer_failed: bool,
    stderr: Vec<u8>,
}

/// Replay a pipe attempt's captured producer stderr verbatim (lossy).
fn replay_pipe_stderr(stderr: &[u8]) {
    if !stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(stderr));
    }
}

/// One non-dry-run `--pipe` attempt (see [`pipe`]'s doc for the retry
/// wrapper). The producer's stderr is piped and drained by a reader
/// thread that keeps at most ~64 KiB (discarding the rest while still
/// draining, so the producer never blocks on a full pipe) and ends at
/// EOF when the producer exits; the thread is joined on every path
/// after the producer is waited for, so it can neither leak nor hang
/// the return. Only the first ~64 KiB is kept for replay/outdated
/// detection — enough for yt-dlp's warning/error lines, which precede
/// any bulk progress spam.
#[allow(
    clippy::too_many_lines,
    reason = "single producer/consumer attempt: spawn, stderr drain, watcher and cleanup must stay sequenced together"
)]
fn pipe_attempt(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    target: &str,
    start_secs: Option<u64>,
) -> PipeAttempt {
    const STDERR_CAP: usize = 64 * 1024;

    let mut producer = ytdlp.stream_command(target, spec);
    let ipc_socket = (player.is_mpv() || player.is_vlc()).then(Player::default_ipc_socket_path);
    let mut consumer = player.build_stdin_from(
        &cli.player_args,
        cli.audio,
        start_secs,
        ipc_socket.as_deref(),
    );

    let mut child = match producer
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            return PipeAttempt {
                result: Err(error.into()),
                producer_failed: false,
                stderr: Vec::new(),
            };
        }
    };
    let stderr_thread = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut captured: Vec<u8> = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        let keep = read.min(STDERR_CAP.saturating_sub(captured.len()));
                        captured.extend_from_slice(&chunk[..keep]);
                    }
                }
            }
            captured
        })
    });
    let join_stderr = |thread: Option<std::thread::JoinHandle<Vec<u8>>>| -> Vec<u8> {
        thread
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default()
    };

    let Some(stream) = child.stdout.take() else {
        let producer_failed = child.wait().is_ok_and(|status| !status.success());
        return PipeAttempt {
            result: Err(Error::YtDlpStreamCapture),
            producer_failed,
            stderr: join_stderr(stderr_thread),
        };
    };

    // Start the watcher just before the consumer launches, so
    // spawn-failure paths above never leave a watcher thread behind.
    let watcher = ipc_socket
        .as_deref()
        .map(|path| PositionWatcher::start(player, path));

    consumer.stdin(Stdio::from(stream));
    let (result, producer_status) = match consumer.status() {
        Ok(status) => {
            let producer_status = match child.wait() {
                Ok(producer) if producer.success() => Some(producer),
                Ok(producer) => {
                    // Logged only here: a player the user quits early also
                    // makes the producer fail (SIGPIPE), which must not turn
                    // into an error; `pipe` decides on heal/replay from it.
                    debug!(status = %producer, "yt-dlp stream ended after the player");
                    Some(producer)
                }
                Err(error) => {
                    debug!(%error, "could not wait for the yt-dlp stream");
                    None
                }
            };

            // Finish (stop + join) the watcher even on consumer failure, so
            // its thread never outlives this call; the position is discarded
            // when playback failed, mirroring `play_from`.
            let position = watcher.map(PositionWatcher::finish);
            if let Some(socket) = ipc_socket.as_deref() {
                let _ = fs::remove_file(socket);
            }

            let result = if status.success() {
                Ok(position.flatten())
            } else {
                Err(Error::PlayerFailed {
                    player: player.bin().to_string(),
                    status: status.to_string(),
                })
            };
            (result, producer_status)
        }
        Err(error) => {
            let _ = watcher.map(PositionWatcher::finish);
            if let Some(socket) = ipc_socket.as_deref() {
                let _ = fs::remove_file(socket);
            }
            let producer_status = child.wait().ok();
            (Err(error.into()), producer_status)
        }
    };

    PipeAttempt {
        result,
        producer_failed: producer_status.is_some_and(|status| !status.success()),
        stderr: join_stderr(stderr_thread),
    }
}
