use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex};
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
/// term adds an entry), so this caps growth. The cap is strict: a cache
/// never holds more than this many entries. Inserting a new key into a
/// full cache first prunes expired and fingerprint-mismatched entries,
/// then evicts least-recently-used entries one at a time until there is
/// room — it never clears the whole cache (issue #124).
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
    /// `fetched_at + ttl` at store time; the capacity-pressure prune
    /// compares `now` against it (the fresh-hit check still uses
    /// `fetched_at`/`ttl` directly, with saturating arithmetic).
    expires_at: Instant,
    /// Last use (fresh hit or stale serve), for LRU eviction. Never moves
    /// backwards: a caller-supplied `now` earlier than the stored value
    /// leaves it unchanged.
    last_used: Instant,
    fingerprint: u64,
    /// Shared so the entry, an in-flight fetch's outcome, and any
    /// followers waiting on that fetch all reference one loaded value
    /// without cloning it (see the cloning note on [`TtlCache`]).
    value: Arc<V>,
}

/// Key of one in-flight fetch: the cache key plus the API-key fingerprint
/// it is being fetched under, so concurrent misses share a fetch only
/// when they would serve each other's result.
type FlightKey = (CacheKey, u64);

/// One in-flight loader call, shared between its leader and the followers
/// that joined it. The leader sets the outcome exactly once (directly, or
/// via its [`FlightGuard`] when the loader panics); followers block in
/// [`Flight::wait`] holding no locks.
#[derive(Debug)]
enum FlightOutcome<V> {
    Pending,
    /// The leader finished; the inner `None` means its fetch failed.
    Done(Option<Arc<V>>),
}

#[derive(Debug)]
struct Flight<V> {
    outcome: Mutex<FlightOutcome<V>>,
    ready: Condvar,
}

impl<V> Flight<V> {
    const fn new() -> Self {
        Self {
            outcome: Mutex::new(FlightOutcome::Pending),
            ready: Condvar::new(),
        }
    }

    fn wait(&self) -> Option<Arc<V>> {
        let mut outcome = self
            .outcome
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            match &*outcome {
                FlightOutcome::Done(done) => return done.clone(),
                FlightOutcome::Pending => {}
            }
            outcome = self
                .ready
                .wait(outcome)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    fn complete(&self, result: Option<Arc<V>>) {
        {
            let mut outcome = self
                .outcome
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *outcome = FlightOutcome::Done(result);
        }
        self.ready.notify_all();
    }
}

/// Completes a [`Flight`] with a `None` outcome if the leader's loader
/// panics (or the leader otherwise unwinds) before finishing, so followers
/// can never wait forever on a flight whose leader is gone.
struct FlightGuard<'a, V> {
    cache: &'a TtlCache<V>,
    flight_key: FlightKey,
    flight: Arc<Flight<V>>,
    completed: bool,
}

impl<'a, V> FlightGuard<'a, V> {
    const fn new(cache: &'a TtlCache<V>, flight_key: FlightKey, flight: Arc<Flight<V>>) -> Self {
        Self {
            cache,
            flight_key,
            flight,
            completed: false,
        }
    }

    fn finish(mut self, outcome: Option<Arc<V>>) {
        self.completed = true;
        self.cache
            .finish_flight(&self.flight_key, &self.flight, outcome);
    }
}

