//! Configurable thumbnail/frame image moderation (NSFW) provider.
//!
//! # Honest scope
//!
//! This layer ships **no bundled ML model and no external API keys** —
//! there is no classifier in the desktop app. The layer activates only
//! when an admin configures an HTTP moderation endpoint through the
//! environment (see below). Unconfigured means the layer is *absent*
//! (an admin decision, logged at startup): every image is accepted
//! exactly as before, and verdicts report [`ImageVerdict::NotConfigured`].
//! Configured but erroring / uncertain / NSFW means **fail-closed**:
//! callers drop the poster (see `artwork_service::fetch`) and a frame
//! check blocks (see [`verdict_for_video_frame`]).
//!
//! Only the image URL (and an optional API-key header) is ever sent to
//! the endpoint — never user data, magnet links, torrent metadata, or
//! titles.
//!
//! # Environment contract (admin-facing)
//!
//! * `PLAYR_NSFW_ENDPOINT` — moderation endpoint URL. Unset or blank
//!   disables the layer (`NoopModerator`).
//! * `PLAYR_NSFW_API_KEY` — optional; sent as the `x-api-key` header.
//!   Keys come **only** from the environment, never from a settings
//!   file persisted by the UI, so a key cannot leak into saved config
//!   or backups of it.
//! * `PLAYR_NSFW_THRESHOLD` — optional `f64` in `[0.0, 1.0]`, default
//!   `0.5`; unparseable or non-finite values fall back to the default,
//!   out-of-range values are clamped.
//!
//! ## Endpoint API an admin must implement
//!
//! Request: `POST <endpoint>` with `Content-Type: application/json`
//! and body `{"url": "<image URL>"}` (plus the `x-api-key` header when
//! configured). The server fetches that URL itself and judges the
//! image; playr sends no bytes.
//!
//! Any of these JSON replies is accepted:
//!
//! * `{"verdict": "safe"}` / `{"verdict": "nsfw"}` /
//!   `{"verdict": "uncertain"}` — recognised case-insensitively; a
//!   recognised verdict string wins over any score fields. An
//!   unrecognised verdict string falls through to the score forms.
//! * `{"nsfw": true, "score": 0.9}` — `nsfw: true` →
//!   [`ImageVerdict::Nsfw`]; otherwise `score >= threshold` →
//!   [`ImageVerdict::Nsfw`], `score < threshold` →
//!   [`ImageVerdict::Safe`], and `{"nsfw": false}` with no score →
//!   [`ImageVerdict::Safe`].
//!
//! Anything else — transport error, non-2xx, oversized body, or
//! unparseable JSON — is [`ImageVerdict::Uncertain`] (fail-closed).
//!
//! # SSRF guard and residual risk
//!
//! Before any URL is sent, [`url_is_fetchable`] parses it minimally
//! (no DNS resolution is available here): scheme must be `http` /
//! `https`, and the host must not be `localhost` (or `*.localhost`),
//! a single-label host, a `*.local` mDNS name, or an IP literal in a
//! private / loopback / link-local / unspecified range
//! (`10/8`, `172.16/12`, `192.168/16`, `127/8`, `169.254/16`, `0/8`,
//! `::1`, `fc00::/7`, `fe80::/10`, and IPv4-mapped IPv6 forms).
//! Alternate IP encodings (single decimal integer, `0x…` hex,
//! leading-zero dotted quads — all digit/dot hosts that fail strict
//! parsing) are refused too. A refused URL yields
//! [`ImageVerdict::Uncertain`] and is never sent.
//!
//! Residual risk, documented honestly: a *public hostname* that
//! resolves (via attacker-controlled DNS, rebinding, or a poisoned
//! resolver) to a private address passes this literal check — we
//! cannot resolve DNS here. The endpoint server performs the actual
//! fetch, so its own fetcher policy (redirects, resolved-address
//! checks) is the admin's responsibility. The endpoint itself is
//! admin-configured and trusted, so it may legitimately be a local
//! `http://localhost:…` model server; the guard applies to the
//! *image* URL, not the endpoint.
//!
//! # Cache
//!
//! Verdicts are cached process-wide (`static`, keyed by the SHA-256
//! hex of the URL) and consulted before any HTTP request, so each
//! unique poster URL costs at most one endpoint call per process run.
//! Verdicts derived from a 2xx response body are cached (including an
//! explicit `uncertain`); transport errors and non-2xx responses are
//! **not** cached, so a transient outage retries on the next poster
//! with that URL instead of pinning a failure. The cache is keyed by
//! URL only, so the threshold of the (single, process-wide) default
//! moderator applies to every entry. It holds at most a fixed number
//! of entries; inserting a new URL when full evicts the oldest cached
//! entry, keeping memory bounded in long-running sessions.
//!
//! # Frame checks and their honest limits
//!
//! [`verdict_for_video_frame`] extracts a JPEG frame with ffmpeg
//! ([`extract_frame`], [`frame_command`]) for a future playback-time
//! check. The HTTP endpoint contract above is **URL-based**: it
//! judges a URL it fetches itself, not an uploaded file. So the
//! trait's `verdict_for_image_file` defaults to
//! [`ImageVerdict::Uncertain`] for [`HttpModerator`] — an extracted
//! frame can never produce a fake pass until an endpoint supports
//! file upload (multipart), which is future work an admin endpoint
//! would have to opt into. `NoopModerator` reports
//! [`ImageVerdict::NotConfigured`] for files too.
//!
//! Local sidecar posters (file paths, not URLs) are never judged:
//! the artwork hook skips non-HTTP inputs, treating the user's own
//! disk as trusted input (text-layer filters still apply to local
//! titles).

// The frame helpers are wiring for the playback-time integrator and the
// HTTP moderator is only reachable through the process-wide default, so
// some items are unused in the default (non-Vistora) build.
#![allow(
    dead_code,
    reason = "moderation provider is opt-in via environment; frame helpers await playback wiring"
)]

