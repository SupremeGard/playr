//! Subprocess wrapper around `yt-dlp`.
//!
//! Everything here is thin on purpose: the wrapper decides *which* yt-dlp
//! invocation to run and turns its output into typed results, while the
//! orchestration in [`crate::run`] decides what to do with them.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
    /// Only separate video and audio exist; download and mux.
    Merge,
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
        let selector = spec.probe();
        let output = self
            .command(&["-g", "--no-warnings", "-f", &selector])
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
        let urls: Vec<&str> = stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();

        match urls.as_slice() {
            [] => Err(Error::YtDlpNoUrl),
            [single] => Ok(Probe::Single((*single).to_string())),
            _ => Ok(Probe::Merge),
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
            .arg(target)
            .stdout(Stdio::piped())
            // Captured (was inherited) so an outdated-extractor failure
            // can be classified for `run`'s heal-and-retry; replayed on
            // success / non-outdated failure below to preserve the
            // user-visible progress and warnings.
            .stderr(Stdio::piped());

        if dry_run {
            println!("{}", describe(&command));
            return Ok(());
        }

        let output = command.output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            // As in `fetch_with`: keep the outdated line itself as the
            // detail so the caller can match on it; do not replay the
            // rest of this attempt's stderr (a heal retry re-runs the
            // download and replays its own output instead).
            if let Some(line) = outdated_line(&stderr) {
                return Err(Error::YtDlpFailed { detail: line });
            }
            if !stderr.is_empty() {
                eprint!("{stderr}");
            }
            return Err(Error::YtDlpDownloadFailed);
        }
        if !stderr.is_empty() {
            eprint!("{stderr}");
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
            .arg(target)
            .stderr(Stdio::piped());

        let output = command.output()?;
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
    fn with_bin_swaps_only_the_executable() {
        let ytdlp = YtDlp::new("yt-dlp", vec!["--cookies-from-browser".to_string()]);
        let swapped = ytdlp.with_bin("/data/playr/tools/yt-dlp");
        assert_eq!(swapped.bin(), "/data/playr/tools/yt-dlp");
        assert_eq!(ytdlp.bin(), "yt-dlp");
    }
}
