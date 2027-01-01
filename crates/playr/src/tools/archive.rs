use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{Error, Result};
use crate::subprocess::{self, Bounds, Capture};

use super::checksum::{install_verified_file, sha256_file};
use super::spec::spec;
use super::tempfiles::{copy_installed_file, create_unique_temp_dir};
use super::types::{InstallKind, Platform, Tool, ToolSpec, installed_file_name};

const MAX_EXTRACTED_ENTRIES: usize = 10_000;

const MAX_EXTRACTED_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy)]
pub(super) struct ExtractLimits {
    pub(super) max_entries: usize,
    pub(super) max_bytes: u64,
}

impl Default for ExtractLimits {
    fn default() -> Self {
        Self {
            max_entries: MAX_EXTRACTED_ENTRIES,
            max_bytes: MAX_EXTRACTED_BYTES,
        }
    }
}

fn tar_extract_flag(file_name: &str, archive_path: &Path) -> &'static str {
    let in_name = file_name.to_ascii_lowercase();
    let in_path = archive_path.to_string_lossy().to_ascii_lowercase();
    if in_name.ends_with(".tar.xz") || in_path.ends_with(".tar.xz") {
        "-xJf"
    } else {
        "-xf"
    }
}

#[must_use]
pub(super) fn tar_extract_args(file_name: &str, archive: &Path, dest_dir: &Path) -> Vec<String> {
    vec![
        tar_extract_flag(file_name, archive).to_string(),
        archive.to_string_lossy().into_owned(),
        "--no-same-owner".to_string(),
        "--no-same-permissions".to_string(),
        "-C".to_string(),
        dest_dir.to_string_lossy().into_owned(),
    ]
}

pub(super) fn find_tool_binary(root: &Path, tool: Tool) -> Option<PathBuf> {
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

#[cfg(all(test, unix))]
pub(crate) fn install_from_archive(archive_path: &Path, tool: Tool, dir: &Path) -> Result<PathBuf> {
    let platform = Platform::current();
    let spec = spec(tool, platform).ok_or_else(|| no_pinned_build_error(tool, platform))?;
    install_from_archive_with_spec(archive_path, tool, dir, &spec)
}

pub(super) fn no_pinned_build_error(tool: Tool, platform: Platform) -> Error {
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

pub(super) fn install_from_archive_with_spec(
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

pub(super) fn enforce_extract_limits(root: &Path, tool: Tool, limits: ExtractLimits) -> Result<()> {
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

const TAR_EXTRACT_TIMEOUT: Duration = Duration::from_secs(300);

const TAR_STDERR_CAPTURE: usize = 64 * 1024;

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

pub(crate) fn install_from_file(tool: Tool, src: &Path, dir: &Path) -> Result<PathBuf> {
    let platform = Platform::current();
    let spec = spec(tool, platform).ok_or_else(|| no_pinned_build_error(tool, platform))?;
    if spec.kind == InstallKind::Archive {
        return install_from_archive_with_spec(src, tool, dir, &spec);
    }
    fs::create_dir_all(dir)?;
    let dest = dir.join(installed_file_name(tool, platform.os));
    install_verified_file(tool, src, &dest, &spec.sha256)
}
