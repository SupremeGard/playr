//! Self-provisioned external tools (`yt-dlp`, and `ffmpeg` by spec).
//!
//! playr normally shells out to a system `yt-dlp`. This module pins one
//! known release of each supported tool together with the SHA-256 that
//! upstream publishes for it, resolves where a provisioned copy would
//! live, and can download + verify + install a copy into playr's own data
//! directory (`$XDG_DATA_HOME/playr/tools`, else
//! `~/.local/share/playr/tools`) so no manual install is needed.
//!
//! Scope: `yt-dlp` is fully provisionable (single-file upstream
//! binaries). `ffmpeg` is provisionable from its pinned BtbN archive
//! (name, URL and checksum verified against upstream): the download is
//! SHA-256-verified, extracted with a system `tar` subprocess (see
//! [`install_from_archive`]), and the `ffmpeg` binary is copied out of
//! the extracted tree into the tools directory. On Linux the asset is
//! `.tar.xz` (GNU/bsdtar `tar -xJf`); on Windows it is `.zip`, handled
//! by `tar -xf` where the system `tar` is bsdtar (as shipped with
//! Windows), which reads zip archives. macOS has no BtbN build at all,
//! so provisioning `ffmpeg` there stays a structured "install it
//! manually" error. johnvansickle's static builds are not used: they
//! sit behind a bot wall and use rolling URLs whose checksum would rot.
//!
//! During normal playback [`crate::run`] only *resolves* an
//! already-provisioned `yt-dlp` when the requested binary is the bare
//! default name and is not on `PATH`, except for one auto-heal: when a
//! web target needs `yt-dlp`, the bare default is missing, and
//! `PLAYR_NO_AUTO_DOWNLOAD` is unset, playback provisions a managed
//! copy via [`provision`] and retries once. `playr setup` does the same
//! explicitly; `playr doctor` only reports.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::util::command_exists;

/// Pinned yt-dlp release. SHA-256 values below are from upstream's
/// `SHA2-256SUMS` asset for this release (downloaded and cross-checked
/// against the individual assets, which exist at these URLs).
const YTDLP_VERSION: &str = "2026.12.06";

/// Pinned BtbN FFmpeg-Builds autobuild tag for the `ffmpeg` spec.
const FFMPEG_TAG: &str = "autobuild-2026-12-11-12-45";

/// A tool playr can provision for itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    /// `yt-dlp`, used to resolve web pages.
    YtDlp,
    /// `ffmpeg`, used to merge/download media.
    Ffmpeg,
}

impl Tool {
    /// Stable tool name, as used in messages and errors.
    #[must_use]
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp",
            Self::Ffmpeg => "ffmpeg",
        }
    }
}

/// How a downloaded asset becomes the installed file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallKind {
    /// The asset *is* the executable: verify, chmod, rename into place.
    DirectBinary,
    /// The asset is an archive that must be extracted first (via a
    /// system `tar` subprocess; see [`install_from_archive`]).
    Archive,
}

/// Everything needed to fetch and verify one tool on one OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolSpec {
    /// Which tool this describes.
    pub(crate) tool: Tool,
    /// Upstream asset file name (the download's file name).
    pub(crate) file_name: String,
    /// Download URL for that asset.
    pub(crate) url: String,
    /// Published SHA-256 of the asset (lowercase hex).
    pub(crate) sha256: String,
    /// How the asset is installed.
    pub(crate) kind: InstallKind,
}

/// Upstream asset file name for `tool` on `os` (`"linux"`, `"macos"`,
/// `"windows"`, as in [`std::env::consts::OS`]), or `None` when upstream
/// publishes no build for that OS. Pure: no I/O, no environment reads.
///
/// For `ffmpeg` the Linux asset is the x86-64 BtbN build (arm64 asset
/// names are recorded in the pinned release but not selected here, since
/// this helper keys on OS only).
#[must_use]
pub(crate) fn asset_file_name(tool: Tool, os: &str) -> Option<&'static str> {
    match (tool, os) {
        (Tool::YtDlp, "linux") => Some("yt-dlp_linux"),
        (Tool::YtDlp, "macos") => Some("yt-dlp_macos"),
        (Tool::YtDlp, "windows") => Some("yt-dlp.exe"),
        // Pinned BtbN autobuild (see FFMPEG_TAG); names verified against
        // that release's published `checksums.sha256` and asset list.
        (Tool::Ffmpeg, "linux") => Some("ffmpeg-n8.1.4-18-g22b33bc196-linux64-gpl-8.1.tar.xz"),
        (Tool::Ffmpeg, "windows") => Some("ffmpeg-n8.1.4-18-g22b33bc196-win64-gpl-8.1.zip"),
        _ => None,
    }
}

/// File name of the installed executable for `tool` on `os`.
/// Pure: no I/O, no environment reads.
#[must_use]
pub(crate) fn installed_file_name(tool: Tool, os: &str) -> &'static str {
    match (tool, os) {
        (Tool::YtDlp, "windows") => "yt-dlp.exe",
        (Tool::YtDlp, _) => "yt-dlp",
        (Tool::Ffmpeg, "windows") => "ffmpeg.exe",
        (Tool::Ffmpeg, _) => "ffmpeg",
    }
}

