use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::Value;
use tracing::debug;

use super::super::super::ProfileContext;
use super::model::{TmdbPage, TmdbTitle};
use crate::search::{get_text, percent_encode};

/// Whether a TMDB API key is configured (Settings or env, no network;
/// resolves through the cached key, so this is a memory read after the
/// first call).
///
/// Lets the UI distinguish "TMDB not configured" (hide TMDB sections,
/// show a hint) from "configured but no results".
#[must_use]
pub(crate) fn has_api_key(ctx: &ProfileContext) -> bool {
    api_key(ctx).is_some()
}

/// Resolve the effective TMDB key: the Settings value wins over the
/// environment (UI settings are authoritative, as with playback), blank
/// counts as unset. Pure.
fn resolve_api_key(configured: Option<&String>, env: Option<String>) -> Option<String> {
    let pick = |value: &str| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    };
    configured
        .and_then(|value| pick(value))
        .or_else(|| env.and_then(|value| pick(&value)))
}

/// [`resolve_api_key`] over the two env vars named explicitly, so the
/// full precedence is pure-testable: settings, then `TMDB_API_KEY`, then
/// `PLAYR_TMDB_API_KEY`. The env vars are coalesced by *presence* (as
/// before this cache): a present-but-blank `TMDB_API_KEY` is the env
/// value and does not fall through to `PLAYR_TMDB_API_KEY`, while a
/// blank settings value does fall through to the environment.
fn resolve_api_key_from(
    configured: Option<&String>,
    env_tmdb: Option<String>,
    env_playr: Option<String>,
) -> Option<String> {
    resolve_api_key(configured, env_tmdb.or(env_playr))
}

/// In-process cache of the *resolved* TMDB key, keyed by profile slug.
///
/// `Unresolved` means unpopulated; `Resolved { key: None, .. }` is a
/// cached "no key" so repeated calls for the same slug never re-read
/// the settings file or environment. A request for a different slug
/// than the cached one reloads (each profile's settings file carries
/// its own key; the boot ctx is process-stable, so in the app the
/// slug never flips mid-session — the slug keying keeps the cache
/// correct if it ever does, e.g. across tests). The lock is held
/// across the single-flight load on a miss only: that makes a
/// concurrent invalidation either happen before the load (the load
/// then re-reads fresh state) or after the store (clearing it), so a
/// stale store can never overwrite an invalidation. The lock is held
/// only for that load itself on a miss — a cache hit drops it without
/// any IO, and no network work happens under it. A poisoned lock is
/// recovered rather than panicking — callers here never panic on
/// failure.
#[derive(Debug, Default)]
enum CachedKey {
    #[default]
    Unresolved,
    Resolved {
        /// Slug the key was resolved for (`None` = default profile).
        slug: Option<String>,
        /// The resolved key (`None` = no key configured).
        key: Option<String>,
    },
}

#[derive(Debug, Default)]
struct ApiKeyCache {
    resolved: std::sync::Mutex<CachedKey>,
}

impl ApiKeyCache {
    fn get_or_load_for(
        &self,
        slug: Option<&str>,
        load: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        let mut slot = self
            .resolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let CachedKey::Resolved {
            slug: cached_slug,
            key,
        } = &*slot
            && cached_slug.as_deref() == slug
        {
            return key.clone();
        }
        let resolved = load();
        *slot = CachedKey::Resolved {
            slug: slug.map(ToOwned::to_owned),
            key: resolved.clone(),
        };
        resolved
    }

    pub(super) fn invalidate(&self) {
        let mut slot = self
            .resolved
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *slot = CachedKey::Unresolved;
    }
}

/// The process-wide resolved-key cache, created on first use.
static API_KEY_CACHE: std::sync::OnceLock<ApiKeyCache> = std::sync::OnceLock::new();

fn api_key_cache() -> &'static ApiKeyCache {
    API_KEY_CACHE.get_or_init(ApiKeyCache::default)
}

/// The `TMDB_API_KEY` / `PLAYR_TMDB_API_KEY` env values, captured
/// once per process on first resolution (issue #85): production code
/// never mutates these variables, so a per-call read could only race
/// a hypothetical concurrent mutation; the snapshot is immutable
/// thereafter (mirroring the key cache itself).
fn env_api_keys() -> &'static (Option<String>, Option<String>) {
    static ENV_KEYS: std::sync::OnceLock<(Option<String>, Option<String>)> =
        std::sync::OnceLock::new();
    ENV_KEYS.get_or_init(|| {
        (
            std::env::var("TMDB_API_KEY").ok(),
            std::env::var("PLAYR_TMDB_API_KEY").ok(),
        )
    })
}

