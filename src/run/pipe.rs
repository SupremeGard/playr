//! `--pipe` mode: stream a target through yt-dlp into the player's stdin.
//!
//! Extracted from `run` orchestration: the producer/consumer piping,
//! position capture, and outdated-extractor heal-and-retry live here,
//! sharing only the parent module's heal decision via `super::`.

use std::io::Read as _;
use std::process::Stdio;

use tracing::debug;

use super::moderation::gate_best_effort_probe;
use super::playback::PlayTarget;
use super::setup::heal_outdated;
use crate::cli::Cli;
use crate::error::{Error, Result};
use crate::player::{Audio, Player, PositionWatcher, cleanup_ipc_session_dir, cleanup_ipc_socket};
use crate::util::describe;
use crate::ytdlp::{StderrPump, YtDlp};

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
/// Outdated-extractor heal: the producer's stderr is streamed live
/// to our own stderr segment-by-segment via [`StderrPump`] (see
/// [`pipe_attempt`]), except segments carrying an outdated-extractor
/// marker, which the pump holds back so a stale yt-dlp can be
/// detected without flashing the warning before a heal retry. When
/// the consumer (player) succeeded but the producer failed and such
/// a segment was held back, and healing is allowed (bare-default or
/// managed bin, never dry-run — dry runs return above), the pinned
/// managed copy is force-provisioned, the bin swapped, and the whole
/// pipe retried exactly once (its stderr also streams live); the
/// failed attempt's held-back segment stays suppressed in that case.
/// When healing is not done (not allowed or no heal happened) the
/// retained segment is printed once so it stays visible; the same
/// applies when the consumer failed (the marker is also debug-logged,
/// as before, and the player error wins). All other producer stderr
/// has already streamed live, so nothing is replayed afterwards. The
/// existing outcome semantics hold: a consumer success is `Ok` even
/// if the producer then failed (e.g. SIGPIPE when the user quits
/// early), and a consumer failure is the player error.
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
pub(super) fn pipe(ytdlp: &mut YtDlp, input: &PlayTarget<'_>) -> Result<Option<u64>> {
    let PlayTarget {
        cli,
        player,
        spec,
        target,
        start_secs,
    } = *input;
    if cli.dry_run {
        let producer = ytdlp.stream_command(target, spec);
        // Capturable consumers get the capture socket argument even
        // in dry-run prints (see above); the watcher itself only
        // starts on a real run.
        let ipc_socket = (player.is_mpv() || player.is_vlc()).then(Player::default_ipc_socket_path);
        let consumer = player.build_stdin_from(
            &cli.player_args,
            audio_mode(cli),
            start_secs,
            ipc_socket.as_deref(),
        );
        println!("{} | {}", describe(&producer), describe(&consumer));
        if let Some(socket) = ipc_socket.as_deref() {
            cleanup_ipc_session_dir(socket);
        }
        return Ok(None);
    }

    let attempt = pipe_attempt(ytdlp, input);

    // Heal-and-retry-once (see the doc above): only a consumer success
    // whose producer failed with a held-back outdated segment retries;
    // that segment stays suppressed then, and the retry's stderr streams
    // live on its own.
    if attempt.result.is_ok()
        && attempt.producer_failed
        && let Some(segment) = &attempt.outdated_segment
    {
        if heal_outdated(cli, ytdlp, segment)? {
            debug!("retrying --pipe once with a freshly provisioned yt-dlp");
            // The healed binary may resolve different URLs than
            // the pre-probe saw: re-gate its merge-selector probe
            // (the producer's selector) before retrying.
            gate_best_effort_probe(cli, ytdlp.probe_with_selector(target, &spec.merge()))?;
            let retry = pipe_attempt(ytdlp, input);
            return retry.result;
        }
        // No heal: the held-back segment never reached the terminal
        // during streaming, so print it once now (already trimmed).
        eprintln!("{segment}");
        return attempt.result;
    }

    if attempt.result.is_err()
        && let Some(segment) = &attempt.outdated_segment
    {
        // Consumer failure wins (unchanged): the marker is
        // debug-logged, then shown once so the producer error
        // stays visible before the player error is returned.
        debug!("yt-dlp stream failed outdated after the player failed; not retrying");
        eprintln!("{segment}");
    }
    attempt.result
}

