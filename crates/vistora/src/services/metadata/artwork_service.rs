use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use tracing::debug;

use super::super::ProfileContext;

use playr::backend::tools::sha256_hex;
use playr::backend::util::{FileMode, atomic_write_unique};

mod cache;
mod download;

pub(crate) use cache::is_artwork_cache_file_name;
use cache::sweep_cache_once_per_process;
#[cfg(test)]
use cache::{cache_files, eviction_candidates, sweep_cache_at};
#[cfg(test)]
use download::resolve_redirect;
#[cfg(feature = "vistora-tests")]
use download::test_fetch_hook;
use download::{can_fetch, download, moderation_blocks};

const ARTWORK_USER_AGENT: &str = "Vistora/1.9.0 (https://github.com/SupremeGard/playr)";

const MAX_ARTWORK_BYTES: u64 = 25 * 1024 * 1024;

const MAX_REDIRECTS: u32 = 10;

#[cfg(test)]
const CAP_BYTES: u64 = 512 * 1024 * 1024;

#[must_use]
pub(crate) fn cap_bytes_for_mib(mib: u32) -> u64 {
    u64::from(super::super::settings_service::sanitize_artwork_cache_cap_mib(mib))
        .saturating_mul(1024 * 1024)
}

const MIN_EVICTION_AGE: Duration = Duration::from_hours(24);

#[must_use]
pub(crate) fn cache_dir() -> PathBuf {
    static CACHE_DIR: OnceLock<PathBuf> = OnceLock::new();
    CACHE_DIR
        .get_or_init(|| {
            resolve_cache_dir(
                env::var_os("XDG_CACHE_HOME").map(PathBuf::from),
                env::var_os("HOME").map(PathBuf::from),
                &env::temp_dir(),
            )
        })
        .clone()
}

fn resolve_cache_dir(
    xdg_cache_home: Option<PathBuf>,
    home: Option<PathBuf>,
    fallback_temp: &Path,
) -> PathBuf {
    if let Some(cache_home) = xdg_cache_home {
        if cache_home.is_absolute() {
            return cache_home.join("playr").join("artwork");
        }
        debug!(
            path = %cache_home.display(),
            "artwork: relative XDG_CACHE_HOME ignored"
        );
    }
    if let Some(home) = home
        && !home.as_os_str().is_empty()
    {
        return home
            .join(".local")
            .join("cache")
            .join("playr")
            .join("artwork");
    }
    fallback_temp.join("playr").join("artwork")
}

fn extension_for(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last_segment = path.rsplit('/').next().unwrap_or(path);
    let extension = last_segment.rsplit('.').next().unwrap_or("");
    if !last_segment.contains('.') {
        return "jpg";
    }
    match extension.to_ascii_lowercase().as_str() {
        "png" => "png",
        "webp" => "webp",
        _ => "jpg",
    }
}

#[must_use]
pub(crate) fn local_path_for(url: &str) -> PathBuf {
    let file_name = format!("{}.{}", sha256_hex(url.as_bytes()), extension_for(url));
    cache_dir().join(file_name)
}

#[must_use]
pub(crate) fn cached(url: &str) -> Option<PathBuf> {
    let path = local_path_for(url);
    match fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() && metadata.len() > 0 => Some(path),
        Ok(_) => None,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            debug!(path = %path.display(), %error, "artwork: cached file not statable");
            None
        }
    }
}

pub(crate) fn fetch(ctx: &ProfileContext, url: &str) -> Option<PathBuf> {
    fetch_with_cancel(ctx, url, &|| false)
}

pub(crate) fn fetch_with_cancel(
    ctx: &ProfileContext,
    url: &str,
    cancelled: &dyn Fn() -> bool,
) -> Option<PathBuf> {
    if cancelled() {
        return None;
    }
    if url.trim().is_empty() {
        debug!("artwork: refusing to fetch an empty URL");
        return None;
    }
    #[cfg(feature = "vistora-tests")]
    if test_fetch_hook() || cancelled() {
        return None;
    }
    if let Some(path) = cached(url) {
        return (!cancelled()).then_some(path);
    }
    if cancelled() {
        return None;
    }
    if !can_fetch(url) {
        debug!(url, "artwork: refusing to fetch URL rejected by SSRF guard");
        return None;
    }
    if moderation_blocks(url) {
        return None;
    }
    if cancelled() {
        return None;
    }
    sweep_cache_once_per_process(ctx);
    if cancelled() {
        return None;
    }
    let bytes = download(url)?;
    if cancelled() {
        return None;
    }
    if bytes.is_empty() {
        debug!(url, "artwork: download was empty");
        return None;
    }
    let path = local_path_for(url);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(error) = fs::create_dir_all(parent)
    {
        debug!(path = %parent.display(), %error, "artwork: cache dir not creatable");
        return None;
    }
    if let Err(error) = atomic_write_unique(&path, &bytes, FileMode::User) {
        debug!(path = %path.display(), %error, "artwork: cache write failed");
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests;
