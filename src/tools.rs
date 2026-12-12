//! Self-provisioned external tools (`yt-dlp`, and `ffmpeg` by spec).
//!
//! playr normally shells out to a system `yt-dlp`. This module pins one
//! known release of each supported tool together with the SHA-256 that
//! upstream publishes for it, resolves where a provisioned copy would
//! live, and can download + verify + install a copy into playr's own data
//! directory (`$XDG_DATA_HOME/playr/tools`, else
//! `~/.local/share/playr/tools`) so no manual install is needed.
//!
//! Scope in this phase: `yt-dlp` is fully provisionable (single-file
//! upstream binaries). `ffmpeg` is spec-and-resolution only: a pinned
//! BtbN build is recorded below (name, URL and checksum verified against
//! upstream), but archives are not extracted yet, so [`provision`] for
//! `ffmpeg` fails with a structured "deferred" error. The reasons are
//! recorded on [`ToolSpec`]: johnvansickle's static builds sit behind a
//! bot wall and use rolling URLs whose checksum would rot, and BtbN
//! publishes no macOS build and ships Windows as `.zip` (not `tar`
//! readable), so clean cross-platform extraction is not yet available.
//! Extraction via a `tar` subprocess for the Linux `.tar.xz` is the
//! obvious follow-up once the other platforms have a story.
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
// `allow` (not `expect`): in test builds the variant *is* constructed,
// so an expectation would be unfulfilled there.
#[allow(
    dead_code,
    reason = "`ffmpeg` is spec/resolution-only this phase; nothing constructs it \
              until the future provisioning command wires it up"
)]
pub(crate) enum Tool {
    /// `yt-dlp`, used to resolve web pages.
    YtDlp,
    /// `ffmpeg`, used to merge/download media (spec only for now).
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
    /// The asset is an archive that must be extracted first. Recorded
    /// as a spec only; provisioning such a tool is a structured error
    /// until extraction lands (see module docs).
    Archive,
}

/// Everything needed to fetch and verify one tool on one OS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolSpec {
    /// Which tool this describes.
    pub(crate) tool: Tool,
    /// Upstream asset file name (the download's file name).
    pub(crate) file_name: &'static str,
    /// Download URL for that asset.
    pub(crate) url: String,
    /// Published SHA-256 of the asset (lowercase hex).
    pub(crate) sha256: &'static str,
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

/// Full spec for `tool` on `os`, or `None` when no pinned build exists
/// for that OS (e.g. `ffmpeg` on macOS). Pure except for URL formatting.
#[must_use]
pub(crate) fn spec(tool: Tool, os: &str) -> Option<ToolSpec> {
    let file_name = asset_file_name(tool, os)?;
    let sha256 = asset_sha256(tool, os)?;
    let url = match tool {
        Tool::YtDlp => format!(
            "https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/{file_name}"
        ),
        Tool::Ffmpeg => format!(
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/{FFMPEG_TAG}/{file_name}"
        ),
    };
    let kind = match tool {
        Tool::YtDlp => InstallKind::DirectBinary,
        Tool::Ffmpeg => InstallKind::Archive,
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

/// Install `tool` into `dir` from an already-downloaded local file
/// `src`, verifying it against the pinned checksum for this OS. This is
/// the testable core of [`provision`]: the network half is a thin ureq fetch
/// invocation on top of it.
///
/// # Errors
///
/// Returns [`Error::ToolDownloadFailed`] when no pinned build exists
/// for this OS or the tool is archive-only (deferred extraction),
/// [`Error::ToolChecksumMismatch`] when `src` fails verification, and
/// [`Error::Io`] on filesystem failures.
pub(crate) fn install_from_file(tool: Tool, src: &Path, dir: &Path) -> Result<PathBuf> {
    let os = std::env::consts::OS;
    let spec = spec(tool, os).ok_or_else(|| Error::ToolDownloadFailed {
        tool: tool.name(),
        detail: format!(
            "no pinned {name} build is available for this platform",
            name = tool.name()
        ),
    })?;
    if spec.kind == InstallKind::Archive {
        return Err(Error::ToolDownloadFailed {
            tool: tool.name(),
            detail: format!(
                "{name} is recorded (pinned {file}) but archive extraction is not \
                 implemented yet; install {name} manually for now",
                name = tool.name(),
                file = spec.file_name,
            ),
        });
    }
    fs::create_dir_all(dir)?;
    let dest = dir.join(installed_file_name(tool, os));
    install_verified_file(tool, src, &dest, spec.sha256)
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
/// and install it. The network path is intentionally not exercised by
/// the test suite (no network in tests); [`install_from_file`] is the
/// tested core.
///
/// # Errors
///
/// Returns [`Error::ToolDownloadFailed`] when no pinned build exists
/// for this OS, when the tool is archive-only, when the download fails,
/// or when the download fails;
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
    // Reuse install_from_file's spec/archive gating before any download.
    // A nonexistent placeholder fails later checks only if we got past
    // this point, which archive/missing-spec tools never do.
    let spec = spec(tool, std::env::consts::OS).ok_or_else(|| Error::ToolDownloadFailed {
        tool: tool.name(),
        detail: format!(
            "no pinned {} build is available for this platform",
            tool.name()
        ),
    })?;
    if spec.kind == InstallKind::Archive {
        return Err(Error::ToolDownloadFailed {
            tool: tool.name(),
            detail: format!(
                "{} is recorded (pinned {}) but archive extraction is not \
                 implemented yet; install {} manually for now",
                tool.name(),
                spec.file_name,
                tool.name(),
            ),
        });
    }
    fs::create_dir_all(dir)?;
    eprintln!("playr: downloading {} …", tool.name());
    let tmp = dir.join(format!("{}.tmp-download", spec.file_name));
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(300)))
            .build(),
    );
    let download = (|| -> Result<Vec<u8>, Error> {
        let mut response =
            agent
                .get(&spec.url)
                .call()
                .map_err(|error| Error::ToolDownloadFailed {
                    tool: tool.name(),
                    detail: format!("download of {} failed: {error}", spec.url),
                })?;
        response
            .body_mut()
            .with_config()
            .limit(512 * 1024 * 1024)
            .read_to_vec()
            .map_err(|error| Error::ToolDownloadFailed {
                tool: tool.name(),
                detail: format!("download of {} failed: {error}", spec.url),
            })
    })();
    let bytes = match download {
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

    use super::*;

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

        // ffmpeg is archive-only in this phase (where a spec exists).
        if spec(Tool::Ffmpeg, std::env::consts::OS).is_some() {
            let error = install_from_file(Tool::Ffmpeg, &src, dir.path())
                .expect_err("ffmpeg extraction is deferred");
            assert!(matches!(
                error,
                Error::ToolDownloadFailed { tool: "ffmpeg", .. }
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
    fn provision_in_ffmpeg_is_deferred_not_downloaded() {
        if spec(Tool::Ffmpeg, std::env::consts::OS).is_none() {
            return; // e.g. macOS: no pinned build at all.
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