/// Drop the cached resolved TMDB key so the next [`api_key`] re-reads
/// the settings file. Called by `settings_service::save` after a
/// successful persist. (The env fallback values themselves are the
/// once-per-process snapshot in [`env_api_keys`].)
///
/// Caveat (mirroring the `OnceLock` note in `crate::moderation`):
/// hand-edits to `vistora-settings.json` and environment changes are
/// *not* seen until settings are next saved through the app or the
/// process restarts — restart to reload them, which is acceptable for
/// a desktop app.
pub(crate) fn invalidate_api_key_cache() {
    api_key_cache().invalidate();
    // The TTL caches hold data fetched with the previous key, so a
    // settings save clears them too (the per-entry key fingerprint in
    // [`key_fingerprint`] additionally guards every entry, in case the
    // resolved key changes without this hook).
    list_cache().invalidate();
    details_cache().invalidate();
}

/// Resolve the key from disk + environment (the cache-miss path only):
/// the persisted Settings value first, else `TMDB_API_KEY` / falling
/// back to `PLAYR_TMDB_API_KEY`.
fn load_resolved_api_key(ctx: &ProfileContext) -> Option<String> {
    let configured = crate::vistora::services::settings_service::load(ctx).tmdb_api_key;
    let (env_tmdb, env_playr) = env_api_keys();
    resolve_api_key_from(configured.as_ref(), env_tmdb.clone(), env_playr.clone())
}

/// TMDB API key for `ctx`'s profile: the cached resolved key (see
/// [`ApiKeyCache`], slug-keyed); repeated calls for the same slug are
/// pure memory reads and never re-read the settings file.
pub(super) fn api_key(ctx: &ProfileContext) -> Option<String> {
    api_key_cache().get_or_load_for(ctx.slug(), || load_resolved_api_key(ctx))
}

/// Append the (percent-encoded) API key to `url`, choosing `?` or `&`
/// separator depending on whether `url` already carries a query string.
pub(super) fn with_api_key(url: &str, key: &str) -> String {
    let separator = if url.contains('?') { '&' } else { '?' };
    format!("{url}{separator}api_key={}", percent_encode(key, false))
}

/// Replacement text for a redacted `api_key` value in log output.
const REDACTED: &str = "REDACTED";

