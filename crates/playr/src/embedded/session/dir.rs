use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static SESSION_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

pub(super) fn session_leaf_name(infohash: &str, pid: u32, nanos: u128, seq: usize) -> String {
    format!("{infohash}-{pid}-{nanos}-{seq}")
}

#[must_use]
pub(crate) fn session_dir(infohash: &str) -> PathBuf {
    let seq = SESSION_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir()
        .join(crate::temp_names::TORRENT_TEMP_SUBDIR)
        .join(session_leaf_name(infohash, std::process::id(), nanos, seq))
}
