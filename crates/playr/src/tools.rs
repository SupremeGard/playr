mod archive;
mod checksum;
mod paths;
mod provision;
mod spec;
mod tempfiles;
mod types;

#[cfg(any(feature = "frontend-api", test))]
pub use checksum::sha256_hex;
pub(crate) use paths::{
    auto_download_allowed, may_auto_provision, provisioned_path, should_provision,
};
pub use paths::{default_tools_dir, probe_version, resolve_ytdlp_bin};
pub(crate) use provision::{provision, provision_force};
pub(crate) use types::Tool;

#[cfg(all(test, unix))]
pub(crate) use archive::install_from_archive;
#[cfg(test)]
pub(crate) use archive::install_from_file;
#[cfg(test)]
pub(crate) use checksum::sha256_file;
#[cfg(test)]
pub(crate) use paths::{parse_version_output, provisioned_path_in, tools_dir};
#[cfg(test)]
pub(crate) use provision::provision_in;
#[cfg(test)]
pub(crate) use spec::spec;
#[cfg(all(test, unix))]
pub(crate) use types::ToolSpec;
#[cfg(test)]
pub(crate) use types::{InstallKind, Platform, asset_file_name, installed_file_name, pinned_asset};

#[cfg(all(test, unix))]
use archive::install_from_archive_with_spec;
#[cfg(test)]
use archive::{ExtractLimits, enforce_extract_limits, find_tool_binary, tar_extract_args};
#[cfg(test)]
use checksum::install_verified_file;
#[cfg(all(test, unix))]
use paths::probe_version_with_timeout;
#[cfg(test)]
use provision::download_agent;
#[cfg(test)]
use spec::{FFMPEG_MACOS_ARM64_URL, FFMPEG_MACOS_X86_64_URL, FFMPEG_TAG};
#[cfg(test)]
use tempfiles::{create_unique_temp_dir, create_unique_temp_file};

#[cfg(test)]
mod tests_archive;
#[cfg(test)]
mod tests_provision;
#[cfg(test)]
mod tests_spec;
