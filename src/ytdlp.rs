//! Subprocess wrapper around `yt-dlp`.
//!
//! Everything here is thin on purpose: the wrapper decides *which* yt-dlp
//! invocation to run and turns its output into typed results, while the
//! orchestration in [`crate::run`] decides what to do with them.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tracing::debug;

use crate::error::{Error, Result};
use crate::media::FormatSpec;
use crate::util::{command_exists, describe, error_line, is_unsupported};

/// A resolved target: either one URL a player can open, or a stream that needs
/// video and audio merged first.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum Probe {
    /// A single progressive URL.
    Single(String),
    /// Only separate video and audio exist; download and mux. Carries
    /// every probed URL (untrusted text: gate, never re-pass as argv).
    Merge(Vec<String>),
}

/// Parse `yt-dlp -g` stdout into probed URLs: one trimmed, non-empty
/// URL per line, in order. Pure so the probe contract is testable
/// without spawning the subprocess.
#[must_use]
pub(crate) fn parse_probe_urls(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

/// Hard deadline for pre-playback calls (`-g` probe, `-F` listing): a
/// stalled extractor/network must not block a worker forever.
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(60);

/// Streaming downloads may run for hours, so they are bounded by
/// inactivity: if yt-dlp emits no stdout or stderr bytes for this long,
/// the child is considered stalled and killed.
const STREAM_INACTIVITY_TIMEOUT: Duration = Duration::from_secs(120);

/// Maximum stdout accepted from a child (`--print` results are tiny; a
/// format listing is capped rather than buffering without bound).
const MAX_CAPTURED_STDOUT: usize = 1024 * 1024;

/// Polling interval while waiting on a child and its output readers.
const CHILD_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Configurable process deadlines, overridden in tests with short bounds.
#[derive(Debug, Clone, Copy)]
struct YtDlpLimits {
    capture: Duration,
    stream_inactivity: Duration,
}

impl Default for YtDlpLimits {
    fn default() -> Self {
        Self {
            capture: CAPTURE_TIMEOUT,
            stream_inactivity: STREAM_INACTIVITY_TIMEOUT,
        }
    }
}

/// The `yt-dlp` executable.
#[derive(Debug, Clone)]
pub(crate) struct YtDlp {
    bin: String,
    args: Vec<String>,
    limits: YtDlpLimits,
}

impl YtDlp {
    /// Wrap the given executable name or path, with optional extra arguments
    /// appended to every invocation (cookies, proxy, impersonation, …).
    #[must_use]
    pub(crate) fn new(bin: impl Into<String>, args: Vec<String>) -> Self {
        Self::with_args(bin, args)
    }

    /// Like [`YtDlp::new`], but accepts any iterable of arguments, so callers
    /// need not clone into a `Vec` first.
    #[must_use]
    pub(crate) fn with_args(
        bin: impl Into<String>,
        args: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            bin: bin.into(),
            args: args.into_iter().collect(),
            limits: YtDlpLimits::default(),
        }
    }

    /// Override the process deadlines for tests, so timeout paths can be
    /// exercised in milliseconds instead of waiting for production bounds.
    #[cfg(test)]
    const fn with_limits(mut self, capture: Duration, stream_inactivity: Duration) -> Self {
        self.limits = YtDlpLimits {
            capture,
            stream_inactivity,
        };
        self
    }

    /// Executable name or path, for messages and provisioning decisions.
    #[must_use]
    pub(crate) fn bin(&self) -> &str {
        &self.bin
    }

    /// A copy of this wrapper running a different executable (the
    /// auto-heal swap: a freshly provisioned binary replaces the
    /// missing/outdated one without rebuilding the extra arguments).
    #[must_use]
    pub(crate) fn with_bin(&self, bin: impl Into<String>) -> Self {
        Self {
            bin: bin.into(),
            args: self.args.clone(),
            limits: self.limits,
        }
    }

    /// Fail early with a helpful message when yt-dlp is not on `PATH`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::YtDlpMissing`] when the executable is not resolvable.
    pub(crate) fn ensure_installed(&self) -> Result<()> {
        if command_exists(&self.bin) {
            Ok(())
        } else {
            Err(Error::YtDlpMissing)
        }
    }

    /// Ask yt-dlp for playable URLs without downloading anything.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unsupported`] when yt-dlp has no extractor for the
    /// target, [`Error::YtDlpFailed`] / [`Error::YtDlpNoUrl`] when the run fails otherwise or returns no
    /// URL, and [`Error::Io`] when the subprocess cannot be spawned,
    /// times out, or produces oversized output.
    pub(crate) fn probe(&self, target: &str, spec: &FormatSpec) -> Result<Probe> {
        self.probe_with_selector(target, &spec.probe())
    }

    /// Like [`YtDlp::probe`], but with an explicit format selector.
    ///
    /// Moderation pre-probes for `--pipe`/`--download` and for the
    /// merged-fetch retry use this with the `merge()` /
    /// `merge_unconstrained()` selectors, so the URLs they gate are
    /// the ones those paths will actually resolve — not the
    /// progressive-first selection [`YtDlp::probe`] makes.
    ///
    /// # Errors
    ///
    /// Same errors as [`YtDlp::probe`], plus [`Error::Io`] when the run
    /// exceeds its hard deadline or captured stdout exceeds the cap.
    pub(crate) fn probe_with_selector(&self, target: &str, selector: &str) -> Result<Probe> {
        let mut command = self.probe_command(target, selector);
        let output = run_child(
            &mut command,
            WaitPolicy::Deadline(self.limits.capture),
            StderrMode::Capture,
        )?;

        if !output.status.success() {
            return Err(Self::classify(
                target,
                &String::from_utf8_lossy(&output.stderr),
            ));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let urls = parse_probe_urls(&stdout);

        match urls.as_slice() {
            [] => Err(Error::YtDlpNoUrl),
            [single] => Ok(Probe::Single(single.clone())),
            _ => Ok(Probe::Merge(urls)),
        }
    }

    /// Download and mux video+audio into `dir`, returning the finished file.
    ///
    /// When a capped selection fails (sites sometimes refuse a specific
    /// rendition), retry once at best available quality rather than giving up.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unsupported`] when yt-dlp has no extractor,
    /// [`Error::MissingOutput`] when a run reports success but produces no
    /// file, [`Error::YtDlpFailed`] / [`Error::YtDlpDownloadFailed`] for other yt-dlp failures, and [`Error::Io`]
    /// when the subprocess cannot be spawned, stalls past the inactivity
    /// bound, or exceeds the stdout cap.
    pub(crate) fn fetch(&self, target: &str, spec: &FormatSpec, dir: &Path) -> Result<PathBuf> {
        let primary = spec.merge();
        match self.fetch_with(target, &primary, dir) {
            Ok(path) => Ok(path),
            Err(error @ Error::Unsupported { .. }) => Err(error),
            Err(error) if primary != spec.merge_unconstrained() => {
                debug!(%error, "capped selection failed; retrying at best quality");
                self.fetch_with(target, &spec.merge_unconstrained(), dir)
            }
            Err(error) => Err(error),
        }
    }

    /// Print yt-dlp's format list.
    ///
    /// Output is captured (not streamed straight through) so an
    /// outdated-extractor failure can be classified and healed by the
    /// caller; on success the captured stdout/stderr are replayed
    /// verbatim, and on a non-outdated failure the captured stderr is
    /// replayed before the generic error (the old inherited-stderr
    /// behaviour). `yt-dlp -F` output is text, so lossy replay is exact
    /// in practice; capture is bounded, so an oversized listing fails
    /// with a typed error instead of consuming unbounded memory.
    ///
    /// # Errors
    ///
    /// Returns [`Error::YtDlpFailed`] (detail: the outdated-extractor
    /// line) when the failure says the extractor is outdated,
    /// [`Error::YtDlpFormatsFailed`] for other non-zero exits, and
    /// [`Error::Io`] when the subprocess cannot be spawned, exceeds its
    /// hard deadline, or produces more stdout than the capture cap.
    pub(crate) fn formats(&self, target: &str) -> Result<()> {
        let mut command = self.formats_command(target);
        let output = run_child(
            &mut command,
            WaitPolicy::Deadline(self.limits.capture),
            StderrMode::Capture,
        )?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            // Preserve the outdated line as the detail (as `fetch_with`
            // does): `error_line` would keep the ERROR line and drop the
            // warning `run` matches on to heal-and-retry.
            if let Some(line) = outdated_line(&stderr) {
                return Err(Error::YtDlpFailed { detail: line });
            }
            if !stderr.is_empty() {
                eprint!("{stderr}");
            }
            return Err(Error::YtDlpFormatsFailed);
        }
        print!("{}", String::from_utf8_lossy(&output.stdout));
        if !stderr.is_empty() {
            eprint!("{stderr}");
        }
        Ok(())
    }

    /// Download to `dir` without playing, printing each finished path.
    ///
    /// yt-dlp's stderr (progress and warnings) is streamed to our own
    /// stderr live as it arrives — a long download no longer looks frozen
    /// until it finishes — except segments carrying an outdated-extractor
    /// marker, which are held back so a heal-and-retry by the caller does
    /// not flash the stale warning before the retry's own output. The
    /// full stderr is still captured for that classification.
    ///
    /// # Errors
    ///
    /// Returns [`Error::YtDlp`] when yt-dlp exits non-zero and [`Error::Io`]
    /// when the subprocess cannot be spawned, stalls past the inactivity
    /// bound, or exceeds the stdout cap.
    pub(crate) fn download(
        &self,
        target: &str,
        spec: &FormatSpec,
        dir: &Path,
        dry_run: bool,
    ) -> Result<()> {
        let selector = spec.merge();
        let mut command = self.download_command(target, &selector, dir);

        if dry_run {
            println!("{}", describe(&command));
            return Ok(());
        }

        // stderr streams live (see `run_streaming`); nothing is replayed
        // afterwards, so a failure must not print it a second time.
        let output = run_streaming(&mut command, self.limits.stream_inactivity)?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            // As in `fetch_with`: keep the outdated line itself as the
            // detail so the caller can match on it. The outdated segment
            // was held back during streaming, so a heal retry shows only
            // its own output.
            if let Some(line) = outdated_line(&stderr) {
                return Err(Error::YtDlpFailed { detail: line });
            }
            return Err(Error::YtDlpDownloadFailed);
        }

        for line in String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
        {
            println!("{line}");
        }
        Ok(())
    }

    /// Command that writes the muxed stream to stdout, for `--pipe`.
    #[must_use]
    pub(crate) fn stream_command(&self, target: &str, spec: &FormatSpec) -> Command {
        let selector = spec.merge();
        let mut command = self.command(&["-o", "-", "--no-warnings", "-f", &selector]);
        command.arg("--").arg(target);
        command
    }

    fn fetch_with(&self, target: &str, selector: &str, dir: &Path) -> Result<PathBuf> {
        let mut command = self.fetch_command(target, selector, dir);

        // stderr streams live (progress is visible while the merge
        // downloads) and is captured for the classification below.
        let output = run_streaming(&mut command, self.limits.stream_inactivity)?;
        if !output.status.success() {
            let report = String::from_utf8_lossy(&output.stderr);
            // Preserve the outdated-extractor warning as the detail:
            // `classify`/`error_line` would keep the ERROR line and drop
            // the warning, and `run` matches on this detail to retry
            // once with a freshly provisioned yt-dlp.
            if let Some(line) = outdated_line(&report) {
                return Err(Error::YtDlpFailed { detail: line });
            }
            return Err(Self::classify(target, &report));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let path = stdout
            .lines()
            .map(str::trim)
            .rfind(|line| !line.is_empty())
            .map(PathBuf::from)
            .ok_or(Error::MissingOutput)?;

        if !path.exists() {
            return Err(Error::MissingOutput);
        }
        Ok(path)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(&self.bin);
        command.args(args).args(&self.args);
        command
    }

    fn probe_command(&self, target: &str, selector: &str) -> Command {
        let mut command = self.command(&["-g", "--no-warnings", "-f", selector]);
        command.arg("--").arg(target);
        command
    }

    fn formats_command(&self, target: &str) -> Command {
        let mut command = self.command(&["-F"]);
        command.arg("--").arg(target);
        command
    }

    fn download_command(&self, target: &str, selector: &str, dir: &Path) -> Command {
        let template = dir.join("%(title)s [%(id)s].%(ext)s");
        let mut command = self.command(&["-f", selector, "-o"]);
        command
            .arg(&template)
            .args(["--print", "after_move:filepath"])
            .arg("--")
            .arg(target);
        command
    }

    fn fetch_command(&self, target: &str, selector: &str, dir: &Path) -> Command {
        let template = dir.join("media.%(ext)s");
        let mut command = self.command(&[
            "-f",
            selector,
            "--no-warnings",
            "--no-simulate",
            "--retries",
            "10",
            "--fragment-retries",
            "10",
            "-o",
        ]);
        command
            .arg(&template)
            .args(["--print", "after_move:filepath"])
            .arg("--")
            .arg(target);
        command
    }

    /// Map a failed run to the most specific error we can justify.
    fn classify(target: &str, report: &str) -> Error {
        if is_unsupported(report) {
            Error::Unsupported {
                target: target.to_string(),
                detail: error_line(report),
            }
        } else {
            Error::YtDlpFailed {
                detail: error_line(report),
            }
        }
    }
}