use std::collections::{HashMap, VecDeque};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use tracing::debug;

use crate::subprocess::{self, Bounds, Capture, tail_chars};

/// Default NSFW score threshold when `PLAYR_NSFW_THRESHOLD` is unset,
/// blank, unparseable, or non-finite.
const DEFAULT_THRESHOLD: f64 = 0.5;

/// Endpoint request timeout.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Hard deadline for extracting one moderation frame with `ffmpeg`; a hung
/// extraction fails closed instead of stalling a worker.
const FRAME_EXTRACTION_TIMEOUT: Duration = Duration::from_secs(20);

/// Retained stderr tail for extraction errors (the last 500 characters are
/// reported, so a bounded tail is enough).
const FRAME_ERROR_TAIL_BYTES: usize = 4096;

/// Largest moderation reply body read, in bytes (verdict JSON is tiny).
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;

/// Maximum entries retained by the process-wide verdict cache; the
/// oldest cached entry is evicted when a new URL arrives at the cap.
const MAX_CACHE_ENTRIES: usize = 4096;

/// Environment variable naming the moderation endpoint URL.
const ENDPOINT_ENV: &str = "PLAYR_NSFW_ENDPOINT";
/// Environment variable naming the optional endpoint API key.
const API_KEY_ENV: &str = "PLAYR_NSFW_API_KEY";
/// Environment variable naming the optional score threshold.
const THRESHOLD_ENV: &str = "PLAYR_NSFW_THRESHOLD";

/// A moderation judgement for one image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImageVerdict {
    /// The image was judged safe.
    Safe,
    /// The image was judged NSFW.
    Nsfw,
    /// No trustworthy judgement: the endpoint errored, replied
    /// uncertain/unparseably, the URL was refused by the SSRF guard,
    /// or (for files) the moderator cannot judge file uploads.
    /// Callers must fail closed on this.
    Uncertain,
    /// No moderator is configured; the layer is absent and callers
    /// proceed exactly as they would without moderation.
    NotConfigured,
}

impl ImageVerdict {
    /// Whether callers must block the image: NSFW or any failure to
    /// obtain a trustworthy safe judgement. `NotConfigured` (layer
    /// absent) and `Safe` do not block.
    #[must_use]
    pub(crate) const fn is_blocking(self) -> bool {
        matches!(self, Self::Nsfw | Self::Uncertain)
    }
}

/// Image moderation backend.
///
/// Implementors must never panic; every failure path returns
/// [`ImageVerdict::Uncertain`] (configured) or
/// [`ImageVerdict::NotConfigured`] (unconfigured).
pub(crate) trait ImageModerator: Send + Sync {
    /// Judge the image at `url`. Only the URL string leaves the
    /// process (to the configured endpoint).
    fn verdict_for_url(&self, url: &str) -> ImageVerdict;

    /// Judge an already-extracted local image file. Defaults to
    /// [`ImageVerdict::Uncertain`]: the HTTP endpoint contract is
    /// URL-based (see the module docs), so file judging needs an
    /// endpoint that accepts uploads — future work, never a fake pass.
    fn verdict_for_image_file(&self, _path: &Path) -> ImageVerdict {
        ImageVerdict::Uncertain
    }

    /// Whether a real moderator is configured (vs. the absent layer).
    fn is_configured(&self) -> bool {
        false
    }
}

/// Moderator used when no endpoint is configured: the layer is
/// absent and every input reports [`ImageVerdict::NotConfigured`].
pub(crate) struct NoopModerator;

impl ImageModerator for NoopModerator {
    fn verdict_for_url(&self, _url: &str) -> ImageVerdict {
        ImageVerdict::NotConfigured
    }

    fn verdict_for_image_file(&self, _path: &Path) -> ImageVerdict {
        ImageVerdict::NotConfigured
    }
}

/// HTTP moderator talking to an admin-configured endpoint (see the
/// module docs for the request/reply contract).
pub(crate) struct HttpModerator {
    /// Endpoint URL (admin-configured, trusted; may be a local server).
    endpoint: String,
    /// Optional API key, sent as the `x-api-key` header.
    api_key: Option<String>,
    /// NSFW score at/above which a scored reply is [`ImageVerdict::Nsfw`].
    threshold: f64,
}

/// Process-wide shared ureq agent for moderation requests, built once
/// so its connection pool survives across requests. Mirrors
/// [`crate::search::shared_agent`] with the moderation timeout.
fn shared_agent() -> &'static ureq::Agent {
    static SHARED_AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    SHARED_AGENT.get_or_init(|| {
        ureq::Agent::new_with_config(
            ureq::Agent::config_builder()
                .timeout_global(Some(REQUEST_TIMEOUT))
                .build(),
        )
    })
}

impl HttpModerator {
    /// Build a moderator for `endpoint`, trimming whitespace from the
    /// endpoint and key; a blank key becomes `None` and a non-finite
    /// threshold becomes the default (finite values are clamped to
    /// `[0.0, 1.0]`).
    fn new(endpoint: &str, api_key: Option<&str>, threshold: f64) -> Self {
        Self {
            endpoint: endpoint.trim().to_string(),
            api_key: api_key.and_then(trim_non_empty),
            threshold: sanitise_threshold(threshold),
        }
    }

