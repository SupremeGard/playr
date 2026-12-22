use std::io::{self, Read, Write};
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::error::{Error, Result};
use crate::subprocess::{
    POLL_INTERVAL, deadline_expired, inactivity_expired, stop_child, touch_activity,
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
    stdout_rx: Receiver<io::Result<Vec<u8>>>,
    stderr_rx: Receiver<io::Result<(Vec<u8>, Option<String>)>>,
    stdout_handle: JoinHandle<()>,
    stderr_handle: JoinHandle<()>,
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
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command.spawn()?;
    run_spawned(child, policy, stderr_mode)
}

pub(super) fn run_spawned(
    mut child: Child,
    policy: WaitPolicy,
    stderr_mode: StderrMode,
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

    let mut stdout_result: Option<io::Result<Vec<u8>>> = None;
    let mut stderr_result: Option<io::Result<(Vec<u8>, Option<String>)>> = None;
    let mut status: Option<ExitStatus> = None;
    let mut timed_out = false;
    let mut wait_error: Option<io::Error> = None;

    loop {
        poll_result(&readers.stdout_rx, &mut stdout_result, "stdout");
        poll_result(&readers.stderr_rx, &mut stderr_result, "stderr");

        if status.is_none() {
            match child.try_wait() {
                Ok(Some(exited)) => status = Some(exited),
                Ok(None) => {}
                Err(error) => {
                    wait_error = Some(error);
                    break;
                }
            }
        }

        let reader_failed =
            matches!(&stdout_result, Some(Err(_))) || matches!(&stderr_result, Some(Err(_)));
        let finished = status.is_some() && stdout_result.is_some() && stderr_result.is_some();
        if finished || reader_failed {
            break;
        }
        if wait_expired(policy, started, &activity) {
            timed_out = true;
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }

    let reader_failed =
        matches!(&stdout_result, Some(Err(_))) || matches!(&stderr_result, Some(Err(_)));
    if wait_error.is_some() || timed_out || reader_failed {
        stop_child(&mut child, status);
        drop(readers);
        if let Some(error) = wait_error {
            return Err(Error::Io(error));
        }
        if timed_out {
            return Err(timeout_error(policy));
        }
        if let Some(Err(error)) = stdout_result {
            return Err(Error::Io(error));
        }
        if let Some(Err(error)) = stderr_result {
            return Err(Error::Io(error));
        }
        return Err(Error::Io(io::Error::other("yt-dlp reader stopped")));
    }

    let stdout = join_reader(
        readers.stdout_handle,
        stdout_result,
        &readers.stdout_rx,
        "stdout",
    );
    let stderr = join_reader(
        readers.stderr_handle,
        stderr_result,
        &readers.stderr_rx,
        "stderr",
    );
    let stdout = stdout?;
    let (stderr, _outdated_segment) = stderr?;
    let status = match status {
        Some(status) => status,
        None => child.wait()?,
    };
    Ok(ProcessOutput {
        status,
        stdout,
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
    let (stdout_tx, stdout_rx) = mpsc::channel();
    let stdout_activity = Arc::clone(&activity);
    let stdout_handle = std::thread::Builder::new()
        .name("ytdlp-stdout".into())
        .spawn(move || {
            let result = read_stdout_capped(stdout, &stdout_activity, started);
            let _ = stdout_tx.send(result);
        })
        .map_err(Error::Io)?;

    let stderr = take_pipe(child.stderr.take(), "stderr")?;

    let (stderr_tx, stderr_rx) = mpsc::channel();
    let stderr_handle = std::thread::Builder::new()
        .name("ytdlp-stderr".into())
        .spawn(move || {
            let result = read_stderr(stderr, stderr_mode, &activity, started);
            let _ = stderr_tx.send(Ok(result));
        })
        .map_err(Error::Io)?;

    Ok(ReaderHandles {
        stdout_rx,
        stderr_rx,
        stdout_handle,
        stderr_handle,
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

fn poll_result<T>(
    receiver: &Receiver<io::Result<T>>,
    slot: &mut Option<io::Result<T>>,
    name: &str,
) {
    if slot.is_some() {
        return;
    }
    match receiver.try_recv() {
        Ok(result) => *slot = Some(result),
        Err(TryRecvError::Empty) => {}
        Err(TryRecvError::Disconnected) => {
            *slot = Some(Err(io::Error::other(format!(
                "yt-dlp {name} reader stopped"
            ))));
        }
    }
}

fn wait_expired(policy: WaitPolicy, started: Instant, activity: &AtomicU64) -> bool {
    match policy {
        WaitPolicy::Deadline(limit) => deadline_expired(started, limit),
        WaitPolicy::Inactivity(limit) => inactivity_expired(started, activity, limit),
    }
}

fn timeout_error(policy: WaitPolicy) -> Error {
    let message = match policy {
        WaitPolicy::Deadline(limit) => format!("yt-dlp timed out after {limit:?}"),
        WaitPolicy::Inactivity(limit) => format!("yt-dlp stalled: no output for {limit:?}"),
    };
    Error::Io(io::Error::new(io::ErrorKind::TimedOut, message))
}

pub(super) fn join_reader<T>(
    handle: JoinHandle<()>,
    result: Option<io::Result<T>>,
    receiver: &Receiver<io::Result<T>>,
    name: &str,
) -> Result<T> {
    if handle.join().is_err() {
        return Err(Error::Io(io::Error::other(format!(
            "yt-dlp {name} reader panicked"
        ))));
    }
    let result = result.or_else(|| receiver.try_recv().ok());
    match result {
        Some(Ok(value)) => Ok(value),
        Some(Err(error)) => Err(Error::Io(error)),
        None => Err(Error::Io(io::Error::other(format!(
            "yt-dlp {name} capture missing"
        )))),
    }
}
