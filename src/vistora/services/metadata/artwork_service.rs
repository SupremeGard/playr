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
//! The cache is bounded: on the first cache miss per process, [`fetch`]
//! sweeps the directory once and evicts oldest-first until the total is
//! at most the configured cap (Settings → Storage, default
//! `CAP_BYTES` = 512 MiB; read from the persisted settings at sweep
//! time on the calling background thread), never touching files younger
//! than `MIN_EVICTION_AGE` (24 h) — see the constants. Sweeping only on a
//! miss (the only path that grows the cache) and only once per process
//! keeps the cost to one directory scan per run, and since every caller
//! already runs [`fetch`] on a background executor, that scan never
//! touches the UI thread.
//!
//! Moderation and SSRF guard (issue #13): before any bytes are
//! downloaded, a cache-miss URL must pass the SSRF guard
//! (`moderation_provider::url_is_fetchable`, via `can_fetch`) —
//! loopback / private / link-local / alternate-encoding hosts are
//! refused with `None` exactly like any other fetch failure. The
//! guard is the floor and applies whether or not moderation is
//! configured. When an image-moderation endpoint is configured via
//! the environment (see `crate::moderation_provider`), the URL is
//! then judged *before* downloading or caching anything (the
//! endpoint contract is URL-based, so the verdict needs no bytes);
//! an NSFW or uncertain verdict drops the poster with nothing
//! written to disk. Unconfigured, the moderation layer is absent —
//! by design — and the download proceeds under the SSRF guard
//! alone. Redirects are followed manually (see `download`) so
//! every hop is re-checked against the same guard; DNS rebinding
//! to a private address from a public hostname remains a residual
//! risk, as documented in `crate::moderation_provider`. Cached
//! files were guard- and verdict-checked when written, so cache
//! hits are returned without re-judging or re-downloading. Local
//! file paths are never judged — the user's own disk is trusted
//! input.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use tracing::debug;

use super::super::ProfileContext;

use crate::moderation_provider::{ImageVerdict, default_moderator, is_http_url, url_is_fetchable};
use crate::search::shared_agent;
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

/// Redirect hops followed per download in [`download`]'s manual
/// redirect loop. Matches the ureq agent default (10) that the
/// shared agent previously applied transparently, so legitimate
/// CDN redirect chains behave as before — except every hop is now
/// re-checked against the SSRF guard before it is requested.
const MAX_REDIRECTS: u32 = 10;

/// Default hard cap on the total artwork cache size, in bytes:
/// 512 MiB (issue #10). Since issue #68 the effective cap is the
/// persisted `artwork_cache_cap_mib` setting (defaulting to this),
/// converted by [`cap_bytes_for_mib`] and read at sweep time.
///
/// Posters/backdrops from the sized image CDNs are typically
/// 100–500 KB each, so 512 MiB holds roughly a thousand to several
/// thousand images — generous headroom for an active library, while
/// still bounding a cache that would otherwise grow monotonically for
/// years.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "the default-cap value; the effective cap is read from settings at sweep time (issue #68)"
    )
)]
const CAP_BYTES: u64 = 512 * 1024 * 1024;

/// Artwork-cache cap in bytes for a settings value in MiB (issue
/// #68): the value is sanitized to the accepted range first, then
/// scaled (saturating). Pure.
#[must_use]
pub(crate) fn cap_bytes_for_mib(mib: u32) -> u64 {
    u64::from(super::super::settings_service::sanitize_artwork_cache_cap_mib(mib))
        .saturating_mul(1024 * 1024)
}

/// Age floor for eviction: files modified within this window are never
/// evicted, even when the cache is over [`CAP_BYTES`]. The UI holds
/// paths to recently fetched posters, so evicting a fresh file would
/// force a redundant re-download (and a visible placeholder flicker)
/// for artwork being displayed right now. The cache may therefore sit
/// modestly over cap until files age past the floor; the next process
/// run's sweep then brings it back under.
const MIN_EVICTION_AGE: Duration = Duration::from_hours(24);

