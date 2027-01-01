use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdout, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{JoinHandle, sleep};
use std::time::Duration;

use clap::Parser as _;

use crate::cli::Cli;
use crate::error::{Error, Result};
use crate::media::{FormatSpec, Height};
use crate::ytdlp::YtDlp;

use super::parse::{LineSplitter, ParsedProgress, parse_progress_line};
use super::{DownloadProgress, DownloadShared, bounded_error};

/// Options for downloading a yt-dlp supported link.
#[derive(Debug, Clone)]
pub struct LinkDownloadOptions<'a> {
    /// Dedicated directory that receives the downloaded file.
    pub output_dir: &'a Path,
    /// Maximum video height in pixels.
    pub quality_cap: Option<u32>,
    /// Download the best audio stream only.
    pub audio_only: bool,
    /// Override the yt-dlp executable.
    pub ytdlp_bin: Option<&'a str>,
    /// Request the moderation override; effective only with operator `PLAYR_MODERATION_ADMIN=1`.
    pub allow_adult: bool,
}

/// Handle to a background yt-dlp link download.
pub struct LinkDownloadHandle {
    shared: Arc<DownloadShared>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl LinkDownloadHandle {
    /// Snapshot the latest download progress.
    #[must_use]
    pub fn progress(&self) -> DownloadProgress {
        self.shared.snapshot()
    }

    /// Stop yt-dlp, join the worker, and leave the download cancelled.
    ///
    /// Cancellation and completion serialize on the progress lock. A cancel
    /// requested before completion keeps `Cancelled`, and a cancel that
    /// linearizes after completion overwrites `Completed` before returning.
    pub fn cancel(&self) {
        self.cancel_and_join();
    }

    fn cancel_and_join(&self) {
        self.shared.request_cancel();
        let worker = self
            .worker
            .lock()
            .expect("link download worker lock poisoned")
            .take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
        self.shared.finish_cancelled();
    }

    #[cfg(test)]
    pub(super) fn request_cancel_for_test(&self) {
        self.shared.request_cancel();
    }
}

impl Drop for LinkDownloadHandle {
    fn drop(&mut self) {
        self.cancel_and_join();
    }
}

/// Start downloading `url` with yt-dlp in a background thread.
///
/// # Errors
///
/// Returns [`Error::InvalidHeight`] for a quality cap outside 144..=4320,
/// [`Error::ModerationBlocked`] when the target is blocked, [`Error::YtDlpMissing`]
/// when yt-dlp cannot be provisioned, or an I/O error when the output directory
/// or worker thread cannot be created.
pub fn start_link_download(
    url: &str,
    opts: &LinkDownloadOptions<'_>,
) -> Result<LinkDownloadHandle> {
    let quality = opts.quality_cap.map(Height::try_from).transpose()?;
    let cli = build_cli(opts, quality)?;
    crate::run::ensure_target_allowed(&cli, url)?;
    let mut ytdlp = crate::run::build_ytdlp(&cli);
    crate::run::ensure_ytdlp(&cli, &mut ytdlp)?;
    std::fs::create_dir_all(opts.output_dir).map_err(|source| Error::Directory {
        path: opts.output_dir.to_path_buf(),
        source,
    })?;
    let output_dir = std::fs::canonicalize(opts.output_dir).map_err(|source| Error::Directory {
        path: opts.output_dir.to_path_buf(),
        source,
    })?;
    let shared = Arc::new(DownloadShared::new());
    let worker_shared = Arc::clone(&shared);
    let url = url.to_string();
    let spec = FormatSpec {
        audio: opts.audio_only,
        quality,
    };
    let worker = std::thread::Builder::new()
        .name("playr-link-download".to_string())
        .spawn(move || {
            run_worker(LinkWorkerParams {
                shared: &worker_shared,
                cli: &cli,
                ytdlp,
                url: &url,
                output_dir: &output_dir,
                spec,
            });
        })
        .map_err(Error::Io)?;
    Ok(LinkDownloadHandle {
        shared,
        worker: Mutex::new(Some(worker)),
    })
}

fn build_cli(opts: &LinkDownloadOptions<'_>, quality: Option<Height>) -> Result<Cli> {
    use std::ffi::OsString;

    let mut args: Vec<OsString> = vec![
        OsString::from("playr"),
        OsString::from("--download"),
        OsString::from("--to"),
        opts.output_dir.as_os_str().to_os_string(),
    ];
    if let Some(bin) = opts.ytdlp_bin {
        args.push(OsString::from("--ytdlp-bin"));
        args.push(OsString::from(bin));
    }
    if let Some(height) = quality {
        args.push(OsString::from("--quality"));
        args.push(OsString::from(height.to_string()));
    }
    if opts.audio_only {
        args.push(OsString::from("--audio"));
    }
    if opts.allow_adult {
        args.push(OsString::from("--allow-adult"));
    }
    Cli::try_parse_from(args).map_err(|error| {
        Error::Io(std::io::Error::other(format!(
            "could not configure yt-dlp download: {error}"
        )))
    })
}

struct LinkWorkerParams<'a> {
    shared: &'a Arc<DownloadShared>,
    cli: &'a Cli,
    ytdlp: YtDlp,
    url: &'a str,
    output_dir: &'a Path,
    spec: FormatSpec,
}

