use std::io::{self, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// How a subprocess stream is captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capture {
    /// Discard the stream.
    Discard,
    /// Keep the first `usize` bytes.
    Head(usize),
    /// Keep the last `usize` bytes.
    #[cfg(any(feature = "frontend-api", test))]
    Tail(usize),
}

/// Timeout policy for a subprocess run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitPolicy {
    /// Stop after the given total duration.
    Deadline(Duration),
    /// Stop after the given duration without output.
    #[cfg(any(feature = "frontend-api", test))]
    Inactivity(Duration),
}

/// Capture and timeout settings for a subprocess run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// Wait timeout policy.
    pub wait: WaitPolicy,
    pub(crate) stdout: Capture,
    pub(crate) stderr: Capture,
}

impl Bounds {
    /// Bounds with a fixed total timeout.
    #[must_use]
    pub const fn deadline(timeout: Duration, stdout: Capture, stderr: Capture) -> Self {
        Self {
            wait: WaitPolicy::Deadline(timeout),
            stdout,
            stderr,
        }
    }

    /// Bounds with an inactivity timeout.
    #[must_use]
    #[cfg(any(feature = "frontend-api", test))]
    pub const fn inactivity(timeout: Duration, stdout: Capture, stderr: Capture) -> Self {
        Self {
            wait: WaitPolicy::Inactivity(timeout),
            stdout,
            stderr,
        }
    }
}

/// Captured result of a subprocess run.
#[derive(Debug)]
pub struct Output {
    /// Process exit status.
    pub status: ExitStatus,
    /// Captured standard output bytes.
    pub stdout: Vec<u8>,
    /// Captured standard error bytes.
    pub stderr: Vec<u8>,
}

/// Return the trailing `max_chars` characters of a byte slice lossily.
#[cfg(any(feature = "frontend-api", test))]
#[must_use]
pub fn tail_chars(bytes: &[u8], max_chars: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let count = text.chars().count();
    if count <= max_chars {
        return text.into_owned();
    }
    text.chars().skip(count - max_chars).collect()
}

struct CaptureThread {
    handle: JoinHandle<()>,
    receiver: Receiver<io::Result<Vec<u8>>>,
}

/// Run `command` under `bounds` and return its captured output.
///
/// # Errors
///
/// Returns an I/O error when spawning, reading, or waiting fails, or when
/// the timeout or cancellation stops the process.
pub fn run(command: &mut Command, bounds: Bounds) -> io::Result<Output> {
    run_with_cancel(command, bounds, || false)
}

/// Run `command` under `bounds` with a cancellation predicate.
///
/// # Errors
///
/// Returns an I/O error when spawning, reading, or waiting fails, or when
/// the timeout or cancellation stops the process.
pub fn run_with_cancel(
    command: &mut Command,
    bounds: Bounds,
    is_cancelled: impl Fn() -> bool,
) -> io::Result<Output> {
    let program = command.get_program().to_string_lossy().into_owned();
    command
        .stdout(stream_stdio(bounds.stdout))
        .stderr(stream_stdio(bounds.stderr));
    let child = command.spawn()?;
    run_spawned(child, &program, bounds, is_cancelled)
}

fn run_spawned(
    mut child: Child,
    program: &str,
    bounds: Bounds,
    is_cancelled: impl Fn() -> bool,
) -> io::Result<Output> {
    let started = Instant::now();
    let activity = Arc::new(AtomicU64::new(0));
    let (stdout_thread, stderr_thread) =
        match spawn_readers(&mut child, bounds, started, Arc::clone(&activity)) {
            Ok(readers) => readers,
            Err(error) => {
                stop_child(&mut child, None);
                return Err(error);
            }
        };

    let mut stdout_result = stdout_thread.is_none().then(|| Ok(Vec::new()));
    let mut stderr_result = stderr_thread.is_none().then(|| Ok(Vec::new()));
    let mut status: Option<ExitStatus> = None;
    let mut timed_out = false;
    let mut cancelled = false;
    let mut wait_error: Option<io::Error> = None;

    loop {
        poll_reader(stdout_thread.as_ref(), &mut stdout_result);
        poll_reader(stderr_thread.as_ref(), &mut stderr_result);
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
        if is_cancelled() {
            cancelled = true;
            break;
        }
        if wait_expired(bounds.wait, started, &activity) {
            timed_out = true;
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }

    let reader_failed =
        matches!(&stdout_result, Some(Err(_))) || matches!(&stderr_result, Some(Err(_)));
    if wait_error.is_some() || cancelled || timed_out || reader_failed {
        stop_child(&mut child, status);
        drop(stdout_thread);
        drop(stderr_thread);
        if let Some(error) = wait_error {
            return Err(error);
        }
        if cancelled {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                format!("{program} cancelled"),
            ));
        }
        if timed_out {
            return Err(timeout_error(program, bounds.wait));
        }
        if let Some(Err(error)) = stdout_result {
            return Err(error);
        }
        if let Some(Err(error)) = stderr_result {
            return Err(error);
        }
        return Err(io::Error::other("subprocess reader stopped"));
    }

    let stdout = join_reader(stdout_thread, stdout_result, "stdout");
    let stderr = join_reader(stderr_thread, stderr_result, "stderr");
    let stdout = stdout?;
    let stderr = stderr?;
    let status = match status {
        Some(status) => status,
        None => child.wait()?,
    };
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn stream_stdio(capture: Capture) -> Stdio {
    match capture {
        Capture::Discard => Stdio::null(),
        Capture::Head(_) => Stdio::piped(),
        #[cfg(any(feature = "frontend-api", test))]
        Capture::Tail(_) => Stdio::piped(),
    }
}

