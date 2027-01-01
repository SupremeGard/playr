use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use playr::backend::temp_names::player_html_name;

use super::player_temp;

pub(crate) use super::player_temp::is_managed_temp_path;

static PLAYER_HTML_COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn player_html_path() -> std::path::PathBuf {
    let seq = PLAYER_HTML_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(player_html_name(std::process::id(), nanos, seq))
}

pub(crate) fn write_player_html(path: &std::path::Path, html: &str) -> std::io::Result<()> {
    player_temp::write_new_private_file(path, html)
}

pub(crate) fn cleanup_player_html_file(path: &std::path::Path) {
    player_temp::cleanup_managed_temp_file(path, "embedded player HTML cleanup failed");
}

#[cfg(test)]
mod tests;