/// Artwork cache directory for this process: `$XDG_CACHE_HOME/playr/artwork`
/// when `XDG_CACHE_HOME` is set, absolute, and non-empty; otherwise
/// `$HOME/.local/cache/playr/artwork`; otherwise
/// `<temp_dir>/playr/artwork` (mirrors the `history::history_path`
/// fallback style). Per the XDG spec a relative `XDG_CACHE_HOME` is
/// invalid and ignored.
///
/// Resolved once per process on first use and immutable thereafter
/// (issue #85): this runs on render and background paths alike, so a
/// per-call env read could flip the cache mid-session if the vars
/// were mutated concurrently.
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
pub(crate) fn local_path_for(url: &str) -> PathBuf {
    let file_name = format!("{}.{}", sha256_hex(url.as_bytes()), extension_for(url));
    cache_dir().join(file_name)
}

/// The cached file for `url` when one exists and is non-empty; `None`
/// otherwise (missing, unreadable, or a zero-byte leftover). `None` is
/// the normal cache-miss answer — the caller's cue to [`fetch`] — not
/// a failure to report (see [`fetch`]'s `Option` audit).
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

/// Download `url` into the cache (or reuse the cached copy) and return
/// its local path. `None` on any failure: empty URL, a URL refused by
/// the SSRF guard (see `can_fetch`), a blocking image-moderation
/// verdict (see `moderation_blocks`), transport/HTTP error, empty or
/// oversized body, or a filesystem error — every failure renders the
/// UI placeholder, with no error surface change.
///
/// Blocking network + filesystem work — call from a background executor.
/// The bytes are written to a sibling temp file and renamed over the
/// final path, so a crash mid-write cannot leave a partial image behind.
///
/// Order on a cache miss (issue #13): SSRF guard first, then — when a
/// moderator is configured — the verdict, and only then the download;
/// bytes are never fetched or cached for a URL that is refused or
/// blocked. When moderation is configured it adds one endpoint
/// request per unique URL per process (verdicts are cached in the
/// moderation layer). A cache hit was guard- and verdict-checked when
/// it was written and is returned as-is, without re-judging the URL
/// or re-downloading.
///
/// `Option` is deliberate here (issue #86 audit): absence is the
/// normal case — a title may have no artwork URL, the cache may miss,
/// the device may be offline, or the SSRF/moderation guard may refuse
/// the URL — and every caller treats all of those alike (render the
/// placeholder). No caller can act differently on a typed cause
/// without new UI, so each failure branch logs at `debug!` instead of
/// surfacing an error; failures are degraded, never silent.
pub(crate) fn fetch(ctx: &ProfileContext, url: &str) -> Option<PathBuf> {
    if url.trim().is_empty() {
        debug!("artwork: refusing to fetch an empty URL");
        return None;
    }
    if let Some(path) = cached(url) {
        return Some(path);
    }
    // SSRF guard (issue #13): refuse before any GET is issued — and
    // before the moderator is consulted — whether or not a moderator
    // is configured. This is the floor the unconfigured path relies on.
    if !can_fetch(url) {
        debug!(url, "artwork: refusing to fetch URL rejected by SSRF guard");
        return None;
    }
    // Verdict-before-cache (issue #13): the moderator contract is
    // URL-based, so judge now; only a passing verdict downloads bytes.
    if moderation_blocks(url) {
        return None;
    }
    // First cache miss per process: bound the cache (see module
    // docs). A miss is the only path that grows the cache, and
    // `fetch` already runs on a background executor for every
    // caller, so this one-time synchronous scan stays off the UI.
    sweep_cache_once_per_process(ctx);
    let bytes = download(url)?;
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
    Some(path)
}

