//! Subprocess wrapper around `yt-dlp`.
//!
//! Everything here is thin on purpose: the wrapper decides *which* yt-dlp
//! invocation to run and turns its output into typed results, while the
//! orchestration in [`crate::run`] decides what to do with them.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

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

/// The `yt-dlp` executable.
#[derive(Debug, Clone)]
pub(crate) struct YtDlp {
    bin: String,
    args: Vec<String>,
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
        }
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
    /// URL, and [`Error::Io`] when the subprocess cannot be spawned.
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
    /// Same errors as [`YtDlp::probe`].
    pub(crate) fn probe_with_selector(&self, target: &str, selector: &str) -> Result<Probe> {
        let output = self
            .command(&["-g", "--no-warnings", "-f", selector])
            .arg(target)
            .stderr(Stdio::piped())
            .output()?;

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
    /// when the subprocess cannot be spawned.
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
    /// in practice; a huge listing is simply buffered in memory, bounded
    /// by what yt-dlp itself prints.
    ///
    /// # Errors
    ///
    /// Returns [`Error::YtDlpFailed`] (detail: the outdated-extractor
    /// line) when the failure says the extractor is outdated,
    /// [`Error::YtDlpFormatsFailed`] for other non-zero exits, and
    /// [`Error::Io`] when the subprocess cannot be spawned.
    pub(crate) fn formats(&self, target: &str) -> Result<()> {
        let output = self.command(&["-F"]).arg(target).output()?;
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
    /// when the subprocess cannot be spawned.
    pub(crate) fn download(
        &self,
        target: &str,
        spec: &FormatSpec,
        dir: &Path,
        dry_run: bool,
    ) -> Result<()> {
        let template = dir.join("%(title)s [%(id)s].%(ext)s");
        let selector = spec.merge();

        let mut command = self.command(&["-f", &selector, "-o"]);
        command
            .arg(&template)
            .args(["--print", "after_move:filepath"])
            .arg(target);

        if dry_run {
            println!("{}", describe(&command));
            return Ok(());
        }

        // stderr streams live (see `run_streaming`); nothing is replayed
        // afterwards, so a failure must not print it a second time.
        let output = run_streaming(&mut command)?;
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
        command.arg(target);
        command
    }

    fn fetch_with(&self, target: &str, selector: &str, dir: &Path) -> Result<PathBuf> {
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
            .arg(target);

        // stderr streams live (progress is visible while the merge
        // downloads) and is captured for the classification below.
        let output = run_streaming(&mut command)?;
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

/// Output of a [`run_streaming`] child: status, captured stdout, and the
/// captured stderr (everything yt-dlp wrote, including any segment that
/// was held back from the live stream).
struct StreamedOutput {
    status: ExitStatus,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// Bound on retained stderr capture: a long download's progress segments
/// would otherwise accumulate without limit just for classification,
/// which only ever needs the tail (the ERROR / outdated lines).
const MAX_CAPTURED_STDERR: usize = 256 * 1024;

/// Run `command` with stdout and stderr piped: stdout is collected whole
/// (callers read one `--print` filepath line from it), while stderr is
/// pumped to our own stderr as each `\n`- or `\r`-terminated segment
/// arrives — yt-dlp progress updates end in `\r`, so segment-wise
/// forwarding is what makes progress live — and captured in full for
/// classification. A segment carrying an outdated-extractor marker is
/// captured but *not* forwarded: the caller heals and retries, and the
/// stale warning must not appear before the retry's output.
///
/// # Errors
///
/// Returns [`Error::Io`] when the subprocess cannot be spawned or waited on.
fn run_streaming(command: &mut Command) -> Result<StreamedOutput> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    // Both streams were configured piped above, so `take()` cannot
    // legitimately fail; map it to a typed error anyway — no panics in
    // library paths (issue #76).
    let mut child_stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("stdout was piped but missing"))?;
    let mut child_stderr = child
        .stderr
        .take()
        .ok_or_else(|| std::io::Error::other("stderr was piped but missing"))?;

    let stderr_thread = std::thread::spawn(move || {
        let err = std::io::stderr();
        let mut sink = err.lock();
        let mut pump = StderrPump::default();
        let mut buf = [0u8; 8192];
        loop {
            match child_stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => pump.feed(&buf[..n], &mut sink),
            }
        }
        pump.finish(&mut sink)
    });

    let mut stdout = Vec::new();
    let stdout_result = child_stdout.read_to_end(&mut stdout);
    let status = child.wait()?;
    stdout_result?;
    let (stderr, _outdated_segment) = stderr_thread.join().unwrap_or_default();

    Ok(StreamedOutput {
        status,
        stdout,
        stderr,
    })
}

/// Forwards stderr bytes to a sink segment-by-segment as they arrive,
/// capturing every byte. Segments are delimited by `\n` or `\r` (kept
/// with the segment) so `\r` progress updates flush immediately instead
/// of waiting for a newline that may never come. A completed segment
/// carrying an outdated-extractor marker is captured but not forwarded.
#[derive(Default)]
pub(crate) struct StderrPump {
    segment: Vec<u8>,
    captured: Vec<u8>,
    outdated_segment: Option<String>,
}

impl StderrPump {
    pub(crate) fn feed(&mut self, bytes: &[u8], sink: &mut impl Write) {
        for &byte in bytes {
            self.segment.push(byte);
            if matches!(byte, b'\n' | b'\r') {
                self.flush_segment(sink);
            }
        }
    }

    /// Flush any unterminated tail segment and return the capture and the
    /// first held-back outdated segment, if any.
    pub(crate) fn finish(mut self, sink: &mut impl Write) -> (Vec<u8>, Option<String>) {
        self.flush_segment(sink);
        (self.captured, self.outdated_segment)
    }

    fn flush_segment(&mut self, sink: &mut impl Write) {
        if self.segment.is_empty() {
            return;
        }
        self.captured.extend_from_slice(&self.segment);
        if self.captured.len() > MAX_CAPTURED_STDERR {
            self.captured
                .drain(..self.captured.len() - MAX_CAPTURED_STDERR / 2);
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
}
