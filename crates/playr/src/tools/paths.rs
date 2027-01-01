#[cfg(unix)]
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::subprocess::{self, Bounds, Capture};
use crate::util::command_exists;

use super::types::{Tool, installed_file_name};

#[must_use]
pub(crate) fn tools_dir(data_home: Option<&Path>, home: Option<&Path>) -> PathBuf {
    if let Some(data_home) = data_home.filter(|path| !path.as_os_str().is_empty()) {
        return data_home.join("playr").join("tools");
    }
    if let Some(home) = home.filter(|path| !path.as_os_str().is_empty()) {
        return home
            .join(".local")
            .join("share")
            .join("playr")
            .join("tools");
    }
    PathBuf::from(".local/share/playr/tools")
}

/// Default directory for self-provisioned tools.
#[must_use]
pub fn default_tools_dir() -> PathBuf {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    tools_dir(data_home.as_deref(), home.as_deref())
}

#[must_use]
pub(crate) fn provisioned_path_in(tool: Tool, os: &str, dir: &Path) -> Option<PathBuf> {
    let candidate = dir.join(installed_file_name(tool, os));
    if !candidate.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let executable =
            fs::metadata(&candidate).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0);
        if !executable {
            return None;
        }
    }
    Some(candidate)
}

#[must_use]
pub(crate) fn provisioned_path(tool: Tool, dir: &Path) -> Option<PathBuf> {
    provisioned_path_in(tool, std::env::consts::OS, dir)
}

const VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

const VERSION_PROBE_STDOUT_CAPTURE: usize = 64 * 1024;

/// Resolve the requested yt-dlp binary, preferring a provisioned copy.
#[must_use]
pub fn resolve_ytdlp_bin(requested: &str) -> String {
    if requested == "yt-dlp"
        && !command_exists("yt-dlp")
        && let Some(path) = provisioned_path(Tool::YtDlp, &default_tools_dir())
    {
        return path.to_string_lossy().into_owned();
    }
    requested.to_string()
}

#[must_use]
pub(crate) fn parse_version_output(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToOwned::to_owned)
}

/// Run `bin --version` and return its first non-empty output line.
#[must_use]
pub fn probe_version(bin: &str) -> Option<String> {
    probe_version_with_timeout(bin, VERSION_PROBE_TIMEOUT)
}

#[must_use]
pub(super) fn probe_version_with_timeout(bin: &str, timeout: Duration) -> Option<String> {
    let mut command = std::process::Command::new(bin);
    command.arg("--version");
    let bounds = Bounds::deadline(
        timeout,
        Capture::Head(VERSION_PROBE_STDOUT_CAPTURE),
        Capture::Discard,
    );
    let output = subprocess::run(&mut command, bounds).ok()?;
    if !output.status.success() {
        return None;
    }
    parse_version_output(&String::from_utf8_lossy(&output.stdout))
}

#[must_use]
pub(crate) fn may_auto_provision(requested: &str, auto_allowed: bool) -> bool {
    auto_allowed && requested == "yt-dlp"
}

#[must_use]
pub(crate) fn should_provision(requested: &str, exists: bool, auto_allowed: bool) -> bool {
    may_auto_provision(requested, auto_allowed) && !exists
}

#[must_use]
pub(crate) fn auto_download_allowed() -> bool {
    std::env::var_os("PLAYR_NO_AUTO_DOWNLOAD").is_none_or(|value| value.is_empty())
}
