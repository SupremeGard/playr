use std::sync::{Arc, Condvar, Mutex};

use super::*;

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
