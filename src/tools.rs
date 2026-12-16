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
//! binaries). `ffmpeg` is provisionable from a pinned, SHA-256-verified
//! archive (see [`spec`]): the download is verified, extracted with a
//! system `tar` subprocess (see [`install_from_archive`]), and the
//! `ffmpeg` binary is copied out of the extracted tree into the tools
//! directory. On Linux the asset is the BtbN `.tar.xz` (`tar -xJf`); on
//! Windows it is the BtbN `.zip` and on macOS the Martin Riedl `.zip`
//! (per-arch build id, see [`FFMPEG_MACOS_X86_64_URL`]), both handled by
//! `tar -xf` where the system `tar` is bsdtar (as shipped with Windows
//! and macOS), which reads zip archives — GNU tar cannot read zip at
//! all (verified locally).
//! macOS has no BtbN build: evermeet.cx publishes only Intel x86_64
//! builds there (explicitly no Apple Silicon build) and no `.zip.sha256`,
//! so the pinned macOS source is Martin Riedl's versioned zips, whose
//! published `ffmpeg.zip.sha256` sidecars were cross-checked against
//! the downloaded bytes for both arches (see [`asset_sha256`]).
//! [`spec`] keys on ([`Platform`]: OS + architecture, from
//! `std::env::consts`), because several assets differ by arch:
//! `yt-dlp_linux` vs `yt-dlp_linux_aarch64`, BtbN `linux64` vs
//! `linuxarm64`, `yt-dlp.exe` vs `yt-dlp_arm64.exe`, and the two
//! Martin Riedl macOS zips. `yt-dlp_macos` is a universal (fat Mach-O:
//! x86_64 + arm64 slices, verified) binary serving both macOS arches.
//! Platforms with no pinned build — notably `ffmpeg` on
//! (windows, aarch64), where BtbN publishes no winarm64 asset, and any
//! unknown OS/arch — yield `None` from [`spec`] and a "install it
//! manually" provisioning error, never a wrong-arch download. The
//! `PLAYR_FFMPEG_ARCHIVE_URL`/`PLAYR_FFMPEG_SHA256` (and yt-dlp) env
//! overrides apply regardless of arch: paired with a SHA-256 override
//! they can synthesise a spec even on a platform with no pinned build.
//! johnvansickle's static builds are not used: they sit behind a bot
//! wall and use rolling URLs whose checksum would rot.
//!
//! During normal playback [`crate::run`] only *resolves* an
//! already-provisioned `yt-dlp` when the requested binary is the bare
//! default name and is not on `PATH`, except for one auto-heal: when a
//! web target needs `yt-dlp`, the bare default is missing, and
//! `PLAYR_NO_AUTO_DOWNLOAD` is unset, playback provisions a managed
//! copy via [`provision`] and retries once. `playr setup` does the same
//! explicitly; `playr doctor` only reports.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::subprocess::{self, Bounds, Capture};
use crate::util::{command_exists, unique_temp_path};

/// Pinned yt-dlp release. SHA-256 values below are from upstream's
/// `SHA2-256SUMS` asset for this release (downloaded and cross-checked
/// against the individual assets, which exist at these URLs).
const YTDLP_VERSION: &str = "2026.12.06";

/// Pinned BtbN FFmpeg-Builds autobuild tag for the `ffmpeg` spec.
const FFMPEG_TAG: &str = "autobuild-2026-12-11-12-45";

/// Pinned Martin Riedl FFmpeg 9.1 macOS arm64 zip (upstream basename is
/// the bare `ffmpeg.zip`; [`asset_file_name`] records a descriptive
/// local name for it). This is a concrete versioned URL, not Riedl's
/// rolling `redirect/latest/...` endpoint. BtbN publishes no macOS
/// build and evermeet.cx publishes only Intel x86_64 builds there (no
/// `.zip.sha256` either, only `.sig`), so neither can supply a pinned
/// arm64 asset; Riedl publishes `ffmpeg.zip.sha256` beside this file.
const FFMPEG_MACOS_ARM64_URL: &str =
    "https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1/ffmpeg.zip";

/// Pinned Martin Riedl FFmpeg 9.1 macOS x86_64 zip. Upstream's arch
/// path segment is `amd64` (not Rust's `ARCH` spelling `x86_64`) and
/// the build-id prefix differs from the arm64 build (each arch is
/// built separately); the version segment is the same `9.1` release.
/// Provenance (2026-12-12): the `ffmpeg.zip.sha256` beside this URL
/// reads the digest in [`asset_sha256`], `sha256sum` of the downloaded
/// 34,064,287-byte archive matched it exactly, and the zip's single
/// root `ffmpeg` entry (mode 100755) is a thin Mach-O x86_64 binary
/// (cputype `0x0100_0007`).
const FFMPEG_MACOS_X86_64_URL: &str =
    "https://ffmpeg.martin-riedl.de/download/macos/amd64/1795212433_9.1/ffmpeg.zip";

/// Target platform for spec selection: OS + CPU architecture, spelled
/// as in [`std::env::consts::OS`] / [`std::env::consts::ARCH`]
/// (`"linux"`/`"macos"`/`"windows"` × `"x86_64"`/`"aarch64"` in
/// practice). Unknown values simply select no pinned build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Platform {
    /// Operating system (`std::env::consts::OS` spelling).
    pub(crate) os: &'static str,
    /// CPU architecture (`std::env::consts::ARCH` spelling).
    pub(crate) arch: &'static str,
}

impl Platform {
    /// The platform this binary was built for.
    #[must_use]
    pub(crate) const fn current() -> Self {
        Self {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        }
    }

    /// `"os/arch"` label for error messages.
    #[must_use]
    pub(crate) fn label(self) -> String {
        format!("{}/{}", self.os, self.arch)
    }
}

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

/// Everything needed to fetch and verify one tool on one platform.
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

