//! Build helper: on Windows the `gpui-webview`/`wry` stack loads
//! `WebView2Loader.dll` dynamically at runtime (GNU toolchain), so copy
//! the loader shipped by `webview2-com-sys` next to the built binary.
//! No-op without the `vistora` feature or off Windows.

use std::path::PathBuf;
use std::time::SystemTime;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_VISTORA").is_none() {
        return;
    }
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("windows") && std::env::consts::OS != "windows" {
        return;
    }
    let arch_dir = arch_dir(&target);
    let Some(arch_dir) = arch_dir else {
        return;
    };
    let manifest_dir =
        PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| ".".into()));
    let mut target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| manifest_dir.join("target"), PathBuf::from);
    if !target_dir.is_absolute() {
        target_dir = manifest_dir.join(target_dir);
    }
    let profile = std::env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    let mut profile_dir = target_dir.join(&profile);
    let host = std::env::var("HOST").unwrap_or_default();
    if !target.is_empty() && !host.is_empty() && target != host {
        profile_dir = target_dir.join(&target).join(&profile);
    }
    let Some(loader) = newest_loader(&profile_dir.join("build"), arch_dir) else {
        return;
    };
    let _ = std::fs::copy(&loader, profile_dir.join("WebView2Loader.dll"));
}

/// `webview2-com-sys` loader subdirectory for the target architecture.
fn arch_dir(target: &str) -> Option<&'static str> {
    let arch = if target.is_empty() {
        std::env::consts::ARCH
    } else {
        target.split('-').next().unwrap_or_default()
    };
    match arch {
        "x86_64" => Some("x64"),
        "x86" | "i686" => Some("x86"),
        "aarch64" => Some("arm64"),
        _ => None,
    }
}

/// Newest `WebView2Loader.dll` under any `webview2-com-sys` build output
/// (`<crate>/<hash>/out/...` and `<crate>-<hash>/out/...` layouts).
fn newest_loader(build_root: &std::path::Path, arch_dir: &str) -> Option<PathBuf> {
    let mut newest: Option<(SystemTime, PathBuf)> = None;
    let mut consider = |candidate: PathBuf| {
        let Ok(modified) = candidate.metadata().and_then(|m| m.modified()) else {
            return;
        };
        if newest.as_ref().is_none_or(|(when, _)| modified > *when) {
            newest = Some((modified, candidate));
        }
    };
    for entry in std::fs::read_dir(build_root).ok()?.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with("webview2-com-sys")
        {
            continue;
        }
        let base = entry.path();
        consider(base.join("out").join(arch_dir).join("WebView2Loader.dll"));
        if let Ok(subdirs) = std::fs::read_dir(&base) {
            for subdir in subdirs.flatten() {
                consider(
                    subdir
                        .path()
                        .join("out")
                        .join(arch_dir)
                        .join("WebView2Loader.dll"),
                );
            }
        }
    }
    newest.map(|(_, path)| path)
}