enum ProbeEnd {
    Ready(Option<String>),
    Cancelled,
    Retry,
    Failed(Error),
}

fn fail_probe(shared: &Arc<DownloadShared>, error: &Error) {
    if matches!(error, Error::ModerationBlocked { .. }) {
        shared.fail_error(error);
    } else {
        shared.fail(bounded_error(&format!("yt-dlp probe failed: {error}")));
    }
}

fn probe_before_download(params: &mut LinkWorkerParams<'_>, attempts: u8) -> ProbeEnd {
    let shared = params.shared;
    let metadata = match params.ytdlp.probe_metadata_with_selector_cancellable(
        params.url,
        &params.spec.merge(),
        || shared.is_cancelled(),
    ) {
        Ok(metadata) => metadata,
        Err(error) => {
            if shared.is_cancelled() {
                return ProbeEnd::Cancelled;
            }
            if attempts == 1
                && let Error::YtDlpFailed { detail } = &error
                && crate::ytdlp::is_outdated(detail)
            {
                match crate::run::heal_outdated(params.cli, &mut params.ytdlp, detail) {
                    Ok(true) => return ProbeEnd::Retry,
                    Ok(false) => {}
                    Err(error) => return ProbeEnd::Failed(error),
                }
            }
            return ProbeEnd::Failed(error);
        }
    };
    if shared.is_cancelled() {
        return ProbeEnd::Cancelled;
    }
    if let Err(error) = crate::run::ensure_probe_metadata_allowed(
        params.cli,
        &metadata.probe,
        metadata.title.as_deref(),
    ) {
        return ProbeEnd::Failed(error);
    }
    ProbeEnd::Ready(metadata.title)
}

fn run_worker(mut params: LinkWorkerParams<'_>) {
    let mut attempts = 0u8;
    loop {
        if params.shared.is_cancelled() {
            params.shared.finish_cancelled();
            return;
        }
        attempts = attempts.saturating_add(1);
        let resolved_title = match probe_before_download(&mut params, attempts) {
            ProbeEnd::Ready(title) => title,
            ProbeEnd::Cancelled => {
                params.shared.finish_cancelled();
                return;
            }
            ProbeEnd::Retry => continue,
            ProbeEnd::Failed(error) => {
                fail_probe(params.shared, &error);
                return;
            }
        };
        if params.shared.is_cancelled() {
            params.shared.finish_cancelled();
            return;
        }
        let outcome = run_attempt(
            params.shared,
            &params.ytdlp,
            params.url,
            params.output_dir,
            &params.spec,
        );
        if params.shared.is_cancelled() {
            params.shared.finish_cancelled();
            return;
        }
        match outcome {
            AttemptEnd::Cancelled => {
                params.shared.finish_cancelled();
                return;
            }
            AttemptEnd::SpawnFailed(error) => {
                params
                    .shared
                    .fail(format!("could not start yt-dlp: {error}"));
                return;
            }
            AttemptEnd::ReaderFailed(detail) => {
                params.shared.fail(bounded_error(&detail));
                return;
            }
            AttemptEnd::Success { reported_path } => {
                if let Err(detail) = finish_success(
                    params.shared,
                    params.cli,
                    reported_path,
                    params.output_dir,
                    resolved_title.as_deref(),
                ) {
                    params.shared.fail(bounded_error(&detail));
                }
                return;
            }
            AttemptEnd::Failed { detail, outdated } => {
                if let Some(line) = outdated
                    && attempts == 1
                    && !params.shared.is_cancelled()
                {
                    match crate::run::heal_outdated(params.cli, &mut params.ytdlp, &line) {
                        Ok(true) => continue,
                        Ok(false) => {}
                        Err(error) => {
                            params.shared.fail_error(&error);
                            return;
                        }
                    }
                }
                params
                    .shared
                    .fail(bounded_error(&format!("yt-dlp failed: {detail}")));
                return;
            }
        }
    }
}