/// Upstream asset file name for `tool` on `platform`, or `None` when
/// upstream publishes no build for that (OS, arch) — never a
/// wrong-arch asset. Pure: no I/O, no environment reads.
///
/// Arch notes (all verified 2026-12-12 against the pinned releases):
/// `yt-dlp_macos` is one universal fat Mach-O binary (x86_64 + arm64
/// slices) serving both macOS arches; Linux yt-dlp splits
/// `yt-dlp_linux` (ELF `e_machine` 62) vs `yt-dlp_linux_aarch64` (183);
/// Windows yt-dlp splits `yt-dlp.exe` (PE `0x8664`) vs
/// `yt-dlp_arm64.exe` (`0xaa64`); ffmpeg splits BtbN `linux64` vs
/// `linuxarm64` and the two Martin Riedl macOS zips. BtbN publishes no
/// winarm64 ffmpeg asset, so (windows, aarch64) ffmpeg is `None`.
#[must_use]
pub(crate) fn asset_file_name(tool: Tool, platform: Platform) -> Option<&'static str> {
    match (tool, platform.os, platform.arch) {
        (Tool::YtDlp, "linux", "x86_64") => Some("yt-dlp_linux"),
        (Tool::YtDlp, "linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        (Tool::YtDlp, "macos", "x86_64" | "aarch64") => Some("yt-dlp_macos"),
        (Tool::YtDlp, "windows", "x86_64") => Some("yt-dlp.exe"),
        (Tool::YtDlp, "windows", "aarch64") => Some("yt-dlp_arm64.exe"),
        // Pinned BtbN autobuild (see FFMPEG_TAG); names verified against
        // that release's published `checksums.sha256` and asset list.
        (Tool::Ffmpeg, "linux", "x86_64") => {
            Some("ffmpeg-n8.1.4-18-g22b33bc196-linux64-gpl-8.1.tar.xz")
        }
        (Tool::Ffmpeg, "linux", "aarch64") => {
            Some("ffmpeg-n8.1.4-18-g22b33bc196-linuxarm64-gpl-8.1.tar.xz")
        }
        (Tool::Ffmpeg, "windows", "x86_64") => {
            Some("ffmpeg-n8.1.4-18-g22b33bc196-win64-gpl-8.1.zip")
        }
        // Local descriptive names: upstream's basename is plain
        // `ffmpeg.zip` under the versioned Martin Riedl directory (see
        // the FFMPEG_MACOS_*_URL constants). The `.zip` suffix drives
        // extraction.
        (Tool::Ffmpeg, "macos", "aarch64") => Some("ffmpeg-macos-arm64.zip"),
        (Tool::Ffmpeg, "macos", "x86_64") => Some("ffmpeg-macos-x86_64.zip"),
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

/// Published SHA-256 (lowercase hex) of `tool`'s asset on `platform`,
/// if any. Mirrors [`asset_file_name`]'s (tool, OS, arch) table.
#[must_use]
fn asset_sha256(tool: Tool, platform: Platform) -> Option<&'static str> {
    match (tool, platform.os, platform.arch) {
        // yt-dlp 2026.12.06 `SHA2-256SUMS`, verified by downloading it;
        // the linux / linux_aarch64 / macos / windows-x64 / windows-arm64
        // asset bytes were also downloaded and `sha256sum`-matched
        // against these digests (2026-12-12).
        (Tool::YtDlp, "linux", "x86_64") => {
            Some("babeaad74de6d6457ea026b3934fff8de57e0d65a353d93895957af07c427046")
        }
        (Tool::YtDlp, "linux", "aarch64") => {
            Some("08f4e51c5b8ed97db1a9ee4b0a30d4865472223f8ebb8684dc343f726e2cac31")
        }
        (Tool::YtDlp, "macos", "x86_64" | "aarch64") => {
            Some("4cc85940e10e5d7f8705d1461dba87fda6d9f703fc3ea3de978349c4492c1417")
        }
        (Tool::YtDlp, "windows", "x86_64") => {
            Some("ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5")
        }
        (Tool::YtDlp, "windows", "aarch64") => {
            Some("c573b573e0a12d6889ab9c39a96377026cfb31b50503499f9793cca69c0f6c82")
        }
        // BtbN autobuild-2026-12-11-12-45 `checksums.sha256`, verified by
        // downloading it; the linuxarm64 asset bytes of the same build
        // were also downloaded and `sha256sum`-matched (2026-12-12;
        // extracted `bin/ffmpeg` is ELF `e_machine` 183).
        (Tool::Ffmpeg, "linux", "x86_64") => {
            Some("9077fa82c2d54c6322c0d094ae4a174efd423e87acebe8653fe5e8de989f0911")
        }
        (Tool::Ffmpeg, "linux", "aarch64") => {
            Some("e4fb0162dbc3bd83d10decb92813373599fef93e47e65038ef6fefa10f53c3fd")
        }
        (Tool::Ffmpeg, "windows", "x86_64") => {
            Some("a225e9a7a1e51cf153ee24190fc128853c6c989874fb04d30cff130072291e3d")
        }
        // Martin Riedl FFmpeg 9.1 macOS `ffmpeg.zip`, per arch.
        // Provenance (2026-12-12): each upstream `ffmpeg.zip.sha256`
        // beside its FFMPEG_MACOS_*_URL reads the digest below, and
        // `sha256sum` of the downloaded archive matched it exactly
        // (arm64: 28,623,086 bytes; x86_64: 34,064,287 bytes). Each
        // archive lists a single root entry `ffmpeg` (mode 100755).
        (Tool::Ffmpeg, "macos", "aarch64") => {
            Some("1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1")
        }
        (Tool::Ffmpeg, "macos", "x86_64") => {
            Some("35b3d82cccc2c1d644d49d15f5e57eb913a08ef68f798042c90eecec62c51f1e")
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

/// Pinned download URL for `tool` on `platform` from the
/// already-resolved `file_name`. Only `ffmpeg` is platform-dependent
/// beyond the file name: BtbN publishes no macOS build, so macOS uses
/// the per-arch Martin Riedl asset (the `_` arm is the env-override
/// fallback for an unpinned arch, never a pinned spec).
fn pinned_url(tool: Tool, platform: Platform, file_name: &str) -> String {
    match (tool, platform.os, platform.arch) {
        (Tool::YtDlp, _, _) => format!(
            "https://github.com/yt-dlp/yt-dlp/releases/download/{YTDLP_VERSION}/{file_name}"
        ),
        (Tool::Ffmpeg, "macos", "x86_64") => FFMPEG_MACOS_X86_64_URL.to_string(),
        (Tool::Ffmpeg, "macos", _) => FFMPEG_MACOS_ARM64_URL.to_string(),
        (Tool::Ffmpeg, _, _) => format!(
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/{FFMPEG_TAG}/{file_name}"
        ),
    }
}

/// Full spec for `tool` on `platform`, or `None` when no pinned build
/// exists for that (OS, arch) — e.g. `ffmpeg` on FreeBSD or on
/// (windows, aarch64), where BtbN publishes no winarm64 asset; macOS
/// has a pinned Martin Riedl build per arch (see the
/// `FFMPEG_MACOS_*_URL` constants).
/// Pure except for URL formatting and the
/// `PLAYR_FFMPEG_ARCHIVE_URL` / `PLAYR_FFMPEG_SHA256` test overrides
/// (ffmpeg) and `PLAYR_YTDLP_URL` / `PLAYR_YTDLP_SHA256` (yt-dlp):
/// when either is set, it replaces that field of the pinned spec (and
/// can synthesise a spec on a platform with no pinned build). The
/// overrides apply regardless of arch.
#[must_use]
pub(crate) fn spec(tool: Tool, platform: Platform) -> Option<ToolSpec> {
    let pinned_file = asset_file_name(tool, platform);
    let pinned_sha = asset_sha256(tool, platform);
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
            let url = url_override.unwrap_or_else(|| pinned_url(tool, platform, &file_name));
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
    let url = pinned_url(tool, platform, &file_name);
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
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the feature-gated Vistora artwork cache hashes in-memory bytes in production (artwork_service::local_path_for); CLI-only builds reach this only from tests, which pin the known-answer vectors"
    )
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

/// Process-wide sequence for unique provisioning temp paths (issue #111):
/// every temp file/dir claims the next value so concurrent operations in
/// this process use distinct leaves even within one clock tick.
static PROVISION_TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Maximum number of entries accepted from an extracted tool archive.
const MAX_EXTRACTED_ENTRIES: usize = 10_000;

/// Maximum total regular-file bytes accepted from an extracted tool archive.
const MAX_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024;

/// Limits applied to the tree unpacked from a tool archive.
#[derive(Debug, Clone, Copy)]
struct ExtractLimits {
    max_entries: usize,
    max_bytes: u64,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        Self {
            max_entries: MAX_EXTRACTED_ENTRIES,
            max_bytes: MAX_EXTRACTED_BYTES,
        }
    }
}

/// Fresh unique sibling path for `target` using the shared atomic-write
/// naming strategy (pid + nanos + counter).
fn next_provision_temp_path(target: &Path) -> PathBuf {
    let seq = PROVISION_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    unique_temp_path(target, std::process::id(), nanos, seq)
}

/// Create a fresh unique temp file beside `target` with `create_new`
/// (so a pre-planted symlink or file at a guessed name is never followed
/// or truncated) and `0600` on Unix. Retries bounded on collision.
fn create_unique_temp_file(target: &Path) -> std::io::Result<(PathBuf, fs::File)> {
    let mut last_error: Option<std::io::Error> = None;
    for _ in 0..16 {
        let path = next_provision_temp_path(target);
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique provisioning temp file",
        )
    }))
}

