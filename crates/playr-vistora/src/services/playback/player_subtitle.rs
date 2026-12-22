use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::subtitle_service;
use playr::backend::temp_names::player_subtitle_name;

static PLAYER_SUBTITLE_COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn player_subtitle_path() -> PathBuf {
    let seq = PLAYER_SUBTITLE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(player_subtitle_name(std::process::id(), nanos, seq))
}

pub(crate) fn write_player_subtitle(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write as _;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(error) = file.write_all(content.as_bytes()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

pub(crate) fn is_managed_temp_path(path: &Path) -> bool {
    path.parent() == Some(std::env::temp_dir().as_path())
}

pub(crate) fn cleanup_player_subtitle_file(path: &Path) {
    if !is_managed_temp_path(path) {
        return;
    }
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(
            ?error,
            path = %path.display(),
            "embedded player subtitle cleanup failed"
        );
    }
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