impl<V> Drop for FlightGuard<'_, V> {
    fn drop(&mut self) {
        if !self.completed {
            self.cache
                .finish_flight(&self.flight_key, &self.flight, None);
        }
    }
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
///   to the strict size cap, below) and is returned, `None` (the
///   fetch/parse failure shape of [`get_json`]) serves the stale entry
///   when one exists under the same fingerprint, else propagates `None`
///   so callers keep their existing empty/`None` behaviour — and caches
///   nothing, so the next call retries the fetch;
/// * fingerprint mismatch: treated as no entry for both hit and stale.
///
/// Capacity (issue #124): the cache never holds more than `max_entries`
/// entries and never clears wholesale. Inserting a *new* key into a full
/// cache evicts expired and fingerprint-mismatched entries first, then
/// least-recently-used entries (by `last_used`, refreshed on fresh hits
/// and stale serves) one at a time until there is room; replacing an
/// existing key never evicts. Expired entries are deliberately kept
/// while the cache is under its cap so stale-on-failure keeps working;
/// they are the first to go only when capacity pressure needs their
/// slots.
///
/// Locking mirrors [`ApiKeyCache`] (a `Mutex` behind `OnceLock`, poison
/// recovered via `into_inner`) with one deliberate difference: no lock
/// is held across `loader`. These loaders are 30 s network requests, and
/// holding a lock across one would block fresh hits for unrelated keys
/// behind a slow fetch. Instead, concurrent misses for the same
/// `(key, fingerprint)` single-flight (#124): the first caller (the
/// leader) runs its `loader` unlocked and publishes the outcome on a
/// shared [`Flight`]; followers block on the flight's `Condvar` holding
/// no locks, then take the leader's result — or, when the leader's fetch
/// failed, apply the same stale fallback without running their own
/// `loader` in this call (the next call retries). Unrelated keys never
/// wait on a flight. `loader` must not re-enter this cache for the same
/// key: the leader's own re-entrant call would join its own flight.
///
/// Cloning: values are held as `Arc<V>` internally, so storing a loaded
/// value, publishing it to followers, and serving it to the next caller
/// share one allocation. `get` still returns an owned `V` (one clone at
/// the boundary) because every caller needs owned values —
/// `search`/`search_person` move `page.titles` out, and `details`,
/// `trending_page` and `popular_page` return owned `TmdbTitle`/
/// `TmdbPage` from `pub(crate)` APIs — so returning `Arc<V>` would
/// cascade signature changes through the metadata service for no
/// reduction in boundary clones on the search path. The remaining clone
/// per hit is the same one this cache always made.
#[derive(Debug)]
pub(super) struct TtlCache<V> {
    entries: Mutex<HashMap<CacheKey, CacheEntry<V>>>,
    /// In-flight fetches by `(key, fingerprint)`; see the type docs.
    flights: Mutex<HashMap<FlightKey, Arc<Flight<V>>>>,
    max_entries: usize,
}