/// Create a fresh unique temp directory beside `target` with an exclusive
/// `mkdir` (`0700` on Unix), retrying bounded on collision.
fn create_unique_temp_dir(target: &Path) -> std::io::Result<PathBuf> {
    let mut last_error: Option<std::io::Error> = None;
    for _ in 0..16 {
        let path = next_provision_temp_path(target);
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt as _;
            builder.mode(0o700);
        }
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique provisioning temp directory",
        )
    }))
}

/// Copy `src` to `dest` via a unique staging name beside `dest` created
/// with `create_new` (no symlink following), chmod `0o755` on Unix, then
/// rename into place (so `dest` never holds a partial file).
fn copy_installed_file(tool: Tool, src: &Path, dest: &Path) -> Result<PathBuf> {
    let dir = dest
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let file_name = dest.file_name().map_or_else(
        || tool.name().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let staging_target = dir.join(format!("{file_name}.installing"));
    let (staging, mut output) = create_unique_temp_file(&staging_target)?;
    let copy_result = (|| -> std::io::Result<()> {
        let mut input = fs::File::open(src)?;
        std::io::copy(&mut input, &mut output)?;
        output.flush()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            output.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })();
    if let Err(error) = copy_result {
        drop(output);
        let _ = fs::remove_file(&staging);
        return Err(Error::Io(error));
    }
    drop(output);
    if let Err(error) = fs::rename(&staging, dest) {
        let _ = fs::remove_file(&staging);
        return Err(Error::Io(error));
    }
    Ok(dest.to_path_buf())
}

/// `tar` extraction flag for an archive: `-xJf` for `.tar.xz` (the
/// Linux BtbN asset), `-xf` otherwise. GNU `tar -xf` auto-detects
/// compression for `.tar.gz`/`.tar.xz`/`.tar.bz2` but cannot read zip
/// at all (verified with GNU tar 1.35 against both zip assets);
/// bsdtar (the `tar` shipped with Windows and macOS) additionally
/// reads `.zip` with `-xf`, which covers the Windows BtbN asset and
/// the macOS Martin Riedl asset. A GNU-tar-only system therefore
/// cannot provision `ffmpeg` from either zip — documented on
/// [`install_from_archive`].
fn tar_extract_flag(file_name: &str, archive_path: &Path) -> &'static str {
    let in_name = file_name.to_ascii_lowercase();
    let in_path = archive_path.to_string_lossy().to_ascii_lowercase();
    if in_name.ends_with(".tar.xz") || in_path.ends_with(".tar.xz") {
        "-xJf"
    } else {
        "-xf"
    }
}

/// Full `tar` extraction argv (after the program name) for `archive`
/// extracted into `dest_dir`: the extension-derived flag (which
/// carries its own `f` and consumes the archive path immediately after
/// it), restrictive ownership/permission flags accepted by both GNU tar
/// and bsdtar (`--no-same-owner`, `--no-same-permissions`; verified
/// GNU tar 1.35), then `-C <dest_dir>`. Pure: the extension dispatch is
/// unit-tested without invoking `tar`.
#[must_use]
fn tar_extract_args(file_name: &str, archive: &Path, dest_dir: &Path) -> Vec<String> {
    vec![
        tar_extract_flag(file_name, archive).to_string(),
        archive.to_string_lossy().into_owned(),
        "--no-same-owner".to_string(),
        "--no-same-permissions".to_string(),
        "-C".to_string(),
        dest_dir.to_string_lossy().into_owned(),
    ]
}

/// Locate the tool binary inside an extracted archive tree: walk every
/// directory under `root` for a file named like the installed tool
/// (`ffmpeg` / `ffmpeg.exe`), preferring one directly under a `bin/`
/// directory (the BtbN layout `ffmpeg-<ver>-<os>-gpl-<ver>/bin/ffmpeg`),
/// then the shallowest path, then lexicographically for determinism.
/// The shallowest tier also covers the Martin Riedl macOS zip layout,
/// whose sole entry is a root-level `ffmpeg` (verified by listing the
/// pinned archive).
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
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            let file_type = metadata.file_type();
            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file()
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
/// at `archive_path`, using the spec for this platform (see [`spec`], which
/// honours the ffmpeg env overrides). This is the testable core of
/// archive provisioning; [`provision`] is a thin download on top.
///
/// # Errors
///
/// Returns [`Error::ToolChecksumMismatch`] when the archive fails
/// verification against the spec, [`Error::ToolDownloadFailed`] when
/// no pinned build exists for this platform, when `tar` cannot be run or
/// fails (note: GNU tar cannot read the `.zip` assets used on Windows
/// and macOS — those platforms ship bsdtar as `tar`, which can), or
/// when the archive contains no tool binary, and [`Error::Io`] on
/// filesystem failures.
pub(crate) fn install_from_archive(archive_path: &Path, tool: Tool, dir: &Path) -> Result<PathBuf> {
    let platform = Platform::current();
    let spec = spec(tool, platform).ok_or_else(|| no_pinned_build_error(tool, platform))?;
    install_from_archive_with_spec(archive_path, tool, dir, &spec)
}

/// Structured "no pinned build for this platform" error shared by the
/// provisioning entry points: names the (OS, arch) so a deferred
/// platform (e.g. ffmpeg on windows/aarch64) reads as such, and tells
/// the user to install the tool manually.
fn no_pinned_build_error(tool: Tool, platform: Platform) -> Error {
    Error::ToolDownloadFailed {
        tool: tool.name(),
        detail: format!(
            "no pinned {name} build is available for this platform ({}); \
             install {name} manually for now",
            platform.label(),
            name = tool.name()
        ),
    }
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
    let extract_target = dir.join(format!("{}-extract", tool.name()));
    let extract_tmp = create_unique_temp_dir(&extract_target)?;
    let result = install_extracted_archive(archive_path, tool, dir, spec, &extract_tmp);
    if let Err(error) = fs::remove_dir_all(&extract_tmp) {
        tracing::debug!(path = %extract_tmp.display(), %error, "could not remove extract dir");
    }
    result
}

