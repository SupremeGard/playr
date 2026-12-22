use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::error::{Error, Result};

use super::archive::{install_from_file, no_pinned_build_error};
use super::paths::{default_tools_dir, provisioned_path};
use super::spec::spec;
use super::tempfiles::create_unique_temp_file;
use super::types::{Platform, Tool};

pub(super) fn download_agent() -> &'static ureq::Agent {
    static DOWNLOAD_AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    DOWNLOAD_AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(300)))
                .build(),
        )
    })
}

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

pub(crate) fn provision(tool: Tool) -> Result<PathBuf> {
    provision_in(tool, &default_tools_dir())
}

pub(crate) fn provision_force(tool: Tool) -> Result<PathBuf> {
    provision_in_force(tool, &default_tools_dir(), true)
}

pub(crate) fn provision_in(tool: Tool, dir: &Path) -> Result<PathBuf> {
    provision_in_force(tool, dir, false)
}

fn provision_in_force(tool: Tool, dir: &Path, force: bool) -> Result<PathBuf> {
    if !force && let Some(path) = provisioned_path(tool, dir) {
        return Ok(path);
    }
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