enum AttemptEnd {
    Cancelled,
    SpawnFailed(std::io::Error),
    ReaderFailed(String),
    Success {
        reported_path: Option<String>,
    },
    Failed {
        detail: String,
        outdated: Option<String>,
    },
}

fn run_attempt(
    shared: &Arc<DownloadShared>,
    ytdlp: &YtDlp,
    url: &str,
    output_dir: &Path,
    spec: &FormatSpec,
) -> AttemptEnd {
    let mut command = ytdlp.download_command(url, &spec.merge(), output_dir);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return AttemptEnd::SpawnFailed(error),
    };
    shared.update_while_active(|progress| {
        progress.state = super::DownloadState::Downloading;
    });
    let Some(stdout) = child.stdout.take() else {
        stop_child(&mut child);
        return AttemptEnd::ReaderFailed("yt-dlp stdout pipe missing".to_string());
    };
    let Some(stderr) = child.stderr.take() else {
        stop_child(&mut child);
        return AttemptEnd::ReaderFailed("yt-dlp stderr pipe missing".to_string());
    };
    let stdout_shared = Arc::clone(shared);
    let stdout_worker = std::thread::Builder::new()
        .name("playr-link-stdout".to_string())
        .spawn(move || read_stdout(stdout, &stdout_shared));
    let stdout_worker = match stdout_worker {
        Ok(worker) => worker,
        Err(error) => {
            stop_child(&mut child);
            return AttemptEnd::ReaderFailed(format!("could not read yt-dlp stdout: {error}"));
        }
    };
    let stderr_shared = Arc::clone(shared);
    let stderr_worker = std::thread::Builder::new()
        .name("playr-link-stderr".to_string())
        .spawn(move || read_stderr(stderr, &stderr_shared));
    let stderr_worker = match stderr_worker {
        Ok(worker) => worker,
        Err(error) => {
            stop_child(&mut child);
            let _ = stdout_worker.join();
            return AttemptEnd::ReaderFailed(format!("could not read yt-dlp stderr: {error}"));
        }
    };

    loop {
        if shared.is_cancelled() {
            stop_child(&mut child);
            drop(stdout_worker);
            drop(stderr_worker);
            return AttemptEnd::Cancelled;
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let (stdout_outcome, stderr_outcome) =
                    match join_readers(stdout_worker, stderr_worker) {
                        Ok(readers) => readers,
                        Err(detail) => return AttemptEnd::ReaderFailed(detail),
                    };
                if status.success() {
                    return AttemptEnd::Success {
                        reported_path: stdout_outcome.final_path,
                    };
                }
                let outdated = stderr_outcome.outdated;
                let detail = outdated.clone().unwrap_or_else(|| {
                    let line = crate::util::error_line(&stderr_outcome.tail);
                    if line == "yt-dlp failed" {
                        format!("exit status {status}")
                    } else {
                        line
                    }
                });
                return AttemptEnd::Failed { detail, outdated };
            }
            Ok(None) => sleep(Duration::from_millis(10)),
            Err(error) => {
                stop_child(&mut child);
                drop(stdout_worker);
                drop(stderr_worker);
                return AttemptEnd::ReaderFailed(format!("wait for yt-dlp failed: {error}"));
            }
        }
    }
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn join_readers(
    stdout: JoinHandle<StdoutOutcome>,
    stderr: JoinHandle<StderrOutcome>,
) -> std::result::Result<(StdoutOutcome, StderrOutcome), String> {
    let stdout = stdout
        .join()
        .map_err(|_| "yt-dlp stdout reader panicked".to_string())?;
    let stderr = stderr
        .join()
        .map_err(|_| "yt-dlp stderr reader panicked".to_string())?;
    Ok((stdout, stderr))
}