/// Enforce entry-count and total regular-file byte caps on the tree
/// extracted into `root` before any binary is installed. Symlinks and
/// special entries are counted but never followed; cap failures surface
/// as [`Error::ToolDownloadFailed`].
fn enforce_extract_limits(root: &Path, tool: Tool, limits: ExtractLimits) -> Result<()> {
    let mut stack = vec![root.to_path_buf()];
    let mut entries = 0usize;
    let mut bytes = 0u64;
    while let Some(dir) = stack.pop() {
        let read = fs::read_dir(&dir)?;
        for entry in read {
            let path = entry?.path();
            let metadata = fs::symlink_metadata(&path)?;
            entries += 1;
            if entries > limits.max_entries {
                return Err(Error::ToolDownloadFailed {
                    tool: tool.name(),
                    detail: format!(
                        "extracted archive for {} exceeds the {} entry limit",
                        tool.name(),
                        limits.max_entries
                    ),
                });
            }
            if metadata.file_type().is_dir() {
                stack.push(path);
            } else if metadata.file_type().is_file() {
                bytes = bytes.saturating_add(metadata.len());
                if bytes > limits.max_bytes {
                    return Err(Error::ToolDownloadFailed {
                        tool: tool.name(),
                        detail: format!(
                            "extracted archive for {} exceeds the {} byte limit",
                            tool.name(),
                            limits.max_bytes
                        ),
                    });
                }
            }
        }
    }
    Ok(())
}

/// Hard deadline for extracting a pinned tool archive with system `tar`.
const TAR_EXTRACT_TIMEOUT: Duration = Duration::from_secs(300);

/// Captured stderr bound for `tar` extraction error detail.
const TAR_STDERR_CAPTURE: usize = 64 * 1024;

/// Hard deadline for `<bin> --version` probes.
const VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Captured stdout bound for `--version` probes.
const VERSION_PROBE_STDOUT_CAPTURE: usize = 64 * 1024;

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
    let mut command = std::process::Command::new("tar");
    command.args(tar_extract_args(&spec.file_name, archive_path, extract_tmp));
    let bounds = Bounds::deadline(
        TAR_EXTRACT_TIMEOUT,
        Capture::Discard,
        Capture::Head(TAR_STDERR_CAPTURE),
    );
    let output =
        subprocess::run(&mut command, bounds).map_err(|error| Error::ToolDownloadFailed {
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
    enforce_extract_limits(extract_tmp, tool, ExtractLimits::default())?;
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
/// `src`, verifying it against the pinned checksum for this platform. This is
/// the testable core of [`provision`]: the network half is a thin ureq fetch
/// invocation on top of it.
///
/// # Errors
///
/// Returns [`Error::ToolDownloadFailed`] when no pinned build exists
/// for this platform, when an archive tool cannot be extracted (see
/// [`install_from_archive`]), [`Error::ToolChecksumMismatch`] when
/// `src` fails verification, and [`Error::Io`] on filesystem failures.
pub(crate) fn install_from_file(tool: Tool, src: &Path, dir: &Path) -> Result<PathBuf> {
    let platform = Platform::current();
    let spec = spec(tool, platform).ok_or_else(|| no_pinned_build_error(tool, platform))?;
    if spec.kind == InstallKind::Archive {
        return install_from_archive(src, tool, dir);
    }
    fs::create_dir_all(dir)?;
    let dest = dir.join(installed_file_name(tool, platform.os));
    install_verified_file(tool, src, &dest, &spec.sha256)
}

/// Process-wide shared ureq agent for tool downloads, built once so
/// repeated force/heal downloads reuse connections. Configured with
/// the same 300 s global timeout as [`download_bytes`].
fn download_agent() -> &'static ureq::Agent {
    static DOWNLOAD_AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    DOWNLOAD_AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(300)))
                .build(),
        )
    })
}

