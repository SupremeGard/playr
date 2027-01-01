use super::*;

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
    assert_eq!(
        load(&cache, 1, t0 + Duration::from_secs(20)),
        Some(vec![sample_title(1)]),
        "id 1 fresh hit"
    );
    assert_eq!(calls.get(), 2, "fresh hits must not call the loader");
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
