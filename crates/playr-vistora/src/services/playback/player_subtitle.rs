use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::player_temp;
use super::subtitle_service;
use playr::backend::temp_names::player_subtitle_name;

pub(crate) use super::player_temp::is_managed_temp_path;

static PLAYER_SUBTITLE_COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn player_subtitle_path() -> PathBuf {
    let seq = PLAYER_SUBTITLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(player_subtitle_name(std::process::id(), nanos, seq))
}

pub(crate) fn write_player_subtitle(path: &Path, content: &str) -> std::io::Result<()> {
    player_temp::write_new_private_file(path, content)
}

pub(crate) fn cleanup_player_subtitle_file(path: &Path) {
    player_temp::cleanup_managed_temp_file(path, "embedded player subtitle cleanup failed");
}

pub(crate) fn materialize_player_subtitle(sidecar: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(sidecar)
        .map_err(|error| format!("could not read subtitle {}: {error}", sidecar.display()))?;
    let content = String::from_utf8_lossy(&bytes);
    let source_name = sidecar
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let webvtt = subtitle_service::convert_to_webvtt(&content, &source_name)
        .map_err(|error| error.to_string())?;
    let path = player_subtitle_path();
    write_player_subtitle(&path, &webvtt)
        .map_err(|error| format!("could not write subtitle {}: {error}", path.display()))?;
    Ok(path)
}

const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "ssa", "sub"];
const SIDECAR_DIR_NAMES: &[&str] = &["subs", "subtitles"];
const MAX_SIDECAR_SCAN_ENTRIES: usize = 2048;

fn bounded_dir_entries(dir: &Path) -> Vec<std::fs::DirEntry> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries.flatten().take(MAX_SIDECAR_SCAN_ENTRIES).collect()
}

fn candidate_matches_stem(path: &Path, stem_lower: &str) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    if !SUBTITLE_EXTENSIONS
        .iter()
        .any(|known| ext.eq_ignore_ascii_case(known))
    {
        return false;
    }
    let candidate_stem = path
        .file_stem()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
        .to_ascii_lowercase();
    candidate_stem == stem_lower
        || candidate_stem
            .strip_prefix(stem_lower)
            .is_some_and(|rest| rest.starts_with('.'))
}

fn collect_sidecars_in_dir(dir: &Path, stem_lower: &str, out: &mut Vec<PathBuf>) {
    let mut matches: Vec<PathBuf> = bounded_dir_entries(dir)
        .into_iter()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
        .filter(|path| candidate_matches_stem(path, stem_lower))
        .collect();
    matches.sort();
    for path in matches {
        if !out.contains(&path) {
            out.push(path);
        }
    }
}

fn sibling_sidecar_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = bounded_dir_entries(dir)
        .into_iter()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            SIDECAR_DIR_NAMES.contains(&name.as_str())
        })
        .map(|entry| entry.path())
        .collect();
    dirs.sort();
    dirs
}

#[must_use]
pub(crate) fn discover_local_sidecars(video: &Path) -> Vec<PathBuf> {
    let Some(stem) = video.file_stem() else {
        return Vec::new();
    };
    let stem_lower = stem.to_string_lossy().to_ascii_lowercase();
    if stem_lower.is_empty() {
        return Vec::new();
    }
    let dir = video
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut sidecars = Vec::new();
    collect_sidecars_in_dir(dir, &stem_lower, &mut sidecars);
    for subdir in sibling_sidecar_dirs(dir) {
        collect_sidecars_in_dir(&subdir, &stem_lower, &mut sidecars);
    }
    sidecars
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LocalSidecarOutcome {
    None,
    Ready {
        temp_path: PathBuf,
        lang: Option<String>,
    },
    Failed {
        source_path: PathBuf,
        lang: Option<String>,
        error: String,
    },
}

#[must_use]
pub(crate) fn prepare_local_sidecar(
    sidecars: &[PathBuf],
    preferred_lang: Option<&str>,
) -> LocalSidecarOutcome {
    let Some(choice) = subtitle_service::select_local_sidecar(sidecars, preferred_lang) else {
        return LocalSidecarOutcome::None;
    };
    match materialize_player_subtitle(&choice.path) {
        Ok(temp_path) => LocalSidecarOutcome::Ready {
            temp_path,
            lang: choice.lang,
        },
        Err(error) => LocalSidecarOutcome::Failed {
            source_path: choice.path,
            lang: choice.lang,
            error,
        },
    }
}

#[cfg(test)]
mod tests;
