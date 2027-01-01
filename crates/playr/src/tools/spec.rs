use super::types::{InstallKind, Platform, Tool, ToolSpec, pinned_asset};

const YTDLP_VERSION: &str = "2026.12.06";

pub(super) const FFMPEG_TAG: &str = "autobuild-2026-12-11-12-45";

pub(super) const FFMPEG_MACOS_ARM64_URL: &str =
    "https://ffmpeg.martin-riedl.de/download/macos/arm64/1795207104_9.1/ffmpeg.zip";

pub(super) const FFMPEG_MACOS_X86_64_URL: &str =
    "https://ffmpeg.martin-riedl.de/download/macos/amd64/1795212433_9.1/ffmpeg.zip";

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
    let pinned = pinned_asset(tool, platform);
    let pinned_file = pinned.map(|asset| asset.file_name);
    let pinned_sha = pinned.map(|asset| asset.sha256);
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