/// Published SHA-256 (lowercase hex) of `tool`'s asset on `os`, if any.
#[must_use]
fn asset_sha256(tool: Tool, os: &str) -> Option<&'static str> {
    match (tool, os) {
        // yt-dlp 2026.12.06 `SHA2-256SUMS`, verified by downloading it.
        (Tool::YtDlp, "linux") => {
            Some("babeaad74de6d6457ea026b3934fff8de57e0d65a353d93895957af07c427046")
        }
        (Tool::YtDlp, "macos") => {
            Some("4cc85940e10e5d7f8705d1461dba87fda6d9f703fc3ea3de978349c4492c1417")
        }
        (Tool::YtDlp, "windows") => {
            Some("ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5")
        }
        // BtbN autobuild-2026-12-11-12-45 `checksums.sha256`, verified by
        // downloading it. The linuxarm64 asset of the same build
        // (e4fb0162…) is deliberately not selected: see asset_file_name.
        (Tool::Ffmpeg, "linux") => {
            Some("9077fa82c2d54c6322c0d094ae4a174efd423e87acebe8653fe5e8de989f0911")
        }
        (Tool::Ffmpeg, "windows") => {
            Some("a225e9a7a1e51cf153ee24190fc128853c6c989874fb04d30cff130072291e3d")
        }
        _ => None,
    }
}

/// Trimmed, non-empty value of environment variable `name`, if any.
/// Shared by the per-tool provisioning overrides below (test hooks).
fn env_override(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Environment override for the ffmpeg archive URL, when set and
/// non-empty. Test hook (fixture-server e2e): lets tests point
/// provisioning at a local archive instead of the pinned BtbN URL.
fn ffmpeg_url_override() -> Option<String> {
    env_override("PLAYR_FFMPEG_ARCHIVE_URL")
}

/// Environment override for the ffmpeg archive SHA-256, when set and
/// non-empty. Test hook paired with [`ffmpeg_url_override`].
fn ffmpeg_sha256_override() -> Option<String> {
    env_override("PLAYR_FFMPEG_SHA256")
}

/// Environment override for the yt-dlp binary URL, when set and
/// non-empty. Test hook (fixture-server e2e): lets tests point the
/// outdated-extractor heal (`provision_force`) at a local fake binary
/// instead of the pinned GitHub release, so the heal-and-retry paths
/// are testable offline. Paired with [`ytdlp_sha256_override`].
fn ytdlp_url_override() -> Option<String> {
    env_override("PLAYR_YTDLP_URL")
}

/// Environment override for the yt-dlp binary SHA-256, when set and
/// non-empty. Test hook paired with [`ytdlp_url_override`].
fn ytdlp_sha256_override() -> Option<String> {
    env_override("PLAYR_YTDLP_SHA256")
}

/// Full spec for `tool` on `os`, or `None` when no pinned build exists
/// for that OS (e.g. `ffmpeg` on macOS, where BtbN publishes none).
/// Pure except for URL formatting and — for `ffmpeg` only — the
/// `PLAYR_FFMPEG_ARCHIVE_URL` / `PLAYR_FFMPEG_SHA256` test overrides
/// (ffmpeg) and `PLAYR_YTDLP_URL` / `PLAYR_YTDLP_SHA256` (yt-dlp):
/// when either is set, it replaces that field of the pinned spec (and
/// can synthesise a spec on an OS with no pinned build).
#[must_use]
pub(crate) fn spec(tool: Tool, os: &str) -> Option<ToolSpec> {
    let pinned_file = asset_file_name(tool, os);
    let pinned_sha = asset_sha256(tool, os);
    let kind = match tool {
        Tool::YtDlp => InstallKind::DirectBinary,
        Tool::Ffmpeg => InstallKind::Archive,
    };
    if tool == Tool::YtDlp {
        let url_override = ytdlp_url_override();
        let sha_override = ytdlp_sha256_override();
        if url_override.is_some() || sha_override.is_some() {
            let file_name = pinned_file.map_or_else(
                || {
                    url_override
                        .as_deref()
                        .and_then(|url| url.rsplit('/').next())
                        .filter(|name| !name.is_empty())
                        .unwrap_or("yt-dlp")
                        .to_string()
                },
                ToString::to_string,
            );
            let sha256 = sha_override.or_else(|| pinned_sha.map(ToString::to_string))?;
            let url = url_override.unwrap_or_else(|| {
                format!(
                    "https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/{file_name}"
                )
            });
            return Some(ToolSpec {
                tool,
                file_name,
                url,
                sha256,
                kind,
            });
        }
    }
    if tool == Tool::Ffmpeg {
        let url_override = ffmpeg_url_override();
        let sha_override = ffmpeg_sha256_override();
        if url_override.is_some() || sha_override.is_some() {
            let file_name = pinned_file.map_or_else(
                || {
                    url_override
                        .as_deref()
                        .and_then(|url| url.rsplit('/').next())
                        .filter(|name| !name.is_empty())
                        .unwrap_or("ffmpeg.tar.xz")
                        .to_string()
                },
                ToString::to_string,
            );
            let sha256 = sha_override.or_else(|| pinned_sha.map(ToString::to_string))?;
            let url = url_override.unwrap_or_else(|| {
                format!(
                    "https://github.com/BtbN/FFmpeg-Builds/releases/download/{FFMPEG_TAG}/{file_name}"
                )
            });
            return Some(ToolSpec {
                tool,
                file_name,
                url,
                sha256,
                kind,
            });
        }
    }
    let file_name = pinned_file?.to_string();
    let sha256 = pinned_sha?.to_string();
    let url = match tool {
        Tool::YtDlp => format!(
            "https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/{file_name}"
        ),
        Tool::Ffmpeg => format!(
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/{FFMPEG_TAG}/{file_name}"
        ),
    };
    Some(ToolSpec {
        tool,
        file_name,
        url,
        sha256,
        kind,
    })
}

/// Directory provisioned tools live in: `$XDG_DATA_HOME/playr/tools`
/// when `data_home` is given and non-empty, else
/// `$HOME/.local/share/playr/tools` when `home` is given and non-empty,
/// else the relative `.local/share/playr/tools`. Pure: the caller reads
/// the environment (see [`default_tools_dir`]).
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

/// [`tools_dir`] with the real environment: `XDG_DATA_HOME`, else `HOME`.
#[must_use]
pub(crate) fn default_tools_dir() -> PathBuf {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    tools_dir(data_home.as_deref(), home.as_deref())
}

/// Path of the provisioned `tool` inside `dir` for `os`, if the file
/// exists there (and, on Unix, has an executable bit set).
///
/// Presence only: the checksum is verified at install time, not on
/// every resolution, matching how a system-installed tool is trusted.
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

/// [`provisioned_path_in`] for the current OS.
#[must_use]
pub(crate) fn provisioned_path(tool: Tool, dir: &Path) -> Option<PathBuf> {
    provisioned_path_in(tool, std::env::consts::OS, dir)
}

/// Lowercase hex SHA-256 of `bytes`.
#[must_use]
#[allow(
    dead_code,
    reason = "test fixture helper: production code hashes files via sha256_file; \
              this in-memory form pins the known-answer vectors in tests"
)]
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex_string(&Sha256::digest(bytes))
}

