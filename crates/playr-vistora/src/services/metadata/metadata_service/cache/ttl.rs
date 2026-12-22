use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tracing::debug;

use super::super::model::{TmdbPage, TmdbTitle};
use super::flight::{Flight, FlightGuard, FlightKey};

pub(crate) const LIST_TTL: Duration = Duration::from_mins(15);

pub(crate) const DETAILS_TTL: Duration = Duration::from_hours(6);

pub(super) const CACHE_MAX_ENTRIES: usize = 512;

pub(crate) fn key_fingerprint(key: &str) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum CacheKey {
    Search {
        media_type: &'static str,
        query: String,
        year: Option<i64>,
    },
    PersonSearch {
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
pub(super) struct CacheEntry<V> {
    fetched_at: Instant,
    expires_at: Instant,
    last_used: Instant,
    fingerprint: u64,
    value: Arc<V>,
}

#[derive(Debug)]
pub(crate) struct TtlCache<V> {
    entries: Mutex<HashMap<CacheKey, CacheEntry<V>>>,
    flights: Mutex<HashMap<FlightKey, Arc<Flight<V>>>>,
    max_entries: usize,
}

impl<V> TtlCache<V> {
    pub(super) fn new(max_entries: usize) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            flights: Mutex::new(HashMap::new()),
            max_entries,
        }
    }

    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<CacheKey, CacheEntry<V>>> {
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
    }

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

    pub(super) fn finish_flight(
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

pub(super) fn prune_expired_or_mismatched<V>(
    entries: &mut HashMap<CacheKey, CacheEntry<V>>,
    now: Instant,
    fingerprint: u64,
) {
    entries.retain(|_key, entry| entry.fingerprint == fingerprint && now < entry.expires_at);
}

pub(super) fn evict_least_recently_used<V>(entries: &mut HashMap<CacheKey, CacheEntry<V>>) -> bool {
    let victim = entries
        .iter()
        .min_by_key(|(_key, entry)| (entry.last_used, entry.fetched_at))
        .map(|(key, _entry)| key.clone());
    victim.is_some_and(|key| entries.remove(&key).is_some())
}

pub(crate) struct CacheRequest {
    pub(crate) key: CacheKey,
    pub(crate) now: Instant,
    pub(crate) ttl: Duration,
    pub(crate) fingerprint: u64,
}

impl<V: Clone> TtlCache<V> {
    pub(crate) fn get(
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
        let flight_key = (key.clone(), fingerprint);
        let (flight, is_leader) = self.join_or_start_flight(&flight_key);
        if !is_leader {
            if let Some(shared) = flight.wait() {
                return Some((*shared).clone());
            }
            return self.stale_or_log(&key, now, fingerprint);
        }
        let guard = FlightGuard::new(self, flight_key, flight);
        if let Some(shared) = self.fresh(&key, now, ttl, fingerprint) {
            guard.finish(Some(shared.clone()));
            return Some((*shared).clone());
        }
        let shared = loader().map(Arc::new);
        if let Some(value) = &shared {
            let entry = CacheEntry {
                fetched_at: now,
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

pub(super) static LIST_CACHE: std::sync::OnceLock<TtlCache<TmdbPage>> = std::sync::OnceLock::new();
pub(super) static DETAILS_CACHE: std::sync::OnceLock<TtlCache<TmdbTitle>> =
    std::sync::OnceLock::new();

pub(crate) fn list_cache() -> &'static TtlCache<TmdbPage> {
    LIST_CACHE.get_or_init(|| TtlCache::new(CACHE_MAX_ENTRIES))
}

pub(crate) fn details_cache() -> &'static TtlCache<TmdbTitle> {
    DETAILS_CACHE.get_or_init(|| TtlCache::new(CACHE_MAX_ENTRIES))
}