    /// The moderator described by the `PLAYR_NSFW_*` environment
    /// variables: `NoopModerator` when no endpoint is configured,
    /// otherwise an [`HttpModerator`]. The unconfigured case is
    /// debug-logged (the layer's absence is an admin decision).
    pub(crate) fn from_env() -> Box<dyn ImageModerator> {
        let endpoint = std::env::var(ENDPOINT_ENV).ok();
        let api_key = std::env::var(API_KEY_ENV).ok();
        let threshold = std::env::var(THRESHOLD_ENV).ok();
        let moderator = moderator_from(
            endpoint.as_deref(),
            api_key.as_deref(),
            threshold.as_deref(),
        );
        if !moderator.is_configured() {
            debug!(
                "image moderation not configured ({ENDPOINT_ENV} unset); poster/frame moderation layer absent"
            );
        }
        moderator
    }

    /// POST `{"url": url}` to the endpoint and judge the reply.
    /// Returns the verdict plus whether it may be cached: verdicts
    /// derived from a 2xx body are cacheable, transport errors and
    /// non-2xx responses are not (see the module docs).
    fn request_verdict(&self, url: &str) -> (ImageVerdict, bool) {
        let mut request = shared_agent()
            .post(&self.endpoint)
            .header("Content-Type", "application/json");
        if let Some(api_key) = &self.api_key {
            request = request.header("x-api-key", api_key.as_str());
        }
        // Only the image URL is sent — no titles, magnets, or metadata.
        let body = serde_json::json!({ "url": url }).to_string();
        let mut response = match request.send(body) {
            Ok(response) => response,
            Err(error) => {
                // Never log the API key; the endpoint is admin-visible config.
                debug!(%error, endpoint = %self.endpoint, "image moderation request failed; failing closed");
                return (ImageVerdict::Uncertain, false);
            }
        };
        match response
            .body_mut()
            .with_config()
            .limit(MAX_RESPONSE_BYTES)
            .read_to_string()
        {
            Ok(text) => (parse_verdict(&text, self.threshold), true),
            Err(error) => {
                debug!(%error, endpoint = %self.endpoint, "image moderation reply unreadable; failing closed");
                (ImageVerdict::Uncertain, false)
            }
        }
    }
}

impl ImageModerator for HttpModerator {
    fn verdict_for_url(&self, url: &str) -> ImageVerdict {
        // SSRF guard FIRST: a refused URL is never cached or sent.
        if !url_is_fetchable(url) {
            debug!(
                url,
                "image moderation: URL refused by SSRF guard; failing closed"
            );
            return ImageVerdict::Uncertain;
        }
        if let Some(verdict) = cache_get(url) {
            return verdict;
        }
        let (verdict, cacheable) = self.request_verdict(url);
        if cacheable {
            cache_put(url, verdict);
        }
        verdict
    }

    fn is_configured(&self) -> bool {
        true
    }
}

/// Build the moderator for explicit endpoint/key/threshold values
/// (the pure core of [`HttpModerator::from_env`], testable without
/// mutating the environment). A blank endpoint yields
/// `NoopModerator`.
fn moderator_from(
    endpoint: Option<&str>,
    api_key: Option<&str>,
    threshold: Option<&str>,
) -> Box<dyn ImageModerator> {
    let Some(endpoint) = endpoint.and_then(trim_non_empty) else {
        return Box::new(NoopModerator);
    };
    Box::new(HttpModerator::new(
        &endpoint,
        api_key,
        parse_threshold(threshold),
    ))
}

/// The process-wide default moderator, built once from the
/// environment. Returned by reference because a `Box<dyn _>` cannot
/// be cloned out of the `OnceLock`.
pub(crate) fn default_moderator() -> &'static dyn ImageModerator {
    static DEFAULT_MODERATOR: OnceLock<Box<dyn ImageModerator>> = OnceLock::new();
    DEFAULT_MODERATOR
        .get_or_init(HttpModerator::from_env)
        .as_ref()
}

/// Trimmed, non-empty owned copy of `value`, or `None`.
fn trim_non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Parse a threshold string: unparseable or non-finite → default,
/// finite → clamped to `[0.0, 1.0]`.
fn parse_threshold(raw: Option<&str>) -> f64 {
    let Some(raw) = raw else {
        return DEFAULT_THRESHOLD;
    };
    raw.trim()
        .parse::<f64>()
        .map_or(DEFAULT_THRESHOLD, sanitise_threshold)
}

/// Non-finite → default; finite → clamped to `[0.0, 1.0]`.
const fn sanitise_threshold(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        DEFAULT_THRESHOLD
    }
}

/// Parse an endpoint reply body into a verdict. Pure and total:
/// unparseable input is [`ImageVerdict::Uncertain`], never a panic.
///
/// Precedence: a recognised `verdict` string wins; otherwise
/// `nsfw: true` → [`ImageVerdict::Nsfw`], else `score >= threshold`
/// → [`ImageVerdict::Nsfw`], else a present `score` below threshold
/// or `nsfw: false` → [`ImageVerdict::Safe`]; anything else is
/// [`ImageVerdict::Uncertain`].
pub(crate) fn parse_verdict(body: &str, threshold: f64) -> ImageVerdict {
    let threshold = sanitise_threshold(threshold);
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return ImageVerdict::Uncertain;
    };
    if let Some(verdict) = value.get("verdict").and_then(serde_json::Value::as_str) {
        match verdict.trim().to_ascii_lowercase().as_str() {
            "safe" => return ImageVerdict::Safe,
            "nsfw" => return ImageVerdict::Nsfw,
            "uncertain" => return ImageVerdict::Uncertain,
            _ => {}
        }
    }
    if value.get("nsfw").and_then(serde_json::Value::as_bool) == Some(true) {
        return ImageVerdict::Nsfw;
    }
    if let Some(score) = value.get("score").and_then(serde_json::Value::as_f64) {
        return if score >= threshold {
            ImageVerdict::Nsfw
        } else {
            ImageVerdict::Safe
        };
    }
    if value.get("nsfw").and_then(serde_json::Value::as_bool) == Some(false) {
        return ImageVerdict::Safe;
    }
    ImageVerdict::Uncertain
}