/// Lowercase hex encoding of `digest`.
fn hex_string(digest: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push(char::from(HEX[usize::from(byte >> 4)]));
        hex.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    hex
}

/// Lowercase hex SHA-256 of the file at `path`, streamed.
///
/// # Errors
///
/// Propagates [`Error::Io`] when the file cannot be read.
pub(crate) fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex_string(&hasher.finalize()))
}

/// Verify `src` against `expected_sha256` and install it as `dest`:
/// copy to a staging name beside `dest`, chmod `0o755` on Unix, then
/// rename into place (so `dest` never holds a partial file). A checksum
/// mismatch installs nothing.
///
/// # Errors
///
/// Returns [`Error::ToolChecksumMismatch`] when the digest differs and
/// [`Error::Io`] on filesystem failures.
fn install_verified_file(
    tool: Tool,
    src: &Path,
    dest: &Path,
    expected_sha256: &str,
) -> Result<PathBuf> {
    let actual = sha256_file(src)?;
    if !actual.eq_ignore_ascii_case(expected_sha256) {
        return Err(Error::ToolChecksumMismatch { tool: tool.name() });
    }
    copy_installed_file(tool, src, dest)
}

/// Copy `src` to `dest` via a staging name beside `dest`, chmod
/// `0o755` on Unix, then rename into place (so `dest` never holds a
/// partial file).
fn copy_installed_file(tool: Tool, src: &Path, dest: &Path) -> Result<PathBuf> {
    let staging = dest.with_file_name(format!(
        "{}.installing",
        dest.file_name().map_or_else(
            || tool.name().to_string(),
            |n| n.to_string_lossy().into_owned()
        )
    ));
    fs::copy(src, &staging)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&staging, fs::Permissions::from_mode(0o755))?;
    }
    fs::rename(&staging, dest)?;
    Ok(dest.to_path_buf())
}

/// `tar` extraction flag for an archive: `-xJf` for `.tar.xz` (the
/// Linux BtbN asset), `-xf` otherwise. GNU `tar -xf` auto-detects
/// compression for `.tar.gz`/`.tar.xz`/`.tar.bz2`; bsdtar (the `tar`
/// shipped with Windows and macOS) additionally reads `.zip` with
/// `-xf`, which covers the Windows BtbN asset. A GNU-tar-only system
/// cannot read the zip — documented on [`install_from_archive`].
fn tar_extract_flag(file_name: &str, archive_path: &Path) -> &'static str {
    let in_name = file_name.to_ascii_lowercase();
    let in_path = archive_path.to_string_lossy().to_ascii_lowercase();
    if in_name.ends_with(".tar.xz") || in_path.ends_with(".tar.xz") {
        "-xJf"
    } else {
        "-xf"
    }
}

/// Locate the tool binary inside an extracted archive tree: walk every
/// directory under `root` for a file named like the installed tool
/// (`ffmpeg` / `ffmpeg.exe`), preferring one directly under a `bin/`
/// directory (the BtbN layout `ffmpeg-<ver>-<os>-gpl-<ver>/bin/ffmpeg`),
/// then the shallowest path, then lexicographically for determinism.
fn find_tool_binary(root: &Path, tool: Tool) -> Option<PathBuf> {
    let wanted: Vec<String> = [
        installed_file_name(tool, std::env::consts::OS).to_string(),
        "ffmpeg".to_string(),
        "ffmpeg.exe".to_string(),
    ]
    .into_iter()
    .collect();
    let mut candidates: Vec<PathBuf> = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file()
                && path.file_name().is_some_and(|name| {
                    wanted
                        .iter()
                        .any(|w| name.to_string_lossy().eq_ignore_ascii_case(w))
                })
            {
                candidates.push(path);
            }
        }
    }
    candidates.sort_by_key(|path| {
        let in_bin = path
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name.eq_ignore_ascii_case("bin"));
        (
            usize::from(!in_bin),
            path.components().count(),
            path.to_string_lossy().into_owned(),
        )
    });
    candidates.into_iter().next()
}

/// Install `tool` into `dir` from an already-downloaded local archive
/// at `archive_path`, using the spec for this OS (see [`spec`], which
/// honours the ffmpeg env overrides). This is the testable core of
/// archive provisioning; [`provision`] is a thin download on top.
///
/// # Errors
///
/// Returns [`Error::ToolChecksumMismatch`] when the archive fails
/// verification against the spec, [`Error::ToolDownloadFailed`] when
/// no pinned build exists for this OS (e.g. ffmpeg on macOS), when
/// `tar` cannot be run or fails, or when the archive contains no tool
/// binary, and [`Error::Io`] on filesystem failures.
pub(crate) fn install_from_archive(archive_path: &Path, tool: Tool, dir: &Path) -> Result<PathBuf> {
    let os = std::env::consts::OS;
    let spec = spec(tool, os).ok_or_else(|| Error::ToolDownloadFailed {
        tool: tool.name(),
        detail: format!(
            "no pinned {name} build is available for this platform; \
             install {name} manually for now",
            name = tool.name()
        ),
    })?;
    install_from_archive_with_spec(archive_path, tool, dir, &spec)
}

