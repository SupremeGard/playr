#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Platform {
    pub(crate) os: &'static str,
    pub(crate) arch: &'static str,
}

impl Platform {
    #[must_use]
    pub(crate) const fn current() -> Self {
        Self {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        }
    }

    #[must_use]
    pub(crate) fn label(self) -> String {
        format!("{}/{}", self.os, self.arch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    YtDlp,
    Ffmpeg,
}

impl Tool {
    #[must_use]
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp",
            Self::Ffmpeg => "ffmpeg",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallKind {
    DirectBinary,
    Archive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolSpec {
    pub(crate) tool: Tool,
    pub(crate) file_name: String,
    pub(crate) url: String,
    pub(crate) sha256: String,
    pub(crate) kind: InstallKind,
}

#[must_use]
pub(crate) fn asset_file_name(tool: Tool, platform: Platform) -> Option<&'static str> {
    match (tool, platform.os, platform.arch) {
        (Tool::YtDlp, "linux", "x86_64") => Some("yt-dlp_linux"),
        (Tool::YtDlp, "linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        (Tool::YtDlp, "macos", "x86_64" | "aarch64") => Some("yt-dlp_macos"),
        (Tool::YtDlp, "windows", "x86_64") => Some("yt-dlp.exe"),
        (Tool::YtDlp, "windows", "aarch64") => Some("yt-dlp_arm64.exe"),
        (Tool::Ffmpeg, "linux", "x86_64") => {
            Some("ffmpeg-n8.1.4-18-g22b33bc196-linux64-gpl-8.1.tar.xz")
        }
        (Tool::Ffmpeg, "linux", "aarch64") => {
            Some("ffmpeg-n8.1.4-18-g22b33bc196-linuxarm64-gpl-8.1.tar.xz")
        }
        (Tool::Ffmpeg, "windows", "x86_64") => {
            Some("ffmpeg-n8.1.4-18-g22b33bc196-win64-gpl-8.1.zip")
        }
        (Tool::Ffmpeg, "macos", "aarch64") => Some("ffmpeg-macos-arm64.zip"),
        (Tool::Ffmpeg, "macos", "x86_64") => Some("ffmpeg-macos-x86_64.zip"),
        _ => None,
    }
}

#[must_use]
pub(crate) fn installed_file_name(tool: Tool, os: &str) -> &'static str {
    match (tool, os) {
        (Tool::YtDlp, "windows") => "yt-dlp.exe",
        (Tool::YtDlp, _) => "yt-dlp",
        (Tool::Ffmpeg, "windows") => "ffmpeg.exe",
        (Tool::Ffmpeg, _) => "ffmpeg",
    }
}