/// Whether a yt-dlp failure detail/report says the extractor is outdated
/// (upstream's `Please update` / `You are using an outdated version`
/// warnings). Case-insensitive substring match.
#[must_use]
pub(crate) fn is_outdated(text: &str) -> bool {
    outdated_line(text).is_some()
}

/// Output of a child run: status, captured stdout, and captured stderr
/// (bounded to its tail, including any segment held back from the live stream).
#[derive(Debug)]
struct ProcessOutput {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Bound on retained stderr capture: a long download's progress segments
/// would otherwise accumulate without limit just for classification,
/// which only ever needs the tail (the ERROR / outdated lines).
const MAX_CAPTURED_STDERR: usize = 256 * 1024;

/// How a child's lifetime is bounded.
#[derive(Debug, Clone, Copy)]
enum WaitPolicy {
    /// Hard deadline from spawn, for pre-playback calls.
    Deadline(Duration),
    /// Max silence between output bytes, so long active downloads survive.
    Inactivity(Duration),
}

/// Whether captured stderr should be forwarded to our stderr live.
#[derive(Debug, Clone, Copy)]
enum StderrMode {
    Capture,
    Forward,
}

struct ReaderHandles {
    stdout_rx: Receiver<io::Result<Vec<u8>>>,
    stderr_rx: Receiver<io::Result<(Vec<u8>, Option<String>)>>,
    stdout_handle: JoinHandle<()>,
    stderr_handle: JoinHandle<()>,
}

/// Run `command` with stdout and stderr piped: stdout is collected up to
/// [`MAX_CAPTURED_STDOUT`], while stderr is pumped segment-by-segment to
/// our own stderr (when `Forward`) and captured up to [`MAX_CAPTURED_STDERR`].
/// A stalled child is killed and reaped at the policy deadline; an
/// oversized stdout stream fails with a typed error after killing the child.
/// A segment carrying an outdated-extractor marker is captured but *not*
/// forwarded: the caller heals and retries, and the stale warning must not
/// appear before the retry's output.
///
/// # Errors
///
/// Returns [`Error::Io`] when the subprocess cannot be spawned or waited on,
/// times out, panics a reader, or exceeds the stdout cap.
fn run_streaming(command: &mut Command, inactivity: Duration) -> Result<ProcessOutput> {
    run_child(
        command,
        WaitPolicy::Inactivity(inactivity),
        StderrMode::Forward,
    )
}

/// Spawn `command` with piped streams and concurrently drain both, enforcing the deadline policy.
fn run_child(
    command: &mut Command,
    policy: WaitPolicy,
    stderr_mode: StderrMode,
) -> Result<ProcessOutput> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let started = Instant::now();
    let activity = Arc::new(AtomicU64::new(0));
    let readers = spawn_readers(&mut child, started, Arc::clone(&activity), stderr_mode)?;

