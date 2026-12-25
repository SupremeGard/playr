//! Platform libmpv runtime library candidate lookup.

use std::ffi::OsStr;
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
const MACOS_BUNDLED_LIBRARIES: [&str; 2] = ["libmpv.dylib", "libmpv.2.dylib"];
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
        Platform::MacOs => macos_candidates(executable_dir),
        Platform::Windows => windows_candidates(executable_dir),
    }
}

fn macos_candidates(executable_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = Vec::with_capacity(MACOS_LIBRARIES.len() + 4);
    if let Some(dir) = executable_dir {
        for name in MACOS_BUNDLED_LIBRARIES {
            push_unique(&mut candidates, dir.join(name));
        }
        if dir.file_name() == Some(OsStr::new("MacOS"))
            && dir.parent().and_then(Path::file_name) == Some(OsStr::new("Contents"))
        {
            let frameworks = dir.join("..").join("Frameworks");
            for name in MACOS_BUNDLED_LIBRARIES {
                push_unique(&mut candidates, frameworks.join(name));
            }
        }
    }
    for name in MACOS_LIBRARIES {
        push_unique(&mut candidates, PathBuf::from(name));
    }
    candidates
}

fn push_unique(candidates: &mut Vec<PathBuf>, candidate: PathBuf) {
    if !candidates.contains(&candidate) {
        candidates.push(candidate);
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
    let executable_dir = if matches!(platform, Platform::MacOs | Platform::Windows) {
        current_executable_dir()
    } else {
        None
    };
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
    fn macos_candidates_prefer_flat_bundled_dylibs_then_loader_and_homebrew_paths() {
        let dir = Path::new("vistora");
        assert_eq!(
            candidates(Platform::MacOs, Some(dir)),
            vec![
                dir.join("libmpv.dylib"),
                dir.join("libmpv.2.dylib"),
                PathBuf::from("libmpv.dylib"),
                PathBuf::from("libmpv.2.dylib"),
                PathBuf::from("/opt/homebrew/lib/libmpv.dylib"),
                PathBuf::from("/usr/local/lib/libmpv.dylib"),
            ]
        );
    }

    #[test]
    fn macos_candidates_include_app_bundle_frameworks_before_loader_paths() {
        let dir = Path::new("/Applications/Vistora.app/Contents/MacOS");
        let frameworks = dir.join("..").join("Frameworks");
        assert_eq!(
            candidates(Platform::MacOs, Some(dir)),
            vec![
                dir.join("libmpv.dylib"),
                dir.join("libmpv.2.dylib"),
                frameworks.join("libmpv.dylib"),
                frameworks.join("libmpv.2.dylib"),
                PathBuf::from("libmpv.dylib"),
                PathBuf::from("libmpv.2.dylib"),
                PathBuf::from("/opt/homebrew/lib/libmpv.dylib"),
                PathBuf::from("/usr/local/lib/libmpv.dylib"),
            ]
        );
    }

    #[test]
    fn macos_candidates_without_executable_dir_keep_loader_and_homebrew_paths() {
        assert_eq!(
            candidates(Platform::MacOs, None),
            vec![
                PathBuf::from("libmpv.dylib"),
                PathBuf::from("libmpv.2.dylib"),
                PathBuf::from("/opt/homebrew/lib/libmpv.dylib"),
                PathBuf::from("/usr/local/lib/libmpv.dylib"),
            ]
        );
    }

    #[test]
    fn macos_candidates_do_not_duplicate_bundled_and_homebrew_paths() {
        let dir = Path::new("/opt/homebrew/lib");
        assert_eq!(
            candidates(Platform::MacOs, Some(dir)),
            vec![
                dir.join("libmpv.dylib"),
                dir.join("libmpv.2.dylib"),
                PathBuf::from("libmpv.dylib"),
                PathBuf::from("libmpv.2.dylib"),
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
