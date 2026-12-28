use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use tracing::debug;

use crate::error::{Error, Result};
use crate::media::FormatSpec;
use crate::util::{command_exists, describe, error_line, is_unsupported};

use super::output::{StderrMode, WaitPolicy, run_child, run_streaming};
use super::pump::outdated_line;

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub(crate) enum Probe {
    Single(String),
    Merge(Vec<String>),
}

#[must_use]
pub(crate) fn parse_probe_urls(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(60);

const STREAM_INACTIVITY_TIMEOUT: Duration = Duration::from_secs(120);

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

#[derive(Debug, Clone)]
pub(crate) struct YtDlp {
    bin: String,
    args: Vec<String>,
    limits: YtDlpLimits,
}

impl YtDlp {
    #[must_use]
    pub(crate) fn new(bin: impl Into<String>, args: Vec<String>) -> Self {
        Self::with_args(bin, args)
    }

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

    #[cfg(test)]
    pub(super) const fn with_limits(
        mut self,
        capture: Duration,
        stream_inactivity: Duration,
    ) -> Self {
        self.limits = YtDlpLimits {
            capture,
            stream_inactivity,
        };
        self
    }

    #[must_use]
    pub(crate) fn bin(&self) -> &str {
        &self.bin
    }

    #[must_use]
    pub(crate) fn with_bin(&self, bin: impl Into<String>) -> Self {
        Self {
            bin: bin.into(),
            args: self.args.clone(),
            limits: self.limits,
        }
    }

    pub(crate) fn ensure_installed(&self) -> Result<()> {
        if command_exists(&self.bin) {
            Ok(())
        } else {
            Err(Error::YtDlpMissing)
        }
    }

    pub(crate) fn probe(&self, target: &str, spec: &FormatSpec) -> Result<Probe> {
        self.probe_with_selector(target, &spec.probe())
    }

    pub(crate) fn probe_with_selector(&self, target: &str, selector: &str) -> Result<Probe> {
        let mut command = self.probe_command(target, selector);
        let output = run_child(
            &mut command,
            WaitPolicy::Deadline(self.limits.capture),
            StderrMode::Capture,
        )?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if let Some(line) = outdated_line(&stderr) {
                return Err(Error::YtDlpFailed { detail: line });
            }
            return Err(Self::classify(target, &stderr));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let urls = super::parse_probe_urls(&stdout);

        match urls.as_slice() {
            [] => Err(Error::YtDlpNoUrl),
            [single] => Ok(Probe::Single(single.clone())),
            _ => Ok(Probe::Merge(urls)),
        }
    }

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

    pub(crate) fn formats(&self, target: &str) -> Result<()> {
        let mut command = self.formats_command(target);
        let output = run_child(
            &mut command,
            WaitPolicy::Deadline(self.limits.capture),
            StderrMode::Capture,
        )?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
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

        let output = run_streaming(&mut command, self.limits.stream_inactivity)?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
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

    #[must_use]
    pub(crate) fn stream_command(&self, target: &str, spec: &FormatSpec) -> Command {
        let selector = spec.merge();
        let mut command = self.command(&["-o", "-", "--no-warnings", "-f", &selector]);
        command.arg("--").arg(target);
        command
    }

    fn fetch_with(&self, target: &str, selector: &str, dir: &Path) -> Result<PathBuf> {
        let mut command = self.fetch_command(target, selector, dir);

        let output = run_streaming(&mut command, self.limits.stream_inactivity)?;
        if !output.status.success() {
            let report = String::from_utf8_lossy(&output.stderr);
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

    pub(super) fn probe_command(&self, target: &str, selector: &str) -> Command {
        let mut command = self.command(&["-g", "--no-warnings", "-f", selector]);
        command.arg("--").arg(target);
        command
    }

    pub(super) fn formats_command(&self, target: &str) -> Command {
        let mut command = self.command(&["-F"]);
        command.arg("--").arg(target);
        command
    }

    pub(crate) fn download_command(&self, target: &str, selector: &str, dir: &Path) -> Command {
        let template = dir.join("%(title)s [%(id)s].%(ext)s");
        let mut command = self.command(&["-f", selector, "-o"]);
        command
            .arg(&template)
            .args(["--progress", "--newline", "--print", "after_move:filepath"])
            .arg("--")
            .arg(target);
        command
    }

    pub(super) fn fetch_command(&self, target: &str, selector: &str, dir: &Path) -> Command {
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
