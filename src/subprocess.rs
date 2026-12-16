//! Bounded subprocess execution shared by external tool call sites.
//!
//! Every child here has stdout/stderr drained concurrently on reader
//! threads, retains only a caller-chosen head or tail bound, and is
//! killed and waited on when its deadline or inactivity bound expires.
//! Callers map the returned [`io::Error`] (including
//! [`io::ErrorKind::TimedOut`]) into their own domain errors.

use std::io::{self, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Polling interval while waiting on a child and its output readers.
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// How much of one child stream to retain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Capture {
    /// Connect the stream to the null device; nothing is read or retained.
    Discard,
    /// Retain at most the first N bytes and drain the rest.
    Head(usize),
    /// Retain at most the last N bytes and drain the rest.
    Tail(usize),
}

/// How a child's lifetime is bounded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WaitPolicy {
    /// Hard wall-clock deadline from spawn.
    Deadline(Duration),
    /// Maximum silence between output bytes on either stream.
    #[cfg_attr(
        not(any(test, feature = "vistora")),
        expect(
            dead_code,
            reason = "inactivity bounds are only used by feature-gated Vistora remuxing and tests"
        )
    )]
    Inactivity(Duration),
}

/// Capture and lifetime bounds for one child run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Bounds {
    /// Lifetime bound.
    pub(crate) wait: WaitPolicy,
    /// Stdout capture bound.
    pub(crate) stdout: Capture,
    /// Stderr capture bound.
    pub(crate) stderr: Capture,
}

impl Bounds {
    /// Hard deadline from spawn with the given stream capture bounds.
    #[must_use]
    pub(crate) const fn deadline(timeout: Duration, stdout: Capture, stderr: Capture) -> Self {
        Self {
            wait: WaitPolicy::Deadline(timeout),
            stdout,
            stderr,
        }
    }

    /// Inactivity bound with the given stream capture bounds.
    #[must_use]
    #[cfg_attr(
        not(any(test, feature = "vistora")),
        expect(
            dead_code,
            reason = "inactivity bounds are only used by feature-gated Vistora remuxing and tests"
        )
    )]
    pub(crate) const fn inactivity(timeout: Duration, stdout: Capture, stderr: Capture) -> Self {
        Self {
            wait: WaitPolicy::Inactivity(timeout),
            stdout,
            stderr,
        }
    }
}

/// Exit status and bounded stream captures from [`run`].
#[derive(Debug)]
pub(crate) struct Output {
    /// Child exit status.
    pub(crate) status: ExitStatus,
    /// Captured stdout, bounded by [`Bounds::stdout`].
    pub(crate) stdout: Vec<u8>,
    /// Captured stderr, bounded by [`Bounds::stderr`].
    pub(crate) stderr: Vec<u8>,
}

