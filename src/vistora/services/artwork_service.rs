//! Artwork disk cache: remote poster/backdrop images under a stable,
//! content-of-URL filename.
//!
//! Files live in [`cache_dir`] named by the SHA-256 hex of the source URL
//! plus an extension taken from the URL path, so a given URL always maps
//! to the same path and two different URLs never collide. Downloads are
//! atomic: bytes land in a sibling temp file and are renamed over the
//! final name (mirroring `history::save`), so a reader never sees a
//! half-written image.
//!
//! [`fetch`] / [`poster_path`] do blocking network + filesystem work —
//! call them from a background executor.
//!
//! Moderation: when an image-moderation endpoint is configured via
//! the environment (see `crate::moderation_provider`), remote poster
//! URLs are judged before a path is returned; an NSFW or uncertain
//! verdict drops the poster (the cached file is removed and `None`
//! returned, so the UI renders its placeholder like any other fetch
//! failure). Unconfigured, the moderation layer is absent and this
//! module behaves exactly as before. Local file paths are never
//! judged — the user's own disk is trusted input.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tracing::debug;

use crate::moderation_provider::{default_moderator, is_http_url, ImageVerdict};
use crate::tools::sha256_hex;

/// Descriptive User-Agent for artwork downloads. Wikimedia (upload/
/// thumb hosts) rate-limits generic browser UAs with HTTP 429 but
/// accepts an identifying UA per its robot policy; TMDB's CDN accepts
/// any UA, so use the descriptive one for every artwork host.
const ARTWORK_USER_AGENT: &str = "Vistora/1.9.0 (https://github.com/SupremeGard/playr)";

/// Largest artwork download accepted, in bytes. Posters/backdrops from
/// TMDB's sized image CDN are far below this; anything bigger is not
/// artwork we can use.
const MAX_ARTWORK_BYTES: u64 = 25 * 1024 * 1024;

/// Artwork cache directory for this process: `$XDG_CACHE_HOME/playr/artwork`
/// when `XDG_CACHE_HOME` is set, absolute, and non-empty; otherwise
/// `$HOME/.local/cache/playr/artwork`; otherwise
/// `<temp_dir>/playr/artwork` (mirrors the `history::history_path`
/// fallback style). Per the XDG spec a relative `XDG_CACHE_HOME` is
/// invalid and ignored.
#[must_use]
pub fn cache_dir() -> PathBuf {
    resolve_cache_dir(
        env::var_os("XDG_CACHE_HOME").map(PathBuf::from),
        env::var_os("HOME").map(PathBuf::from),
        &env::temp_dir(),
    )
}

/// Pure cache-directory resolution behind [`cache_dir`], split out so the
/// fallback order is testable without mutating the environment.
fn resolve_cache_dir(
    xdg_cache_home: Option<PathBuf>,
    home: Option<PathBuf>,
    fallback_temp: &Path,
) -> PathBuf {
    if let Some(cache_home) = xdg_cache_home {
        // Per the XDG spec a relative value is invalid and ignored.
        if cache_home.is_absolute() {
            return cache_home.join("playr").join("artwork");
        }
        debug!(
            path = %cache_home.display(),
            "artwork: relative XDG_CACHE_HOME ignored"
        );
    }
    if let Some(home) = home {
        if !home.as_os_str().is_empty() {
            return home
                .join(".local")
                .join("cache")
                .join("playr")
                .join("artwork");
        }
    }
    fallback_temp.join("playr").join("artwork")
}

/// Image extension for `url`: `jpg` / `png` / `webp` (lowercased, `jpeg`
/// normalised to `jpg`) from the last path segment, ignoring any query
/// string or fragment. Anything else — including no extension — is `jpg`.
fn extension_for(url: &str) -> &'static str {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last_segment = path.rsplit('/').next().unwrap_or(path);
    let extension = last_segment.rsplit('.').next().unwrap_or("");
    // A segment with no dot yields the whole segment here; only exact
    // whitelisted extensions survive the match below.
    if !last_segment.contains('.') {
        return "jpg";
    }
    match extension.to_ascii_lowercase().as_str() {
        "png" => "png",
        "webp" => "webp",
        _ => "jpg",
    }
}

