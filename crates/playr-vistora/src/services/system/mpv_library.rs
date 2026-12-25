//! Platform libmpv runtime library candidate lookup.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Platform {
    Linux,
    MacOs,
    Windows,
}

impl Platform {
    pub(crate) const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

const LINUX_LIBRARIES: [&str; 3] = ["libmpv.so.2", "libmpv.so.1", "libmpv.so"];
const MACOS_LIBRARIES: [&str; 4] = [
    "libmpv.dylib",
    "libmpv.2.dylib",
    "/opt/homebrew/lib/libmpv.dylib",
    "/usr/local/lib/libmpv.dylib",
];
const WINDOWS_LIBRARIES: [&str; 3] = ["mpv-2.dll", "libmpv-2.dll", "libmpv.dll"];
const WINDOWS_SUBDIR: &str = "mpv";

pub(crate) fn candidates(platform: Platform, executable_dir: Option<&Path>) -> Vec<PathBuf> {
    match platform {
        Platform::Linux => LINUX_LIBRARIES.iter().map(PathBuf::from).collect(),
        Platform::MacOs => MACOS_LIBRARIES.iter().map(PathBuf::from).collect(),
        Platform::Windows => windows_candidates(executable_dir),
    }
}

fn windows_candidates(executable_dir: Option<&Path>) -> Vec<PathBuf> {
    let Some(dir) = executable_dir else {
        return WINDOWS_LIBRARIES.iter().map(PathBuf::from).collect();
    };
    let mut candidates = Vec::with_capacity(WINDOWS_LIBRARIES.len() * 2);
    for name in WINDOWS_LIBRARIES {
        candidates.push(dir.join(name));
    }
    for name in WINDOWS_LIBRARIES {
        candidates.push(dir.join(WINDOWS_SUBDIR).join(name));
    }
    candidates
}

fn current_executable_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

pub(crate) fn current_candidates() -> Vec<PathBuf> {
    let platform = Platform::current();
    let executable_dir = (platform == Platform::Windows)
        .then(current_executable_dir)
        .flatten();
    candidates(platform, executable_dir.as_deref())
}

#[cfg(test)]
mod tests {
    use super::{Platform, candidates};
    use std::path::{Path, PathBuf};

    #[test]
    fn linux_candidates_use_ordered_sonames() {
        assert_eq!(
            candidates(Platform::Linux, Some(Path::new("vistora"))),
            vec![
                PathBuf::from("libmpv.so.2"),
                PathBuf::from("libmpv.so.1"),
                PathBuf::from("libmpv.so"),
            ]
        );
    }

    #[test]
    fn macos_candidates_use_bundled_dylibs_then_homebrew_and_local_paths() {
        assert_eq!(
            candidates(Platform::MacOs, Some(Path::new("vistora"))),
            vec![
                PathBuf::from("libmpv.dylib"),
                PathBuf::from("libmpv.2.dylib"),
                PathBuf::from("/opt/homebrew/lib/libmpv.dylib"),
                PathBuf::from("/usr/local/lib/libmpv.dylib"),
            ]
        );
    }

    #[test]
    fn windows_candidates_check_executable_dir_then_mpv_subfolder() {
        let dir = Path::new("vistora");
        assert_eq!(
            candidates(Platform::Windows, Some(dir)),
            vec![
                dir.join("mpv-2.dll"),
                dir.join("libmpv-2.dll"),
                dir.join("libmpv.dll"),
                dir.join("mpv").join("mpv-2.dll"),
                dir.join("mpv").join("libmpv-2.dll"),
                dir.join("mpv").join("libmpv.dll"),
            ]
        );
        assert_eq!(
            candidates(Platform::Windows, None),
            vec![
                PathBuf::from("mpv-2.dll"),
                PathBuf::from("libmpv-2.dll"),
                PathBuf::from("libmpv.dll"),
            ]
        );
    }
}