/// Percent-decode `text` (`%XX` bytes, lossy UTF-8); invalid escapes are
/// left as-is. Used only to recognise an `api_key` parameter name in its
/// encoded spellings — never on the secret value itself.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex_value = |byte: u8| -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    };
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let decoded = if bytes[index] == b'%' && index + 2 < bytes.len() {
            match (hex_value(bytes[index + 1]), hex_value(bytes[index + 2])) {
                (Some(high), Some(low)) => Some(high << 4 | low),
                _ => None,
            }
        } else {
            None
        };
        if let Some(byte) = decoded {
            out.push(byte);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether a raw query parameter name spells `api_key` (percent-decoded,
/// case-insensitive — defensive: TMDB only ever sends the literal name).
fn is_api_key_name(raw_name: &str) -> bool {
    percent_decode(raw_name).eq_ignore_ascii_case("api_key")
}

/// Copy of `url` with the value of every `api_key` query parameter
/// replaced by [`REDACTED`]; everything else (path, other parameters and
/// their order/encoding, fragment) is preserved byte-for-byte, and a URL
/// without an `api_key` parameter is returned unchanged. Pure.
///
/// This is the only form in which a keyed TMDB request URL may reach a
/// log line: the raw URL carries the credential as `?api_key=...`.
pub(super) fn redact_api_key(url: &str) -> String {
    // The query string is the span between the first `?` and any `#`
    // fragment; a `?` inside the fragment is not a query.
    let fragment_at = url.find('#').unwrap_or(url.len());
    let Some(query_at) = url[..fragment_at].find('?') else {
        return url.to_string();
    };
    let (head, rest) = url.split_at(query_at + 1);
    let (query, fragment) = rest.split_at(rest.find('#').unwrap_or(rest.len()));
    let mut redacted = String::with_capacity(url.len());
    redacted.push_str(head);
    for (index, segment) in query.split('&').enumerate() {
        if index > 0 {
            redacted.push('&');
        }
        let name = segment.split('=').next().unwrap_or_default();
        if is_api_key_name(name) {
            redacted.push_str("api_key=");
            redacted.push_str(REDACTED);
        } else {
            redacted.push_str(segment);
        }
    }
    redacted.push_str(fragment);
    redacted
}

/// Copy of free `text` (typically an error's `Display`) with the value of
/// every `api_key=` assignment replaced by [`REDACTED`].
///
/// Needed because [`crate::search::get_text`] embeds the raw request URL
/// in its error detail, so logging `%error` verbatim would leak the key
/// even with the `url` log field redacted. A value runs until the next
/// `&`, whitespace, quote, or similar delimiter, so surrounding prose
/// and following parameters survive; text without an `api_key=`
/// assignment is returned unchanged. Pure.
pub(super) fn redact_api_key_in_text(text: &str) -> String {
    const fn is_delimiter(byte: u8) -> bool {
        matches!(
            byte,
            b'&' | b' '
                | b'\t'
                | b'\r'
                | b'\n'
                | b'\''
                | b'"'
                | b'<'
                | b'>'
                | b'`'
                | b','
                | b';'
                | b')'
                | b']'
                | b'}'
        )
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut copied_up_to = 0;
    let mut search_from = 0;
    while let Some(relative) = text[search_from..].find('=') {
        let eq = search_from + relative;
        // Parameter name: back to the preceding delimiter (a `?`/`&`
        // starting a parameter, whitespace before `name=...` in prose,
        // a quote/bracket, or the start of the text). A literal `=`
        // inside the token (e.g. `other=api_key=...`) keeps the token
        // from matching, mirroring query parsing.
        let mut start = eq;
        while start > 0 && !is_delimiter(bytes[start - 1]) && bytes[start - 1] != b'?' {
            start -= 1;
        }
        if start < copied_up_to || !is_api_key_name(&text[start..eq]) {
            search_from = eq + 1;
            continue;
        }
        let value_start = eq + 1;
        let mut value_end = value_start;
        while value_end < bytes.len() && !is_delimiter(bytes[value_end]) {
            value_end += 1;
        }
        out.push_str(&text[copied_up_to..=eq]);
        out.push_str(REDACTED);
        copied_up_to = value_end;
        search_from = value_end;
    }
    out.push_str(&text[copied_up_to..]);
    out
}

/// GET `url` as JSON via `crate::search::get_text` (30 s timeout, shared
/// user agent, 10 MiB cap — the same failure shape as every search engine).
/// Any failure is logged at `debug!` and becomes `None`.
///
/// `url` carries the TMDB key (`?api_key=...`), and `get_text` embeds the
/// raw URL in its error detail, so both the `url` field and the error
/// text are logged only in redacted form ([`redact_api_key`] /
/// [`redact_api_key_in_text`]).
pub(super) fn get_json(url: &str) -> Option<Value> {
    let text = match get_text(url) {
        Ok(text) => text,
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: TMDB request failed"
            );
            return None;
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => Some(value),
        Err(error) => {
            debug!(
                error = %redact_api_key_in_text(&error.to_string()),
                url = %redact_api_key(url),
                "metadata: TMDB response was not JSON"
            );
            None
        }
    }
}

// ---------------------------------------------------------------------------
// In-memory TTL cache (search / trending / popular / details)
// ---------------------------------------------------------------------------
//
// Mirrors the TVMaze disk cache's freshness policy
// (`crate::tvmaze`: fresh entry served without network; a failed refetch
// serves the stale entry; no entry + failure propagates the failure) but
// in memory only and with TMDB-appropriate TTLs — a persistent disk cache
// is a later slice. Entries live only for the process lifetime, so
// `Instant` (monotonic, no persistence) is the right clock.

/// TTL for list results (search / trending / popular): 15 minutes.
///
/// Trending is "today's" list and popular/search results shift as TMDB
/// ingests ratings and releases, so a quarter-hour keeps on-screen lists
/// current while collapsing the repeated identical requests the UI makes
/// while browsing (home sections, repeated searches).
pub(super) const LIST_TTL: Duration = Duration::from_mins(15);

/// TTL for a single title's details: 6 hours.
///
/// Acceptable staleness: details carry a title's metadata plus its top-
/// billed cast, which changes at most when a cast/re-credit change lands
/// or a poster is replaced — all rare, and none of it breaks browsing.
/// Six hours keeps a long browsing session off the network for repeat
/// visits to the same title while still refreshing within a day.
pub(super) const DETAILS_TTL: Duration = Duration::from_hours(6);

/// Maximum entries kept per cache (lists and details separately).
///
/// The map is otherwise unbounded by construction (every distinct search
/// term adds an entry), so this caps growth: inserting into a cache that
/// already holds more than this many entries clears it wholesale first.
/// Crude — a clear loses every entry, including fresh ones — but bounded,
/// simple, and unreachable in normal use (512 distinct searches/details
/// in one process, each entry holding at most a page of titles).
const CACHE_MAX_ENTRIES: usize = 512;

/// Stable, non-secret fingerprint of a resolved API key (FNV-1a 64-bit
/// over its bytes).
///
/// Entries remember the fingerprint of the key they were fetched with; a
/// different resolved key is a miss (and never serves the other key's
/// stale entry), so removing/rotating the key mid-session cannot keep
/// serving TMDB data fetched under the old key. This is a cache-validity
/// tag, not a credential safeguard — collisions only risk serving a
/// cache entry fetched with a different key until its TTL expires, and
/// [`invalidate_api_key_cache`] clearing the caches on settings save is
/// the primary invalidation path. Pure and deterministic (unlike
/// `DefaultHasher`, whose instance keys are not stable by contract).
pub(super) fn key_fingerprint(key: &str) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

/// Which TMDB request a cache entry answers, mirroring the public
/// functions one-to-one so results never cross between them.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum CacheKey {
    Search {
        media_type: &'static str,
        /// The trimmed query, as sent to TMDB.
        query: String,
        /// The single-year filter, when the search carried one (#64).
        year: Option<i64>,
    },
    PersonSearch {
        /// The trimmed person name, as sent to TMDB.
        query: String,
    },
    Trending {
        media_type: &'static str,
        page: u32,
    },
    Popular {
        media_type: &'static str,
        page: u32,
    },
    Details {
        media_type: &'static str,
        id: i64,
    },
}

#[derive(Debug)]
struct CacheEntry<V> {
    fetched_at: Instant,
    fingerprint: u64,
    value: V,
}

/// Process-wide in-memory TTL cache of already-parsed (hence already
/// adult-filtered: [`parse_title`] rejects `adult == true` at parse time,
/// before anything reaches this cache) TMDB results.
///
/// `get` semantics, mirroring `crate::tvmaze`'s disk cache:
///
/// * fresh hit (`now - fetched_at < ttl`, same key fingerprint): served
///   without calling `loader`;
/// * miss or expired: `loader` runs; `Some` replaces the entry (subject
///   to the size cap) and is returned, `None` (the fetch/parse failure
///   shape of [`get_json`]) serves the stale entry when one exists under
///   the same fingerprint, else propagates `None` so callers keep their
///   existing empty/`None` behaviour — and caches nothing, so the next
///   call retries the fetch;
/// * fingerprint mismatch: treated as no entry for both hit and stale.
///
/// Locking mirrors [`ApiKeyCache`] (a `Mutex` behind `OnceLock`, poison
/// recovered via `into_inner`) with one deliberate difference: the lock
/// is *not* held across `loader`. The key cache's load is a quick disk
/// read, single-flight there; these loaders are 30 s network requests,
/// and holding the lock across one would block fresh hits for unrelated
/// keys behind a slow fetch. The cost is that two concurrent misses for
/// the same key may both fetch (last store wins) — wasted work, never
/// wrong data. `loader` must not re-enter this cache.
#[derive(Debug)]
pub(super) struct TtlCache<V> {
    entries: std::sync::Mutex<HashMap<CacheKey, CacheEntry<V>>>,
    max_entries: usize,
}

impl<V> TtlCache<V> {
    fn new(max_entries: usize) -> Self {
        Self {
            entries: std::sync::Mutex::new(HashMap::new()),
            max_entries,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<CacheKey, CacheEntry<V>>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn invalidate(&self) {
        self.lock().clear();
    }
}

impl<V: Clone> TtlCache<V> {
    pub(super) fn get(
        &self,
        key: CacheKey,
        now: Instant,
        ttl: Duration,
        fingerprint: u64,
        loader: impl FnOnce() -> Option<V>,
    ) -> Option<V> {
        {
            let entries = self.lock();
            if let Some(entry) = entries.get(&key)
                && entry.fingerprint == fingerprint
                && now.saturating_duration_since(entry.fetched_at) < ttl
            {
                return Some(entry.value.clone());
            }
        }
        // Miss/expired/mismatched: fetch with no lock held (see type docs).
        if let Some(value) = loader() {
            {
                let mut entries = self.lock();
                if entries.len() > self.max_entries {
                    debug!(
                        len = entries.len(),
                        max = self.max_entries,
                        "metadata: TMDB cache exceeded cap; clearing all entries"
                    );
                    entries.clear();
                }
                entries.insert(
                    key,
                    CacheEntry {
                        fetched_at: now,
                        fingerprint,
                        value: value.clone(),
                    },
                );
            }
            Some(value)
        } else {
            // Serve stale (re-read under the lock, so a concurrently
            // stored fresh entry wins over our older snapshot too).
            let stale = {
                let entries = self.lock();
                entries
                    .get(&key)
                    .filter(|entry| entry.fingerprint == fingerprint)
                    .map(|entry| entry.value.clone())
            };
            if stale.is_some() {
                debug!("metadata: TMDB fetch failed; serving stale cached result");
            }
            stale
        }
    }
}

/// The process-wide caches, created on first use. List entries are
/// [`TmdbPage`]s (search wraps its single page as page 1 of 1).
static LIST_CACHE: std::sync::OnceLock<TtlCache<TmdbPage>> = std::sync::OnceLock::new();
static DETAILS_CACHE: std::sync::OnceLock<TtlCache<TmdbTitle>> = std::sync::OnceLock::new();

pub(super) fn list_cache() -> &'static TtlCache<TmdbPage> {
    LIST_CACHE.get_or_init(|| TtlCache::new(CACHE_MAX_ENTRIES))
}

pub(super) fn details_cache() -> &'static TtlCache<TmdbTitle> {
    DETAILS_CACHE.get_or_init(|| TtlCache::new(CACHE_MAX_ENTRIES))
}

#[cfg(test)]
mod tests {
    use super::super::model::TmdbTitle;
    use super::*;

    #[test]
    fn with_api_key_keeps_single_question_mark_for_details_url() {
        let base = "https://api.themoviedb.org/3/movie/603?append_to_response=credits";
        let url = with_api_key(base, "KEY");
        assert_eq!(
            url,
            "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=KEY"
        );
        assert_eq!(url.matches('?').count(), 1);
    }

    #[test]
    fn redact_api_key_table() {
        // Only param.
        assert_eq!(
            redact_api_key("https://api.themoviedb.org/3/movie/popular?api_key=SECRET"),
            "https://api.themoviedb.org/3/movie/popular?api_key=REDACTED"
        );
        // Key in the middle: separators and neighbours preserved.
        assert_eq!(
            redact_api_key(
                "https://api.themoviedb.org/3/search/movie?query=inception&api_key=SECRET&page=1"
            ),
            "https://api.themoviedb.org/3/search/movie?query=inception&api_key=REDACTED&page=1"
        );
        // Key at the end (the details-URL shape).
        assert_eq!(
            redact_api_key(
                "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=SECRET"
            ),
            "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=REDACTED"
        );
        // Empty value, and a bare `api_key` with no `=`.
        assert_eq!(
            redact_api_key("https://x.test/?api_key=&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        assert_eq!(
            redact_api_key("https://x.test/?api_key&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        // Encoded variants: percent-encoded value (incl. encoded `&`/`=`
        // inside it) is replaced whole; percent-encoded / differently
        // cased parameter names still match (defensive redaction).
        assert_eq!(
            redact_api_key("https://x.test/?api_key=ab%2Fcd%3D%26ef&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        assert_eq!(
            redact_api_key("https://x.test/?api%5Fkey=SECRET&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        assert_eq!(
            redact_api_key("https://x.test/?API_KEY=SECRET"),
            "https://x.test/?api_key=REDACTED"
        );
        // Value containing `=` is replaced whole.
        assert_eq!(
            redact_api_key("https://x.test/?api_key=a=b=c&page=1"),
            "https://x.test/?api_key=REDACTED&page=1"
        );
        // Repeated key params are all redacted.
        assert_eq!(
            redact_api_key("https://x.test/?api_key=ONE&api_key=TWO"),
            "https://x.test/?api_key=REDACTED&api_key=REDACTED"
        );
        // Fragment is preserved and never treated as query.
        assert_eq!(
            redact_api_key("https://x.test/?api_key=SECRET#frag"),
            "https://x.test/?api_key=REDACTED#frag"
        );
        assert_eq!(
            redact_api_key("https://x.test/path#?api_key=SECRET"),
            "https://x.test/path#?api_key=SECRET"
        );
        // No key: unchanged (incl. no query, empty query, other params,
        // and a merely similar param name).
        for url in [
            "https://x.test/path",
            "https://x.test/path?",
            "https://x.test/?query=inception&page=1",
            "https://x.test/?api_key_extra=SECRET&my_api_key=SECRET2",
            "https://x.test/?other=api_key%3DSECRET",
            "",
        ] {
            assert_eq!(redact_api_key(url), url, "input: {url:?}");
        }
    }

    #[test]
    fn redact_api_key_in_text_removes_key_from_error_detail() {
        // `crate::search::get_text` embeds the raw request URL (with the
        // key) in its error detail; logging `%error` verbatim would leak
        // the key even if the `url` field itself were redacted.
        assert_eq!(
            redact_api_key_in_text(
                "request to https://api.themoviedb.org/3/movie/popular?api_key=SECRET failed with HTTP 401"
            ),
            "request to https://api.themoviedb.org/3/movie/popular?api_key=REDACTED failed with HTTP 401"
        );
        // Key in the middle of the embedded URL: following params and
        // prose survive.
        assert_eq!(
            redact_api_key_in_text(
                "request to https://x.test/?a=1&api_key=SECRET&b=2 failed: boom"
            ),
            "request to https://x.test/?a=1&api_key=REDACTED&b=2 failed: boom"
        );
        // Encoded parameter name in free text still matches (its
        // original spelling is preserved; only the value is replaced).
        assert_eq!(
            redact_api_key_in_text("failed ?api%5Fkey=SECRET&page=1 boom"),
            "failed ?api%5Fkey=REDACTED&page=1 boom"
        );
        // No key: unchanged.
        for text in ["request to https://x.test/?a=1 failed", "no url at all", ""] {
            assert_eq!(redact_api_key_in_text(text), text, "input: {text:?}");
        }
    }

    #[test]
    fn resolve_api_key_prefers_settings_then_env_and_skips_blanks() {
        let settings = "settings-key".to_string();
        assert_eq!(
            resolve_api_key(Some(&settings), Some("env-key".to_string())).as_deref(),
            Some("settings-key")
        );
        let blank = "  ".to_string();
        assert_eq!(
            resolve_api_key(Some(&blank), Some("env-key".to_string())).as_deref(),
            Some("env-key")
        );
        assert_eq!(resolve_api_key(None, None), None);
        assert_eq!(resolve_api_key(None, Some("  ".to_string())), None);
        assert_eq!(
            resolve_api_key(None, Some("  env-key  ".to_string())).as_deref(),
            Some("env-key")
        );
    }

    #[test]
    fn resolve_api_key_from_precedence_table() {
        let s = |v: &str| Some(v.to_string());
        // Settings wins over both env vars; blank settings falls through.
        assert_eq!(
            resolve_api_key_from(s("settings").as_ref(), s("tmdb"), s("playr")).as_deref(),
            Some("settings")
        );
        assert_eq!(
            resolve_api_key_from(s("  ").as_ref(), s("tmdb"), s("playr")).as_deref(),
            Some("tmdb")
        );
        // TMDB wins over PLAYR_TMDB_API_KEY.
        assert_eq!(
            resolve_api_key_from(None, s("tmdb"), s("playr")).as_deref(),
            Some("tmdb")
        );
        assert_eq!(
            resolve_api_key_from(None, None, s("playr")).as_deref(),
            Some("playr")
        );
        // Empty/blank everywhere is no key.
        assert_eq!(resolve_api_key_from(s("").as_ref(), None, None), None);
        assert_eq!(resolve_api_key_from(s("  ").as_ref(), s(""), s("  ")), None);
        assert_eq!(resolve_api_key_from(None, None, None), None);
        // Current coalescing pinned: a present-but-blank TMDB_API_KEY
        // counts as the env value and does not fall through to PLAYR_*.
        assert_eq!(resolve_api_key_from(None, s("  "), s("playr")), None);
        // Surrounding whitespace is trimmed from whichever source wins.
        assert_eq!(
            resolve_api_key_from(s("  settings  ").as_ref(), s("tmdb"), s("playr")).as_deref(),
            Some("settings")
        );
        assert_eq!(
            resolve_api_key_from(None, s("  tmdb  "), s("playr")).as_deref(),
            Some("tmdb")
        );
    }

    #[test]
    fn api_key_cache_hit_avoids_second_load_and_invalidate_reloads() {
        use std::cell::Cell;

        let cache = ApiKeyCache::default();
        let calls = Cell::new(0_usize);
        let first = cache.get_or_load_for(None, || {
            calls.set(calls.get() + 1);
            Some(format!("key-{}", calls.get()))
        });
        assert_eq!(first.as_deref(), Some("key-1"));
        // Cache hit: the loader must not run again (no second disk read).
        let second = cache.get_or_load_for(None, || {
            calls.set(calls.get() + 1);
            Some(format!("key-{}", calls.get()))
        });
        assert_eq!(second.as_deref(), Some("key-1"));
        assert_eq!(calls.get(), 1);

        cache.invalidate();
        let third = cache.get_or_load_for(None, || {
            calls.set(calls.get() + 1);
            Some(format!("key-{}", calls.get()))
        });
        assert_eq!(third.as_deref(), Some("key-2"));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn api_key_cache_caches_none_without_reloading() {
        use std::cell::Cell;

        let cache = ApiKeyCache::default();
        let calls = Cell::new(0_usize);
        for _ in 0..3 {
            assert_eq!(
                cache.get_or_load_for(None, || {
                    calls.set(calls.get() + 1);
                    None
                }),
                None
            );
        }
        // Even a resolved "no key" is cached; only invalidation reloads.
        assert_eq!(calls.get(), 1);
        cache.invalidate();
        assert_eq!(
            cache.get_or_load_for(None, || {
                calls.set(calls.get() + 1);
                None
            }),
            None
        );
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn api_key_cache_reloads_when_slug_changes() {
        // Issue #85 S6: the cache is slug-keyed — a different slug
        // reloads (each profile's settings carry their own key),
        // the same slug hits, and flipping back reloads again
        // (single-slot cache).
        use std::cell::Cell;

        let cache = ApiKeyCache::default();
        let calls = Cell::new(0_usize);
        let load = |calls: &Cell<usize>, label: &str| {
            calls.set(calls.get() + 1);
            Some(format!("{label}-{}", calls.get()))
        };

        assert_eq!(
            cache
                .get_or_load_for(Some("alice"), || load(&calls, "alice"))
                .as_deref(),
            Some("alice-1")
        );
        // Same slug: hit, loader does not run.
        assert_eq!(
            cache
                .get_or_load_for(Some("alice"), || load(&calls, "alice"))
                .as_deref(),
            Some("alice-1")
        );
        assert_eq!(calls.get(), 1);
        // Different slug: reloads and serves that profile's key.
        assert_eq!(
            cache
                .get_or_load_for(Some("bob"), || load(&calls, "bob"))
                .as_deref(),
            Some("bob-2")
        );
        // Default profile (`None`) is its own slug key.
        assert_eq!(
            cache
                .get_or_load_for(None, || load(&calls, "default"))
                .as_deref(),
            Some("default-3")
        );
        assert_eq!(
            cache
                .get_or_load_for(None, || load(&calls, "default"))
                .as_deref(),
            Some("default-3")
        );
        assert_eq!(calls.get(), 3);
        // Flipping back to alice reloads (the single slot held bob,
        // then default, meanwhile).
        assert_eq!(
            cache
                .get_or_load_for(Some("alice"), || load(&calls, "alice"))
                .as_deref(),
            Some("alice-4")
        );
        assert_eq!(calls.get(), 4);
    }

    fn sample_title(id: i64) -> TmdbTitle {
        TmdbTitle {
            id,
            media_type: "movie".to_string(),
            title: format!("Title {id}"),
            year: Some(2000),
            overview: String::new(),
            poster_url: None,
            backdrop_url: None,
            rating: 7.0,
            genre_ids: vec![28],
            cast: Vec::new(),
        }
    }

    #[test]
    fn ttl_cache_fresh_hit_skips_loader_and_expired_refetches() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let key = CacheKey::Search {
            media_type: "movie",
            query: "inception".to_string(),
            year: None,
        };
        let t0 = Instant::now();
        let ttl = Duration::from_mins(15);
        let calls = Cell::new(0_usize);

        let first = cache.get(key.clone(), t0, ttl, 1, || {
            calls.set(calls.get() + 1);
            Some(vec![sample_title(1)])
        });
        assert_eq!(first, Some(vec![sample_title(1)]));
        assert_eq!(calls.get(), 1);

        let second = cache.get(key.clone(), t0 + Duration::from_mins(14), ttl, 1, || {
            calls.set(calls.get() + 1);
            Some(vec![sample_title(2)])
        });
        assert_eq!(second, Some(vec![sample_title(1)]));
        assert_eq!(calls.get(), 1);

        let third = cache.get(key.clone(), t0 + ttl, ttl, 1, || {
            calls.set(calls.get() + 1);
            Some(vec![sample_title(2)])
        });
        assert_eq!(third, Some(vec![sample_title(2)]));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn ttl_cache_error_with_stale_serves_stale_and_error_without_entry_is_none() {
        use std::cell::Cell;
        use std::time::Duration;

        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let key = CacheKey::Trending {
            media_type: "movie",
            page: 1,
        };

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let calls = Cell::new(0_usize);
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 7, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(1)])
            }),
            Some(vec![sample_title(1)])
        );
        let stale = cache.get(
            key.clone(),
            t0 + ttl + Duration::from_secs(5),
            ttl,
            7,
            || {
                calls.set(calls.get() + 1);
                None
            },
        );
        assert_eq!(calls.get(), 2);
        assert_eq!(stale, Some(vec![sample_title(1)]));

        let empty_cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let miss_calls = Cell::new(0_usize);
        for expected_calls in 1..=2 {
            assert_eq!(
                empty_cache.get(key.clone(), t0, ttl, 7, || {
                    miss_calls.set(miss_calls.get() + 1);
                    None
                }),
                None
            );
            assert_eq!(miss_calls.get(), expected_calls);
        }
    }

    #[test]
    fn ttl_cache_fingerprint_mismatch_is_miss_and_never_serves_stale() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<TmdbTitle> = TtlCache::new(512);
        let key = CacheKey::Details {
            media_type: "movie",
            id: 603,
        };
        let t0 = Instant::now();
        let ttl = Duration::from_hours(6);
        let calls = Cell::new(0_usize);

        assert_eq!(
            cache.get(key.clone(), t0, ttl, 1, || {
                calls.set(calls.get() + 1);
                Some(sample_title(603))
            }),
            Some(sample_title(603))
        );
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 2, || {
                calls.set(calls.get() + 1);
                None
            }),
            None
        );
        assert_eq!(calls.get(), 2);
        let mut replacement = sample_title(603);
        replacement.title = "Replacement".to_string();
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 2, || {
                calls.set(calls.get() + 1);
                Some(replacement.clone())
            }),
            Some(replacement)
        );
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 1, || {
                calls.set(calls.get() + 1);
                None
            }),
            None
        );
        assert_eq!(calls.get(), 4);
    }

    #[test]
    fn ttl_cache_keys_distinguish_kind_query_type_and_id() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let calls = Cell::new(0_usize);
        let keys = vec![
            CacheKey::Search {
                media_type: "movie",
                query: "dune".to_string(),
                year: None,
            },
            CacheKey::Search {
                media_type: "tv",
                query: "dune".to_string(),
                year: None,
            },
            CacheKey::Search {
                media_type: "movie",
                query: "inception".to_string(),
                year: None,
            },
            CacheKey::Trending {
                media_type: "movie",
                page: 1,
            },
            CacheKey::Trending {
                media_type: "movie",
                page: 2,
            },
            CacheKey::Popular {
                media_type: "movie",
                page: 1,
            },
        ];
        for (index, key) in keys.iter().enumerate() {
            let id = i64::try_from(index).expect("small index");
            let value = cache.get(key.clone(), t0, ttl, 3, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(id)])
            });
            assert_eq!(value, Some(vec![sample_title(id)]));
        }
        assert_eq!(calls.get(), keys.len());
        for key in &keys {
            assert!(
                cache
                    .get(key.clone(), t0, ttl, 3, || {
                        calls.set(calls.get() + 1);
                        None
                    })
                    .is_some()
            );
        }
        assert_eq!(calls.get(), keys.len());
    }

    #[test]
    fn ttl_cache_returns_clone_and_invalidate_clears() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(512);
        let key = CacheKey::Popular {
            media_type: "tv",
            page: 1,
        };
        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let calls = Cell::new(0_usize);

        let mut first = cache
            .get(key.clone(), t0, ttl, 9, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(1)])
            })
            .expect("first loads");
        first.push(sample_title(999));
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 9, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(2)])
            }),
            Some(vec![sample_title(1)])
        );
        assert_eq!(calls.get(), 1);

        cache.invalidate();
        assert_eq!(
            cache.get(key.clone(), t0, ttl, 9, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(2)])
            }),
            Some(vec![sample_title(2)])
        );
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn ttl_cache_cap_clears_all_when_exceeded() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(2);
        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let calls = Cell::new(0_usize);
        let make_key = |id: i64| CacheKey::Details {
            media_type: "movie",
            id,
        };
        for id in 1..=4 {
            assert!(
                cache
                    .get(make_key(id), t0, ttl, 5, || {
                        calls.set(calls.get() + 1);
                        Some(vec![sample_title(id)])
                    })
                    .is_some()
            );
        }
        let before = calls.get();
        assert_eq!(
            cache.get(make_key(1), t0, ttl, 5, || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(1)])
            }),
            Some(vec![sample_title(1)])
        );
        assert_eq!(calls.get(), before + 1);
    }

    #[test]
    fn ttl_constants_and_key_fingerprint() {
        assert_eq!(LIST_TTL, std::time::Duration::from_mins(15));
        assert_eq!(DETAILS_TTL, std::time::Duration::from_hours(6));
        assert_eq!(CACHE_MAX_ENTRIES, 512);
        assert_eq!(key_fingerprint("key-a"), key_fingerprint("key-a"));
        assert_ne!(key_fingerprint("key-a"), key_fingerprint("key-b"));
        assert_ne!(key_fingerprint("key-a"), key_fingerprint("key-a "));
    }
}