/// Cache key for `url`: lowercase hex SHA-256 of the URL string.
fn cache_key(url: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(url.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push(char::from(HEX[usize::from(byte >> 4)]));
        hex.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    hex
}

/// Bounded verdict cache with FIFO eviction; entries have no TTL (the
/// module docs explain why a cached body-derived verdict stays valid
/// for the process lifetime, up to the entry cap).
struct VerdictCache {
    entries: HashMap<String, ImageVerdict>,
    order: VecDeque<String>,
}

impl VerdictCache {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn get(&self, url: &str) -> Option<ImageVerdict> {
        self.entries.get(&cache_key(url)).copied()
    }

    fn insert(&mut self, url: &str, verdict: ImageVerdict) {
        let key = cache_key(url);
        if let Some(slot) = self.entries.get_mut(&key) {
            *slot = verdict;
            return;
        }
        if self.entries.len() >= MAX_CACHE_ENTRIES
            && let Some(oldest) = self.order.pop_front()
        {
            self.entries.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, verdict);
    }
}

/// Process-wide verdict cache (see the module docs for what is and
/// is not stored).
fn verdict_cache() -> &'static Mutex<VerdictCache> {
    static CACHE: OnceLock<Mutex<VerdictCache>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VerdictCache::new()))
}

fn cache_get(url: &str) -> Option<ImageVerdict> {
    let cache = verdict_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.get(url)
}

fn cache_put(url: &str, verdict: ImageVerdict) {
    let mut cache = verdict_cache()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    cache.insert(url, verdict);
}

/// Whether `url` uses the `http` or `https` scheme (case-insensitive).
/// This is the "is this a remote URL at all" test: local file paths
/// return `false` and are skipped by URL moderators.
#[must_use]
pub(crate) fn is_http_url(url: &str) -> bool {
    let Some((scheme, _)) = url.trim().split_once("://") else {
        return false;
    };
    scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
}

/// SSRF guard: whether `url` may be sent to the moderation endpoint.
/// Pure literal parsing only — no DNS (see the module docs for the
/// residual risk). Fail-closed: anything unparseable is refused.
#[must_use]
pub(crate) fn url_is_fetchable(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() || !is_http_url(url) {
        return false;
    }
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    // Authority ends at the first path/query/fragment delimiter.
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    // Strip any userinfo (`user:pass@host`): the host is after the last '@'.
    let hostport = authority.rsplit('@').next().unwrap_or("");
    if hostport.is_empty() {
        return false;
    }
    if let Some(bracketed) = hostport.strip_prefix('[') {
        return ipv6_host_is_fetchable(bracketed);
    }
    let host = hostport.split(':').next().unwrap_or("");
    hostname_is_fetchable(host)
}

/// Fetchability of a bracketed IPv6 authority (`…]` included in the
/// input past the opening bracket).
fn ipv6_host_is_fetchable(after_open: &str) -> bool {
    let Some((inside, tail)) = after_open.split_once(']') else {
        return false;
    };
    // Only an optional `:port` may follow the closing bracket.
    if !tail.is_empty()
        && !tail
            .strip_prefix(':')
            .is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    // Strip an IPv6 zone id (`fe80::1%25eth0`): the address part is judged.
    let addr = inside.split('%').next().unwrap_or("");
    let Ok(ip) = addr.parse::<Ipv6Addr>() else {
        return false;
    };
    !is_blocked_ipv6(ip)
}

/// Fetchability of a non-bracketed host (hostname or IPv4 literal).
fn hostname_is_fetchable(host: &str) -> bool {
    if host.is_empty() || host.contains('%') {
        // Percent in a host is an encoding trick (or junk), never fetchable.
        return false;
    }
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.rsplit_once('.').is_some_and(|(_, tld)| tld == "local")
        || !host.contains('.')
    {
        // `localhost`, mDNS `*.local`, and single-label names (which on
        // a LAN typically name the host itself or a neighbour) are
        // never public poster CDNs: refuse fail-closed.
        return false;
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return !is_blocked_ipv4(ip);
    }
    // A host made only of digits and dots that failed strict IPv4
    // parsing is an alternate-encoding IP literal (single integer,
    // leading-zero quad, short/long forms): refuse rather than let a
    // resolver interpret it. Same for `0x…` hex labels.
    let digit_dot = host.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let hex_label = host
        .split('.')
        .any(|label| label.starts_with("0x") && label.len() > 2);
    !(digit_dot || hex_label)
}

/// Private / loopback / link-local / unspecified IPv4 ranges:
/// `10/8`, `172.16/12`, `192.168/16`, `127/8`, `169.254/16`, `0/8`.
fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 10
        || a == 0
        || a == 127
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 168)
        || (a == 169 && b == 254)
}

/// Loopback / unspecified / unique-local (`fc00::/7`) / link-local
/// (`fe80::/10`) IPv6, plus IPv4-mapped forms embedding a blocked
/// IPv4 address.
fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() {
        return true;
    }
    let segments = ip.segments();
    // fc00::/7: first seven bits are 1111110 (fc… or fd…).
    if segments[0] & 0xfe00 == 0xfc00 {
        return true;
    }
    // fe80::/10: first ten bits are 1111111010.
    if segments[0] & 0xffc0 == 0xfe80 {
        return true;
    }
    // IPv4-mapped (::ffff:a.b.c.d) or deprecated compatible (::a.b.c.d):
    // judge the embedded IPv4 by the IPv4 rules.
    let mapped = segments[..5] == [0, 0, 0, 0, 0] && segments[5] == 0xffff;
    let compatible = segments[..6] == [0, 0, 0, 0, 0, 0];
    if mapped || compatible {
        let embedded = Ipv4Addr::new(
            u8::try_from(segments[6] >> 8).unwrap_or(0),
            u8::try_from(segments[6] & 0xff).unwrap_or(0),
            u8::try_from(segments[7] >> 8).unwrap_or(0),
            u8::try_from(segments[7] & 0xff).unwrap_or(0),
        );
        return is_blocked_ipv4(embedded);
    }
    false
}