impl<V> TtlCache<V> {
    fn new(max_entries: usize) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            flights: Mutex::new(HashMap::new()),
            max_entries,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<CacheKey, CacheEntry<V>>> {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn flights_lock(&self) -> std::sync::MutexGuard<'_, HashMap<FlightKey, Arc<Flight<V>>>> {
        self.flights
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn invalidate(&self) {
        self.lock().clear();
        // In-flight fetches are left to complete: their waiters already
        // hold the flight, and a leader finishing after invalidation may
        // store its result — the same race the pre-single-flight cache
        // had, bounded by the fingerprint check on every read. Clearing
        // the flight map would only let a duplicate fetch start.
    }

    /// The fresh entry for `key` under `fingerprint`, refreshing its LRU
    /// timestamp; `None` on miss, expiry, or fingerprint mismatch (the
    /// entry is left in place for the stale fallback and for `insert`
    /// to replace).
    fn fresh(
        &self,
        key: &CacheKey,
        now: Instant,
        ttl: Duration,
        fingerprint: u64,
    ) -> Option<Arc<V>> {
        let mut entries = self.lock();
        let shared = entries.get_mut(key).and_then(|entry| {
            if entry.fingerprint == fingerprint
                && now.saturating_duration_since(entry.fetched_at) < ttl
            {
                if now > entry.last_used {
                    entry.last_used = now;
                }
                Some(entry.value.clone())
            } else {
                None
            }
        });
        drop(entries);
        shared
    }

    /// The stale entry for `key` under `fingerprint`, whatever its age,
    /// refreshing its LRU timestamp.
    fn stale(&self, key: &CacheKey, now: Instant, fingerprint: u64) -> Option<Arc<V>> {
        let mut entries = self.lock();
        let shared = entries.get_mut(key).and_then(|entry| {
            if entry.fingerprint == fingerprint {
                if now > entry.last_used {
                    entry.last_used = now;
                }
                Some(entry.value.clone())
            } else {
                None
            }
        });
        drop(entries);
        shared
    }

    /// Store `entry` for `key` under the strict `max_entries` cap (see
    /// the type docs for the eviction order). A zero cap stores nothing.
    fn insert(&self, key: CacheKey, now: Instant, entry: CacheEntry<V>) {
        if self.max_entries == 0 {
            return;
        }
        let mut entries = self.lock();
        if !entries.contains_key(&key) && entries.len() >= self.max_entries {
            let before = entries.len();
            prune_expired_or_mismatched(&mut entries, now, entry.fingerprint);
            while entries.len() >= self.max_entries {
                if !evict_least_recently_used(&mut entries) {
                    break;
                }
            }
            if entries.len() < before {
                debug!(
                    len = entries.len(),
                    max = self.max_entries,
                    evicted = before - entries.len(),
                    "metadata: TMDB cache at cap; evicted expired/LRU entries"
                );
            }
        }
        entries.insert(key, entry);
    }

    /// Join the in-flight fetch for `flight_key`, or start one as its
    /// leader. Returns the flight and whether this caller leads it.
    fn join_or_start_flight(&self, flight_key: &FlightKey) -> (Arc<Flight<V>>, bool) {
        let mut flights = self.flights_lock();
        let existing = flights.get(flight_key).cloned();
        if let Some(existing) = existing {
            drop(flights);
            return (existing, false);
        }
        let flight = Arc::new(Flight::new());
        flights.insert(flight_key.clone(), flight.clone());
        drop(flights);
        (flight, true)
    }

    /// Withdraw `flight` from the in-flight map (if it is still the
    /// registered flight for its key) and publish its outcome. Removal
    /// happens first so a caller arriving afterwards either fresh-hits
    /// the just-stored entry or starts a new flight and retries.
    fn finish_flight(
        &self,
        flight_key: &FlightKey,
        flight: &Arc<Flight<V>>,
        outcome: Option<Arc<V>>,
    ) {
        {
            let mut flights = self.flights_lock();
            if flights
                .get(flight_key)
                .is_some_and(|registered| Arc::ptr_eq(registered, flight))
            {
                flights.remove(flight_key);
            }
        }
        flight.complete(outcome);
    }
}

/// Remove every entry expired at `now` (per its stored `expires_at`) or
/// carrying a different `fingerprint`. Called only under capacity
/// pressure (see [`TtlCache::insert`]), so expired entries otherwise
/// survive to serve the stale fallback.
fn prune_expired_or_mismatched<V>(
    entries: &mut HashMap<CacheKey, CacheEntry<V>>,
    now: Instant,
    fingerprint: u64,
) {
    entries.retain(|_key, entry| entry.fingerprint == fingerprint && now < entry.expires_at);
}

/// Remove the least-recently-used entry (oldest `last_used`, then oldest
/// `fetched_at`). Returns `false` when the map is empty.
fn evict_least_recently_used<V>(entries: &mut HashMap<CacheKey, CacheEntry<V>>) -> bool {
    let victim = entries
        .iter()
        .min_by_key(|(_key, entry)| (entry.last_used, entry.fetched_at))
        .map(|(key, _entry)| key.clone());
    victim.is_some_and(|key| entries.remove(&key).is_some())
}

/// One TTL-cache lookup request, bundled so [`TtlCache::get`] stays
/// within the argument budget: key, freshness parameters, and the
/// API-key fingerprint validity tag.
pub(super) struct CacheRequest {
    pub(super) key: CacheKey,
    pub(super) now: Instant,
    pub(super) ttl: Duration,
    pub(super) fingerprint: u64,
}

impl<V: Clone> TtlCache<V> {
    pub(super) fn get(
        &self,
        request: CacheRequest,
        loader: impl FnOnce() -> Option<V>,
    ) -> Option<V> {
        let CacheRequest {
            key,
            now,
            ttl,
            fingerprint,
        } = request;
        if let Some(shared) = self.fresh(&key, now, ttl, fingerprint) {
            return Some((*shared).clone());
        }
        // Miss/expired/mismatched: single-flight per (key, fingerprint)
        // with no lock held across `loader` (see type docs).
        let flight_key = (key.clone(), fingerprint);
        let (flight, is_leader) = self.join_or_start_flight(&flight_key);
        if !is_leader {
            if let Some(shared) = flight.wait() {
                return Some((*shared).clone());
            }
            // The leader's fetch failed: stale fallback only; this
            // caller's loader does not run (the next call retries).
            return self.stale_or_log(&key, now, fingerprint);
        }
        let guard = FlightGuard::new(self, flight_key, flight);
        // Re-check now that this flight is registered: a previous leader
        // may have stored a fresh entry and removed its flight between
        // our first `fresh` check above and `join_or_start_flight`
        // registering this flight, in which case we would otherwise run
        // a duplicate fetch despite the fresh entry now existing.
        // Publish the fresh value so any followers of this flight wake
        // with it instead of waiting for a fetch that will not happen.
        if let Some(shared) = self.fresh(&key, now, ttl, fingerprint) {
            guard.finish(Some(shared.clone()));
            return Some((*shared).clone());
        }
        let shared = loader().map(Arc::new);
        if let Some(value) = &shared {
            let entry = CacheEntry {
                fetched_at: now,
                // `checked_add` falls back to `now` (already expired)
                // only at an unreachable `Instant` overflow.
                expires_at: now.checked_add(ttl).unwrap_or(now),
                last_used: now,
                fingerprint,
                value: value.clone(),
            };
            self.insert(key.clone(), now, entry);
        }
        let fetched = shared.clone();
        guard.finish(shared);
        fetched.map_or_else(
            || self.stale_or_log(&key, now, fingerprint),
            |value| Some((*value).clone()),
        )
    }