/// Download `url` in full with ureq (300 s global timeout, 512 MiB
/// cap — the pinned ffmpeg archive is well under that). Shared by the
/// direct-binary and archive provisioning paths.
fn download_bytes(tool: Tool, url: &str) -> Result<Vec<u8>> {
    let mut response =
        download_agent()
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
/// for this platform (install it manually), when the download or an archive
/// extraction fails;
/// [`Error::ToolChecksumMismatch`] when the download fails verification;
/// and [`Error::Io`] on filesystem failures.
pub(crate) fn provision_in(tool: Tool, dir: &Path) -> Result<PathBuf> {
    provision_in_force(tool, dir, false)
}

/// [`provision_in`] with an explicit `force`: when `force` is set an
/// already-provisioned copy is re-downloaded instead of returned.
fn provision_in_force(tool: Tool, dir: &Path, force: bool) -> Result<PathBuf> {
    if !force && let Some(path) = provisioned_path(tool, dir) {
        return Ok(path);
    }
    // Resolve the spec before any download: a tool with no pinned
    // build for this platform fails here, before network.
    let platform = Platform::current();
    let spec = spec(tool, platform).ok_or_else(|| no_pinned_build_error(tool, platform))?;
    fs::create_dir_all(dir)?;
    eprintln!("playr: downloading {} …", tool.name());
    let bytes = download_bytes(tool, &spec.url)?;
    let (tmp, mut file) = create_unique_temp_file(&dir.join(&spec.file_name))?;
    let write_result = file.write_all(&bytes).and_then(|()| file.flush());
    drop(file);
    let installed = match write_result {
        Ok(()) => install_from_file(tool, &tmp, dir),
        Err(error) => Err(Error::Io(error)),
    };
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
    if requested == "yt-dlp"
        && !command_exists("yt-dlp")
        && let Some(path) = provisioned_path(Tool::YtDlp, &default_tools_dir())
    {
        return path.to_string_lossy().into_owned();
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
/// and exits successfully, else `None` (missing, unspawnable, failed, or
/// timed out).
#[must_use]
pub(crate) fn probe_version(bin: &str) -> Option<String> {
    probe_version_with_timeout(bin, VERSION_PROBE_TIMEOUT)
}

/// [`probe_version`] with an injectable deadline for fast timeout tests.
#[must_use]
fn probe_version_with_timeout(bin: &str, timeout: Duration) -> Option<String> {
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

    /// Shorthand for a [`Platform`] in spec-table tests.
    const fn platform(os: &'static str, arch: &'static str) -> Platform {
        Platform { os, arch }
    }

    #[test]
    fn asset_names_per_platform() {
        // yt-dlp: linux and windows split by arch; macos is universal.
        assert_eq!(
            asset_file_name(Tool::YtDlp, platform("linux", "x86_64")),
            Some("yt-dlp_linux")
        );
        assert_eq!(
            asset_file_name(Tool::YtDlp, platform("linux", "aarch64")),
            Some("yt-dlp_linux_aarch64")
        );
        assert_eq!(
            asset_file_name(Tool::YtDlp, platform("macos", "x86_64")),
            Some("yt-dlp_macos")
        );
        assert_eq!(
            asset_file_name(Tool::YtDlp, platform("macos", "aarch64")),
            Some("yt-dlp_macos")
        );
        assert_eq!(
            asset_file_name(Tool::YtDlp, platform("windows", "x86_64")),
            Some("yt-dlp.exe")
        );
        assert_eq!(
            asset_file_name(Tool::YtDlp, platform("windows", "aarch64")),
            Some("yt-dlp_arm64.exe")
        );
        assert_eq!(
            asset_file_name(Tool::YtDlp, platform("freebsd", "x86_64")),
            None
        );

        let ffmpeg_linux =
            asset_file_name(Tool::Ffmpeg, platform("linux", "x86_64")).expect("linux ffmpeg");
        assert!(
            ffmpeg_linux.ends_with("-linux64-gpl-8.1.tar.xz"),
            "{ffmpeg_linux}"
        );
        let ffmpeg_linux_arm =
            asset_file_name(Tool::Ffmpeg, platform("linux", "aarch64")).expect("linux arm ffmpeg");
        assert!(
            ffmpeg_linux_arm.ends_with("-linuxarm64-gpl-8.1.tar.xz"),
            "{ffmpeg_linux_arm}"
        );
        let ffmpeg_win =
            asset_file_name(Tool::Ffmpeg, platform("windows", "x86_64")).expect("windows ffmpeg");
        assert!(
            Path::new(ffmpeg_win)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip")),
            "{ffmpeg_win}"
        );
        // BtbN publishes no winarm64 ffmpeg asset.
        assert_eq!(
            asset_file_name(Tool::Ffmpeg, platform("windows", "aarch64")),
            None
        );
        assert_eq!(
            asset_file_name(Tool::Ffmpeg, platform("macos", "aarch64")),
            Some("ffmpeg-macos-arm64.zip")
        );
        assert_eq!(
            asset_file_name(Tool::Ffmpeg, platform("macos", "x86_64")),
            Some("ffmpeg-macos-x86_64.zip")
        );
        assert_eq!(
            asset_file_name(Tool::Ffmpeg, platform("freebsd", "x86_64")),
            None
        );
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
        let linux = spec(Tool::YtDlp, platform("linux", "x86_64")).expect("linux yt-dlp spec");
        assert_eq!(linux.file_name, "yt-dlp_linux");
        assert_eq!(
            linux.url,
            "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.06/yt-dlp_linux"
        );
        assert_eq!(linux.sha256.len(), 64);
        assert_eq!(linux.kind, InstallKind::DirectBinary);

        // Linux aarch64 has its own upstream asset (ELF e_machine 183);
        // digest is its `SHA2-256SUMS` entry, also matched by
        // `sha256sum` of the downloaded bytes (2026-12-12).
        let linux_arm =
            spec(Tool::YtDlp, platform("linux", "aarch64")).expect("linux arm64 yt-dlp spec");
        assert_eq!(linux_arm.file_name, "yt-dlp_linux_aarch64");
        assert_eq!(
            linux_arm.url,
            "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.06/yt-dlp_linux_aarch64"
        );
        assert_eq!(
            linux_arm.sha256,
            "08f4e51c5b8ed97db1a9ee4b0a30d4865472223f8ebb8684dc343f726e2cac31"
        );

        // macOS yt-dlp is universal: identical spec on both arches.
        let macos = spec(Tool::YtDlp, platform("macos", "x86_64")).expect("macos yt-dlp spec");
        assert!(macos.url.ends_with("/yt-dlp_macos"), "{}", macos.url);
        assert_eq!(
            spec(Tool::YtDlp, platform("macos", "aarch64")),
            Some(macos.clone())
        );
        let windows =
            spec(Tool::YtDlp, platform("windows", "x86_64")).expect("windows yt-dlp spec");
        assert!(windows.url.ends_with("/yt-dlp.exe"), "{}", windows.url);
        let windows_arm =
            spec(Tool::YtDlp, platform("windows", "aarch64")).expect("windows arm64 yt-dlp spec");
        assert_eq!(windows_arm.file_name, "yt-dlp_arm64.exe");
        assert_eq!(
            windows_arm.sha256,
            "c573b573e0a12d6889ab9c39a96377026cfb31b50503499f9793cca69c0f6c82"
        );
        assert!(spec(Tool::YtDlp, platform("freebsd", "x86_64")).is_none());

        let ffmpeg = spec(Tool::Ffmpeg, platform("linux", "x86_64")).expect("linux ffmpeg spec");
        assert_eq!(ffmpeg.kind, InstallKind::Archive);
        assert!(ffmpeg.url.contains(FFMPEG_TAG), "{}", ffmpeg.url);
        assert_eq!(ffmpeg.sha256.len(), 64);

        // Linux aarch64 ffmpeg: the linuxarm64 asset of the same pinned
        // BtbN build; digest from that release's `checksums.sha256`,
        // also matched against the downloaded bytes (2026-12-12).
        let ffmpeg_arm =
            spec(Tool::Ffmpeg, platform("linux", "aarch64")).expect("linux arm64 ffmpeg spec");
        assert_eq!(
            ffmpeg_arm.file_name,
            "ffmpeg-n8.1.4-18-g22b33bc196-linuxarm64-gpl-8.1.tar.xz"
        );
        assert_eq!(
            ffmpeg_arm.sha256,
            "e4fb0162dbc3bd83d10decb92813373599fef93e47e65038ef6fefa10f53c3fd"
        );

        // macOS arm64: pinned Martin Riedl zip. The digest is the one
        // upstream publishes in `ffmpeg.zip.sha256`, verified against
        // the downloaded bytes during development (28,623,086 bytes;
        // single root-level `ffmpeg` entry).
        let macos_ffmpeg =
            spec(Tool::Ffmpeg, platform("macos", "aarch64")).expect("macos arm64 ffmpeg spec");
        assert_eq!(macos_ffmpeg.kind, InstallKind::Archive);
        assert_eq!(macos_ffmpeg.file_name, "ffmpeg-macos-arm64.zip");
        assert_eq!(macos_ffmpeg.url, FFMPEG_MACOS_ARM64_URL);
        assert_eq!(
            macos_ffmpeg.sha256,
            "1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1"
        );

        // macOS x86_64: sibling Martin Riedl amd64 9.1 zip (different
        // build-id prefix, same version). Digest verified the same way
        // against the downloaded 34,064,287-byte archive (single
        // root-level `ffmpeg`, thin Mach-O x86_64) — see the constant.
        let macos_x86 =
            spec(Tool::Ffmpeg, platform("macos", "x86_64")).expect("macos x86_64 ffmpeg spec");
        assert_eq!(macos_x86.kind, InstallKind::Archive);
        assert_eq!(macos_x86.file_name, "ffmpeg-macos-x86_64.zip");
        assert_eq!(macos_x86.url, FFMPEG_MACOS_X86_64_URL);
        assert_eq!(
            macos_x86.sha256,
            "35b3d82cccc2c1d644d49d15f5e57eb913a08ef68f798042c90eecec62c51f1e"
        );
        assert!(spec(Tool::Ffmpeg, platform("freebsd", "x86_64")).is_none());
    }

    #[test]
    fn spec_selection_unknown_platforms_is_none() {
        // Locked: `spec` reads the env overrides, which another test
        // mutates (an override could synthesise a spec anywhere).
        let _env = lock_spec_env();
        // Unknown OS and unknown arch select nothing (never wrong-arch).
        assert!(spec(Tool::YtDlp, platform("freebsd", "aarch64")).is_none());
        assert!(spec(Tool::YtDlp, platform("linux", "riscv64")).is_none());
        assert!(spec(Tool::Ffmpeg, platform("linux", "powerpc64")).is_none());
        assert!(spec(Tool::Ffmpeg, platform("macos", "arm")).is_none());
        // Deferred: BtbN publishes no winarm64 ffmpeg asset.
        assert!(spec(Tool::Ffmpeg, platform("windows", "aarch64")).is_none());
        // …while every other supported (tool, OS, arch) has a spec.
        for tool in [Tool::YtDlp, Tool::Ffmpeg] {
            for platform in [
                platform("linux", "x86_64"),
                platform("linux", "aarch64"),
                platform("macos", "x86_64"),
                platform("macos", "aarch64"),
            ] {
                assert!(spec(tool, platform).is_some(), "{tool:?} on {platform:?}");
            }
        }
        assert!(spec(Tool::YtDlp, platform("windows", "x86_64")).is_some());
        assert!(spec(Tool::YtDlp, platform("windows", "aarch64")).is_some());
        assert!(spec(Tool::Ffmpeg, platform("windows", "x86_64")).is_some());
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
        if spec(Tool::YtDlp, Platform::current()).is_some() {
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
        if spec(Tool::Ffmpeg, Platform::current()).is_some() {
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
    fn tar_extract_args_dispatch_by_extension() {
        // `.tar.xz` (Linux BtbN) needs `-xJf`; `.zip` (Windows BtbN and
        // macOS Martin Riedl) uses `-xf`, which bsdtar (the `tar` on
        // Windows/macOS) reads as a zip. Either the recorded file name
        // or the on-disk archive path may carry the suffix.
        let dest = Path::new("/tmp/extract-out");
        assert_eq!(
            tar_extract_args("ffmpeg.tar.xz", Path::new("/dl/a.zip"), dest),
            vec![
                "-xJf",
                "/dl/a.zip",
                "--no-same-owner",
                "--no-same-permissions",
                "-C",
                "/tmp/extract-out"
            ]
        );
        assert_eq!(
            tar_extract_args("ffmpeg.zip", Path::new("/dl/a.tar.xz"), dest),
            vec![
                "-xJf",
                "/dl/a.tar.xz",
                "--no-same-owner",
                "--no-same-permissions",
                "-C",
                "/tmp/extract-out"
            ]
        );
        assert_eq!(
            tar_extract_args(
                "ffmpeg-macos-arm64.zip",
                Path::new("/dl/ffmpeg-macos-arm64.zip"),
                dest
            ),
            vec![
                "-xf",
                "/dl/ffmpeg-macos-arm64.zip",
                "--no-same-owner",
                "--no-same-permissions",
                "-C",
                "/tmp/extract-out"
            ]
        );
        // Case-insensitive suffix matching.
        assert_eq!(
            tar_extract_args("FFMPEG.TAR.XZ", Path::new("/dl/A.TAR.XZ"), dest)[0],
            "-xJf"
        );
        assert_eq!(
            tar_extract_args("ffmpeg.ZIP", Path::new("/dl/A.ZIP"), dest)[0],
            "-xf"
        );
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
        // Our unique temp artifacts are always cleaned up.
        let entries: Vec<String> = fs::read_dir(&tools)
            .expect("read tools dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["ffmpeg".to_string()]);
    }

    #[test]
    fn create_unique_temp_helpers_are_distinct_owner_only_and_exclusive() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("ffmpeg.tar.xz");
        let created = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    let target = &target;
                    scope.spawn(move || {
                        let (file, handle) = create_unique_temp_file(target).expect("temp file");
                        drop(handle);
                        let subdir = create_unique_temp_dir(target).expect("temp dir");
                        (file, subdir)
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle| handle.join().expect("worker thread"))
                .collect::<Vec<_>>()
        });
        let files: std::collections::HashSet<PathBuf> =
            created.iter().map(|(file, _)| file.clone()).collect();
        let dirs: std::collections::HashSet<PathBuf> =
            created.iter().map(|(_, subdir)| subdir.clone()).collect();
        assert_eq!(files.len(), 8, "temp files must be unique");
        assert_eq!(dirs.len(), 8, "temp dirs must be unique");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            for (file, subdir) in &created {
                let file_mode = fs::metadata(file)
                    .expect("file metadata")
                    .permissions()
                    .mode();
                assert_eq!(file_mode & 0o777, 0o600, "temp file mode");
                let dir_mode = fs::metadata(subdir)
                    .expect("dir metadata")
                    .permissions()
                    .mode();
                assert_eq!(dir_mode & 0o777, 0o700, "temp dir mode");
            }
        }
        for (file, subdir) in created {
            let _ = fs::remove_file(file);
            let _ = fs::remove_dir(subdir);
        }
    }

    #[test]
    fn enforce_extract_limits_caps_entries_and_bytes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let too_many = dir.path().join("many");
        fs::create_dir_all(&too_many).expect("mkdir");
        fs::write(too_many.join("a"), b"a").expect("write a");
        fs::write(too_many.join("b"), b"b").expect("write b");
        let error = enforce_extract_limits(
            &too_many,
            Tool::Ffmpeg,
            ExtractLimits {
                max_entries: 1,
                max_bytes: 1024,
            },
        )
        .expect_err("entry cap must reject");
        assert!(
            matches!(error, Error::ToolDownloadFailed { tool: "ffmpeg", ref detail } if detail.contains("entry limit")),
            "{error:?}"
        );

        let too_big = dir.path().join("big");
        fs::create_dir_all(&too_big).expect("mkdir");
        fs::write(too_big.join("payload"), b"12345678901").expect("write payload");
        let error = enforce_extract_limits(
            &too_big,
            Tool::Ffmpeg,
            ExtractLimits {
                max_entries: 10,
                max_bytes: 10,
            },
        )
        .expect_err("byte cap must reject");
        assert!(
            matches!(error, Error::ToolDownloadFailed { tool: "ffmpeg", ref detail } if detail.contains("byte limit")),
            "{error:?}"
        );
        enforce_extract_limits(
            &too_big,
            Tool::Ffmpeg,
            ExtractLimits {
                max_entries: 10,
                max_bytes: 11,
            },
        )
        .expect("exact cap allowed");
    }

    #[test]
    #[cfg(unix)]
    fn enforce_extract_limits_does_not_follow_symlinks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("tempdir");
        let big = outside.path().join("big");
        fs::write(&big, vec![b'x'; 64]).expect("write big");
        let root = dir.path().join("extract");
        fs::create_dir_all(&root).expect("mkdir");
        std::os::unix::fs::symlink(&big, root.join("link")).expect("plant symlink");
        enforce_extract_limits(
            &root,
            Tool::Ffmpeg,
            ExtractLimits {
                max_entries: 10,
                max_bytes: 10,
            },
        )
        .expect("symlink target must not count toward byte cap");
    }

    #[test]
    #[cfg(unix)]
    fn install_from_archive_does_not_follow_preplanted_predictable_temp_paths() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().expect("tempdir");
        let (archive, sha256) = make_ffmpeg_archive(dir.path(), true);
        let spec = ffmpeg_spec_with_sha256(&sha256);
        let tools = dir.path().join("tools");
        fs::create_dir_all(&tools).expect("mkdir tools");
        let victim = dir.path().join("victim");
        fs::write(&victim, b"untouched").expect("write victim");
        // Pre-plant symlinks at the old predictable staging/extract names.
        let staged = tools.join("ffmpeg.installing");
        symlink(&victim, &staged).expect("plant staging symlink");
        let extract = tools.join("ffmpeg-extract.tmp");
        symlink(dir.path(), &extract).expect("plant extract symlink");

        let installed = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
            .expect("install must not touch pre-planted symlinks");
        assert_eq!(installed, tools.join("ffmpeg"));
        assert_eq!(fs::read(&victim).expect("read victim"), b"untouched");
        assert_eq!(
            fs::read(&installed).expect("read installed"),
            fs::read(dir.path().join("src/ffmpeg-test/bin/ffmpeg")).expect("read fixture")
        );
        assert!(
            fs::symlink_metadata(&staged).is_ok(),
            "a pre-planted staging symlink is not ours to remove"
        );
        assert!(
            fs::symlink_metadata(&extract).is_ok(),
            "a pre-planted extract symlink is not ours to remove"
        );
    }

    #[test]
    #[cfg(unix)]
    fn install_from_file_does_not_follow_preplanted_installing_symlink() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("download");
        fs::write(&src, b"abc").expect("write fixture");
        let dest_dir = dir.path().join("tools");
        fs::create_dir_all(&dest_dir).expect("mkdir tools");
        let dest = dest_dir.join("yt-dlp");
        let victim = dir.path().join("victim");
        fs::write(&victim, b"untouched").expect("write victim");
        let staged = dest_dir.join("yt-dlp.installing");
        symlink(&victim, &staged).expect("plant staging symlink");

        let installed =
            install_verified_file(Tool::YtDlp, &src, &dest, &sha256_hex(b"abc")).expect("install");
        assert_eq!(installed, dest);
        assert_eq!(fs::read(&dest).expect("read installed"), b"abc");
        assert_eq!(fs::read(&victim).expect("read victim"), b"untouched");
        assert!(fs::symlink_metadata(&staged).is_ok());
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
        // Cleanup happens on the failure path too: no temp artifacts remain.
        assert_eq!(
            fs::read_dir(&tools).expect("read tools dir").count(),
            0,
            "failure path must clean up its unique temp dir"
        );
    }

    #[expect(
        unsafe_code,
        reason = "edition 2024 makes env::set_var/remove_var unsafe; SPEC_ENV_LOCK serializes the mutation"
    )]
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
        // SAFETY: `_env` holds SPEC_ENV_LOCK, which serializes every test
        // that mutates or reads these variables; they are restored below
        // before the lock is released.
        unsafe {
            std::env::set_var("PLAYR_FFMPEG_ARCHIVE_URL", "http://127.0.0.1/ffmpeg.tar.xz");
            std::env::set_var("PLAYR_FFMPEG_SHA256", &sha256);
        }
        let result = install_from_archive(&archive, Tool::Ffmpeg, &tools);
        // SAFETY: same lock-held window as the set above.
        unsafe {
            std::env::remove_var("PLAYR_FFMPEG_ARCHIVE_URL");
            std::env::remove_var("PLAYR_FFMPEG_SHA256");
        }
        let installed = result.expect("install via env-overridden spec");
        assert_eq!(installed, tools.join("ffmpeg"));
        assert!(installed.exists());
    }

    #[expect(
        unsafe_code,
        reason = "edition 2024 makes env::set_var/remove_var unsafe; SPEC_ENV_LOCK serializes the mutation"
    )]
    #[test]
    fn spec_honours_the_ytdlp_env_overrides() {
        // Locked against `specs_pin_version_url_and_checksum` and the
        // ffmpeg override test: `spec()` reads the process environment.
        let _env = lock_spec_env();
        // SAFETY: `_env` holds SPEC_ENV_LOCK, which serializes every test
        // that mutates or reads these variables; they are restored below
        // before the lock is released.
        unsafe {
            std::env::set_var("PLAYR_YTDLP_URL", "http://127.0.0.1/yt-dlp_fake");
            std::env::set_var("PLAYR_YTDLP_SHA256", "a".repeat(64));
        }
        let overridden =
            spec(Tool::YtDlp, platform("linux", "x86_64")).expect("overridden yt-dlp spec");
        // Overrides apply regardless of arch: the same override pair
        // synthesises a spec on the aarch64 platform too (keeping its
        // pinned file name).
        let overridden_arm =
            spec(Tool::YtDlp, platform("linux", "aarch64")).expect("overridden arm64 yt-dlp spec");
        // SAFETY: same lock-held window as the set above.
        unsafe {
            std::env::remove_var("PLAYR_YTDLP_URL");
            std::env::remove_var("PLAYR_YTDLP_SHA256");
        }
        assert_eq!(overridden.url, "http://127.0.0.1/yt-dlp_fake");
        assert_eq!(overridden.sha256, "a".repeat(64));
        assert_eq!(overridden_arm.url, "http://127.0.0.1/yt-dlp_fake");
        assert_eq!(overridden_arm.file_name, "yt-dlp_linux_aarch64");
        // Pinned file name/kind are kept on a pinned platform.
        assert_eq!(overridden.file_name, "yt-dlp_linux");
        assert_eq!(overridden.kind, InstallKind::DirectBinary);
        // Unset again: back to the pinned GitHub URL.
        let pinned = spec(Tool::YtDlp, platform("linux", "x86_64")).expect("pinned yt-dlp spec");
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
    fn find_tool_binary_finds_a_root_level_binary() {
        // The Martin Riedl macOS zip layout: a single root-level
        // `ffmpeg` entry, no wrapping directory or `bin/`.
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();
        fs::write(root.join("ffmpeg"), b"real").expect("write root ffmpeg");
        assert_eq!(
            find_tool_binary(root, Tool::Ffmpeg).expect("a candidate"),
            root.join("ffmpeg")
        );
    }

    #[test]
    #[cfg(unix)]
    fn find_tool_binary_ignores_symlinks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("tempdir");
        let target = outside.path().join("ffmpeg");
        fs::write(&target, b"real").expect("write real binary");
        let root = dir.path().join("extract");
        fs::create_dir_all(&root).expect("mkdir root");
        std::os::unix::fs::symlink(&target, root.join("ffmpeg")).expect("plant symlink");
        assert_eq!(find_tool_binary(&root, Tool::Ffmpeg), None);
    }

    /// CRC-32 (IEEE) of `data`, as stored in zip local/central headers.
    /// Bitwise: fixture payloads are a handful of bytes.
    #[cfg(unix)]
    fn zip_crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// Write a minimal stored (uncompressed) zip holding one entry.
    /// Pure Rust (no `zip`/`python3` subprocess in tests) with the
    /// dating fields zeroed, so the fixture bytes are deterministic.
    #[cfg(unix)]
    fn write_stored_zip(path: &Path, entry: &str, data: &[u8]) {
        let size = u32::try_from(data.len()).expect("fixture fits u32");
        let name_len = u16::try_from(entry.len()).expect("name fits u16");
        let crc = zip_crc32(data);
        let mut zip: Vec<u8> = Vec::new();
        // Local file header + entry bytes.
        zip.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        zip.extend_from_slice(&20u16.to_le_bytes()); // version needed
        zip.extend_from_slice(&0u16.to_le_bytes()); // flags
        zip.extend_from_slice(&0u16.to_le_bytes()); // method: stored
        zip.extend_from_slice(&0u16.to_le_bytes()); // mod time
        zip.extend_from_slice(&0u16.to_le_bytes()); // mod date
        zip.extend_from_slice(&crc.to_le_bytes());
        zip.extend_from_slice(&size.to_le_bytes());
        zip.extend_from_slice(&size.to_le_bytes());
        zip.extend_from_slice(&name_len.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes()); // extra length
        zip.extend_from_slice(entry.as_bytes());
        zip.extend_from_slice(data);
        let cd_offset = u32::try_from(zip.len()).expect("fixture fits u32");
        // Central directory header.
        zip.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        zip.extend_from_slice(&((3u16 << 8) | 0x14).to_le_bytes()); // made by: unix, v2.0
        zip.extend_from_slice(&20u16.to_le_bytes()); // version needed
        zip.extend_from_slice(&0u16.to_le_bytes()); // flags
        zip.extend_from_slice(&0u16.to_le_bytes()); // method
        zip.extend_from_slice(&0u16.to_le_bytes()); // time
        zip.extend_from_slice(&0u16.to_le_bytes()); // date
        zip.extend_from_slice(&crc.to_le_bytes());
        zip.extend_from_slice(&size.to_le_bytes());
        zip.extend_from_slice(&size.to_le_bytes());
        zip.extend_from_slice(&name_len.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes()); // extra
        zip.extend_from_slice(&0u16.to_le_bytes()); // comment
        zip.extend_from_slice(&0u16.to_le_bytes()); // disk
        zip.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        zip.extend_from_slice(&(0o100_755u32 << 16).to_le_bytes()); // external attrs
        zip.extend_from_slice(&0u32.to_le_bytes()); // local header offset
        zip.extend_from_slice(entry.as_bytes());
        let cd_size = u32::try_from(zip.len()).expect("fixture fits u32") - cd_offset;
        // End of central directory record.
        zip.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes()); // disk
        zip.extend_from_slice(&0u16.to_le_bytes()); // CD start disk
        zip.extend_from_slice(&1u16.to_le_bytes()); // entries on disk
        zip.extend_from_slice(&1u16.to_le_bytes()); // entries total
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes()); // comment length
        fs::write(path, &zip).expect("write zip fixture");
    }

    /// Whether the system `tar` is bsdtar (libarchive), which reads
    /// zip archives. GNU tar cannot (verified: GNU tar 1.35 rejects
    /// both pinned zip assets), so the zip-extraction test below is
    /// skipped — not failed — on GNU-tar-only systems; the dispatch
    /// itself is covered offline by `tar_extract_args_dispatch_by_extension`.
    #[cfg(unix)]
    fn system_tar_is_bsdtar() -> bool {
        let Ok(output) = std::process::Command::new("tar").arg("--version").output() else {
            return false;
        };
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        text.to_ascii_lowercase().contains("bsdtar")
    }

    #[test]
    #[cfg(unix)]
    fn install_from_archive_extracts_a_zip_with_a_root_binary() {
        use std::os::unix::fs::PermissionsExt as _;
        // Skipped on GNU-tar systems (see system_tar_is_bsdtar): on
        // macOS/Windows the shipped `tar` is bsdtar and this runs.
        if !system_tar_is_bsdtar() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let archive = dir.path().join("ffmpeg-macos-arm64.zip");
        write_stored_zip(
            &archive,
            "ffmpeg",
            b"#!/bin/sh\necho 'ffmpeg version 9.1-test-mac'\n",
        );
        let sha256 = sha256_file(&archive).expect("hash zip fixture");
        let spec = ToolSpec {
            tool: Tool::Ffmpeg,
            file_name: "ffmpeg-macos-arm64.zip".to_string(),
            url: "http://127.0.0.1/ffmpeg-macos-arm64.zip".to_string(),
            sha256,
            kind: InstallKind::Archive,
        };
        let tools = dir.path().join("tools");
        let installed = install_from_archive_with_spec(&archive, Tool::Ffmpeg, &tools, &spec)
            .expect("install ffmpeg from macos-style zip");
        assert_eq!(installed, tools.join("ffmpeg"));
        let body = fs::read_to_string(&installed).expect("read installed ffmpeg");
        assert!(body.contains("ffmpeg version 9.1-test-mac"), "{body}");
        let mode = fs::metadata(&installed)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755, "installed ffmpeg is executable");
        assert_eq!(
            fs::read_dir(&tools).expect("read tools dir").count(),
            1,
            "only the installed binary remains"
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

    #[cfg(unix)]
    #[test]
    fn probe_version_kills_a_hung_binary_at_the_timeout() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("fake-version");
        fs::write(&bin, "#!/bin/sh\nexec sleep 10\n").expect("write fake version");
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).expect("chmod");
        let started = std::time::Instant::now();
        let version = probe_version_with_timeout(
            bin.to_str().expect("utf8 script path"),
            Duration::from_millis(150),
        );
        assert_eq!(version, None);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "version probe timeout took {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn probe_version_caps_binary_output_before_the_version_line() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir().expect("tempdir");
        let bin = dir.path().join("fake-version");
        fs::write(
            &bin,
            "#!/bin/sh\nprintf '%70000s' ''\nprintf '\\n2026.12.06\\n'\n",
        )
        .expect("write fake version");
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).expect("chmod");
        assert_eq!(
            probe_version_with_timeout(
                bin.to_str().expect("utf8 script path"),
                Duration::from_secs(5)
            ),
            None,
            "captured stdout is capped before the version line"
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

    #[test]
    fn download_agent_is_process_wide_singleton() {
        assert!(
            std::ptr::eq(download_agent(), download_agent()),
            "download_agent() must return the same process-wide Agent (connection reuse)"
        );
    }
}