/// The cache path for `url`: [`cache_dir`] joined with
/// `sha256_hex(url)` and the URL's image extension.
///
/// Pure apart from reading the environment for [`cache_dir`]; calling it
/// twice with the same URL always yields the same path, and it never
/// touches the filesystem.
#[must_use]
pub fn local_path_for(url: &str) -> PathBuf {
    let file_name = format!("{}.{}", sha256_hex(url.as_bytes()), extension_for(url));
    cache_dir().join(file_name)
}

/// The cached file for `url` when one exists and is non-empty; `None`
/// otherwise (missing, unreadable, or a zero-byte leftover).
#[must_use]
pub fn cached(url: &str) -> Option<PathBuf> {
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

/// Download `url` into the cache (or reuse the cached copy) and return
/// its local path. `None` on any failure: empty URL, transport/HTTP
/// error, empty or oversized body, a filesystem error, or a blocking
/// image-moderation verdict (see [`moderation_blocks`]).
///
/// Blocking network + filesystem work — call from a background executor.
/// The bytes are written to a sibling temp file and renamed over the
/// final path, so a crash mid-write cannot leave a partial image behind.
/// When moderation is configured it adds one endpoint request per
/// unique URL per process (verdicts are cached); the cached file is
/// removed when a poster is blocked, so the next lookup re-downloads
/// and is blocked again by the cached verdict without new HTTP.
pub fn fetch(url: &str) -> Option<PathBuf> {
    if url.trim().is_empty() {
        debug!("artwork: refusing to fetch an empty URL");
        return None;
    }
    let path = if let Some(path) = cached(url) {
        path
    } else {
        let bytes = download(url)?;
        if bytes.is_empty() {
            debug!(url, "artwork: download was empty");
            return None;
        }
        let path = local_path_for(url);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(error) = fs::create_dir_all(parent) {
                    debug!(path = %parent.display(), %error, "artwork: cache dir not creatable");
                    return None;
                }
            }
        }
        let temp_path = sibling_temp_path(&path);
        if let Err(error) = fs::write(&temp_path, &bytes) {
            debug!(path = %temp_path.display(), %error, "artwork: temp write failed");
            remove_quietly(&temp_path);
            return None;
        }
        if let Err(error) = fs::rename(&temp_path, &path) {
            debug!(path = %temp_path.display(), %error, "artwork: rename into cache failed");
            remove_quietly(&temp_path);
            return None;
        }
        path
    };
    if moderation_blocks(url) {
        remove_quietly(&path);
        return None;
    }
    Some(path)
}

/// Whether image moderation blocks the poster at `url`: the default
/// moderator is configured, `url` is a remote HTTP(S) URL (local
/// sidecar paths are trusted input and skipped), and its verdict is
/// NSFW or uncertain (fail-closed). An unconfigured moderator (layer
/// absent) and a `Safe` verdict never block.
fn moderation_blocks(url: &str) -> bool {
    let moderator = default_moderator();
    if !moderator.is_configured() || !is_http_url(url) {
        return false;
    }
    match moderator.verdict_for_url(url) {
        ImageVerdict::Safe | ImageVerdict::NotConfigured => false,
        verdict => {
            debug!(url, ?verdict, "artwork: poster blocked by image moderation");
            true
        }
    }
}

/// Convenience alias for [`fetch`] for poster/backdrop URLs: the cached
/// path if present, otherwise a fresh download. Same blocking contract
/// as [`fetch`] — call from a background executor.
pub fn poster_path(url: &str) -> Option<PathBuf> {
    fetch(url)
}

/// GET `url` as bytes with ureq (30 s global timeout, shared browser user
/// agent, [`MAX_ARTWORK_BYTES`] cap — the `search::get_text` /
/// `tools::download_bytes` shape). Any failure is `None`.
fn download(url: &str) -> Option<Vec<u8>> {
    let agent = ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .build(),
    );
    let mut response = match agent
        .get(url)
        .header("User-Agent", ARTWORK_USER_AGENT)
        .call()
    {
        Ok(response) => response,
        Err(error) => {
            debug!(%error, url, "artwork: download failed");
            return None;
        }
    };
    match response
        .body_mut()
        .with_config()
        .limit(MAX_ARTWORK_BYTES)
        .read_to_vec()
    {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            debug!(%error, url, "artwork: reading body failed");
            None
        }
    }
}