/// [`install_from_archive`] against an explicit `spec` (the unit-test
/// core: tests build a real archive in-process and pin its digest
/// here, with no environment or network involved).
///
/// The archive's SHA-256 is verified first, then it is extracted with
/// a system `tar` subprocess (`tar -xJf` for `.tar.xz`, `tar -xf`
/// otherwise — bsdtar reads `.zip`, see [`tar_extract_flag`]) into a
/// temporary directory inside `dir` that is always removed afterwards
/// (cleanup failures are debug-logged only). The binary found by
/// [`find_tool_binary`] is copied to the installed name and chmodded
/// executable on Unix. A missing/unspawnable `tar` is reported as a
/// structured [`Error::ToolDownloadFailed`] mentioning `tar`.
///
/// # Errors
///
/// As [`install_from_archive`].
fn install_from_archive_with_spec(
    archive_path: &Path,
    tool: Tool,
    dir: &Path,
    spec: &ToolSpec,
) -> Result<PathBuf> {
    let actual = sha256_file(archive_path)?;
    if !actual.eq_ignore_ascii_case(&spec.sha256) {
        return Err(Error::ToolChecksumMismatch { tool: tool.name() });
    }
    fs::create_dir_all(dir)?;
    let extract_tmp = dir.join(format!("{}-extract.tmp", tool.name()));
    if extract_tmp.exists() {
        if let Err(error) = fs::remove_dir_all(&extract_tmp) {
            tracing::debug!(path = %extract_tmp.display(), %error, "could not clear stale extract dir");
        }
    }
    fs::create_dir_all(&extract_tmp)?;
    let result = install_extracted_archive(archive_path, tool, dir, spec, &extract_tmp);
    if let Err(error) = fs::remove_dir_all(&extract_tmp) {
        tracing::debug!(path = %extract_tmp.display(), %error, "could not remove extract dir");
    }
    result
}

/// Extract `archive_path` into `extract_tmp` and install the binary
/// found there as `tool` in `dir`. Split out so the caller can
/// guarantee `extract_tmp` cleanup on every path.
fn install_extracted_archive(
    archive_path: &Path,
    tool: Tool,
    dir: &Path,
    spec: &ToolSpec,
    extract_tmp: &Path,
) -> Result<PathBuf> {
    let output = std::process::Command::new("tar")
        // The flag carries its own `f` (`-xJf` / `-xf`): the archive
        // path is its argument, so no separate `-f` may follow.
        .arg(tar_extract_flag(&spec.file_name, archive_path))
        .arg(archive_path)
        .arg("-C")
        .arg(extract_tmp)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|error| Error::ToolDownloadFailed {
            tool: tool.name(),
            detail: format!(
                "failed to run `tar` to extract {}: {error}; \
                 install `tar` (and {name}, or bsdtar for zip archives) manually for now",
                spec.file_name,
                name = tool.name(),
            ),
        })?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail = detail
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("tar exited unsuccessfully");
        return Err(Error::ToolDownloadFailed {
            tool: tool.name(),
            detail: format!("`tar` failed to extract {}: {detail}", spec.file_name),
        });
    }
    let found = find_tool_binary(extract_tmp, tool).ok_or_else(|| Error::ToolDownloadFailed {
        tool: tool.name(),
        detail: format!(
            "no {} binary found in archive {}",
            tool.name(),
            spec.file_name
        ),
    })?;
    let dest = dir.join(installed_file_name(tool, std::env::consts::OS));
    copy_installed_file(tool, &found, &dest)
}

/// Install `tool` into `dir` from an already-downloaded local file
/// `src`, verifying it against the pinned checksum for this OS. This is
/// the testable core of [`provision`]: the network half is a thin ureq fetch
/// invocation on top of it.
///
/// # Errors
///
/// Returns [`Error::ToolDownloadFailed`] when no pinned build exists
/// for this OS, when an archive tool cannot be extracted (see
/// [`install_from_archive`]), [`Error::ToolChecksumMismatch`] when
/// `src` fails verification, and [`Error::Io`] on filesystem failures.
pub(crate) fn install_from_file(tool: Tool, src: &Path, dir: &Path) -> Result<PathBuf> {
    let os = std::env::consts::OS;
    let spec = spec(tool, os).ok_or_else(|| Error::ToolDownloadFailed {
        tool: tool.name(),
        detail: format!(
            "no pinned {name} build is available for this platform; \
             install {name} manually for now",
            name = tool.name()
        ),
    })?;
    if spec.kind == InstallKind::Archive {
        return install_from_archive(src, tool, dir);
    }
    fs::create_dir_all(dir)?;
    let dest = dir.join(installed_file_name(tool, os));
    install_verified_file(tool, src, &dest, &spec.sha256)
}

/// Download `url` in full with ureq (300 s global timeout, 512 MiB
/// cap — the pinned ffmpeg archive is well under that). Shared by the
/// direct-binary and archive provisioning paths.
fn download_bytes(tool: Tool, url: &str) -> Result<Vec<u8>> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(300)))
            .build(),
    );
    let mut response = agent
        .get(url)
        .call()
        .map_err(|error| Error::ToolDownloadFailed {
            tool: tool.name(),
            detail: format!("download of {url} failed: {error}"),
        })?;
    response
        .body_mut()
        .with_config()
        .limit(512 * 1024 * 1024)
        .read_to_vec()
        .map_err(|error| Error::ToolDownloadFailed {
            tool: tool.name(),
            detail: format!("download of {url} failed: {error}"),
        })
}

/// Provision `tool` into the default tools directory (see
/// [`default_tools_dir`]); see [`provision_in`].
///
/// # Errors
///
/// As [`provision_in`].
pub(crate) fn provision(tool: Tool) -> Result<PathBuf> {
    provision_in(tool, &default_tools_dir())
}