/// Resolve the `ffmpeg` binary the way `run.rs` does: the bare name
/// when it is on `PATH`, else an already-provisioned managed copy,
/// else the bare name (the spawn will fail cleanly). Never downloads.
fn resolve_ffmpeg_bin() -> String {
    if crate::util::command_exists("ffmpeg") {
        return "ffmpeg".to_string();
    }
    if let Some(path) = crate::tools::provisioned_path(
        crate::tools::Tool::Ffmpeg,
        &crate::tools::default_tools_dir(),
    ) {
        return path.to_string_lossy().into_owned();
    }
    "ffmpeg".to_string()
}

/// Format a seek position for `ffmpeg -ss`: negative or non-finite
/// positions clamp to `0`; whole seconds print without a fraction.
fn format_seek(at_secs: f64) -> String {
    if !at_secs.is_finite() || at_secs <= 0.0 {
        return "0".to_string();
    }
    at_secs.to_string()
}

/// Build the full `ffmpeg` argv for extracting one frame:
/// `ffmpeg -ss <at> -i <input> -frames:v 1 -q:v 3 <out>`.
///
/// Pure (no process spawned). `-ss` comes *before* `-i` (input
/// seeking), which is fast for local files; for URL inputs the seek
/// behaves differently (ffmpeg may need to stream from the start),
/// which this simple builder deliberately accepts — callers judging
/// remote inputs should expect slower extraction, not wrong frames.
/// Arguments are a single argv vector (never a shell string), so
/// paths with spaces need no quoting.
#[must_use]
pub(crate) fn frame_command(ffmpeg: &str, input: &str, at_secs: f64, out: &str) -> Vec<String> {
    vec![
        ffmpeg.to_string(),
        "-ss".to_string(),
        format_seek(at_secs),
        "-i".to_string(),
        input.to_string(),
        "-frames:v".to_string(),
        "1".to_string(),
        "-q:v".to_string(),
        "3".to_string(),
        out.to_string(),
    ]
}

/// Extract one JPEG frame from `input` (local path or URL accepted by
/// ffmpeg) at `at_secs` into a fresh temp file
/// (`<temp_dir>/playr-moderation/frame-<pid>-<nanos>.jpg`).
///
/// Blocking (subprocess + file I/O) — call from a background thread.
/// On any failure the partial output is removed.
///
/// # Errors
///
/// Returns a human-readable message when the moderation temp
/// directory cannot be created, `ffmpeg` cannot be run or exits
/// non-zero, or no output frame is produced.
pub(crate) fn extract_frame(input: &str, at_secs: f64) -> Result<PathBuf, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let out = std::env::temp_dir()
        .join("playr-moderation")
        .join(format!("frame-{}-{nanos}.jpg", std::process::id()));
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("could not create frame directory: {error}"))?;
    }
    let command = frame_command(
        &resolve_ffmpeg_bin(),
        input,
        at_secs,
        &out.to_string_lossy(),
    );
    let Some((program, rest)) = command.split_first() else {
        return Err("empty ffmpeg command".to_string());
    };
    let mut child = Command::new(program);
    child.args(rest);
    let bounds = Bounds::deadline(
        FRAME_EXTRACTION_TIMEOUT,
        Capture::Discard,
        Capture::Tail(FRAME_ERROR_TAIL_BYTES),
    );
    let output = match subprocess::run(&mut child, bounds) {
        Ok(output) => output,
        Err(error) => {
            let _ = std::fs::remove_file(&out);
            return Err(format!(
                "could not run ffmpeg to extract a frame from “{input}”: {error}"
            ));
        }
    };
    if !output.status.success() {
        let _ = std::fs::remove_file(&out);
        let tail = tail_chars(&output.stderr, 500);
        let tail = tail.trim();
        return Err(if tail.is_empty() {
            format!("ffmpeg frame extraction from “{input}” failed")
        } else {
            format!("ffmpeg frame extraction from “{input}” failed: {tail}")
        });
    }
    match std::fs::metadata(&out) {
        Ok(metadata) if metadata.len() > 0 => Ok(out),
        _ => {
            let _ = std::fs::remove_file(&out);
            Err(format!(
                "ffmpeg frame extraction from “{input}” produced no output"
            ))
        }
    }
}

