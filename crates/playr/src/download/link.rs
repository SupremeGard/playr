use std::io::Read as _;
use std::path::{Path, PathBuf};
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

    /// Stop yt-dlp and mark the download as cancelled.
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
    let shared = Arc::new(DownloadShared::new());
    let worker_shared = Arc::clone(&shared);
    let url = url.to_string();
    let output_dir = opts.output_dir.to_path_buf();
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

fn run_worker(mut params: LinkWorkerParams<'_>) {
    let mut attempts = 0u8;
    loop {
        if params.shared.is_cancelled() {
            params.shared.finish_cancelled();
            return;
        }
        attempts = attempts.saturating_add(1);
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
                if let Err(detail) = finish_success(params.shared, reported_path, params.output_dir)
                {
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

fn finish_success(
    shared: &DownloadShared,
    reported_path: Option<String>,
    output_dir: &Path,
) -> std::result::Result<(), String> {
    let reported = reported_path.ok_or_else(|| Error::MissingOutput.to_string())?;
    let reported = reported.trim();
    if reported.is_empty() {
        return Err(Error::MissingOutput.to_string());
    }
    let path = PathBuf::from(reported);
    let path = if path.is_file() {
        path
    } else if !path.is_absolute() {
        let joined = output_dir.join(&path);
        if joined.is_file() { joined } else { path }
    } else {
        path
    };
    if !path.is_file() {
        return Err(format!("yt-dlp reported a missing output file: {reported}"));
    }
    let len = std::fs::metadata(&path).map_or(0, |metadata| metadata.len());
    shared.update_while_active(|progress| {
        if progress.total_bytes == 0 {
            progress.total_bytes = len;
            progress.progress_bytes = len;
        } else if progress.progress_bytes == 0 {
            progress.progress_bytes = len.min(progress.total_bytes);
        }
    });
    shared.complete(path);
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
