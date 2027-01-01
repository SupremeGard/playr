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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PinnedAsset {
    pub(crate) file_name: &'static str,
    pub(crate) sha256: &'static str,
}

#[must_use]
pub(crate) fn pinned_asset(tool: Tool, platform: Platform) -> Option<PinnedAsset> {
    let asset = match (tool, platform.os, platform.arch) {
        (Tool::YtDlp, "linux", "x86_64") => PinnedAsset {
            file_name: "yt-dlp_linux",
            sha256: "babeaad74de6d6457ea026b3934fff8de57e0d65a353d93895957af07c427046",
        },
        (Tool::YtDlp, "linux", "aarch64") => PinnedAsset {
            file_name: "yt-dlp_linux_aarch64",
            sha256: "08f4e51c5b8ed97db1a9ee4b0a30d4865472223f8ebb8684dc343f726e2cac31",
        },
        (Tool::YtDlp, "macos", "x86_64" | "aarch64") => PinnedAsset {
            file_name: "yt-dlp_macos",
            sha256: "4cc85940e10e5d7f8705d1461dba87fda6d9f703fc3ea3de978349c4492c1417",
        },
        (Tool::YtDlp, "windows", "x86_64") => PinnedAsset {
            file_name: "yt-dlp.exe",
            sha256: "ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5",
        },
        (Tool::YtDlp, "windows", "aarch64") => PinnedAsset {
            file_name: "yt-dlp_arm64.exe",
            sha256: "c573b573e0a12d6889ab9c39a96377026cfb31b50503499f9793cca69c0f6c82",
        },
        (Tool::Ffmpeg, "linux", "x86_64") => PinnedAsset {
            file_name: "ffmpeg-n8.1.4-18-g22b33bc196-linux64-gpl-8.1.tar.xz",
            sha256: "9077fa82c2d54c6322c0d094ae4a174efd423e87acebe8653fe5e8de989f0911",
        },
        (Tool::Ffmpeg, "linux", "aarch64") => PinnedAsset {
            file_name: "ffmpeg-n8.1.4-18-g22b33bc196-linuxarm64-gpl-8.1.tar.xz",
            sha256: "e4fb0162dbc3bd83d10decb92813373599fef93e47e65038ef6fefa10f53c3fd",
        },
        (Tool::Ffmpeg, "windows", "x86_64") => PinnedAsset {
            file_name: "ffmpeg-n8.1.4-18-g22b33bc196-win64-gpl-8.1.zip",
            sha256: "a225e9a7a1e51cf153ee24190fc128853c6c989874fb04d30cff130072291e3d",
        },
        (Tool::Ffmpeg, "macos", "aarch64") => PinnedAsset {
            file_name: "ffmpeg-macos-arm64.zip",
            sha256: "1f66e9a690a7f1c9e60b012379f8869c11818d1797f45b21dbb2f2564ba61ae1",
        },
        (Tool::Ffmpeg, "macos", "x86_64") => PinnedAsset {
            file_name: "ffmpeg-macos-x86_64.zip",
            sha256: "35b3d82cccc2c1d644d49d15f5e57eb913a08ef68f798042c90eecec62c51f1e",
        },
        _ => return None,
    };
    Some(asset)
}

#[cfg(test)]
#[must_use]
pub(crate) fn asset_file_name(tool: Tool, platform: Platform) -> Option<&'static str> {
    pinned_asset(tool, platform).map(|asset| asset.file_name)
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