/// Judge one video frame at `at_secs` in `input` with `moderator`.
///
/// Fail-closed and truthful:
///
/// * unconfigured moderator → [`ImageVerdict::NotConfigured`] (the
///   layer is absent; nothing is extracted);
/// * extraction failure → [`ImageVerdict::Uncertain`] (blocks);
/// * otherwise the moderator judges the extracted file via
///   [`ImageModerator::verdict_for_image_file`] — which for the HTTP
///   moderator is [`ImageVerdict::Uncertain`] today (URL-based
///   contract; see the module docs), never a fake pass.
///
/// The extracted temp frame is always removed afterwards. Blocking
/// (subprocess + possible HTTP) — call from a background thread.
#[must_use]
pub(crate) fn verdict_for_video_frame(
    moderator: &dyn ImageModerator,
    input: &str,
    at_secs: f64,
) -> ImageVerdict {
    if !moderator.is_configured() {
        return ImageVerdict::NotConfigured;
    }
    match extract_frame(input, at_secs) {
        Ok(path) => {
            let verdict = moderator.verdict_for_image_file(&path);
            let _ = std::fs::remove_file(&path);
            verdict
        }
        Err(error) => {
            debug!(%error, input, at_secs, "frame extraction failed; failing closed");
            ImageVerdict::Uncertain
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_blocking_table() {
        assert!(!ImageVerdict::Safe.is_blocking());
        assert!(!ImageVerdict::NotConfigured.is_blocking());
        assert!(ImageVerdict::Nsfw.is_blocking());
        assert!(ImageVerdict::Uncertain.is_blocking());
    }

    #[test]
    fn noop_moderator_is_never_configured() {
        let moderator = NoopModerator;
        assert!(!moderator.is_configured());
        assert_eq!(
            moderator.verdict_for_url("https://img.example.com/p.jpg"),
            ImageVerdict::NotConfigured
        );
        assert_eq!(
            moderator.verdict_for_image_file(Path::new("/tmp/frame.jpg")),
            ImageVerdict::NotConfigured
        );
    }

    #[test]
    fn ssrf_guard_table() {
        let allowed = [
            "https://image.tmdb.org/t/p/w500/abc.jpg",
            "http://img.example.com/poster.jpg",
            "https://img.example.com:8443/poster.jpg",
            "https://user@img.example.com/poster.jpg",
            "http://8.8.8.8/poster.jpg",
            // Just outside the blocked ranges.
            "http://172.15.0.1/poster.jpg",
            "http://172.32.0.1/poster.jpg",
            "http://192.167.0.1/poster.jpg",
            "http://169.253.0.1/poster.jpg",
            "http://11.0.0.1/poster.jpg",
            "https://[2606:4700:4700::1111]/poster.jpg",
            "https://[::ffff:808:808]/poster.jpg", // mapped public 8.8.8.8
            "HTTPS://IMG.EXAMPLE.COM/poster.jpg",
        ];
        for url in allowed {
            assert!(url_is_fetchable(url), "expected allowed: {url}");
        }

        let blocked = [
            "",
            "   ",
            "ftp://img.example.com/poster.jpg",
            "file:///etc/passwd",
            "//img.example.com/poster.jpg",
            "http:///poster.jpg",
            "https://localhost/poster.jpg",
            "https://localhost:8080/poster.jpg",
            "https://foo.localhost/poster.jpg",
            "https://LOCALHOST./poster.jpg",
            "http://intranet/poster.jpg",
            "http://printer.local/poster.jpg",
            "http://127.0.0.1/poster.jpg",
            "http://127.1.2.3/poster.jpg",
            "http://10.0.0.5/poster.jpg",
            "http://172.16.0.1/poster.jpg",
            "http://172.31.255.255/poster.jpg",
            "http://192.168.1.1/poster.jpg",
            "http://169.254.169.254/latest/meta-data/",
            "http://0.0.0.0/poster.jpg",
            "http://user@127.0.0.1/poster.jpg",
            "https://[::1]/poster.jpg",
            "https://[fd00::1]/poster.jpg",
            "https://[fc12:3456::1]/poster.jpg",
            "https://[fe80::1]/poster.jpg",
            "https://[fe80::1%25eth0]/poster.jpg",
            "https://[::ffff:127.0.0.1]/poster.jpg",
            "https://[::ffff:10.0.0.1]/poster.jpg",
            "https://[::1",
            "https://[]/poster.jpg",
            // Alternate IP encodings a resolver might interpret.
            "http://2130706433/poster.jpg",
            "http://0x7f000001/poster.jpg",
            "http://0x7f.0.0.1/poster.jpg",
            "http://0177.0.0.1/poster.jpg",
            "http://127.1/poster.jpg",
            "http://999.1.1.1/poster.jpg",
            "http://%31%32%37.0.0.1/poster.jpg",
        ];
        for url in blocked {
            assert!(!url_is_fetchable(url), "expected blocked: {url}");
        }
    }

    #[test]
    fn is_http_url_scheme_table() {
        assert!(is_http_url("http://img.example.com/x.jpg"));
        assert!(is_http_url("HTTPS://img.example.com/x.jpg"));
        assert!(!is_http_url("/home/user/poster.jpg"));
        assert!(!is_http_url("poster.jpg"));
        assert!(!is_http_url("ftp://img.example.com/x.jpg"));
        assert!(!is_http_url(""));
    }

    #[test]
    fn parse_verdict_table() {
        let cases: &[(&str, f64, ImageVerdict)] = &[
            (r#"{"verdict":"safe"}"#, 0.5, ImageVerdict::Safe),
            (r#"{"verdict":"nsfw"}"#, 0.5, ImageVerdict::Nsfw),
            (r#"{"verdict":"uncertain"}"#, 0.5, ImageVerdict::Uncertain),
            (r#"{"verdict":"SAFE"}"#, 0.5, ImageVerdict::Safe),
            (r#"{"verdict":" Nsfw "}"#, 0.5, ImageVerdict::Nsfw),
            // A recognised verdict string wins over score fields.
            (
                r#"{"verdict":"safe","score":0.99}"#,
                0.5,
                ImageVerdict::Safe,
            ),
            (
                r#"{"verdict":"nsfw","score":0.01}"#,
                0.5,
                ImageVerdict::Nsfw,
            ),
            // Unrecognised verdict falls through to score/bool.
            (
                r#"{"verdict":"maybe","score":0.9}"#,
                0.5,
                ImageVerdict::Nsfw,
            ),
            (r#"{"verdict":"maybe"}"#, 0.5, ImageVerdict::Uncertain),
            // Bool/score forms.
            (r#"{"nsfw":true,"score":0.9}"#, 0.5, ImageVerdict::Nsfw),
            (r#"{"nsfw":true}"#, 0.5, ImageVerdict::Nsfw),
            (r#"{"nsfw":true,"score":0.1}"#, 0.5, ImageVerdict::Nsfw),
            (r#"{"nsfw":false,"score":0.2}"#, 0.5, ImageVerdict::Safe),
            (r#"{"nsfw":false,"score":0.9}"#, 0.5, ImageVerdict::Nsfw),
            (r#"{"nsfw":false}"#, 0.5, ImageVerdict::Safe),
            (r#"{"score":0.9}"#, 0.5, ImageVerdict::Nsfw),
            (r#"{"score":0.1}"#, 0.5, ImageVerdict::Safe),
            // Threshold boundary: score == threshold is NSFW.
            (r#"{"score":0.5}"#, 0.5, ImageVerdict::Nsfw),
            (r#"{"score":0.49}"#, 0.5, ImageVerdict::Safe),
            (r#"{"score":0.8}"#, 0.9, ImageVerdict::Safe),
            (r#"{"score":0.95}"#, 0.9, ImageVerdict::Nsfw),
            // Garbage / missing fields: fail closed.
            ("", 0.5, ImageVerdict::Uncertain),
            ("not json", 0.5, ImageVerdict::Uncertain),
            ("[]", 0.5, ImageVerdict::Uncertain),
            ("{}", 0.5, ImageVerdict::Uncertain),
            (r#"{"score":"high"}"#, 0.5, ImageVerdict::Uncertain),
            (r#"{"nsfw":"yes"}"#, 0.5, ImageVerdict::Uncertain),
            (r#"{"unrelated":1}"#, 0.5, ImageVerdict::Uncertain),
        ];
        for (body, threshold, expected) in cases {
            assert_eq!(
                parse_verdict(body, *threshold),
                *expected,
                "body={body} threshold={threshold}"
            );
        }
        // A non-finite threshold sanitises to the default instead of
        // silently classifying differently.
        assert_eq!(
            parse_verdict(r#"{"score":0.4}"#, f64::NAN),
            ImageVerdict::Safe
        );
        assert_eq!(
            parse_verdict(r#"{"score":0.6}"#, f64::INFINITY),
            ImageVerdict::Nsfw
        );
    }

    #[test]
    fn cache_key_is_stable_sha256_hex() {
        // Known-answer: SHA-256 of "abc".
        assert_eq!(
            cache_key("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let url = "https://img.example.com/poster.jpg";
        let key = cache_key(url);
        assert_eq!(key.len(), 64);
        assert_eq!(key, cache_key(url), "same URL, same key");
        assert_ne!(key, cache_key("https://img.example.com/other.jpg"));
    }

    #[test]
    fn verdict_cache_roundtrips_by_url() {
        // Unique URLs: the cache is process-global and other tests
        // share it.
        let url_a = "https://img.example.com/cache-test-a-9f3b7c.jpg";
        let url_b = "https://img.example.com/cache-test-b-9f3b7c.jpg";
        assert_eq!(cache_get(url_a), None);
        cache_put(url_a, ImageVerdict::Nsfw);
        assert_eq!(cache_get(url_a), Some(ImageVerdict::Nsfw));
        cache_put(url_a, ImageVerdict::Safe);
        assert_eq!(cache_get(url_a), Some(ImageVerdict::Safe));
        assert_eq!(cache_get(url_b), None);
    }

    #[test]
    fn moderation_shared_agent_is_process_wide_singleton() {
        assert!(
            std::ptr::eq(shared_agent(), shared_agent()),
            "shared_agent() must return the same process-wide Agent (connection reuse)"
        );
    }

    #[test]
    fn verdict_cache_evicts_oldest_entry_at_cap() {
        let mut cache = VerdictCache::new();
        let oldest = "https://img.example.com/cap-test-0.jpg";
        for index in 0..MAX_CACHE_ENTRIES {
            let url = format!("https://img.example.com/cap-test-{index}.jpg");
            cache.insert(&url, ImageVerdict::Safe);
        }
        let newest = format!(
            "https://img.example.com/cap-test-{}.jpg",
            MAX_CACHE_ENTRIES - 1
        );
        assert_eq!(cache.entries.len(), MAX_CACHE_ENTRIES);
        assert_eq!(cache.order.len(), MAX_CACHE_ENTRIES);
        assert_eq!(cache.get(oldest), Some(ImageVerdict::Safe));
        assert_eq!(cache.get(&newest), Some(ImageVerdict::Safe));

        // Updating an existing entry at the cap must not evict anything.
        cache.insert(&newest, ImageVerdict::Nsfw);
        assert_eq!(cache.entries.len(), MAX_CACHE_ENTRIES);
        assert_eq!(cache.get(&newest), Some(ImageVerdict::Nsfw));
        assert_eq!(cache.get(oldest), Some(ImageVerdict::Safe));

        // A new entry at the cap evicts the oldest and stays bounded.
        let overflow = "https://img.example.com/cap-test-overflow.jpg";
        cache.insert(overflow, ImageVerdict::Nsfw);
        assert_eq!(
            cache.entries.len(),
            MAX_CACHE_ENTRIES,
            "cache stays bounded"
        );
        assert_eq!(
            cache.order.len(),
            MAX_CACHE_ENTRIES,
            "eviction order stays bounded"
        );
        assert_eq!(cache.get(oldest), None, "oldest entry evicted first");
        assert_eq!(cache.get(overflow), Some(ImageVerdict::Nsfw));
        assert_eq!(
            cache.get(&newest),
            Some(ImageVerdict::Nsfw),
            "newer entries are retained"
        );
    }

    #[test]
    fn ssrf_refused_url_is_never_cached() {
        let url = "http://127.0.0.1/ssrf-cache-test-114.jpg";
        let http = HttpModerator::new("https://mod.example.com/check", None, 0.5);
        assert_eq!(http.verdict_for_url(url), ImageVerdict::Uncertain);
        assert_eq!(cache_get(url), None, "refused URLs are never cached");
    }

    #[test]
    fn parse_threshold_table() {
        assert_eq!(parse_threshold(None), 0.5);
        assert_eq!(parse_threshold(Some("")), 0.5);
        assert_eq!(parse_threshold(Some("junk")), 0.5);
        assert_eq!(parse_threshold(Some("NaN")), 0.5);
        assert_eq!(parse_threshold(Some("inf")), 0.5);
        assert_eq!(parse_threshold(Some("0.9")), 0.9);
        assert_eq!(parse_threshold(Some(" 0.25 ")), 0.25);
        assert_eq!(parse_threshold(Some("0")), 0.0);
        assert_eq!(parse_threshold(Some("1")), 1.0);
        assert_eq!(parse_threshold(Some("2.5")), 1.0, "clamped above");
        assert_eq!(parse_threshold(Some("-1")), 0.0, "clamped below");
    }

    #[test]
    fn moderator_from_env_pure_helper() {
        // Unset/blank endpoint: layer absent.
        assert!(!moderator_from(None, None, None).is_configured());
        assert!(!moderator_from(Some(""), None, None).is_configured());
        assert!(!moderator_from(Some("   "), Some("key"), Some("0.9")).is_configured());
        let absent = moderator_from(None, Some("key"), Some("0.9"));
        assert_eq!(
            absent.verdict_for_url("https://img.example.com/p.jpg"),
            ImageVerdict::NotConfigured
        );

        // Configured endpoint (values trimmed; key/threshold parsed).
        let http = moderator_from(
            Some(" https://mod.example.com/check "),
            Some(" secret "),
            Some("0.9"),
        );
        assert!(http.is_configured());

        // The constructor itself: endpoint/key trimmed, blank key dropped.
        let built = HttpModerator::new(" https://mod.example.com/check ", Some("  "), 0.75);
        assert_eq!(built.endpoint, "https://mod.example.com/check");
        assert_eq!(built.api_key, None);
        assert_eq!(built.threshold, 0.75);
        let built = HttpModerator::new("https://mod.example.com/check", Some(" k "), f64::NAN);
        assert_eq!(built.api_key.as_deref(), Some("k"));
        assert_eq!(built.threshold, 0.5);
    }

    #[test]
    fn http_moderator_file_verdict_is_honest_uncertain() {
        // The endpoint contract is URL-based: files can never pass.
        let http = HttpModerator::new("https://mod.example.com/check", None, 0.5);
        assert!(http.is_configured());
        assert_eq!(
            http.verdict_for_image_file(Path::new("/tmp/frame.jpg")),
            ImageVerdict::Uncertain
        );
        // SSRF-refused URLs never reach the network (and fail closed).
        assert_eq!(
            http.verdict_for_url("http://127.0.0.1/poster.jpg"),
            ImageVerdict::Uncertain
        );
        assert_eq!(
            http.verdict_for_url("ftp://img.example.com/poster.jpg"),
            ImageVerdict::Uncertain
        );
    }

    #[test]
    fn frame_command_argv_exact() {
        let argv = frame_command(
            "ffmpeg",
            "/films/My Movie (2020).mkv",
            12.5,
            "/tmp/playr-moderation/frame-1-2.jpg",
        );
        assert_eq!(
            argv,
            vec![
                "ffmpeg".to_string(),
                "-ss".to_string(),
                "12.5".to_string(),
                "-i".to_string(),
                "/films/My Movie (2020).mkv".to_string(),
                "-frames:v".to_string(),
                "1".to_string(),
                "-q:v".to_string(),
                "3".to_string(),
                "/tmp/playr-moderation/frame-1-2.jpg".to_string(),
            ]
        );
        // A provisioned ffmpeg path is argv[0] verbatim.
        let argv = frame_command("/opt/tools/ffmpeg", "in.mkv", 90.0, "out.jpg");
        assert_eq!(argv[0], "/opt/tools/ffmpeg");
        assert_eq!(argv[2], "90");
    }

    #[test]
    fn format_seek_clamps_bad_positions() {
        assert_eq!(format_seek(0.0), "0");
        assert_eq!(format_seek(-5.0), "0");
        assert_eq!(format_seek(f64::NAN), "0");
        assert_eq!(format_seek(f64::INFINITY), "0");
        assert_eq!(format_seek(12.5), "12.5");
        assert_eq!(format_seek(90.0), "90");
    }

    #[test]
    fn extract_frame_fails_cleanly_for_missing_input() {
        // Whether or not ffmpeg is installed, a nonexistent input is
        // an Err (spawn failure or ffmpeg failure), never a panic,
        // and no frame is handed back.
        assert!(extract_frame("/nonexistent/playr-moderation/nope.mkv", 1.0).is_err());
    }

    /// Configured test moderator whose file verdict is fixed, to
    /// prove `verdict_for_video_frame` ordering without needing a
    /// real video or ffmpeg fixture.
    struct FileVerdictModerator(ImageVerdict);

    impl ImageModerator for FileVerdictModerator {
        fn verdict_for_url(&self, _url: &str) -> ImageVerdict {
            ImageVerdict::Uncertain
        }

        fn verdict_for_image_file(&self, _path: &Path) -> ImageVerdict {
            self.0
        }

        fn is_configured(&self) -> bool {
            true
        }
    }

    #[test]
    fn verdict_for_video_frame_fail_closed_ordering() {
        // Unconfigured: absent layer wins, nothing is extracted.
        assert_eq!(
            verdict_for_video_frame(&NoopModerator, "/nonexistent/nope.mkv", 5.0),
            ImageVerdict::NotConfigured
        );
        // Configured but extraction fails: Uncertain (blocking), even
        // though this moderator would judge a real frame Safe — the
        // file verdict is never reached without a frame.
        let eager = FileVerdictModerator(ImageVerdict::Safe);
        assert_eq!(
            verdict_for_video_frame(&eager, "/nonexistent/nope.mkv", 5.0),
            ImageVerdict::Uncertain
        );
    }
}