/// Process-wide sequence for temp artwork writes: every fetch claims the
/// next value, so two concurrent fetches of the same URL in one process
/// never share a temp path (the pid alone would alias them).
static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Pure temp-name construction behind [`sibling_temp_path`]: sibling of
/// `path` named `<final>.<pid>.<seq>.tmp`. Deterministic for given
/// `(pid, seq)` so the naming scheme is unit-testable without the counter.
fn temp_path_for(path: &Path, pid: u32, seq: usize) -> PathBuf {
    let file_name = path.file_name().map_or_else(
        || "artwork".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    path.with_file_name(format!("{file_name}.{pid}.{seq}.tmp"))
}

/// Sibling temp path for atomic writes (mirrors `history::save`), unique
/// per fetch within this process via [`TEMP_COUNTER`]. `fetch` removes
/// this path on every failure after it is created, and a successful
/// rename consumes it, so unique names do not leak on early returns.
fn sibling_temp_path(path: &Path) -> PathBuf {
    // Relaxed suffices: uniqueness only needs the fetch_add claim to be
    // atomic, with no other memory ordering to publish.
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    temp_path_for(path, std::process::id(), seq)
}

fn remove_quietly(path: &Path) {
    if let Err(error) = fs::remove_file(path) {
        debug!(path = %path.display(), %error, "artwork: could not remove temporary file");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_name(path: &Path) -> String {
        path.file_name()
            .expect("cache path has a file name")
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn local_path_for_is_stable_and_url_keyed() {
        let url = "https://image.tmdb.org/t/p/w500/abc.jpg";
        let first = local_path_for(url);
        let second = local_path_for(url);
        assert_eq!(first, second, "same URL must map to the same path");

        let other = local_path_for("https://image.tmdb.org/t/p/w500/other.jpg");
        assert_ne!(first, other, "different URLs must not collide");

        // SHA-256 hex stem: 64 lowercase hex chars.
        let stem = file_name(&first).trim_end_matches(".jpg").to_string();
        assert_eq!(stem.len(), 64);
        assert!(stem
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase()));

        // Parent is the playr/artwork cache dir.
        let parent = first.parent().expect("cache path has a parent");
        assert_eq!(
            parent.file_name().expect("parent name").to_string_lossy(),
            "artwork"
        );
        assert_eq!(
            parent
                .parent()
                .expect("grandparent")
                .file_name()
                .expect("grandparent name")
                .to_string_lossy(),
            "playr"
        );
    }

    #[test]
    fn extension_handling() {
        let cases = [
            ("https://img.example.com/p/poster.jpg", "jpg"),
            ("https://img.example.com/p/poster.JPG", "jpg"),
            ("https://img.example.com/p/poster.jpeg", "jpg"),
            ("https://img.example.com/p/poster.png", "png"),
            ("https://img.example.com/p/poster.PNG", "png"),
            ("https://img.example.com/p/poster.webp", "webp"),
            // Query strings / fragments must not leak into the extension.
            ("https://img.example.com/p/poster.png?w=500", "png"),
            ("https://img.example.com/p/poster.webp#frag", "webp"),
            // Unknown or missing extensions default to jpg — including a
            // dot that only appears in the host name.
            ("https://img.example.com/p/poster.gif", "jpg"),
            ("https://img.example.com/p/poster", "jpg"),
            ("https://img.example.com/poster", "jpg"),
            ("https://img.example.com/", "jpg"),
            ("", "jpg"),
        ];
        for (url, expected) in cases {
            let name = file_name(&local_path_for(url));
            assert!(
                name.ends_with(&format!(".{expected}")),
                "{url} -> {name}, expected .{expected}"
            );
        }
    }

    #[test]
    fn resolve_cache_dir_precedence() {
        let fallback = PathBuf::from("fallback-temp");
        let home = Some(PathBuf::from("home-dir"));

        // Absolute XDG_CACHE_HOME wins.
        let xdg = std::env::temp_dir().join("xdg-cache");
        let resolved = resolve_cache_dir(Some(xdg.clone()), home.clone(), &fallback);
        assert_eq!(resolved, xdg.join("playr").join("artwork"));

        // Relative XDG_CACHE_HOME is ignored -> HOME/.local/cache.
        let resolved = resolve_cache_dir(
            Some(PathBuf::from("relative-cache")),
            home.clone(),
            &fallback,
        );
        let expected = PathBuf::from("home-dir")
            .join(".local")
            .join("cache")
            .join("playr")
            .join("artwork");
        assert_eq!(resolved, expected);

        // No XDG and no usable HOME -> temp fallback.
        let resolved = resolve_cache_dir(None, Some(PathBuf::new()), &fallback);
        assert_eq!(resolved, fallback.join("playr").join("artwork"));
        let resolved = resolve_cache_dir(None, None, &fallback);
        assert_eq!(resolved, fallback.join("playr").join("artwork"));
    }

    #[test]
    fn sibling_temp_paths_differ_for_same_final_path() {
        // Two concurrent fetches of the same URL in one process must not
        // share a temp path: they would write the same .tmp file and the
        // loser's bytes could be renamed over the winner's final file.
        let path = local_path_for("https://img.example.com/p/poster.jpg");
        let first = sibling_temp_path(&path);
        let second = sibling_temp_path(&path);
        assert_ne!(first, second, "successive temp paths must differ");
        // Both are siblings of the final path and keep the .tmp suffix.
        assert_eq!(first.parent(), path.parent());
        assert_eq!(second.parent(), path.parent());
        assert!(first.extension().is_some_and(|ext| ext == "tmp"));
        assert!(second.extension().is_some_and(|ext| ext == "tmp"));
        // Naming scheme: <final>.<pid>.<counter>.tmp
        let pid = std::process::id().to_string();
        assert!(file_name(&first).contains(&format!(".{pid}.")));
        assert!(file_name(&second).contains(&format!(".{pid}.")));
    }

    #[test]
    fn temp_path_for_is_deterministic_and_seq_keyed() {
        let path = PathBuf::from("/cache/playr/artwork/abc.jpg");
        let first = temp_path_for(&path, 4242, 7);
        assert_eq!(first, temp_path_for(&path, 4242, 7));
        assert_eq!(file_name(&first), "abc.jpg.4242.7.tmp");
        assert_eq!(first.parent(), path.parent());
        // A different seq (or pid) must yield a different temp path.
        assert_ne!(first, temp_path_for(&path, 4242, 8));
        assert_ne!(first, temp_path_for(&path, 4243, 7));
    }

    #[test]
    fn sibling_temp_paths_unique_across_rapid_successive_calls() {
        let path = local_path_for("https://img.example.com/p/poster.jpg");
        let parse_seq = |p: &Path| -> usize {
            let name = file_name(p);
            let stem = name.strip_suffix(".tmp").expect("temp suffix");
            stem.rsplit('.')
                .next()
                .expect("counter component")
                .parse()
                .expect("counter is numeric")
        };
        let mut previous: Option<usize> = None;
        let mut seen = std::collections::HashSet::new();
        for _ in 0..100 {
            let temp = sibling_temp_path(&path);
            assert!(seen.insert(temp.clone()), "temp path reused: {temp:?}");
            let seq = parse_seq(&temp);
            if let Some(prev) = previous {
                assert!(seq > prev, "counter must be monotonic: {prev} -> {seq}");
            }
            previous = Some(seq);
        }
        assert_eq!(seen.len(), 100);
    }

    #[test]
    fn cached_misses_for_never_fetched_url() {
        // A URL no test ever downloads: fetch is never called here, so the
        // cache file cannot exist and cached() must be None (no network).
        let url = "https://img.example.com/artwork-service-test/never-fetched.jpg";
        assert_eq!(cached(url), None);
    }
}