/// Force-provision `tool` into the default tools directory, re-downloading
/// even when a copy is already provisioned (the outdated-extractor heal:
/// the existing copy is exactly what is stale).
///
/// # Errors
///
/// As [`provision_in`].
pub(crate) fn provision_force(tool: Tool) -> Result<PathBuf> {
    provision_in_force(tool, &default_tools_dir(), true)
}

/// Provision `tool` into `dir`: return the already-provisioned path if
/// present, otherwise download the pinned asset over HTTPS (ureq, the same
/// subprocess-to-file style as the search fetches), verify its SHA-256,
/// and install it (directly, or — for archive tools such as `ffmpeg` —
/// by extracting it with `tar`; see [`install_from_archive`]). The
/// network path is intentionally not exercised by the unit test suite
/// (no network in tests); [`install_from_file`] is the tested core.
///
/// # Errors
///
/// Returns [`Error::ToolDownloadFailed`] when no pinned build exists
/// for this OS (e.g. `ffmpeg` on macOS: install it manually), when the
/// download or an archive extraction fails;
/// [`Error::ToolChecksumMismatch`] when the download fails verification;
/// and [`Error::Io`] on filesystem failures.
pub(crate) fn provision_in(tool: Tool, dir: &Path) -> Result<PathBuf> {
    provision_in_force(tool, dir, false)
}

/// [`provision_in`] with an explicit `force`: when `force` is set an
/// already-provisioned copy is re-downloaded instead of returned.
fn provision_in_force(tool: Tool, dir: &Path, force: bool) -> Result<PathBuf> {
    if !force {
        if let Some(path) = provisioned_path(tool, dir) {
            return Ok(path);
        }
    }
    // Resolve the spec before any download: a tool with no pinned
    // build for this OS (ffmpeg on macOS) fails here, before network.
    let spec = spec(tool, std::env::consts::OS).ok_or_else(|| Error::ToolDownloadFailed {
        tool: tool.name(),
        detail: format!(
            "no pinned {} build is available for this platform; \
             install {} manually for now",
            tool.name(),
            tool.name()
        ),
    })?;
    fs::create_dir_all(dir)?;
    eprintln!("playr: downloading {} …", tool.name());
    let tmp = dir.join(format!("{}.tmp-download", spec.file_name));
    let bytes = match download_bytes(tool, &spec.url) {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            return Err(error);
        }
    };
    if let Err(error) = fs::write(&tmp, &bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(Error::Io(error));
    }

    let installed = install_from_file(tool, &tmp, dir);
    let _ = fs::remove_file(&tmp);
    installed
}

/// Resolve the `yt-dlp` binary to run for a requested name: when the
/// request is the bare default `"yt-dlp"` and it is not on `PATH`, fall
/// back to an already-provisioned copy in the default tools directory.
/// Anything else (an explicit path or name) is returned unchanged, and
/// nothing is ever downloaded here.
#[must_use]
pub(crate) fn resolve_ytdlp_bin(requested: &str) -> String {
    if requested == "yt-dlp" && !command_exists("yt-dlp") {
        if let Some(path) = provisioned_path(Tool::YtDlp, &default_tools_dir()) {
            return path.to_string_lossy().into_owned();
        }
    }
    requested.to_string()
}

/// First non-empty, trimmed line of `--version` output. Pure.
#[must_use]
pub(crate) fn parse_version_output(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(ToOwned::to_owned)
}

/// Probe `bin --version`: the first output line when the process runs
/// and exits successfully, else `None` (missing, unspawnable, or failed).
#[must_use]
pub(crate) fn probe_version(bin: &str) -> Option<String> {
    let output = std::process::Command::new(bin)
        .arg("--version")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_version_output(&String::from_utf8_lossy(&output.stdout))
}

/// Whether auto-provisioning may replace `requested`: only the bare
/// default name may be silently swapped for a managed copy — an
/// explicit path/name chosen by the user is never overridden.
#[must_use]
pub(crate) fn may_auto_provision(requested: &str, auto_allowed: bool) -> bool {
    auto_allowed && requested == "yt-dlp"
}

/// Pure auto-heal decision for a missing tool: provision only the bare
/// default name, only when it does not already exist, and only when
/// auto-download is allowed (`PLAYR_NO_AUTO_DOWNLOAD` unset).
#[must_use]
pub(crate) fn should_provision(requested: &str, exists: bool, auto_allowed: bool) -> bool {
    may_auto_provision(requested, auto_allowed) && !exists
}