    /// The stale serve for a failed fetch, with the existing debug log.
    /// Re-reads the entry so a concurrently stored fresh entry (which the
    /// fingerprint check still applies to) wins too.
    fn stale_or_log(&self, key: &CacheKey, now: Instant, fingerprint: u64) -> Option<V> {
        let stale = self
            .stale(key, now, fingerprint)
            .map(|shared| (*shared).clone());
        if stale.is_some() {
            debug!("metadata: TMDB fetch failed; serving stale cached result");
        }
        stale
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

        let first = cache.get(
            CacheRequest {
                key: key.clone(),
                now: t0,
                ttl,
                fingerprint: 1,
            },
            || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(1)])
            },
        );
        assert_eq!(first, Some(vec![sample_title(1)]));
        assert_eq!(calls.get(), 1);

        let second = cache.get(
            CacheRequest {
                key: key.clone(),
                now: t0 + Duration::from_mins(14),
                ttl,
                fingerprint: 1,
            },
            || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(2)])
            },
        );
        assert_eq!(second, Some(vec![sample_title(1)]));
        assert_eq!(calls.get(), 1);

        let third = cache.get(
            CacheRequest {
                key: key.clone(),
                now: t0 + ttl,
                ttl,
                fingerprint: 1,
            },
            || {
                calls.set(calls.get() + 1);
                Some(vec![sample_title(2)])
            },
        );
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
            cache.get(
                CacheRequest {
                    key: key.clone(),
                    now: t0,
                    ttl,
                    fingerprint: 7
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(vec![sample_title(1)])
                }
            ),
            Some(vec![sample_title(1)])
        );
        let stale = cache.get(
            CacheRequest {
                key: key.clone(),
                now: t0 + ttl + Duration::from_secs(5),
                ttl,
                fingerprint: 7,
            },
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
                empty_cache.get(
                    CacheRequest {
                        key: key.clone(),
                        now: t0,
                        ttl,
                        fingerprint: 7
                    },
                    || {
                        miss_calls.set(miss_calls.get() + 1);
                        None
                    }
                ),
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
            cache.get(
                CacheRequest {
                    key: key.clone(),
                    now: t0,
                    ttl,
                    fingerprint: 1
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(sample_title(603))
                }
            ),
            Some(sample_title(603))
        );
        assert_eq!(
            cache.get(
                CacheRequest {
                    key: key.clone(),
                    now: t0,
                    ttl,
                    fingerprint: 2
                },
                || {
                    calls.set(calls.get() + 1);
                    None
                }
            ),
            None
        );
        assert_eq!(calls.get(), 2);
        let mut replacement = sample_title(603);
        replacement.title = "Replacement".to_string();
        assert_eq!(
            cache.get(
                CacheRequest {
                    key: key.clone(),
                    now: t0,
                    ttl,
                    fingerprint: 2
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(replacement.clone())
                }
            ),
            Some(replacement)
        );
        assert_eq!(
            cache.get(
                CacheRequest {
                    key: key.clone(),
                    now: t0,
                    ttl,
                    fingerprint: 1
                },
                || {
                    calls.set(calls.get() + 1);
                    None
                }
            ),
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
            let value = cache.get(
                CacheRequest {
                    key: key.clone(),
                    now: t0,
                    ttl,
                    fingerprint: 3,
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(vec![sample_title(id)])
                },
            );
            assert_eq!(value, Some(vec![sample_title(id)]));
        }
        assert_eq!(calls.get(), keys.len());
        for key in &keys {
            assert!(
                cache
                    .get(
                        CacheRequest {
                            key: key.clone(),
                            now: t0,
                            ttl,
                            fingerprint: 3,
                        },
                        || {
                            calls.set(calls.get() + 1);
                            None
                        }
                    )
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
            .get(
                CacheRequest {
                    key: key.clone(),
                    now: t0,
                    ttl,
                    fingerprint: 9,
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(vec![sample_title(1)])
                },
            )
            .expect("first loads");
        first.push(sample_title(999));
        assert_eq!(
            cache.get(
                CacheRequest {
                    key: key.clone(),
                    now: t0,
                    ttl,
                    fingerprint: 9
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(vec![sample_title(2)])
                }
            ),
            Some(vec![sample_title(1)])
        );
        assert_eq!(calls.get(), 1);

        cache.invalidate();
        assert_eq!(
            cache.get(
                CacheRequest {
                    key: key.clone(),
                    now: t0,
                    ttl,
                    fingerprint: 9
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(vec![sample_title(2)])
                }
            ),
            Some(vec![sample_title(2)])
        );
        assert_eq!(calls.get(), 2);
    }

    fn details_key(id: i64) -> CacheKey {
        CacheKey::Details {
            media_type: "movie",
            id,
        }
    }

    #[test]
    fn ttl_cache_cap_is_exact_and_evicts_only_lru_never_all() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(2);
        let t0 = Instant::now();
        let ttl = Duration::from_mins(15);
        let calls = Cell::new(0_usize);
        let load = |cache: &TtlCache<Vec<TmdbTitle>>, id: i64, at: Instant| {
            cache.get(
                CacheRequest {
                    key: details_key(id),
                    now: at,
                    ttl,
                    fingerprint: 5,
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(vec![sample_title(id)])
                },
            )
        };
        // Exactly `max_entries` distinct entries are all kept.
        assert_eq!(
            load(&cache, 1, t0),
            Some(vec![sample_title(1)]),
            "first insert"
        );
        assert_eq!(
            load(&cache, 2, t0 + Duration::from_secs(10)),
            Some(vec![sample_title(2)]),
            "second insert fills the cap"
        );
        assert_eq!(cache.lock().len(), 2, "cap reached exactly");
        // Touch id 1 so id 2 becomes the least recently used entry.
        assert_eq!(
            load(&cache, 1, t0 + Duration::from_secs(20)),
            Some(vec![sample_title(1)]),
            "id 1 fresh hit"
        );
        assert_eq!(calls.get(), 2, "fresh hits must not call the loader");
        // One more distinct entry evicts only id 2 — never a wholesale
        // clear that would also lose the fresh id 1.
        assert_eq!(
            load(&cache, 3, t0 + Duration::from_secs(30)),
            Some(vec![sample_title(3)]),
            "insert past the cap"
        );
        assert_eq!(cache.lock().len(), 2, "cap stays exactly max_entries");
        let later = t0 + Duration::from_secs(40);
        assert_eq!(
            load(&cache, 1, later),
            Some(vec![sample_title(1)]),
            "recently used id 1 survives"
        );
        assert_eq!(
            load(&cache, 3, later),
            Some(vec![sample_title(3)]),
            "just-inserted id 3 survives"
        );
        assert_eq!(calls.get(), 3, "survivors are fresh hits");
        assert_eq!(
            load(&cache, 2, later),
            Some(vec![sample_title(2)]),
            "evicted id 2 reloads"
        );
        assert_eq!(calls.get(), 4, "only the evicted entry reloads");
        assert_eq!(cache.lock().len(), 2, "cap still exact after reload");
    }

    #[test]
    fn ttl_cache_never_exceeds_cap_over_many_inserts() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(3);
        let t0 = Instant::now();
        let ttl = Duration::from_mins(15);
        let calls = Cell::new(0_usize);
        for id in 1..=10_i64 {
            let at = t0 + Duration::from_secs(u64::try_from(id).expect("small id") * 10);
            assert_eq!(
                cache.get(
                    CacheRequest {
                        key: details_key(id),
                        now: at,
                        ttl,
                        fingerprint: 5
                    },
                    || {
                        calls.set(calls.get() + 1);
                        Some(vec![sample_title(id)])
                    }
                ),
                Some(vec![sample_title(id)]),
                "insert id {id}"
            );
            assert!(
                cache.lock().len() <= 3,
                "len after inserting id {id} exceeds the cap"
            );
        }
        assert_eq!(cache.lock().len(), 3, "full at exactly the cap");
        assert_eq!(calls.get(), 10);
        // The three most recent entries survive: eviction is one-by-one,
        // so no insert ever cleared the whole cache.
        let later = t0 + Duration::from_secs(200);
        for id in 8..=10_i64 {
            assert_eq!(
                cache.get(
                    CacheRequest {
                        key: details_key(id),
                        now: later,
                        ttl,
                        fingerprint: 5
                    },
                    || {
                        calls.set(calls.get() + 1);
                        None
                    }
                ),
                Some(vec![sample_title(id)]),
                "id {id} still cached"
            );
        }
        assert_eq!(calls.get(), 10, "survivors are fresh hits");
    }

    #[test]
    fn ttl_cache_insert_at_cap_prunes_expired_and_keeps_fresh() {
        use std::cell::Cell;
        use std::time::Duration;

        // Expired entries are kept under the cap for the stale fallback
        // (covered elsewhere), but under capacity pressure they are
        // pruned before any fresh entry is considered for eviction.
        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(3);
        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        let calls = Cell::new(0_usize);
        let load = |cache: &TtlCache<Vec<TmdbTitle>>, id: i64, at: Instant| {
            cache.get(
                CacheRequest {
                    key: details_key(id),
                    now: at,
                    ttl,
                    fingerprint: 5,
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(vec![sample_title(id)])
                },
            )
        };
        assert_eq!(load(&cache, 1, t0), Some(vec![sample_title(1)]));
        assert_eq!(load(&cache, 2, t0), Some(vec![sample_title(2)]));
        assert_eq!(
            load(&cache, 3, t0 + Duration::from_secs(50)),
            Some(vec![sample_title(3)]),
            "id 3 fetched later, fills the cap"
        );
        assert_eq!(cache.lock().len(), 3);
        // At t0+61 ids 1 and 2 are expired (61s >= 60s ttl), id 3 is
        // fresh (11s). Inserting id 4 prunes the expired pair.
        assert_eq!(
            load(&cache, 4, t0 + Duration::from_secs(61)),
            Some(vec![sample_title(4)]),
            "insert at cap with expired entries present"
        );
        assert_eq!(
            cache.lock().len(),
            2,
            "expired ids 1 and 2 pruned, fresh id 3 and new id 4 remain"
        );
        let later = t0 + Duration::from_secs(62);
        assert_eq!(load(&cache, 3, later), Some(vec![sample_title(3)]));
        assert_eq!(load(&cache, 4, later), Some(vec![sample_title(4)]));
        assert_eq!(calls.get(), 4, "fresh survivors are hits");
        assert_eq!(
            load(&cache, 1, later),
            Some(vec![sample_title(1)]),
            "pruned id 1 reloads"
        );
        assert_eq!(calls.get(), 5);
    }

    #[test]
    fn ttl_cache_insert_at_cap_prunes_mismatched_before_fresh() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(3);
        let t0 = Instant::now();
        let ttl = Duration::from_mins(15);
        let calls = Cell::new(0_usize);
        let load = |cache: &TtlCache<Vec<TmdbTitle>>, id: i64, at: Instant, fingerprint: u64| {
            cache.get(
                CacheRequest {
                    key: details_key(id),
                    now: at,
                    ttl,
                    fingerprint,
                },
                || {
                    calls.set(calls.get() + 1);
                    Some(vec![sample_title(id)])
                },
            )
        };
        assert_eq!(load(&cache, 1, t0, 1), Some(vec![sample_title(1)]));
        assert_eq!(
            load(&cache, 2, t0 + Duration::from_secs(10), 2),
            Some(vec![sample_title(2)])
        );
        assert_eq!(
            load(&cache, 3, t0 + Duration::from_secs(20), 2),
            Some(vec![sample_title(3)]),
            "cap filled under fingerprint 2"
        );
        // Inserting under fingerprint 2 at cap prunes only the
        // fingerprint-1 entry; the fresh fingerprint-2 entries remain.
        assert_eq!(
            load(&cache, 4, t0 + Duration::from_secs(30), 2),
            Some(vec![sample_title(4)])
        );
        assert_eq!(cache.lock().len(), 3, "only the mismatched entry went");
        let later = t0 + Duration::from_secs(40);
        for id in [2, 3, 4] {
            assert_eq!(
                load(&cache, id, later, 2),
                Some(vec![sample_title(id)]),
                "id {id} survives as a fresh hit"
            );
        }
        assert_eq!(calls.get(), 4);
        assert_eq!(
            load(&cache, 1, later, 1),
            Some(vec![sample_title(1)]),
            "pruned fingerprint-1 entry reloads under its own fingerprint"
        );
        assert_eq!(calls.get(), 5);
    }

    #[test]
    fn ttl_cache_zero_cap_stores_nothing_but_returns_loaded_value() {
        use std::cell::Cell;
        use std::time::Duration;

        let cache: TtlCache<Vec<TmdbTitle>> = TtlCache::new(0);
        let t0 = Instant::now();
        let ttl = Duration::from_mins(15);
        let calls = Cell::new(0_usize);
        for _ in 0..2 {
            assert_eq!(
                cache.get(
                    CacheRequest {
                        key: details_key(1),
                        now: t0,
                        ttl,
                        fingerprint: 5
                    },
                    || {
                        calls.set(calls.get() + 1);
                        Some(vec![sample_title(1)])
                    }
                ),
                Some(vec![sample_title(1)]),
                "loaded value is still returned"
            );
            assert_eq!(cache.lock().len(), 0, "zero cap stores nothing");
        }
        assert_eq!(calls.get(), 2, "nothing cached: every call loads");
    }

    fn release_gate() -> Arc<(Mutex<bool>, Condvar)> {
        Arc::new((Mutex::new(false), Condvar::new()))
    }

    fn wait_for_release(gate: &Arc<(Mutex<bool>, Condvar)>) {
        let (lock, released) = &**gate;
        let mut open = lock.lock().expect("gate lock poisoned");
        while !*open {
            let (guard, timeout) = released
                .wait_timeout(open, Duration::from_secs(5))
                .expect("gate lock poisoned");
            open = guard;
            if timeout.timed_out() {
                break;
            }
        }
        drop(open);
    }

    fn open_gate(gate: &Arc<(Mutex<bool>, Condvar)>) {
        let (lock, released) = &**gate;
        *lock.lock().expect("gate lock poisoned") = true;
        released.notify_all();
    }

    /// Poll until the leader has entered its loader (bounded, so a
    /// broken flight fails the test instead of hanging it).
    fn wait_until_loaded(calls: &std::sync::atomic::AtomicUsize) {
        use std::sync::atomic::Ordering;
        let deadline = Instant::now() + Duration::from_secs(5);
        while calls.load(Ordering::SeqCst) == 0 {
            assert!(Instant::now() < deadline, "leader never entered its loader");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn ttl_cache_concurrent_misses_for_one_key_share_one_fetch() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let cache = Arc::new(TtlCache::<Vec<TmdbTitle>>::new(512));
        let calls = Arc::new(AtomicUsize::new(0));
        let gate = release_gate();
        let t0 = Instant::now();
        let ttl = Duration::from_mins(15);
        let mut handles = Vec::new();
        for _ in 0..8 {
            let cache = cache.clone();
            let calls = calls.clone();
            let gate = gate.clone();
            handles.push(std::thread::spawn(move || {
                cache.get(
                    CacheRequest {
                        key: details_key(7),
                        now: t0,
                        ttl,
                        fingerprint: 5,
                    },
                    move || {
                        calls.fetch_add(1, Ordering::SeqCst);
                        wait_for_release(&gate);
                        Some(vec![sample_title(7)])
                    },
                )
            }));
        }
        wait_until_loaded(&calls);
        // Give every follower time to join the flight before releasing
        // the leader; a thread arriving later still fresh-hits, so the
        // single-fetch assertion holds either way.
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "only the leader runs its loader while followers wait"
        );
        open_gate(&gate);
        for handle in handles {
            assert_eq!(
                handle.join().expect("worker panicked"),
                Some(vec![sample_title(7)]),
                "every caller gets the leader's result"
            );
        }
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "followers shared the one fetch"
        );
    }

    #[test]
    fn ttl_cache_unrelated_key_is_not_blocked_by_inflight_fetch() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let cache = Arc::new(TtlCache::<Vec<TmdbTitle>>::new(512));
        let calls = Arc::new(AtomicUsize::new(0));
        let gate = release_gate();
        let t0 = Instant::now();
        let ttl = Duration::from_mins(15);
        let worker = {
            let cache = cache.clone();
            let calls = calls.clone();
            let gate = gate.clone();
            std::thread::spawn(move || {
                cache.get(
                    CacheRequest {
                        key: details_key(1),
                        now: t0,
                        ttl,
                        fingerprint: 5,
                    },
                    move || {
                        calls.fetch_add(1, Ordering::SeqCst);
                        wait_for_release(&gate);
                        Some(vec![sample_title(1)])
                    },
                )
            })
        };
        wait_until_loaded(&calls);
        // A fetch for an unrelated key completes while id 1 is still in
        // flight: no lock is held across the leader's loader.
        let started = Instant::now();
        let other = cache.get(
            CacheRequest {
                key: details_key(2),
                now: t0,
                ttl,
                fingerprint: 5,
            },
            || Some(vec![sample_title(2)]),
        );
        assert_eq!(other, Some(vec![sample_title(2)]));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "unrelated key blocked behind the in-flight fetch: {:?}",
            started.elapsed()
        );
        open_gate(&gate);
        assert_eq!(
            worker.join().expect("worker panicked"),
            Some(vec![sample_title(1)])
        );
    }

    #[test]
    fn ttl_cache_follower_gets_stale_when_leader_fetch_fails() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        let cache = Arc::new(TtlCache::<Vec<TmdbTitle>>::new(512));
        let t0 = Instant::now();
        let ttl = Duration::from_secs(60);
        assert_eq!(
            cache.get(
                CacheRequest {
                    key: details_key(9),
                    now: t0,
                    ttl,
                    fingerprint: 5
                },
                || { Some(vec![sample_title(9)]) }
            ),
            Some(vec![sample_title(9)]),
            "seed the entry that will go stale"
        );
        let calls = Arc::new(AtomicUsize::new(0));
        let gate = release_gate();
        let later = t0 + ttl + Duration::from_secs(5);
        let mut handles = Vec::new();
        for _ in 0..2 {
            let cache = cache.clone();
            let calls = calls.clone();
            let gate = gate.clone();
            handles.push(std::thread::spawn(move || {
                cache.get(
                    CacheRequest {
                        key: details_key(9),
                        now: later,
                        ttl,
                        fingerprint: 5,
                    },
                    move || {
                        calls.fetch_add(1, Ordering::SeqCst);
                        wait_for_release(&gate);
                        None
                    },
                )
            }));
        }
        wait_until_loaded(&calls);
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "one fetch in flight for the expired key"
        );
        open_gate(&gate);
        for handle in handles {
            assert_eq!(
                handle.join().expect("worker panicked"),
                Some(vec![sample_title(9)]),
                "leader and follower both serve the stale entry"
            );
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn ttl_cache_threads_released_together_fetch_once() {
        // Regression for the leader re-check race in `get`: a thread can
        // miss its first `fresh` check, then have a previous leader store
        // a fresh entry and remove its flight before this thread
        // registers its own flight — becoming a second leader. The
        // re-check after registration must turn that into a fresh hit so
        // the loader still runs exactly once. The precise interleaving
        // has no deterministic seam (there is no hook between the two
        // checks to stall a thread in), so this releases all threads
        // from one barrier with an immediate loader to maximize
        // contention across the window; with the re-check, exactly one
        // fetch per round holds by construction (followers share the
        // leader's result, latecomers fresh-hit or re-check-hit).
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::Duration;

        const THREADS: usize = 8;
        for round in 0..25 {
            let cache = Arc::new(TtlCache::<Vec<TmdbTitle>>::new(512));
            let calls = Arc::new(AtomicUsize::new(0));
            let barrier = Arc::new(std::sync::Barrier::new(THREADS));
            let t0 = Instant::now();
            let ttl = Duration::from_mins(15);
            let mut handles = Vec::new();
            for _ in 0..THREADS {
                let cache = cache.clone();
                let calls = calls.clone();
                let barrier = barrier.clone();
                handles.push(std::thread::spawn(move || {
                    barrier.wait();
                    cache.get(
                        CacheRequest {
                            key: details_key(11),
                            now: t0,
                            ttl,
                            fingerprint: 5,
                        },
                        move || {
                            calls.fetch_add(1, Ordering::SeqCst);
                            Some(vec![sample_title(11)])
                        },
                    )
                }));
            }
            for handle in handles {
                assert_eq!(
                    handle.join().expect("worker panicked"),
                    Some(vec![sample_title(11)]),
                    "round {round}: every thread gets the value"
                );
            }
            assert_eq!(
                calls.load(Ordering::SeqCst),
                1,
                "round {round}: exactly one fetch despite the race window"
            );
        }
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