/// Last `max_chars` characters of a bounded output capture, decoded lossily.
#[must_use]
pub(crate) fn tail_chars(bytes: &[u8], max_chars: usize) -> String {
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

/// Run `command` with piped streams, bounded capture, and a timeout policy.
///
/// On expiry or reader failure the child is killed and waited on, reader
/// threads are joined, and a typed error is returned (timeouts use
/// [`io::ErrorKind::TimedOut`]).
///
/// # Errors
///
/// Returns the spawn, wait, or reader error, or a `TimedOut` error when the
/// configured deadline or inactivity bound expires.
pub(crate) fn run(command: &mut Command, bounds: Bounds) -> io::Result<Output> {
    let program = command.get_program().to_string_lossy().into_owned();
    command
        .stdout(stream_stdio(bounds.stdout))
        .stderr(stream_stdio(bounds.stderr));
    let mut child = command.spawn()?;
    let started = Instant::now();
    let activity = Arc::new(AtomicU64::new(0));
    let (stdout_thread, stderr_thread) =
        match spawn_readers(&mut child, bounds, started, Arc::clone(&activity)) {
            Ok(readers) => readers,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };

    let mut stdout_result = stdout_thread.is_none().then(|| Ok(Vec::new()));
    let mut stderr_result = stderr_thread.is_none().then(|| Ok(Vec::new()));
    let mut status: Option<ExitStatus> = None;
    let mut timed_out = false;

    loop {
        poll_reader(stdout_thread.as_ref(), &mut stdout_result);
        poll_reader(stderr_thread.as_ref(), &mut stderr_result);
        if status.is_none() {
            status = child.try_wait()?;
        }
        let reader_failed =
            matches!(&stdout_result, Some(Err(_))) || matches!(&stderr_result, Some(Err(_)));
        let finished = status.is_some() && stdout_result.is_some() && stderr_result.is_some();
        if finished || reader_failed {
            break;
        }
        if status.is_none() && wait_expired(bounds.wait, started, &activity) {
            timed_out = true;
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }

    if timed_out || matches!(&stdout_result, Some(Err(_))) || matches!(&stderr_result, Some(Err(_)))
    {
        let _ = child.kill();
        if status.is_none() {
            status = child.wait().ok();
        }
    }

    let stdout = join_reader(stdout_thread, stdout_result, "stdout");
    let stderr = join_reader(stderr_thread, stderr_result, "stderr");
    if timed_out {
        return Err(timeout_error(&program, bounds.wait));
    }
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
        Capture::Head(_) | Capture::Tail(_) => Stdio::piped(),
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
    match spawn_reader(
        child.stderr.take(),
        bounds.stderr,
        "stderr",
        activity,
        started,
    ) {
        Ok(stderr_thread) => Ok((stdout_thread, stderr_thread)),
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(thread) = stdout_thread {
                let _ = thread.handle.join();
            }
            Err(error)
        }
    }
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
        Capture::Head(limit) | Capture::Tail(limit) => limit,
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

fn touch_activity(activity: &AtomicU64, started: Instant) {
    let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    activity.store(millis, Ordering::Relaxed);
}

fn wait_expired(policy: WaitPolicy, started: Instant, activity: &AtomicU64) -> bool {
    let now = started.elapsed();
    match policy {
        WaitPolicy::Deadline(limit) => now >= limit,
        WaitPolicy::Inactivity(limit) => {
            let now_millis = u64::try_from(now.as_millis()).unwrap_or(u64::MAX);
            let last_millis = activity.load(Ordering::Relaxed);
            Duration::from_millis(now_millis.saturating_sub(last_millis)) >= limit
        }
    }
}

fn timeout_error(program: &str, policy: WaitPolicy) -> io::Error {
    let message = match policy {
        WaitPolicy::Deadline(limit) => format!("{program} timed out after {limit:?}"),
        WaitPolicy::Inactivity(limit) => format!("{program} stalled: no output for {limit:?}"),
    };
    io::Error::new(io::ErrorKind::TimedOut, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_chars_keeps_the_requested_last_characters() {
        assert_eq!(tail_chars(b"hello", 5), "hello");
        assert_eq!(tail_chars(b"hello", 3), "llo");
        assert_eq!(tail_chars("a\u{e9}\u{1f600}z".as_bytes(), 2), "\u{1f600}z");
        assert_eq!(tail_chars(b"", 3), "");
    }

    #[cfg(unix)]
    fn fake_script(label: &str, body: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join(format!("fake-{label}"));
        std::fs::write(&bin, format!("#!/bin/sh\n{body}")).expect("write fake script");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))
            .expect("chmod fake script");
        (dir, bin)
    }

    #[cfg(unix)]
    #[test]
    fn deadline_kills_and_reaps_a_hung_child() {
        let (_dir, bin) = fake_script("hung-deadline", "exec sleep 10\n");
        let mut command = Command::new(&bin);
        let started = Instant::now();
        let error = run(
            &mut command,
            Bounds::deadline(
                Duration::from_millis(150),
                Capture::Head(1024),
                Capture::Tail(1024),
            ),
        )
        .expect_err("hung child must time out");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
        assert!(error.to_string().contains("timed out"), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "timeout took {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn inactivity_kills_a_silent_child() {
        let (_dir, bin) = fake_script("silent", "printf 'start\\n'\nexec sleep 10\n");
        let mut command = Command::new(&bin);
        let started = Instant::now();
        let error = run(
            &mut command,
            Bounds::inactivity(
                Duration::from_millis(150),
                Capture::Head(1024),
                Capture::Head(1024),
            ),
        )
        .expect_err("silent child must stall out");
        assert_eq!(error.kind(), io::ErrorKind::TimedOut, "{error}");
        assert!(error.to_string().contains("stalled"), "{error}");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "inactivity timeout took {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn inactivity_allows_a_child_that_keeps_writing() {
        let body = r#"
i=0
while [ "$i" -lt 20 ]; do
    printf 'tick\n'
    i=$((i + 1))
    sleep 0.05
done
"#;
        let (_dir, bin) = fake_script("active", body);
        let mut command = Command::new(&bin);
        let output = run(
            &mut command,
            Bounds::inactivity(
                Duration::from_millis(300),
                Capture::Head(1024),
                Capture::Discard,
            ),
        )
        .expect("actively writing child must not time out");
        assert!(output.status.success(), "{}", output.status);
        assert!(String::from_utf8_lossy(&output.stdout).contains("tick"));
    }

    #[cfg(unix)]
    #[test]
    fn captures_are_bounded_and_tail_keeps_the_last_bytes() {
        let body = r#"
i=0
while [ "$i" -lt 2000 ]; do
    printf '0123456789'
    printf 'abcdefghij' >&2
    i=$((i + 1))
done
printf 'TAIL-END'
printf 'ERR-END' >&2
"#;
        let (_dir, bin) = fake_script("bounded", body);
        let mut command = Command::new(&bin);
        let output = run(
            &mut command,
            Bounds::deadline(Duration::from_secs(5), Capture::Head(64), Capture::Tail(32)),
        )
        .expect("bounded output run");
        assert!(output.status.success());
        let expected_head = b"0123456789".repeat(7)[..64].to_vec();
        assert_eq!(output.stdout, expected_head);
        assert_eq!(output.stderr.len(), 32);
        assert!(
            output.stderr.ends_with(b"ERR-END"),
            "{:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[cfg(unix)]
    #[test]
    fn nonzero_exit_returns_status_and_bounded_output() {
        let (_dir, bin) = fake_script("nonzero", "printf 'line one\\nline two\\n' >&2\nexit 3\n");
        let mut command = Command::new(&bin);
        let output = run(
            &mut command,
            Bounds::deadline(Duration::from_secs(5), Capture::Discard, Capture::Head(7)),
        )
        .expect("failing child still runs to completion");
        assert!(!output.status.success());
        assert_eq!(output.stderr, b"line on");
        assert_eq!(output.stdout.len(), 0);
    }
}