/// Whether `PLAYR_NO_AUTO_DOWNLOAD` permits auto-provisioning: unset or
/// empty permits; any non-empty value opts out.
#[must_use]
pub(crate) fn auto_download_allowed() -> bool {
    std::env::var_os("PLAYR_NO_AUTO_DOWNLOAD").is_none_or(|value| value.is_empty())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::sync::{Mutex, MutexGuard};

    use super::*;

    /// Serialises tests that read `PLAYR_FFMPEG_*` overrides through
    /// [`spec`]: the environment is process-global, so the override
    /// test and the pinned-spec test must not run concurrently.
    static SPEC_ENV_LOCK: Mutex<()> = Mutex::new(());

    fn lock_spec_env() -> MutexGuard<'static, ()> {
        // Recover a poisoned lock (a panicked override test must not
        // cascade into unrelated failures).
        SPEC_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn sha256_matches_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn asset_names_per_os() {
        assert_eq!(asset_file_name(Tool::YtDlp, "linux"), Some("yt-dlp_linux"));
        assert_eq!(asset_file_name(Tool::YtDlp, "macos"), Some("yt-dlp_macos"));
        assert_eq!(asset_file_name(Tool::YtDlp, "windows"), Some("yt-dlp.exe"));
        assert_eq!(asset_file_name(Tool::YtDlp, "freebsd"), None);

        let ffmpeg_linux = asset_file_name(Tool::Ffmpeg, "linux").expect("linux ffmpeg asset");
        assert!(ffmpeg_linux.ends_with(".tar.xz"), "{ffmpeg_linux}");
        let ffmpeg_win = asset_file_name(Tool::Ffmpeg, "windows").expect("windows ffmpeg asset");
        assert!(
            Path::new(ffmpeg_win)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip")),
            "{ffmpeg_win}"
        );
        // No BtbN macOS build is pinned: spec/resolution only.
        assert_eq!(asset_file_name(Tool::Ffmpeg, "macos"), None);
        assert_eq!(asset_file_name(Tool::Ffmpeg, "freebsd"), None);
    }

    #[test]
    fn installed_names_per_os() {
        assert_eq!(installed_file_name(Tool::YtDlp, "linux"), "yt-dlp");
        assert_eq!(installed_file_name(Tool::YtDlp, "macos"), "yt-dlp");
        assert_eq!(installed_file_name(Tool::YtDlp, "windows"), "yt-dlp.exe");
        assert_eq!(installed_file_name(Tool::Ffmpeg, "linux"), "ffmpeg");
        assert_eq!(installed_file_name(Tool::Ffmpeg, "windows"), "ffmpeg.exe");
    }

    #[test]
    fn specs_pin_version_url_and_checksum() {
        // Held against the env-override test below, which mutates the
        // process environment that `spec` reads for ffmpeg.
        let _env = lock_spec_env();
        let linux = spec(Tool::YtDlp, "linux").expect("linux yt-dlp spec");
        assert_eq!(linux.file_name, "yt-dlp_linux");
        assert_eq!(
            linux.url,
            "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.06/yt-dlp_linux"
        );
        assert_eq!(linux.sha256.len(), 64);
        assert_eq!(linux.kind, InstallKind::DirectBinary);

        let macos = spec(Tool::YtDlp, "macos").expect("macos yt-dlp spec");
        assert!(macos.url.ends_with("/yt-dlp_macos"), "{}", macos.url);
        let windows = spec(Tool::YtDlp, "windows").expect("windows yt-dlp spec");
        assert!(windows.url.ends_with("/yt-dlp.exe"), "{}", windows.url);
        assert!(spec(Tool::YtDlp, "freebsd").is_none());

        let ffmpeg = spec(Tool::Ffmpeg, "linux").expect("linux ffmpeg spec");
        assert_eq!(ffmpeg.kind, InstallKind::Archive);
        assert!(ffmpeg.url.contains(FFMPEG_TAG), "{}", ffmpeg.url);
        assert_eq!(ffmpeg.sha256.len(), 64);
        assert!(spec(Tool::Ffmpeg, "macos").is_none());
    }

    #[test]
    fn tools_dir_prefers_data_home_then_home() {
        let data = Path::new("/data");
        let home = Path::new("/home/user");
        assert_eq!(
            tools_dir(Some(data), Some(home)),
            Path::new("/data/playr/tools")
        );
        assert_eq!(
            tools_dir(None, Some(home)),
            Path::new("/home/user/.local/share/playr/tools")
        );
        // Empty values count as absent (an empty XDG_DATA_HOME/HOME).
        assert_eq!(
            tools_dir(Some(Path::new("")), Some(home)),
            Path::new("/home/user/.local/share/playr/tools")
        );
        assert_eq!(
            tools_dir(None, None),
            PathBuf::from(".local/share/playr/tools")
        );
    }

    #[test]
    fn provisioned_path_requires_existing_executable() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(provisioned_path_in(Tool::YtDlp, "linux", dir.path()).is_none());

        let file = dir.path().join("yt-dlp");
        fs::write(&file, b"fake").expect("write fixture");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            // Not executable yet: not a usable provisioned tool.
            assert!(provisioned_path_in(Tool::YtDlp, "linux", dir.path()).is_none());
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        assert_eq!(
            provisioned_path_in(Tool::YtDlp, "linux", dir.path()),
            Some(file.clone())
        );
        // Windows naming is a different candidate file in the same dir.
        assert!(provisioned_path_in(Tool::YtDlp, "windows", dir.path()).is_none());
        let exe = dir.path().join("yt-dlp.exe");
        fs::write(&exe, b"fake").expect("write fixture");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        assert_eq!(
            provisioned_path_in(Tool::YtDlp, "windows", dir.path()),
            Some(exe)
        );
    }

    #[test]
    fn install_verified_file_checks_digest_and_installs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("download");
        let dest_dir = dir.path().join("tools");
        fs::create_dir_all(&dest_dir).expect("mkdir");
        let dest = dest_dir.join("yt-dlp");
        let mut fixture = fs::File::create(&src).expect("create fixture");
        fixture.write_all(b"abc").expect("write fixture");
        drop(fixture);

        // Wrong digest: structured mismatch, nothing installed.
        let error = install_verified_file(Tool::YtDlp, &src, &dest, &"0".repeat(64))
            .expect_err("bad checksum must fail");
        assert!(matches!(
            error,
            Error::ToolChecksumMismatch { tool: "yt-dlp" }
        ));
        assert!(!dest.exists());

        let installed =
            install_verified_file(Tool::YtDlp, &src, &dest, &sha256_hex(b"abc")).expect("install");
        assert_eq!(installed, dest);
        assert_eq!(fs::read(&dest).expect("read installed"), b"abc");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&dest).expect("metadata").permissions().mode();
            assert_eq!(mode & 0o777, 0o755, "installed tool is executable");
        }
        // And resolution now finds it.
        assert_eq!(
            provisioned_path_in(Tool::YtDlp, "linux", &dest_dir),
            Some(dest)
        );
    }

    #[test]
    fn install_from_file_rejects_wrong_tool_bytes_and_archives() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("download");
        fs::write(&src, b"not the pinned yt-dlp").expect("write fixture");

        // On this (linux/macos/windows) test host the pinned yt-dlp digest
        // cannot match the fixture, so install_from_file must refuse.
        if spec(Tool::YtDlp, std::env::consts::OS).is_some() {
            let error = install_from_file(Tool::YtDlp, &src, dir.path())
                .expect_err("fixture is not the pinned binary");
            assert!(matches!(
                error,
                Error::ToolChecksumMismatch { tool: "yt-dlp" }
            ));
        }

        // ffmpeg installs from an archive (where a spec exists): the
        // fixture bytes fail the pinned archive digest before any
        // extraction is attempted.
        if spec(Tool::Ffmpeg, std::env::consts::OS).is_some() {
            let error = install_from_file(Tool::Ffmpeg, &src, dir.path())
                .expect_err("fixture is not the pinned ffmpeg archive");
            assert!(matches!(
                error,
                Error::ToolChecksumMismatch { tool: "ffmpeg" }
            ));
        }
    }

    #[test]
    fn provision_in_returns_existing_without_downloading() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir
            .path()
            .join(installed_file_name(Tool::YtDlp, std::env::consts::OS));
        fs::write(&file, b"already here").expect("write fixture");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        // Already provisioned: no download, no network, straight back.
        assert_eq!(
            provision_in(Tool::YtDlp, dir.path()).expect("provisioned"),
            file
        );
    }

    #[test]
    fn provision_in_ffmpeg_without_a_spec_is_deferred_not_downloaded() {
        // Only an OS with no pinned build (macOS) reaches this path
        // without the network: it must fail before any download. On
        // Linux/Windows a spec exists, so provisioning would download
        // — the unit suite never does that (no network in tests).
        if spec(Tool::Ffmpeg, std::env::consts::OS).is_some() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let error = provision_in(Tool::Ffmpeg, dir.path()).expect_err("deferred");
        assert!(matches!(
            error,
            Error::ToolDownloadFailed { tool: "ffmpeg", .. }
        ));
        assert!(!dir
            .path()
            .join(installed_file_name(Tool::Ffmpeg, std::env::consts::OS))
            .exists());
    }

    /// Build a real `.tar.xz` in-test with the system `tar`: a tree
    /// `ffmpeg-test/bin/ffmpeg` holding a fake-ffmpeg script (or, with
    /// `with_binary = false`, no ffmpeg at all). Returns the archive
    /// path and its SHA-256. Unix only: the script needs a shebang.
    #[cfg(unix)]
    fn make_ffmpeg_archive(root: &Path, with_binary: bool) -> (PathBuf, String) {
        use std::os::unix::fs::PermissionsExt as _;
        let staging = root.join("src");
        let bin = staging.join("ffmpeg-test").join("bin");
        fs::create_dir_all(&bin).expect("mkdir archive tree");
        if with_binary {
            let fake = bin.join("ffmpeg");
            fs::write(&fake, "#!/bin/sh\necho 'ffmpeg version 9.9-test'\n")
                .expect("write fake ffmpeg");
            fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).expect("chmod fake");
        } else {
            fs::write(bin.join("README.txt"), "no binary here\n").expect("write readme");
        }
        let archive = root.join("ffmpeg.tar.xz");
        let status = std::process::Command::new("tar")
            .args(["-cJf"])
            .arg(&archive)
            .args(["-C", staging.to_str().expect("utf8 staging")])
            .arg("ffmpeg-test")
            .status()
            .expect("run tar to build fixture archive");
        assert!(status.success(), "tar fixture build failed");
        let sha256 = sha256_file(&archive).expect("hash fixture archive");
        (archive, sha256)
    }

    #[cfg(unix)]
    fn ffmpeg_spec_with_sha256(sha256: &str) -> ToolSpec {
        ToolSpec {
            tool: Tool::Ffmpeg,
            file_name: "ffmpeg.tar.xz".to_string(),
            url: "http://127.0.0.1/ffmpeg.tar.xz".to_string(),
            sha256: sha256.to_string(),
            kind: InstallKind::Archive,
        }
    }

    #[test]
    #[cfg(unix)]
    fn install_from_archive_extracts_the_bin_binary() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let (archive, sha256) = make_ffmpeg_archive(dir.path(), true);
        let spec = ffmpeg_spec_with_sha256(&sha256);
        let tools = dir.path().join("tools");

        let installed = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
            .expect("install ffmpeg from archive");
        assert_eq!(installed, tools.join("ffmpeg"));
        let body = fs::read_to_string(&installed).expect("read installed ffmpeg");
        assert!(body.contains("ffmpeg version 9.9-test"), "{body}");
        let mode = fs::metadata(&installed)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755, "installed ffmpeg is executable");
        assert_eq!(
            provisioned_path_in(Tool::Ffmpeg, "linux", &tools),
            Some(installed)
        );
        // The extract temp dir is always cleaned up.
        assert!(!tools.join("ffmpeg-extract.tmp").exists());
    }

    #[test]
    #[cfg(unix)]
    fn install_from_archive_rejects_a_wrong_sha_without_installing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (archive, _sha256) = make_ffmpeg_archive(dir.path(), true);
        let spec = ffmpeg_spec_with_sha256(&"0".repeat(64));
        let tools = dir.path().join("tools");

        let error = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
            .expect_err("wrong archive checksum must fail");
        assert!(matches!(
            error,
            Error::ToolChecksumMismatch { tool: "ffmpeg" }
        ));
        assert!(!tools.join("ffmpeg").exists());
    }

    #[test]
    #[cfg(unix)]
    fn install_from_archive_rejects_an_archive_without_the_binary() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (archive, sha256) = make_ffmpeg_archive(dir.path(), false);
        let spec = ffmpeg_spec_with_sha256(&sha256);
        let tools = dir.path().join("tools");

        let error = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
            .expect_err("archive without ffmpeg must fail");
        assert!(
            matches!(error, Error::ToolDownloadFailed { tool: "ffmpeg", ref detail } if detail.contains("no ffmpeg binary")),
            "{error:?}"
        );
        assert!(!tools.join("ffmpeg").exists());
        // Cleanup happens on the failure path too.
        assert!(!tools.join("ffmpeg-extract.tmp").exists());
    }

    #[test]
    #[cfg(unix)]
    fn install_from_archive_honours_the_spec_env_overrides() {
        // The env-driven wrapper: `spec()` reads PLAYR_FFMPEG_* so a
        // fixture archive can be pinned without touching the real
        // BtbN checksum. Locked against `specs_pin_version_url_and_checksum`.
        let _env = lock_spec_env();
        let dir = tempfile::tempdir().expect("tempdir");
        let (archive, sha256) = make_ffmpeg_archive(dir.path(), true);
        let tools = dir.path().join("tools");
        // Serialised by SPEC_ENV_LOCK and restored immediately below.
        std::env::set_var("PLAYR_FFMPEG_ARCHIVE_URL", "http://127.0.0.1/ffmpeg.tar.xz");
        std::env::set_var("PLAYR_FFMPEG_SHA256", &sha256);
        let result = install_from_archive(&archive, Tool::Ffmpeg, &tools);
        std::env::remove_var("PLAYR_FFMPEG_ARCHIVE_URL");
        std::env::remove_var("PLAYR_FFMPEG_SHA256");
        let installed = result.expect("install via env-overridden spec");
        assert_eq!(installed, tools.join("ffmpeg"));
        assert!(installed.exists());
    }

    #[test]
    fn spec_honours_the_ytdlp_env_overrides() {
        // Locked against `specs_pin_version_url_and_checksum` and the
        // ffmpeg override test: `spec()` reads the process environment.
        let _env = lock_spec_env();
        std::env::set_var("PLAYR_YTDLP_URL", "http://127.0.0.1/yt-dlp_fake");
        std::env::set_var("PLAYR_YTDLP_SHA256", "a".repeat(64));
        let overridden = spec(Tool::YtDlp, "linux").expect("overridden yt-dlp spec");
        std::env::remove_var("PLAYR_YTDLP_URL");
        std::env::remove_var("PLAYR_YTDLP_SHA256");
        assert_eq!(overridden.url, "http://127.0.0.1/yt-dlp_fake");
        assert_eq!(overridden.sha256, "a".repeat(64));
        // Pinned file name/kind are kept on a pinned OS.
        assert_eq!(overridden.file_name, "yt-dlp_linux");
        assert_eq!(overridden.kind, InstallKind::DirectBinary);
        // Unset again: back to the pinned GitHub URL.
        let pinned = spec(Tool::YtDlp, "linux").expect("pinned yt-dlp spec");
        assert!(pinned.url.contains("github.com/yt-dlp"), "{}", pinned.url);
    }

    #[test]
    fn find_tool_binary_prefers_bin_over_a_stray_copy() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        let bin = root.join("ffmpeg-test").join("bin");
        fs::create_dir_all(&bin).expect("mkdir bin");
        fs::write(bin.join("ffmpeg"), b"real").expect("write bin ffmpeg");
        fs::write(root.join("ffmpeg"), b"stray").expect("write stray ffmpeg");
        assert_eq!(
            find_tool_binary(root, Tool::Ffmpeg).expect("a candidate"),
            bin.join("ffmpeg")
        );
    }

    #[test]
    fn explicit_ytdlp_bin_is_never_rewritten() {
        assert_eq!(
            resolve_ytdlp_bin("/opt/custom/yt-dlp"),
            "/opt/custom/yt-dlp"
        );
        assert_eq!(resolve_ytdlp_bin("yt-dlp-custom"), "yt-dlp-custom");
    }

    #[test]
    fn version_output_parsing_takes_the_first_non_empty_line() {
        assert_eq!(
            parse_version_output("2026.12.06\nsecond line\n").as_deref(),
            Some("2026.12.06")
        );
        assert_eq!(
            parse_version_output("\n  2026.12.06  \n").as_deref(),
            Some("2026.12.06")
        );
        assert_eq!(parse_version_output(""), None);
        assert_eq!(parse_version_output("\n  \n"), None);
        assert_eq!(
            parse_version_output("yt-dlp 2024.01.01").as_deref(),
            Some("yt-dlp 2024.01.01")
        );
    }

    #[test]
    fn probe_version_of_a_missing_binary_is_none() {
        assert_eq!(probe_version("definitely-not-a-real-yt-dlp-xyz"), None);
    }

    #[test]
    fn should_provision_only_for_the_missing_bare_default_name() {
        // Bare default, missing, auto allowed -> provision.
        assert!(should_provision("yt-dlp", false, true));
        // Already present -> nothing to heal.
        assert!(!should_provision("yt-dlp", true, true));
        // Opted out via PLAYR_NO_AUTO_DOWNLOAD -> nothing.
        assert!(!should_provision("yt-dlp", false, false));
        // An explicit path/name is the user's choice, never replaced.
        assert!(!should_provision("/opt/custom/yt-dlp", false, true));
        assert!(!should_provision("yt-dlp-custom", false, true));
        assert!(may_auto_provision("yt-dlp", true));
        assert!(!may_auto_provision("yt-dlp", false));
        assert!(!may_auto_provision("/opt/yt-dlp", true));
    }

    #[test]
    fn sha256_file_streams_the_same_digest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("fixture");
        fs::write(&path, b"abc").expect("write fixture");
        assert_eq!(sha256_file(&path).expect("hash"), sha256_hex(b"abc"));
    }
}
