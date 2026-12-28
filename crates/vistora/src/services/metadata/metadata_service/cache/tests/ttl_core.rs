use super::*;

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