    let mut stdout_result: Option<io::Result<Vec<u8>>> = None;
    let mut stderr_result: Option<io::Result<(Vec<u8>, Option<String>)>> = None;
    let mut status: Option<ExitStatus> = None;
    let mut timed_out = false;

    loop {
        poll_result(&readers.stdout_rx, &mut stdout_result, "stdout");
        poll_result(&readers.stderr_rx, &mut stderr_result, "stderr");

        if status.is_none() {
            status = child.try_wait()?;
        }

        let reader_failed =
            matches!(&stdout_result, Some(Err(_))) || matches!(&stderr_result, Some(Err(_)));
        let finished = status.is_some() && stdout_result.is_some() && stderr_result.is_some();
        if finished || reader_failed {
            break;
        }
        if status.is_none() && wait_expired(policy, started, &activity) {
            timed_out = true;
            break;
        }
        std::thread::sleep(CHILD_POLL_INTERVAL);
    }

    if timed_out || matches!(&stdout_result, Some(Err(_))) || matches!(&stderr_result, Some(Err(_)))
    {
        let _ = child.kill();
        if status.is_none() {
            status = child.wait().ok();
        }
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

    if timed_out {
        return Err(timeout_error(policy));
    }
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

/// Spawn the stdout and stderr reader threads, returning their handles and result channels.
fn spawn_readers(
    child: &mut Child,
    started: Instant,
    activity: Arc<AtomicU64>,
    stderr_mode: StderrMode,
) -> Result<ReaderHandles> {
    let stdout = take_pipe(child.stdout.take(), "stdout")?;
    let stderr = take_pipe(child.stderr.take(), "stderr")?;

    let (stdout_tx, stdout_rx) = mpsc::channel();
    let stdout_activity = Arc::clone(&activity);
    let stdout_handle = std::thread::Builder::new()
        .name("ytdlp-stdout".into())
        .spawn(move || {
            let result = read_stdout_capped(stdout, &stdout_activity, started);
            let _ = stdout_tx.send(result);
        })
        .map_err(Error::Io)?;

    let (stderr_tx, stderr_rx) = mpsc::channel();
    let stderr_handle = match std::thread::Builder::new()
        .name("ytdlp-stderr".into())
        .spawn(move || {
            let result = read_stderr(stderr, stderr_mode, &activity, started);
            let _ = stderr_tx.send(Ok(result));
        }) {
        Ok(handle) => handle,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_handle.join();
            return Err(error.into());
        }
    };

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

/// Read stdout up to [`MAX_CAPTURED_STDOUT`], recording activity for the timeout policy.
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

/// Drain stderr to a sink (live or discard), returning the bounded capture and held-back segment.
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
            let err = io::stderr();
            let mut sink = err.lock();
            drain_stderr(&mut stderr, &mut sink, activity, started)
        }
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

fn touch_activity(activity: &AtomicU64, started: Instant) {
    let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    activity.store(millis, Ordering::Relaxed);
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

fn timeout_error(policy: WaitPolicy) -> Error {
    let message = match policy {
        WaitPolicy::Deadline(limit) => format!("yt-dlp timed out after {limit:?}"),
        WaitPolicy::Inactivity(limit) => format!("yt-dlp stalled: no output for {limit:?}"),
    };
    Error::Io(io::Error::new(io::ErrorKind::TimedOut, message))
}

/// Join a reader thread, surfacing a panic as a typed error rather than
/// silently replacing its captured output with an empty buffer.
fn join_reader<T>(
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

/// Forwards stderr bytes to a sink segment-by-segment as they arrive,
/// retaining a bounded tail in a deque so front trimming is amortized
/// linear. Segments are delimited by `\n` or `\r` (kept with the segment)
/// so `\r` progress updates flush immediately instead of waiting for a
/// newline that may never come. A completed segment carrying an
/// outdated-extractor marker is captured but not forwarded.
#[derive(Default)]
pub(crate) struct StderrPump {
    segment: Vec<u8>,
    captured: VecDeque<u8>,
    outdated_segment: Option<String>,
}

impl StderrPump {
    pub(crate) fn feed(&mut self, bytes: &[u8], sink: &mut impl Write) {
        for &byte in bytes {
            self.segment.push(byte);
            if matches!(byte, b'\n' | b'\r') || self.segment.len() >= MAX_CAPTURED_STDERR {
                self.flush_segment(sink);
            }
        }
    }

    /// Flush any unterminated tail segment and return the capture and the
    /// first held-back outdated segment, if any.
    pub(crate) fn finish(mut self, sink: &mut impl Write) -> (Vec<u8>, Option<String>) {
        self.flush_segment(sink);
        (self.captured.into_iter().collect(), self.outdated_segment)
    }

    fn flush_segment(&mut self, sink: &mut impl Write) {
        if self.segment.is_empty() {
            return;
        }
        self.captured.extend(self.segment.iter().copied());
        if self.captured.len() > MAX_CAPTURED_STDERR {
            let excess = self.captured.len() - MAX_CAPTURED_STDERR / 2;
            self.captured.drain(..excess);
        }
        if segment_is_outdated(&self.segment) {
            if self.outdated_segment.is_none() {
                let text = String::from_utf8_lossy(&self.segment);
                self.outdated_segment = Some(text.trim_end_matches(['\r', '\n']).to_owned());
            }
        } else {
            // Best-effort: a broken stderr pipe must not fail a download
            // that is otherwise succeeding.
            let _ = sink.write_all(&self.segment);
            let _ = sink.flush();
        }
        self.segment.clear();
    }
}

/// Whether one stderr segment carries an outdated-extractor marker
/// (the same substrings [`outdated_line`] looks for).
fn segment_is_outdated(segment: &[u8]) -> bool {
    let text = String::from_utf8_lossy(segment).to_ascii_lowercase();
    text.contains("outdated") || text.contains("please update")
}

/// The first line of `report` carrying an outdated-extractor marker.
fn outdated_line(report: &str) -> Option<String> {
    report
        .lines()
        .map(str::trim)
        .find(|line| {
            let lower = line.to_ascii_lowercase();
            lower.contains("outdated") || lower.contains("please update")
        })
        .map(ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outdated_markers_are_case_insensitive() {
        assert!(is_outdated(
            "WARNING: You are using an outdated version of yt-dlp"
        ));
        assert!(is_outdated("Please update yt-dlp to the latest version"));
        assert!(is_outdated("ERROR: please UPDATE now"));
        assert!(!is_outdated("ERROR: Unsupported URL: https://x"));
        assert!(!is_outdated(""));
        assert_eq!(
            outdated_line("noise\nPlease update yt-dlp\nother").as_deref(),
            Some("Please update yt-dlp")
        );
    }

    #[test]
    fn pump_forwards_cr_progress_immediately() {
        let mut pump = StderrPump::default();
        let mut sink: Vec<u8> = Vec::new();
        // No newline anywhere: the `\r`-terminated update must be out
        // after this feed, before any later segment is ever sent.
        pump.feed(b"[download]  42.0% of 10MiB\r", &mut sink);
        assert_eq!(sink, b"[download]  42.0% of 10MiB\r");
        pump.feed(b"[download] 100.0% of 10MiB\n", &mut sink);
        assert_eq!(
            sink,
            b"[download]  42.0% of 10MiB\r[download] 100.0% of 10MiB\n"
        );
        let (captured, _outdated_segment) = pump.finish(&mut sink);
        assert_eq!(captured, sink);
    }

    #[test]
    fn pump_holds_back_outdated_segments_split_across_feeds() {
        let mut pump = StderrPump::default();
        let mut sink: Vec<u8> = Vec::new();
        // The marker word itself is split over two reads; detection must
        // work on the assembled segment, not on either chunk.
        pump.feed(b"WARNING: You are using an out", &mut sink);
        pump.feed(b"dated version of yt-dlp. Please update.\n", &mut sink);
        pump.feed(b"[download] healed progress\n", &mut sink);
        let (captured, _outdated_segment) = pump.finish(&mut sink);
        assert_eq!(sink, b"[download] healed progress\n");
        // Held back from the terminal, but captured for classification.
        assert!(String::from_utf8_lossy(&captured).contains("outdated version"));
    }

    #[test]
    fn pump_captures_everything_and_flushes_unterminated_tail() {
        let mut pump = StderrPump::default();
        let mut sink: Vec<u8> = Vec::new();
        pump.feed(b"ERROR: HTTP Error 403: Forbidden", &mut sink);
        assert!(sink.is_empty(), "no delimiter yet, nothing forwarded");
        let (captured, _outdated_segment) = pump.finish(&mut sink);
        assert_eq!(sink, b"ERROR: HTTP Error 403: Forbidden");
        assert_eq!(captured, sink);
    }

    #[test]
    fn segment_outdated_match_is_case_insensitive() {
        assert!(segment_is_outdated(b"ERROR: PLEASE UPDATE now\n"));
        assert!(segment_is_outdated(b"OutDated yt-dlp\n"));
        assert!(!segment_is_outdated(b"[download] 100%\n"));
    }

    #[test]
    fn pump_retains_first_outdated_segment_after_capture_drains_past_cap() {
        let mut pump = StderrPump::default();
        let mut sink: Vec<u8> = Vec::new();
        pump.feed(
            b"WARNING: You are using an outdated version of yt-dlp\n",
            &mut sink,
        );
        // > MAX_CAPTURED_STDERR of progress, in 1 KiB segments, so the
        // capture drains the early outdated segment from its front.
        let mut progress = vec![b'x'; 1024];
        progress.push(b'\n');
        for _ in 0..300 {
            pump.feed(&progress, &mut sink);
        }
        let (captured, outdated_segment) = pump.finish(&mut sink);
        assert!(
            captured.len() <= MAX_CAPTURED_STDERR,
            "capture grew to {} bytes",
            captured.len()
        );
        assert!(
            !String::from_utf8_lossy(&captured).contains("outdated version"),
            "outdated segment drained from the bounded capture"
        );
        assert_eq!(
            outdated_segment.as_deref(),
            Some("WARNING: You are using an outdated version of yt-dlp")
        );
    }

    #[test]
    fn pump_retains_only_first_outdated_segment() {
        let mut pump = StderrPump::default();
        let mut sink: Vec<u8> = Vec::new();
        pump.feed(b"WARNING: outdated version (first)\n", &mut sink);
        pump.feed(b"WARNING: Please update yt-dlp (second)\n", &mut sink);
        let (_captured, outdated_segment) = pump.finish(&mut sink);
        assert_eq!(
            outdated_segment.as_deref(),
            Some("WARNING: outdated version (first)")
        );
    }

    #[test]
    fn pump_returns_no_outdated_segment_when_none_was_held_back() {
        let mut pump = StderrPump::default();
        let mut sink: Vec<u8> = Vec::new();
        pump.feed(b"[download] 100.0% of 10MiB\n", &mut sink);
        let (_captured, outdated_segment) = pump.finish(&mut sink);
        assert_eq!(outdated_segment, None);
    }

    #[test]
    fn pump_retained_outdated_segment_has_no_trailing_cr_or_lf() {
        let mut pump = StderrPump::default();
        let mut sink: Vec<u8> = Vec::new();
        pump.feed(b"WARNING: outdated version of yt-dlp\r", &mut sink);
        pump.feed(b"Please update yt-dlp\r\n", &mut sink);
        let (_captured, outdated_segment) = pump.finish(&mut sink);
        assert_eq!(
            outdated_segment.as_deref(),
            Some("WARNING: outdated version of yt-dlp")
        );
        assert!(!outdated_segment.unwrap().ends_with(['\r', '\n']));
    }

    #[test]
    fn parse_probe_urls_handles_zero_one_and_many_lines() {
        assert_eq!(parse_probe_urls(""), Vec::<String>::new());
        assert_eq!(parse_probe_urls("\n  \n\n"), Vec::<String>::new());
        assert_eq!(
            parse_probe_urls("https://cdn.example.com/a.mp4\n"),
            ["https://cdn.example.com/a.mp4"]
        );
        assert_eq!(
            parse_probe_urls(
                "  https://cdn.example.com/video.mp4  \n\nhttps://cdn.example.com/audio.m4a\n"
            ),
            [
                "https://cdn.example.com/video.mp4",
                "https://cdn.example.com/audio.m4a"
            ]
        );
        // The merge contract carries every probed URL to the gate.
        assert_eq!(
            Probe::Merge(vec![
                "https://cdn.example.com/video.mp4".to_string(),
                "https://cdn.example.com/audio.m4a".to_string(),
            ]),
            Probe::Merge(vec![
                "https://cdn.example.com/video.mp4".to_string(),
                "https://cdn.example.com/audio.m4a".to_string(),
            ])
        );
    }

    #[test]
    fn with_bin_swaps_only_the_executable() {
        let ytdlp = YtDlp::new("yt-dlp", vec!["--cookies-from-browser".to_string()]);
        let swapped = ytdlp.with_bin("/data/playr/tools/yt-dlp");
        assert_eq!(swapped.bin(), "/data/playr/tools/yt-dlp");
        assert_eq!(ytdlp.bin(), "yt-dlp");
    }

    #[cfg(unix)]
    fn fake_ytdlp(label: &str, body: &str) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("playr-ytdlp-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create fake dir");
        let bin = dir.join("fake-ytdlp");
        std::fs::write(&bin, format!("#!/bin/sh\n{body}")).expect("write fake yt-dlp");
        let mut perms = std::fs::metadata(&bin)
            .expect("fake metadata")
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&bin, perms).expect("chmod fake yt-dlp");
        (dir, bin)
    }

    #[cfg(unix)]
    #[test]
    fn hung_probe_and_formats_are_killed_at_deadline() {
        let (dir, bin) = fake_ytdlp("hung-capture", "exec sleep 10\n");
        let ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new())
            .with_limits(Duration::from_millis(100), Duration::from_secs(5));

        let started = Instant::now();
        let error = ytdlp
            .probe_with_selector("https://example.com/watch/1", "best")
            .expect_err("hung probe must time out");
        assert!(
            matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::TimedOut),
            "{error:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "probe timeout took {:?}",
            started.elapsed()
        );

        let started = Instant::now();
        let error = ytdlp
            .formats("https://example.com/watch/1")
            .expect_err("hung formats must time out");
        assert!(
            matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::TimedOut),
            "{error:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "formats timeout took {:?}",
            started.elapsed()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn streaming_kills_silently_stalled_child_by_inactivity() {
        let (dir, bin) = fake_ytdlp("stream-stall", "printf 'start\\n'\nexec sleep 10\n");
        let mut command = Command::new(&bin);
        let started = Instant::now();
        let error = run_streaming(&mut command, Duration::from_millis(120))
            .expect_err("stalled stream must time out");
        assert!(
            matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::TimedOut),
            "{error:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "inactivity timeout took {:?}",
            started.elapsed()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn streaming_survives_activity_past_inactivity_window() {
        let body = r#"
i=0
while [ "$i" -lt 20 ]; do
    printf 'progress\n'
    i=$((i + 1))
    sleep 0.02
done
"#;
        let (dir, bin) = fake_ytdlp("stream-active", body);
        let mut command = Command::new(&bin);
        let output = run_streaming(&mut command, Duration::from_millis(200))
            .expect("actively progressing stream must not time out");
        assert!(output.status.success(), "{}", output.status);
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("progress"),
            "stdout must still be captured"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn streaming_rejects_oversized_stdout() {
        let (dir, bin) = fake_ytdlp("stream-cap", "yes x | head -c 1100000\n");
        let mut command = Command::new(&bin);
        let error = run_streaming(&mut command, Duration::from_secs(5))
            .expect_err("oversized stdout must fail");
        assert!(
            matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::InvalidData),
            "{error:?}"
        );
        assert!(error.to_string().contains("stdout"), "{error}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn probe_and_formats_reject_oversized_stdout() {
        let (dir, bin) = fake_ytdlp("capture-cap", "yes x | head -c 1100000\n");
        let ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());

        let error = ytdlp
            .probe_with_selector("https://example.com/watch/1", "best")
            .expect_err("oversized probe stdout must fail");
        assert!(
            matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::InvalidData),
            "{error:?}"
        );

        let error = ytdlp
            .formats("https://example.com/watch/1")
            .expect_err("oversized formats stdout must fail");
        assert!(
            matches!(&error, Error::Io(source) if source.kind() == io::ErrorKind::InvalidData),
            "{error:?}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pump_keeps_bounded_tail_after_many_progress_segments() {
        let mut pump = StderrPump::default();
        let mut sink = io::sink();
        let mut progress = vec![b'x'; 1024];
        progress.push(b'\n');
        let started = Instant::now();
        for _ in 0..20_000 {
            pump.feed(&progress, &mut sink);
        }
        let (captured, outdated_segment) = pump.finish(&mut sink);
        assert!(
            captured.len() <= MAX_CAPTURED_STDERR,
            "capture grew to {} bytes",
            captured.len()
        );
        assert!(captured.ends_with(&progress), "tail segment must be kept");
        assert_eq!(outdated_segment, None);
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "pump trimming took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn pump_thread_join_failure_is_reported() {
        let (tx, rx) = std::sync::mpsc::channel::<io::Result<(Vec<u8>, Option<String>)>>();
        drop(tx);
        let handle = std::thread::spawn(|| panic!("simulated stderr pump panic"));
        let error = join_reader(handle, None, &rx, "stderr")
            .expect_err("join failure must surface as an error");
        assert!(matches!(&error, Error::Io(_)), "{error:?}");
        assert!(
            error.to_string().contains("stderr reader panicked"),
            "{error}"
        );
    }

    fn assert_target_after_separator(command: &Command, target: &str) {
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(
            args.len() >= 2 && args[args.len() - 2] == "--" && args[args.len() - 1] == target,
            "target not separated by `--`: {args:?}"
        );
    }

    #[test]
    fn ytdlp_commands_separate_option_like_targets_with_end_of_options() {
        let ytdlp = YtDlp::new("yt-dlp", Vec::new());
        let target = "-dash-target";
        let spec = crate::media::FormatSpec::default();
        let selector = spec.merge();
        let dir = Path::new("/tmp");

        for command in [
            ytdlp.probe_command(target, &selector),
            ytdlp.formats_command(target),
            ytdlp.download_command(target, &selector, dir),
            ytdlp.fetch_command(target, &selector, dir),
        ] {
            assert_target_after_separator(&command, target);
        }
        assert_target_after_separator(&ytdlp.stream_command(target, &spec), target);
    }
}
