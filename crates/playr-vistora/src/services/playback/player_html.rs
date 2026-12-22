use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use playr::backend::temp_names::player_html_name;

static PLAYER_HTML_COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn player_html_path() -> std::path::PathBuf {
    let seq = PLAYER_HTML_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(player_html_name(std::process::id(), nanos, seq))
}

pub(crate) fn write_player_html(path: &std::path::Path, html: &str) -> std::io::Result<()> {
    use std::io::Write as _;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    if let Err(error) = file.write_all(html.as_bytes()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    Ok(())
}

pub(crate) fn is_managed_temp_path(path: &std::path::Path) -> bool {
    path.parent() == Some(std::env::temp_dir().as_path())
}

pub(crate) fn cleanup_player_html_file(path: &std::path::Path) {
    if !is_managed_temp_path(path) {
        return;
    }
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!(
            ?error,
            path = %path.display(),
            "embedded player HTML cleanup failed"
        );
    }
}

#[cfg(test)]
mod tests;
