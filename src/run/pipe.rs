use std::io::Read as _;
use std::process::{Child, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use tracing::debug;

use super::moderation::gate_best_effort_probe;
use super::playback::PlayTarget;
use super::setup::heal_outdated;
use crate::cli::Cli;
use crate::error::{Error, Result};
use crate::player::{Audio, Player, PositionWatcher, cleanup_ipc_session_dir, cleanup_ipc_socket};
use crate::util::describe;
use crate::ytdlp::{StderrPump, YtDlp};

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

    if attempt.result.is_ok()
        && attempt.producer_failed
        && let Some(segment) = &attempt.outdated_segment
    {
        if heal_outdated(cli, ytdlp, segment)? {
            debug!("retrying --pipe once with a freshly provisioned yt-dlp");
            gate_best_effort_probe(cli, ytdlp.probe_with_selector(target, &spec.merge()))?;
            let retry = pipe_attempt(ytdlp, input);
            return retry.result;
        }
        eprintln!("{segment}");
        return attempt.result;
    }

    if attempt.result.is_err()
        && let Some(segment) = &attempt.outdated_segment
    {
        debug!("yt-dlp stream failed outdated after the player failed; not retrying");
        eprintln!("{segment}");
    }
    attempt.result
}

struct PipeAttempt {
    result: Result<Option<u64>>,
    producer_failed: bool,
    outdated_segment: Option<String>,
}

const PRODUCER_EXIT_GRACE: Duration = Duration::from_secs(2);
const STDERR_JOIN_GRACE: Duration = Duration::from_secs(1);
const WAIT_POLL: Duration = Duration::from_millis(10);

const fn audio_mode(cli: &Cli) -> Audio {
    if cli.audio {
        Audio::Only
    } else {
        Audio::WithVideo
    }
}

fn spawn_stderr_pump(
    mut pipe: std::process::ChildStderr,
) -> std::thread::JoinHandle<(Vec<u8>, Option<String>)> {
    std::thread::spawn(move || {
        let mut pump = StderrPump::default();
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let err = std::io::stderr();
                    let mut sink = err.lock();
                    pump.feed(&chunk[..read], &mut sink);
                }
            }
        }
        let err = std::io::stderr();
        let mut sink = err.lock();
        pump.finish(&mut sink)
    })
}

fn terminate_child(child: &mut Child) -> Option<ExitStatus> {
    let _ = child.kill();
    child.wait().ok()
}

fn join_stderr_thread(
    thread: Option<std::thread::JoinHandle<(Vec<u8>, Option<String>)>>,
) -> Option<String> {
    let handle = thread?;
    let deadline = Instant::now() + STDERR_JOIN_GRACE;
    while !handle.is_finished() {
        if Instant::now() >= deadline {
            debug!("yt-dlp stderr pump did not finish; detaching it");
            return None;
        }
        std::thread::sleep(WAIT_POLL);
    }
    handle
        .join()
        .ok()
        .and_then(|(_captured, outdated_segment)| outdated_segment)
}

fn wait_child_with_grace(child: &mut Child, grace: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + grace;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {}
            Err(error) => {
                debug!(%error, "could not poll the yt-dlp stream; terminating it");
                return terminate_child(child);
            }
        }
        if Instant::now() >= deadline {
            debug!("yt-dlp stream did not exit after the player; terminating it");
            return terminate_child(child);
        }
        std::thread::sleep(WAIT_POLL);
    }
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
    let Some(stream) = child.stdout.take() else {
        let producer_failed = terminate_child(&mut child).is_some_and(|status| !status.success());
        if let Some(socket) = ipc_socket.as_deref() {
            cleanup_ipc_session_dir(socket);
        }
        return PipeAttempt {
            result: Err(Error::YtDlpStreamCapture),
            producer_failed,
            outdated_segment: join_stderr_thread(stderr_thread),
        };
    };

    let watcher = ipc_socket
        .as_deref()
        .map(|path| PositionWatcher::start(player, path));

    consumer.stdin(Stdio::from(stream));
    let (result, producer_status) = match consumer.status() {
        Ok(status) => {
            let producer_status = match wait_child_with_grace(&mut child, PRODUCER_EXIT_GRACE) {
                Some(producer) if producer.success() => Some(producer),
                Some(producer) => {
                    debug!(status = %producer, "yt-dlp stream ended after the player");
                    Some(producer)
                }
                None => {
                    debug!("could not wait for the yt-dlp stream");
                    None
                }
            };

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
            let producer_status = terminate_child(&mut child);
            (Err(error.into()), producer_status)
        }
    };

    PipeAttempt {
        result,
        producer_failed: producer_status.is_some_and(|status| !status.success()),
        outdated_segment: join_stderr_thread(stderr_thread),
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[cfg(unix)]
    #[test]
    fn wait_child_with_grace_kills_a_hung_producer_and_collects_exited_status() {
        let mut exited = Command::new("sh")
            .args(["-c", "exit 0"])
            .spawn()
            .expect("spawn exiting child");
        let status = wait_child_with_grace(&mut exited, Duration::from_secs(1));
        assert!(status.is_some_and(|status| status.success()));

        let mut hung = Command::new("sh")
            .args(["-c", "sleep 30"])
            .spawn()
            .expect("spawn hung child");
        let started = Instant::now();
        let status = wait_child_with_grace(&mut hung, Duration::from_millis(100));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "hung child waited {:?}",
            started.elapsed()
        );
        assert!(status.is_some(), "hung child is reaped after termination");
    }
}