/// Outcome of one `--pipe` attempt: the consumer's result, whether the
/// producer exited non-successfully, and the first held-back outdated
/// segment from its stderr, if any (already streamed live otherwise).
struct PipeAttempt {
    result: Result<Option<u64>>,
    producer_failed: bool,
    outdated_segment: Option<String>,
}

/// One non-dry-run `--pipe` attempt (see [`pipe`]'s doc for the retry
/// wrapper). The producer's stderr is piped and drained by a reader
/// thread driving a [`StderrPump`] that forwards each segment to our
/// own stderr live (so `\r` progress is visible as it arrives) and
/// ends at EOF when the producer exits; the thread is joined on every
/// path after the producer is waited for, so it can neither leak nor
/// hang the return. Outdated-marker segments are held back by the
/// pump; only the first such segment is retained (for the heal check
/// and any later one-time print in [`pipe`]) — it survives however
/// much progress follows, unlike a bounded whole-stderr capture.
/// Map the `--audio` CLI flag onto the player's audio mode.
const fn audio_mode(cli: &Cli) -> Audio {
    if cli.audio {
        Audio::Only
    } else {
        Audio::WithVideo
    }
}

/// Drain the producer's stderr on its own thread, forwarding live
/// segments through [`StderrPump`] and returning the retained
/// outdated-extractor segment.
fn spawn_stderr_pump(
    mut pipe: std::process::ChildStderr,
) -> std::thread::JoinHandle<(Vec<u8>, Option<String>)> {
    std::thread::spawn(move || {
        let err = std::io::stderr();
        let mut sink = err.lock();
        let mut pump = StderrPump::default();
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => pump.feed(&chunk[..read], &mut sink),
            }
        }
        pump.finish(&mut sink)
    })
}

fn pipe_attempt(ytdlp: &YtDlp, input: &PlayTarget<'_>) -> PipeAttempt {
    let PlayTarget {
        cli,
        player,
        spec,
        target,
        start_secs,
    } = *input;
    let mut producer = ytdlp.stream_command(target, spec);
    let ipc_socket = (player.is_mpv() || player.is_vlc()).then(Player::default_ipc_socket_path);
    let mut consumer = player.build_stdin_from(
        &cli.player_args,
        audio_mode(cli),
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
            if let Some(socket) = ipc_socket.as_deref() {
                cleanup_ipc_session_dir(socket);
            }
            return PipeAttempt {
                result: Err(error.into()),
                producer_failed: false,
                outdated_segment: None,
            };
        }
    };
    let stderr_thread = child.stderr.take().map(spawn_stderr_pump);
    // The pump's bounded capture is not needed here (classification is
    // the retained outdated segment alone); keep only that half of
    // `finish()`'s tuple.
    let join_stderr_thread =
        |thread: Option<std::thread::JoinHandle<(Vec<u8>, Option<String>)>>| -> Option<String> {
            thread
                .and_then(|handle| handle.join().ok())
                .and_then(|(_captured, outdated_segment)| outdated_segment)
        };

    let Some(stream) = child.stdout.take() else {
        let producer_failed = child.wait().is_ok_and(|status| !status.success());
        if let Some(socket) = ipc_socket.as_deref() {
            cleanup_ipc_session_dir(socket);
        }
        return PipeAttempt {
            result: Err(Error::YtDlpStreamCapture),
            producer_failed,
            outdated_segment: join_stderr_thread(stderr_thread),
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
                    // into an error; `pipe` decides on heal/print from it.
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
                cleanup_ipc_socket(socket);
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
                cleanup_ipc_socket(socket);
            }
            let producer_status = child.wait().ok();
            (Err(error.into()), producer_status)
        }
    };

    PipeAttempt {
        result,
        producer_failed: producer_status.is_some_and(|status| !status.success()),
        outdated_segment: join_stderr_thread(stderr_thread),
    }
}