/// SSRF-guard seam for the artwork download path (issue #13): whether
/// `url` may be fetched at all, per the shared literal predicate in
/// `crate::moderation_provider`. A pure wrapper so the guard decision
/// is unit-testable without the network, the filesystem, or the
/// environment. Fail-closed: anything the predicate refuses —
/// non-HTTP(S) schemes, `localhost` / single-label / `*.local`
/// hosts, private/loopback/link-local IP literals (including
/// IPv4-mapped IPv6), alternate IP encodings — is refused here too.
fn can_fetch(url: &str) -> bool {
    url_is_fetchable(url)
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

/// GET `url` as bytes with ureq (30 s global timeout via the shared
/// agent, descriptive user agent, [`MAX_ARTWORK_BYTES`] cap — the
/// `search::get_text` shape). Any failure is `None`.
///
/// Redirects (issue #13): a fetchable URL redirecting to e.g.
/// `169.254.169.254` would defeat a check of the initial URL alone,
/// and ureq's transparent redirect following (up to 10, via the
/// shared agent) cannot be intercepted per hop — middleware wraps
/// the whole exchange, and the redirect history is only visible
/// after the guarded request was already issued. So each request
/// here sets a per-request `max_redirects(0)` (the request-level
/// config still inherits the shared agent's 30 s timeout and
/// status-as-error defaults) and this loop follows 3xx responses
/// manually, re-validating every resolved `Location` with
/// [`can_fetch`] before requesting it, up to [`MAX_REDIRECTS`] hops
/// — the same budget ureq applied before. A 3xx without a usable
/// `Location` (304 included) is treated as the final response,
/// mirroring ureq-proto's own redirect predicate. Residual risk,
/// unchanged and documented in `crate::moderation_provider`: a
/// *public hostname* resolving (DNS rebinding, poisoned resolver)
/// to a private address passes the literal check — no DNS
/// resolution is available to this predicate.
fn download(url: &str) -> Option<Vec<u8>> {
    let mut current = url.to_string();
    for hop in 0..=MAX_REDIRECTS {
        if !can_fetch(&current) {
            debug!(url = %current, "artwork: refusing to request URL rejected by SSRF guard");
            return None;
        }
        let mut response = match shared_agent()
            .get(&current)
            .config()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .header("User-Agent", ARTWORK_USER_AGENT)
            .call()
        {
            Ok(response) => response,
            Err(error) => {
                debug!(%error, url = %current, "artwork: download failed");
                return None;
            }
        };
        let status = response.status();
        // Mirror ureq-proto: a redirection other than 304 with a
        // Location header is a redirect to follow; anything else is
        // the final response.
        if status.is_redirection()
            && status.as_u16() != 304
            && let Some(location) = response.headers().get(ureq::http::header::LOCATION)
        {
            let location = match location.to_str() {
                Ok(location) => location.to_string(),
                Err(error) => {
                    debug!(%error, url = %current, "artwork: redirect Location is not valid text");
                    return None;
                }
            };
            if hop == MAX_REDIRECTS {
                debug!(url = %current, "artwork: too many redirects");
                return None;
            }
            drop(response);
            let Some(next) = resolve_redirect(&current, &location) else {
                debug!(url = %current, location, "artwork: redirect Location not resolvable");
                return None;
            };
            current = next;
            continue;
        }
        return match response
            .body_mut()
            .with_config()
            .limit(MAX_ARTWORK_BYTES)
            .read_to_vec()
        {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                debug!(%error, url = %current, "artwork: reading body failed");
                None
            }
        };
    }
    None
}

