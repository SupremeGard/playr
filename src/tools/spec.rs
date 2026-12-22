use super::types::{InstallKind, Platform, Tool, ToolSpec, asset_file_name};

const YTDLP_VERSION: &str = "2026.12.06";

pub(super) const FFMPEG_TAG: &str = "autobuild-2026-12-11-12-45";

pub(super) const FFMPEG_MACOS_ARM64_URL: &str =
    "https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1/ffmpeg.zip";

pub(super) const FFMPEG_MACOS_X86_64_URL: &str =
    "https://ffmpeg.martin-riedl.de/download/macos/amd64/1795212433_9.1/ffmpeg.zip";

#[must_use]
fn asset_sha256(tool: Tool, platform: Platform) -> Option<&'static str> {
    match (tool, platform.os, platform.arch) {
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
        (Tool::Ffmpeg, "linux", "x86_64") => {
            Some("9077fa82c2d54c6322c0d094ae4a174efd423e87acebe8653fe5e8de989f0911")
        }
        (Tool::Ffmpeg, "linux", "aarch64") => {
            Some("e4fb0162dbc3bd83d10decb92813373599fef93e47e65038ef6fefa10f53c3fd")
        }
        (Tool::Ffmpeg, "windows", "x86_64") => {
            Some("a225e9a7a1e51cf153ee24190fc128853c6c989874fb04d30cff130072291e3d")
        }
        (Tool::Ffmpeg, "macos", "aarch64") => {
            Some("1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1")
        }
        (Tool::Ffmpeg, "macos", "x86_64") => {
            Some("35b3d82cccc2c1d644d49d15f5e57eb913a08ef68f798042c90eecec62c51f1e")
        }
        _ => None,
    }
}

fn env_override(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[derive(Clone, Copy)]
struct OverrideSpec {
    url_env: &'static str,
    sha256_env: &'static str,
    fallback_file_name: &'static str,
    kind: InstallKind,
}

const fn override_spec(tool: Tool) -> OverrideSpec {
    match tool {
        Tool::YtDlp => OverrideSpec {
            url_env: "PLAYR_YTDLP_URL",
            sha256_env: "PLAYR_YTDLP_SHA256",
            fallback_file_name: "yt-dlp",
            kind: InstallKind::DirectBinary,
        },
        Tool::Ffmpeg => OverrideSpec {
            url_env: "PLAYR_FFMPEG_ARCHIVE_URL",
            sha256_env: "PLAYR_FFMPEG_SHA256",
            fallback_file_name: "ffmpeg.tar.xz",
            kind: InstallKind::Archive,
        },
    }
}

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

#[must_use]
pub(crate) fn spec(tool: Tool, platform: Platform) -> Option<ToolSpec> {
    let pinned_file = asset_file_name(tool, platform);
    let pinned_sha = asset_sha256(tool, platform);
    let overrides = override_spec(tool);
    let url_override = env_override(overrides.url_env);
    let sha_override = env_override(overrides.sha256_env);
    let has_override = url_override.is_some() || sha_override.is_some();
    let file_name = if has_override {
        pinned_file.map_or_else(
            || {
                url_override
                    .as_deref()
                    .and_then(|url| url.rsplit('/').next())
                    .filter(|name| !name.is_empty())
                    .unwrap_or(overrides.fallback_file_name)
                    .to_string()
            },
            ToString::to_string,
        )
    } else {
        pinned_file?.to_string()
    };
    let sha256 = sha_override.or_else(|| pinned_sha.map(ToString::to_string))?;
    let url = url_override.unwrap_or_else(|| pinned_url(tool, platform, &file_name));
    Some(ToolSpec {
        tool,
        file_name,
        url,
        sha256,
        kind: overrides.kind,
    })
}