struct StdoutOutcome {
    final_path: Option<String>,
}

struct StderrOutcome {
    tail: String,
    outdated: Option<String>,
}

fn read_stdout(mut pipe: ChildStdout, shared: &DownloadShared) -> StdoutOutcome {
    let mut splitter = LineSplitter::new();
    let mut final_path: Option<String> = None;
    let mut handle_line = |line: &str| {
        if let Some(parsed) = parse_progress_line(line) {
            update_progress(shared, parsed);
            return;
        }
        let trimmed = line.trim();
        if !trimmed.is_empty() && !shared.is_cancelled() {
            final_path = Some(bounded_error(trimmed));
        }
    };
    let mut buffer = [0u8; 8192];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => splitter.feed(&buffer[..read], &mut handle_line),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    splitter.finish(&mut handle_line);
    StdoutOutcome { final_path }
}

fn read_stderr(mut pipe: ChildStderr, shared: &DownloadShared) -> StderrOutcome {
    let mut splitter = LineSplitter::new();
    let mut tail = BoundedTail::new(8192);
    let mut outdated: Option<String> = None;
    let mut handle_line = |line: &str| {
        if let Some(parsed) = parse_progress_line(line) {
            update_progress(shared, parsed);
            return;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        if outdated.is_none() && crate::ytdlp::is_outdated(trimmed) {
            outdated = Some(bounded_error(trimmed));
        }
        tail.push_line(trimmed);
    };
    let mut buffer = [0u8; 8192];
    loop {
        match pipe.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => splitter.feed(&buffer[..read], &mut handle_line),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    splitter.finish(&mut handle_line);
    StderrOutcome {
        tail: tail.text,
        outdated,
    }
}

fn update_progress(shared: &DownloadShared, parsed: ParsedProgress) {
    shared.update_while_active(|progress| {
        progress.state = super::DownloadState::Downloading;
        progress.progress_bytes = parsed.progress_bytes;
        progress.total_bytes = parsed.total_bytes;
        progress.download_bps = parsed.download_bps;
        progress.upload_bps = 0;
        progress.peers = None;
    });
}

struct ContainedOutput {
    path: PathBuf,
    relative: PathBuf,
}

fn validate_output_components(
    canonical_dir: &Path,
    candidate: &Path,
    reported: &str,
) -> std::result::Result<(), String> {
    let relative = candidate.strip_prefix(canonical_dir).map_err(|_| {
        format!("yt-dlp reported an output outside the download directory: {reported}")
    })?;
    let mut current = canonical_dir.to_path_buf();
    for component in relative.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => {
                current.push(part);
                let metadata = std::fs::symlink_metadata(&current)
                    .map_err(|_| format!("yt-dlp reported a missing output file: {reported}"))?;
                if metadata.file_type().is_symlink() {
                    return Err(format!(
                        "yt-dlp reported a symlinked output path: {reported}"
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "yt-dlp reported an output outside the download directory: {reported}"
                ));
            }
        }
    }
    Ok(())
}

fn resolve_contained_output(
    output_dir: &Path,
    reported: &str,
) -> std::result::Result<ContainedOutput, String> {
    let canonical_dir = std::fs::canonicalize(output_dir)
        .map_err(|error| format!("could not resolve download directory: {error}"))?;
    let reported_path = Path::new(reported);
    if reported_path.is_absolute() && !reported_path.starts_with(&canonical_dir) {
        return Err(format!(
            "yt-dlp reported an output outside the download directory: {reported}"
        ));
    }
    let candidate = if reported_path.is_absolute() {
        reported_path.to_path_buf()
    } else {
        canonical_dir.join(reported_path)
    };
    validate_output_components(&canonical_dir, &candidate, reported)?;
    let metadata = std::fs::symlink_metadata(&candidate)
        .map_err(|_| format!("yt-dlp reported a missing output file: {reported}"))?;
    if !metadata.file_type().is_file() {
        return Err(format!(
            "yt-dlp reported an output that is not a regular file: {reported}"
        ));
    }
    let canonical_file = std::fs::canonicalize(&candidate)
        .map_err(|error| format!("could not resolve yt-dlp output file: {error}"))?;
    if !canonical_file.starts_with(&canonical_dir) || canonical_file == canonical_dir {
        return Err(format!(
            "yt-dlp reported an output outside the download directory: {reported}"
        ));
    }
    let relative = canonical_file
        .strip_prefix(&canonical_dir)
        .map_err(|_| {
            format!("yt-dlp reported an output outside the download directory: {reported}")
        })?
        .to_path_buf();
    Ok(ContainedOutput {
        path: canonical_file,
        relative,
    })
}

fn finish_success(
    shared: &Arc<DownloadShared>,
    cli: &Cli,
    reported_path: Option<String>,
    output_dir: &Path,
    resolved_title: Option<&str>,
) -> std::result::Result<(), String> {
    let reported = reported_path.ok_or_else(|| Error::MissingOutput.to_string())?;
    let reported = reported.trim();
    if reported.is_empty() {
        return Err(Error::MissingOutput.to_string());
    }
    let output = resolve_contained_output(output_dir, reported)?;
    if let Err(error) =
        crate::run::ensure_output_file_allowed(cli, &output.relative, resolved_title)
    {
        if let Err(remove_error) = std::fs::remove_file(&output.path) {
            return Err(format!(
                "{error}; could not remove rejected output {}: {remove_error}",
                output.path.display()
            ));
        }
        return Err(error.to_string());
    }
    let len = std::fs::metadata(&output.path).map_or(0, |metadata| metadata.len());
    shared.update_while_active(|progress| {
        if progress.total_bytes == 0 {
            progress.total_bytes = len;
            progress.progress_bytes = len;
        } else if progress.progress_bytes == 0 {
            progress.progress_bytes = len.min(progress.total_bytes);
        }
    });
    #[cfg(test)]
    finish_test_hook::run(output_dir);
    shared.complete_link_unless_cancelled(output.path);
    Ok(())
}

struct BoundedTail {
    text: String,
    limit: usize,
}

impl BoundedTail {
    const fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            limit,
        }
    }

    fn push_line(&mut self, line: &str) {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        self.text.push_str(line);
        while self.text.len() > self.limit {
            let excess = self.text.len() - self.limit;
            let mut cut = excess;
            while cut < self.text.len() && !self.text.is_char_boundary(cut) {
                cut += 1;
            }
            self.text.drain(..cut);
        }
    }
}

#[cfg(test)]
pub(crate) mod finish_test_hook {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};

    type Hook = Box<dyn FnOnce() + Send + 'static>;

    static BEFORE_COMPLETE: OnceLock<Mutex<HashMap<PathBuf, Hook>>> = OnceLock::new();

    fn hooks() -> &'static Mutex<HashMap<PathBuf, Hook>> {
        BEFORE_COMPLETE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    pub(crate) fn set(output_dir: &Path, hook: impl FnOnce() + Send + 'static) {
        hooks()
            .lock()
            .expect("link completion test hook lock poisoned")
            .insert(output_dir.to_path_buf(), Box::new(hook));
    }

    pub(crate) fn run(output_dir: &Path) {
        let hook = hooks()
            .lock()
            .expect("link completion test hook lock poisoned")
            .remove(output_dir);
        if let Some(hook) = hook {
            hook();
        }
    }
}
