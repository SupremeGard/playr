mod runner;

use std::io::{self, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[cfg(test)]
pub(crate) use runner::join_reader_parts;
pub(crate) use runner::{
    ReaderTask, RunnerLabels, RunnerOptions, StreamLabels, collect_output, spawn_reader_task,
};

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

struct SpawnedReaders {
    stdout: Option<ReaderTask<Vec<u8>>>,
    stderr: Option<ReaderTask<Vec<u8>>>,
}

fn run_spawned(
    mut child: Child,
    program: &str,
    bounds: Bounds,
    is_cancelled: impl Fn() -> bool,
) -> io::Result<Output> {
    let started = Instant::now();
    let activity = Arc::new(AtomicU64::new(0));
    let SpawnedReaders { stdout, stderr } =
        match spawn_readers(&mut child, bounds, started, Arc::clone(&activity)) {
            Ok(readers) => readers,
            Err(error) => {
                stop_child(&mut child, None);
                return Err(error);
            }
        };
    let collected = collect_output(
        child,
        stdout,
        stderr,
        RunnerOptions {
            started,
            activity,
            cancellation: || {
                is_cancelled().then(|| {
                    io::Error::new(io::ErrorKind::Interrupted, format!("{program} cancelled"))
                })
            },
            wait_expired: |run_started: Instant, run_activity: &AtomicU64| {
                wait_expired(bounds.wait, run_started, run_activity)
            },
            timeout_error: || timeout_error(program, bounds.wait),
            labels: RunnerLabels {
                stdout: StreamLabels {
                    stopped: "subprocess reader stopped",
                    join: "stdout",
                },
                stderr: StreamLabels {
                    stopped: "subprocess reader stopped",
                    join: "stderr",
                },
                fallback: "subprocess reader stopped",
            },
        },
    )?;
    Ok(Output {
        status: collected.status,
        stdout: collected.stdout,
        stderr: collected.stderr,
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
) -> io::Result<SpawnedReaders> {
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
    Ok(SpawnedReaders {
        stdout: stdout_thread,
        stderr: stderr_thread,
    })
}

fn spawn_reader<P>(
    pipe: Option<P>,
    capture: Capture,
    name: &'static str,
    activity: Arc<AtomicU64>,
    started: Instant,
) -> io::Result<Option<ReaderTask<Vec<u8>>>>
where
    P: Read + Send + 'static,
{
    if matches!(capture, Capture::Discard) {
        return Ok(None);
    }
    let Some(pipe) = pipe else {
        return Err(io::Error::other(format!("{name} was piped but missing")));
    };
    let task = spawn_reader_task(format!("{name}-reader"), move || {
        read_captured(pipe, capture, &activity, started)
    })?;
    Ok(Some(task))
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
