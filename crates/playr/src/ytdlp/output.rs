use std::io::{self, Read, Write};
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
#[cfg(test)]
use std::sync::mpsc::Receiver;
#[cfg(test)]
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::error::{Error, Result};
#[cfg(test)]
use crate::subprocess::join_reader_parts;
use crate::subprocess::{
    ReaderTask, RunnerLabels, RunnerOptions, StreamLabels, collect_output, deadline_expired,
    inactivity_expired, spawn_reader_task, stop_child, touch_activity,
};

use super::StderrPump;

const MAX_CAPTURED_STDOUT: usize = 1024 * 1024;

#[derive(Debug)]
pub(super) struct ProcessOutput {
    pub(super) status: ExitStatus,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum WaitPolicy {
    Deadline(Duration),
    Inactivity(Duration),
}

#[derive(Debug, Clone, Copy)]
pub(super) enum StderrMode {
    Capture,
    Forward,
}

struct ReaderHandles {
    stdout: ReaderTask<Vec<u8>>,
    stderr: ReaderTask<(Vec<u8>, Option<String>)>,
}

pub(super) fn run_streaming(command: &mut Command, inactivity: Duration) -> Result<ProcessOutput> {
    run_child(
        command,
        WaitPolicy::Inactivity(inactivity),
        StderrMode::Forward,
    )
}

pub(super) fn run_child(
    command: &mut Command,
    policy: WaitPolicy,
    stderr_mode: StderrMode,
) -> Result<ProcessOutput> {
    run_child_with_cancel(command, policy, stderr_mode, || false)
}

pub(super) fn run_child_with_cancel(
    command: &mut Command,
    policy: WaitPolicy,
    stderr_mode: StderrMode,
    is_cancelled: impl Fn() -> bool,
) -> Result<ProcessOutput> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command.spawn()?;
    run_spawned_with_cancel(child, policy, stderr_mode, is_cancelled)
}

#[cfg(all(test, unix))]
pub(super) fn run_spawned(
    child: Child,
    policy: WaitPolicy,
    stderr_mode: StderrMode,
) -> Result<ProcessOutput> {
    run_spawned_with_cancel(child, policy, stderr_mode, || false)
}

pub(super) fn run_spawned_with_cancel(
    mut child: Child,
    policy: WaitPolicy,
    stderr_mode: StderrMode,
    is_cancelled: impl Fn() -> bool,
) -> Result<ProcessOutput> {
    let started = Instant::now();
    let activity = Arc::new(AtomicU64::new(0));
    let readers = match spawn_readers(&mut child, started, Arc::clone(&activity), stderr_mode) {
        Ok(readers) => readers,
        Err(error) => {
            stop_child(&mut child, None);
            return Err(error);
        }
    };
    let collected = collect_output(
        child,
        Some(readers.stdout),
        Some(readers.stderr),
        RunnerOptions {
            started,
            activity,
            cancellation: || {
                is_cancelled()
                    .then(|| io::Error::new(io::ErrorKind::Interrupted, "yt-dlp cancelled"))
            },
            wait_expired: |run_started: Instant, run_activity: &AtomicU64| {
                wait_expired(policy, run_started, run_activity)
            },
            timeout_error: || timeout_error(policy),
            labels: RunnerLabels {
                stdout: StreamLabels {
                    stopped: "yt-dlp stdout reader stopped",
                    join: "yt-dlp stdout",
                },
                stderr: StreamLabels {
                    stopped: "yt-dlp stderr reader stopped",
                    join: "yt-dlp stderr",
                },
                fallback: "yt-dlp reader stopped",
            },
        },
    )
    .map_err(Error::Io)?;
    let (stderr, _outdated_segment) = collected.stderr;
    Ok(ProcessOutput {
        status: collected.status,
        stdout: collected.stdout,
        stderr,
    })
}

fn spawn_readers(
    child: &mut Child,
    started: Instant,
    activity: Arc<AtomicU64>,
    stderr_mode: StderrMode,
) -> Result<ReaderHandles> {
    let stdout = take_pipe(child.stdout.take(), "stdout")?;
    let stdout_activity = Arc::clone(&activity);
    let stdout_task = spawn_reader_task("ytdlp-stdout".to_owned(), move || {
        read_stdout_capped(stdout, &stdout_activity, started)
    })
    .map_err(Error::Io)?;

    let stderr = take_pipe(child.stderr.take(), "stderr")?;
    let stderr_task = spawn_reader_task("ytdlp-stderr".to_owned(), move || {
        Ok(read_stderr(stderr, stderr_mode, &activity, started))
    })
    .map_err(Error::Io)?;

    Ok(ReaderHandles {
        stdout: stdout_task,
        stderr: stderr_task,
    })
}

fn take_pipe<T>(pipe: Option<T>, name: &str) -> Result<T> {
    pipe.ok_or_else(|| Error::Io(io::Error::other(format!("{name} was piped but missing"))))
}

fn read_stdout_capped(
    mut stdout: ChildStdout,
    activity: &AtomicU64,
    started: Instant,
) -> io::Result<Vec<u8>> {
    let mut captured = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => {
                touch_activity(activity, started);
                if captured.len() + read > MAX_CAPTURED_STDOUT {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("yt-dlp stdout exceeded {MAX_CAPTURED_STDOUT} bytes"),
                    ));
                }
                captured.extend_from_slice(&buf[..read]);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(captured)
}

fn read_stderr(
    mut stderr: ChildStderr,
    mode: StderrMode,
    activity: &AtomicU64,
    started: Instant,
) -> (Vec<u8>, Option<String>) {
    match mode {
        StderrMode::Capture => {
            let mut sink = io::sink();
            drain_stderr(&mut stderr, &mut sink, activity, started)
        }
        StderrMode::Forward => {
            let mut sink = ForwardStderr;
            drain_stderr(&mut stderr, &mut sink, activity, started)
        }
    }
}

struct ForwardStderr;

impl Write for ForwardStderr {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let stderr = io::stderr();
        let mut lock = stderr.lock();
        lock.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        let stderr = io::stderr();
        let mut lock = stderr.lock();
        lock.flush()
    }
}

fn drain_stderr(
    stderr: &mut ChildStderr,
    sink: &mut impl Write,
    activity: &AtomicU64,
    started: Instant,
) -> (Vec<u8>, Option<String>) {
    let mut pump = StderrPump::default();
    let mut buf = [0u8; 8192];
    loop {
        match stderr.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => {
                touch_activity(activity, started);
                pump.feed(&buf[..read], sink);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    pump.finish(sink)
}

fn wait_expired(policy: WaitPolicy, started: Instant, activity: &AtomicU64) -> bool {
    match policy {
        WaitPolicy::Deadline(limit) => deadline_expired(started, limit),
        WaitPolicy::Inactivity(limit) => inactivity_expired(started, activity, limit),
    }
}

fn timeout_error(policy: WaitPolicy) -> io::Error {
    let message = match policy {
        WaitPolicy::Deadline(limit) => format!("yt-dlp timed out after {limit:?}"),
        WaitPolicy::Inactivity(limit) => format!("yt-dlp stalled: no output for {limit:?}"),
    };
    io::Error::new(io::ErrorKind::TimedOut, message)
}

#[cfg(test)]
pub(super) fn join_reader<T>(
    handle: JoinHandle<()>,
    result: Option<io::Result<T>>,
    receiver: &Receiver<io::Result<T>>,
    name: &str,
) -> Result<T> {
    let label = format!("yt-dlp {name}");
    join_reader_parts(handle, receiver, result, &label).map_err(Error::Io)
}
