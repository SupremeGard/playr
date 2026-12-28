use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use tracing::debug;

use super::{MIN_EVICTION_AGE, cache_dir, cap_bytes_for_mib};
use crate::services::ProfileContext;

pub(crate) fn is_artwork_cache_file_name(name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(extension, "jpg" | "png" | "webp")
        && stem.len() == 64
        && stem
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
}

pub(super) fn cache_files(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            debug!(path = %dir.display(), %error, "artwork: cache dir not listable, skipping sweep");
            return Vec::new();
        }
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                debug!(%error, "artwork: cache entry unreadable, skipping it");
                continue;
            }
        };
        match entry.file_type() {
            Ok(file_type) if file_type.is_file() => {}
            Ok(_) => continue,
            Err(error) => {
                debug!(path = %entry.path().display(), %error, "artwork: cache entry not statable, skipping it");
                continue;
            }
        }
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_artwork_cache_file_name(name) {
            continue;
        }
        match entry.metadata() {
            Ok(metadata) => match metadata.modified() {
                Ok(modified) => files.push((entry.path(), metadata.len(), modified)),
                Err(error) => {
                    debug!(path = %entry.path().display(), %error, "artwork: cache file mtime unreadable, skipping it");
                }
            },
            Err(error) => {
                debug!(path = %entry.path().display(), %error, "artwork: cache file not statable, skipping it");
            }
        }
    }
    files
}

pub(super) fn eviction_candidates(
    files: &[(PathBuf, u64, SystemTime)],
    cap_bytes: u64,
    now: SystemTime,
) -> Vec<PathBuf> {
    let total: u64 = files
        .iter()
        .fold(0_u64, |acc, (_, len, _)| acc.saturating_add(*len));
    if total <= cap_bytes {
        return Vec::new();
    }
    let floor = now
        .checked_sub(MIN_EVICTION_AGE)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let mut eligible: Vec<&(PathBuf, u64, SystemTime)> = files
        .iter()
        .filter(|(_, _, modified)| *modified <= floor)
        .collect();
    eligible.sort_by(|a, b| a.2.cmp(&b.2).then_with(|| a.0.cmp(&b.0)));
    let mut remaining = total;
    let mut candidates = Vec::new();
    for (path, len, _) in eligible {
        if remaining <= cap_bytes {
            break;
        }
        candidates.push(path.clone());
        remaining = remaining.saturating_sub(*len);
    }
    candidates
}

pub(super) fn sweep_cache_at(dir: &Path, cap_bytes: u64, now: SystemTime) {
    let files = cache_files(dir);
    let candidates = eviction_candidates(&files, cap_bytes, now);
    if candidates.is_empty() {
        return;
    }
    let total: u64 = files
        .iter()
        .fold(0_u64, |acc, (_, len, _)| acc.saturating_add(*len));
    debug!(
        dir = %dir.display(),
        total,
        cap_bytes,
        evict = candidates.len(),
        "artwork: cache over cap, evicting oldest files"
    );
    for path in &candidates {
        if let Err(error) = fs::remove_file(path) {
            debug!(path = %path.display(), %error, "artwork: sweep could not evict cache file");
        }
    }
}

static CACHE_SWEEP_DONE: OnceLock<()> = OnceLock::new();

pub(super) fn sweep_cache_once_per_process(ctx: &ProfileContext) {
    CACHE_SWEEP_DONE.get_or_init(|| {
        let cap_mib = crate::services::settings_service::load(ctx).artwork_cache_cap_mib;
        sweep_cache_at(&cache_dir(), cap_bytes_for_mib(cap_mib), SystemTime::now());
    });
}