/// Resolve a redirect `Location` against the URL that produced it
/// (RFC 9112 §15.4 / RFC 3986 §5.2, simplified to the absolute-URI
/// shapes a CDN emits): an absolute URI is used as-is, a
/// scheme-relative `//host/…` inherits the current scheme, an
/// absolute-path `/…` keeps scheme + authority, a query-only
/// `?…` keeps the current path, and any other relative reference
/// merges against the current path's directory with dot segments
/// normalised. Empty and fragment-only references yield `None`
/// (fail-closed: there is no new resource to fetch). The result is
/// *not* trusted — callers must still pass it through [`can_fetch`]
/// before requesting it.
fn resolve_redirect(current: &str, location: &str) -> Option<String> {
    let location = location.trim();
    if location.is_empty() || location.starts_with('#') {
        return None;
    }
    if location.contains("://") {
        return Some(location.to_string());
    }
    let (scheme, rest) = current.trim().split_once("://")?;
    if scheme.is_empty() {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() {
        return None;
    }
    if let Some(after_slashes) = location.strip_prefix("//") {
        if after_slashes.is_empty() {
            return None;
        }
        return Some(format!("{scheme}://{after_slashes}"));
    }
    let origin = format!("{scheme}://{authority}");
    if let Some(query) = location.strip_prefix('?') {
        let path = rest[authority_end..].split(['?', '#']).next().unwrap_or("");
        let path = if path.is_empty() { "/" } else { path };
        return Some(format!("{origin}{path}?{query}"));
    }
    let (location_path, suffix) = location
        .find(['?', '#'])
        .map_or((location, ""), |index| location.split_at(index));
    let merged = if location_path.starts_with('/') {
        location_path.to_string()
    } else {
        let current_path = rest[authority_end..].split(['?', '#']).next().unwrap_or("");
        let directory = current_path
            .rfind('/')
            .map_or("/", |index| &current_path[..=index]);
        format!("{directory}{location_path}")
    };
    Some(format!("{origin}{}{suffix}", normalize_path(&merged)))
}

/// Remove `.` / `..` segments from an absolute path (RFC 3986
/// §5.2.4), never climbing above the root. A trailing empty, `.`,
/// or `..` segment keeps a trailing slash.
fn normalize_path(path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    let mut trailing_slash = false;
    for segment in path.split('/') {
        match segment {
            "" | "." => trailing_slash = true,
            ".." => {
                segments.pop();
                trailing_slash = true;
            }
            segment => {
                segments.push(segment);
                trailing_slash = false;
            }
        }
    }
    let mut normalized = format!("/{}", segments.join("/"));
    if trailing_slash && !normalized.ends_with('/') {
        normalized.push('/');
    }
    normalized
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

/// Whether `name` is one of this module's own cache files: a 64-char
/// lowercase hex SHA-256 stem (see [`local_path_for`]) plus a
/// whitelisted image extension. The cache directory is ours alone, but
/// the sweep must never count or delete a foreign file that happens to
/// land there — nor a sibling `<final>.<pid>.<seq>.tmp` write in flight.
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

/// List the cache's own files in `dir` as `(path, len, modified)`
/// triples. Only regular files with our naming pattern (see
/// [`is_artwork_cache_file_name`]) are listed: directories are skipped
/// and symlinks are never followed (`DirEntry::file_type` does not
/// traverse them, and a symlink reports as neither file nor dir here).
/// A missing/unreadable directory or a vanished entry yields fewer (or
/// no) results — the sweep is best-effort and must never fail `fetch`.
fn cache_files(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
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

/// Pure eviction choice: given the cache inventory, the byte cap, and
/// "now", return the paths to delete — oldest first, stopping as soon
/// as the remainder fits under the cap. Files newer than
/// [`MIN_EVICTION_AGE`] are never chosen, even if the cache stays over
/// cap without them. Ties on mtime break by path so the result is
/// deterministic for a given inventory.
fn eviction_candidates(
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

/// Sweep `dir` down to `cap_bytes` as of `now`: list the cache, pick
/// [`eviction_candidates`], delete them oldest-first. Best-effort —
/// every failure is a `debug!` log and the sweep carries on, so a
/// racing cleanup or a locked file can never fail a fetch.
fn sweep_cache_at(dir: &Path, cap_bytes: u64, now: SystemTime) {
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

/// Process-wide once-flag for the cache sweep. `get_or_init` also
/// serialises concurrent first-miss callers: the loser waits for the
/// winner's sweep instead of scanning the directory a second time.
static CACHE_SWEEP_DONE: OnceLock<()> = OnceLock::new();

/// Run the bounded-cache sweep (the configured cap against
/// [`cache_dir`]) at most once per process, synchronously, on the
/// calling thread — which is a background executor thread for every
/// `fetch` caller (see the module docs), never the UI thread.
///
/// The cap is read from the persisted settings at sweep time
/// (issue #68): [`fetch`] callers are numerous background closures,
/// none of which owns the settings value, so threading it through
/// every call site is impractical — reading the sanitized persisted
/// setting once per process on this background thread is the
/// explicit data flow (no mutable global; the `OnceLock` only
/// bounds how often the file is read). A changed cap applies from
/// the next process's first sweep.
///
/// Issue #85 S6: the settings are read through `ctx` (the first
/// fetch's ctx wins for the process — the boot ctx is
/// process-stable and a profile switch restarts the app, so the
/// once-per-process cap read stays correct).
fn sweep_cache_once_per_process(ctx: &ProfileContext) {
    CACHE_SWEEP_DONE.get_or_init(|| {
        let cap_mib = super::super::settings_service::load(ctx).artwork_cache_cap_mib;
        sweep_cache_at(&cache_dir(), cap_bytes_for_mib(cap_mib), SystemTime::now());
    });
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
        assert!(
            stem.chars()
                .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
        );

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

    // --- Bounded cache (issue #10) -------------------------------------

    fn fixed_now() -> std::time::SystemTime {
        std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)
    }

    fn cache_entry(
        name: &str,
        len: u64,
        modified: std::time::SystemTime,
    ) -> (PathBuf, u64, std::time::SystemTime) {
        (PathBuf::from(name), len, modified)
    }

    #[test]
    fn cap_bytes_for_mib_sanitizes_and_scales() {
        // Issue #68: the injected-cap parameter of sweep_cache_at is
        // fed from the settings MiB value through this conversion.
        assert_eq!(cap_bytes_for_mib(512), CAP_BYTES);
        assert_eq!(cap_bytes_for_mib(0), 16 * 1024 * 1024);
        assert_eq!(cap_bytes_for_mib(999_999), 8192 * 1024 * 1024);
        assert_eq!(cap_bytes_for_mib(1024), 1024 * 1024 * 1024);
    }

    #[test]
    fn cache_cap_and_age_floor_constants_match_issue() {
        assert_eq!(CAP_BYTES, 512 * 1024 * 1024);
        assert_eq!(MIN_EVICTION_AGE, std::time::Duration::from_hours(24));
    }

    #[test]
    fn eviction_candidates_none_at_or_under_cap() {
        let now = fixed_now();
        let old = now - std::time::Duration::from_hours(48);
        let files = vec![
            cache_entry("a.jpg", 100, old),
            cache_entry("b.jpg", 100, old),
        ];
        // Exact-cap boundary: total == cap evicts nothing.
        assert_eq!(eviction_candidates(&files, 200, now), Vec::<PathBuf>::new());
        assert_eq!(eviction_candidates(&files, 201, now), Vec::<PathBuf>::new());
        assert_eq!(eviction_candidates(&[], 0, now), Vec::<PathBuf>::new());
    }

    #[test]
    fn eviction_candidates_oldest_first_until_fits() {
        let now = fixed_now();
        let oldest = cache_entry("oldest.jpg", 100, now - std::time::Duration::from_hours(72));
        let middle = cache_entry("middle.jpg", 100, now - std::time::Duration::from_hours(48));
        let newest_eligible =
            cache_entry("newest.jpg", 100, now - std::time::Duration::from_hours(25));
        // Deliberately shuffled: selection must sort by mtime, not input order.
        let files = vec![newest_eligible.clone(), oldest.clone(), middle.clone()];
        let path = |entry: &(PathBuf, u64, std::time::SystemTime)| entry.0.clone();
        assert_eq!(
            eviction_candidates(&files, 200, now),
            vec![path(&oldest)],
            "one notch over: only the oldest goes"
        );
        assert_eq!(eviction_candidates(&files, 299, now), vec![path(&oldest)]);
        assert_eq!(
            eviction_candidates(&files, 100, now),
            vec![path(&oldest), path(&middle)],
            "evict oldest-first until the remainder fits"
        );
        assert_eq!(
            eviction_candidates(&files, 0, now),
            vec![path(&oldest), path(&middle), path(&newest_eligible)]
        );
    }

    #[test]
    fn eviction_age_floor_protects_recent_even_when_over_cap() {
        let now = fixed_now();
        let day = std::time::Duration::from_hours(24);
        let old = cache_entry("old.jpg", 100, now - 2 * day);
        // Exactly 24h old is eligible ("newer than 24h" is protected).
        let exactly_a_day = cache_entry("exact.jpg", 100, now - day);
        let just_inside_floor = cache_entry(
            "recent.jpg",
            100,
            now - day + std::time::Duration::from_secs(1),
        );
        let recent = cache_entry("fresh.jpg", 100, now - std::time::Duration::from_secs(3600));
        let files = vec![
            recent.clone(),
            just_inside_floor.clone(),
            exactly_a_day.clone(),
            old.clone(),
        ];
        // Total 400, cap 50: even evicting every eligible file leaves the
        // cache over cap, but the protected recent files must survive.
        assert_eq!(
            eviction_candidates(&files, 50, now),
            vec![old.0.clone(), exactly_a_day.0.clone()]
        );
        // All-recent over-cap cache: nothing is evictable.
        let protected_only = vec![recent, just_inside_floor];
        assert_eq!(
            eviction_candidates(&protected_only, 10, now),
            Vec::<PathBuf>::new()
        );
    }

    #[test]
    fn sweep_evicts_old_artwork_and_spares_recent_and_foreign_entries() {
        use std::time::Duration;

        let dir = tempfile::tempdir().expect("tempdir");
        let now = std::time::SystemTime::now();
        let write_file = |name: &str, len: usize, modified: std::time::SystemTime| {
            let path = dir.path().join(name);
            fs::write(&path, vec![0xABu8; len]).expect("write cache file");
            let file = fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .expect("open cache file");
            file.set_times(std::fs::FileTimes::new().set_modified(modified))
                .expect("backdate cache file");
            path
        };
        let artwork_name = |ch: char| format!("{}.jpg", ch.to_string().repeat(64));

        let oldest = write_file(&artwork_name('a'), 100, now - Duration::from_hours(72));
        let middle = write_file(&artwork_name('b'), 100, now - Duration::from_hours(48));
        let surviving_old = write_file(&artwork_name('c'), 100, now - Duration::from_hours(25));
        let recent = write_file(&artwork_name('d'), 100, now - Duration::from_secs(3600));
        // Foreign entries the sweep must never count or remove: a
        // non-artwork file, a directory wearing an artwork name, and
        // (unix) a symlink wearing an artwork name.
        let foreign = write_file("notes.txt", 100, now - Duration::from_hours(96));
        let dir_entry = dir.path().join(artwork_name('f'));
        fs::create_dir(&dir_entry).expect("create dir entry");
        #[cfg(unix)]
        let link_entry = {
            let link = dir.path().join(artwork_name('e'));
            std::os::unix::fs::symlink(&recent, &link).expect("create symlink");
            link
        };

        // 400 bytes of artwork, cap 200: the two oldest go, the rest fit.
        sweep_cache_at(dir.path(), 200, now);

        assert!(!oldest.exists(), "oldest artwork evicted");
        assert!(!middle.exists(), "second-oldest artwork evicted");
        assert!(
            surviving_old.exists(),
            "third-oldest survives once under cap"
        );
        assert!(recent.exists(), "recent artwork survives (age floor)");
        assert!(foreign.exists(), "non-artwork file untouched");
        assert!(dir_entry.is_dir(), "directory untouched");
        #[cfg(unix)]
        assert!(
            link_entry
                .symlink_metadata()
                .expect("symlink metadata")
                .file_type()
                .is_symlink(),
            "symlink not followed or removed"
        );
        let remaining: u64 = cache_files(dir.path()).iter().map(|(_, len, _)| *len).sum();
        assert_eq!(remaining, 200, "artwork total back at cap");
    }

    // --- SSRF guard + verdict-before-cache (issue #13) ------------------

    #[test]
    fn can_fetch_matches_ssrf_guard_table() {
        let allowed = [
            "https://image.tmdb.org/t/p/w500/abc.jpg",
            "http://img.example.com/poster.jpg",
            "https://upload.wikimedia.org/wikipedia/en/thumb/poster.jpg",
            "http://8.8.8.8/poster.jpg",
            "https://[::ffff:808:808]/poster.jpg", // mapped public 8.8.8.8
        ];
        for url in allowed {
            assert!(can_fetch(url), "expected allowed: {url}");
        }
        let blocked = [
            "",
            "poster.jpg",
            "/home/user/poster.jpg",
            "ftp://img.example.com/poster.jpg",
            "file:///etc/passwd",
            "http://127.0.0.1/x.jpg",
            "http://127.1.2.3/poster.jpg",
            "http://10.0.0.5/poster.jpg",
            "http://172.16.0.1/poster.jpg",
            "http://192.168.1.1/poster.jpg",
            "http://169.254.169.254/latest/meta-data/",
            "http://0.0.0.0/poster.jpg",
            "https://localhost/poster.jpg",
            "https://foo.localhost/poster.jpg",
            "http://intranet/poster.jpg",
            "http://printer.local/poster.jpg",
            "https://[::1]/poster.jpg",
            "https://[fe80::1]/poster.jpg",
            "https://[fd00::1]/poster.jpg",
            "https://[::ffff:127.0.0.1]/poster.jpg",
            // Alternate IP encodings a resolver might interpret.
            "http://2130706433/poster.jpg",
            "http://0x7f000001/poster.jpg",
            "http://0x7f.0.0.1/poster.jpg",
            "http://0177.0.0.1/poster.jpg",
            "http://127.1/poster.jpg",
        ];
        for url in blocked {
            assert!(!can_fetch(url), "expected blocked: {url}");
        }
    }

    #[test]
    fn fetch_refuses_unfetchable_urls_without_cache_write() {
        // None of these may issue a GET or leave a cache file: the SSRF
        // guard runs before any network or disk write (unconfigured
        // moderator included — that is the floor). The URLs are unique
        // to this test so no earlier download can have cached them.
        let blocked = [
            "http://127.0.0.1/x.jpg",
            "http://169.254.169.254/latest/meta-data/issue13-ssrf-test",
            "http://192.168.1.1/issue13-ssrf-test.jpg",
            "http://10.0.0.5/issue13-ssrf-test.jpg",
            "https://[::1]/issue13-ssrf-test.jpg",
            "https://[::ffff:127.0.0.1]/issue13-ssrf-test.jpg",
            "http://2130706433/issue13-ssrf-test.jpg",
            "http://0x7f000001/issue13-ssrf-test.jpg",
            "http://0177.0.0.1/issue13-ssrf-test.jpg",
            "https://localhost/issue13-ssrf-test.jpg",
            "http://printer.local/issue13-ssrf-test.jpg",
        ];
        let ctx = ProfileContext::from_validated_slug(None);
        for url in blocked {
            assert_eq!(fetch(&ctx, url), None, "fetch must refuse: {url}");
            assert_eq!(cached(url), None, "no cache file may be written: {url}");
            assert!(
                !local_path_for(url).exists(),
                "cache path must not exist: {url}"
            );
        }
    }

    #[test]
    fn resolve_redirect_table_and_target_validation() {
        let cases = [
            // Absolute Location is used as-is.
            (
                "https://img.example.com/a/b/poster.jpg",
                "https://upload.wikimedia.org/x.jpg",
                Some("https://upload.wikimedia.org/x.jpg"),
            ),
            // Scheme-relative inherits the current scheme.
            (
                "http://img.example.com/a/b.jpg",
                "//cdn.example.com/x.jpg",
                Some("http://cdn.example.com/x.jpg"),
            ),
            // Absolute-path keeps scheme + authority.
            (
                "https://img.example.com/a/b.jpg?z=1",
                "/t/p/w500/x.jpg",
                Some("https://img.example.com/t/p/w500/x.jpg"),
            ),
            // Relative path merges against the current directory.
            (
                "https://img.example.com/a/b/poster.jpg",
                "next.jpg?size=2",
                Some("https://img.example.com/a/b/next.jpg?size=2"),
            ),
            (
                "https://img.example.com/a/b/poster.jpg",
                "./sibling.jpg",
                Some("https://img.example.com/a/b/sibling.jpg"),
            ),
            (
                "https://img.example.com/a/b/poster.jpg",
                "../other.jpg",
                Some("https://img.example.com/a/other.jpg"),
            ),
            // Dot segments cannot climb above the root.
            (
                "https://img.example.com/a/",
                "../../etc.jpg",
                Some("https://img.example.com/etc.jpg"),
            ),
            // No current path: merge against the root.
            (
                "https://img.example.com",
                "poster.jpg",
                Some("https://img.example.com/poster.jpg"),
            ),
            // Query-only Location keeps the current path.
            (
                "https://img.example.com/a/b/poster.jpg?old=1",
                "?new=2",
                Some("https://img.example.com/a/b/poster.jpg?new=2"),
            ),
            // Absent policy: a redirect to a guarded target resolves
            // verbatim — the caller must refuse it via can_fetch.
            (
                "https://img.example.com/a/b.jpg",
                "http://169.254.169.254/latest/meta-data/",
                Some("http://169.254.169.254/latest/meta-data/"),
            ),
            (
                "https://img.example.com/a/b.jpg",
                "//127.0.0.1/admin",
                Some("https://127.0.0.1/admin"),
            ),
            // Empty / fragment-only Locations are not followable.
            ("https://img.example.com/a/b.jpg", "", None),
            ("https://img.example.com/a/b.jpg", "#frag", None),
        ];
        for (current, location, expected) in cases {
            assert_eq!(
                resolve_redirect(current, location),
                expected.map(str::to_string),
                "{current} + {location:?}"
            );
        }
        // Redirect targets are re-validated hop by hop in download():
        // guarded targets fail can_fetch, ordinary CDN targets pass.
        for location in [
            "http://169.254.169.254/latest/meta-data/",
            "//127.0.0.1/admin",
        ] {
            let resolved = resolve_redirect("https://img.example.com/a/b.jpg", location)
                .expect("redirect resolves");
            assert!(!can_fetch(&resolved), "redirect target refused: {resolved}");
        }
        let resolved = resolve_redirect(
            "https://img.example.com/a/b.jpg",
            "https://upload.wikimedia.org/x.jpg",
        )
        .expect("redirect resolves");
        assert!(
            can_fetch(&resolved),
            "CDN redirect target allowed: {resolved}"
        );
    }
}