fn spawn_readers(
    child: &mut Child,
    bounds: Bounds,
    started: Instant,
    activity: Arc<AtomicU64>,
) -> io::Result<(Option<CaptureThread>, Option<CaptureThread>)> {
    let stdout_thread = spawn_reader(
        child.stdout.take(),
        bounds.stdout,
        "stdout",
        Arc::clone(&activity),
        started,
    )?;
    let stderr_thread = spawn_reader(
        child.stderr.take(),
        bounds.stderr,
        "stderr",
        activity,
        started,
    )?;
    Ok((stdout_thread, stderr_thread))
}

fn spawn_reader<P>(
    pipe: Option<P>,
    capture: Capture,
    name: &'static str,
    activity: Arc<AtomicU64>,
    started: Instant,
) -> io::Result<Option<CaptureThread>>
where
    P: Read + Send + 'static,
{
    if matches!(capture, Capture::Discard) {
        return Ok(None);
    }
    let Some(pipe) = pipe else {
        return Err(io::Error::other(format!("{name} was piped but missing")));
    };
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::Builder::new()
        .name(format!("{name}-reader"))
        .spawn(move || {
            let result = read_captured(pipe, capture, &activity, started);
            let _ = sender.send(result);
        })?;
    Ok(Some(CaptureThread { handle, receiver }))
}

fn read_captured(
    mut pipe: impl Read,
    capture: Capture,
    activity: &AtomicU64,
    started: Instant,
) -> io::Result<Vec<u8>> {
    let limit = match capture {
        Capture::Discard => 0,
        Capture::Head(limit) => limit,
        #[cfg(any(feature = "frontend-api", test))]
        Capture::Tail(limit) => limit,
    };
    let mut captured = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match pipe.read(&mut buf) {
            Ok(0) => break,
            Ok(read) => {
                touch_activity(activity, started);
                let chunk = &buf[..read];
                match capture {
                    Capture::Discard => {}
                    Capture::Head(_) => {
                        if captured.len() < limit {
                            let take = (limit - captured.len()).min(chunk.len());
                            captured.extend_from_slice(&chunk[..take]);
                        }
                    }
                    #[cfg(any(feature = "frontend-api", test))]
                    Capture::Tail(_) => {
                        captured.extend_from_slice(chunk);
                        if captured.len() > limit {
                            let excess = captured.len() - limit;
                            captured.drain(..excess);
                        }
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(captured)
}

fn poll_reader(thread: Option<&CaptureThread>, slot: &mut Option<io::Result<Vec<u8>>>) {
    if slot.is_some() {
        return;
    }
    let Some(thread) = thread else {
        *slot = Some(Ok(Vec::new()));
        return;
    };
    match thread.receiver.try_recv() {
        Ok(result) => *slot = Some(result),
        Err(TryRecvError::Empty) => {}
        Err(TryRecvError::Disconnected) => {
            *slot = Some(Err(io::Error::other("subprocess reader stopped")));
        }
    }
}

fn join_reader(
    thread: Option<CaptureThread>,
    mut result: Option<io::Result<Vec<u8>>>,
    name: &str,
) -> io::Result<Vec<u8>> {
    let Some(CaptureThread { handle, receiver }) = thread else {
        return result.unwrap_or_else(|| Ok(Vec::new()));
    };
    if handle.join().is_err() {
        return Err(io::Error::other(format!("{name} reader panicked")));
    }
    result = result.or_else(|| receiver.try_recv().ok());
    result.unwrap_or_else(|| Err(io::Error::other(format!("{name} capture missing"))))
}

pub(crate) fn touch_activity(activity: &AtomicU64, started: Instant) {
    let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    activity.store(millis, Ordering::Relaxed);
}

pub(crate) fn deadline_expired(started: Instant, limit: Duration) -> bool {
    started.elapsed() >= limit
}

pub(crate) fn inactivity_expired(started: Instant, activity: &AtomicU64, limit: Duration) -> bool {
    let now_millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let last_millis = activity.load(Ordering::Relaxed);
    Duration::from_millis(now_millis.saturating_sub(last_millis)) >= limit
}

pub(crate) fn stop_child(child: &mut Child, status: Option<ExitStatus>) {
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn wait_expired(policy: WaitPolicy, started: Instant, activity: &AtomicU64) -> bool {
    #[cfg(not(any(feature = "frontend-api", test)))]
    let _ = activity;
    match policy {
        WaitPolicy::Deadline(limit) => deadline_expired(started, limit),
        #[cfg(any(feature = "frontend-api", test))]
        WaitPolicy::Inactivity(limit) => inactivity_expired(started, activity, limit),
    }
}

fn timeout_error(program: &str, policy: WaitPolicy) -> io::Error {
    let message = match policy {
        WaitPolicy::Deadline(limit) => format!("{program} timed out after {limit:?}"),
        #[cfg(any(feature = "frontend-api", test))]
        WaitPolicy::Inactivity(limit) => format!("{program} stalled: no output for {limit:?}"),
    };
    io::Error::new(io::ErrorKind::TimedOut, message)
}

#[cfg(test)]
mod tests;
