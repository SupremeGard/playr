use super::*;

#[test]
fn schedule_coalesces_pending_snapshot_to_latest_value() {
    let writes = Arc::new(Mutex::new(Vec::new()));
    let recorded = writes.clone();
    let queue = PersistQueue::with_writer(move |_ctx, payload| {
        recorded
            .lock()
            .expect("writes lock")
            .push(payload_label(payload));
        Ok(())
    });
    let ctx = test_ctx("alice", "/root-a");

    let key = queue
        .schedule(&ctx, settings("v1"), PersistErrorReport::Silent)
        .expect("first schedule starts worker");
    assert!(
        queue
            .schedule(&ctx, settings("v2"), PersistErrorReport::Silent)
            .is_none(),
        "pending key coalesces instead of spawning another worker"
    );
    assert!(
        queue
            .schedule(&ctx, settings("v3"), PersistErrorReport::Silent)
            .is_none()
    );
    assert_eq!(queue.pending_count(), 1, "one merged pending snapshot");

    let outcome = queue.run_worker(&key);
    assert!(outcome.last_report.is_none());
    assert_eq!(
        *writes.lock().expect("writes lock"),
        vec!["v3".to_string()],
        "only the latest snapshot is written"
    );
    assert_eq!(queue.pending_count(), 0);
}

#[test]
fn payload_merge_keeps_latest_snapshot_and_appends_watchlist_changes() {
    let merged = settings("v1").merge(settings("v2"));
    assert_eq!(payload_label(&merged), "v2");
    let item = WatchlistItem {
        id: "a".to_string(),
        title: "Alpha".to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: None,
        play_target: None,
        added_at: 1,
    };
    let merged = PersistPayload::Watchlist(vec![WatchlistChange::Add(item.clone())]).merge(
        PersistPayload::Watchlist(vec![WatchlistChange::Remove("a".to_string())]),
    );
    match merged {
        PersistPayload::Watchlist(changes) => assert_eq!(
            changes,
            vec![
                WatchlistChange::Add(item),
                WatchlistChange::Remove("a".to_string())
            ],
            "ordered mutation batches preserve earlier intents"
        ),
        other => panic!("expected watchlist payload, got {other:?}"),
    }
}

#[test]
fn worker_serializes_in_flight_and_newer_generations_without_loss() {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let writes = Arc::new(Mutex::new(Vec::new()));
    let recorded = writes.clone();
    let queue = PersistQueue::with_writer(move |_ctx, payload| {
        let label = payload_label(payload);
        if label == "v1" {
            entered_tx.send(()).expect("send entered");
            release_rx
                .lock()
                .expect("release lock")
                .recv()
                .expect("recv release");
        }
        recorded.lock().expect("writes lock").push(label);
        Ok(())
    });
    let ctx = test_ctx("alice", "/root-a");
    let key = queue
        .schedule(
            &ctx,
            PersistPayload::SearchRecents(vec!["v1".to_string()]),
            PersistErrorReport::Silent,
        )
        .expect("start worker");
    let worker_queue = queue.clone();
    let worker_key = key.clone();
    let handle = std::thread::spawn(move || worker_queue.run_worker(&worker_key));
    entered_rx.recv().expect("worker entered writer");

    assert!(
        queue
            .schedule(
                &ctx,
                PersistPayload::SearchRecents(vec!["v2".to_string()]),
                PersistErrorReport::Silent,
            )
            .is_none(),
        "schedule during an in-flight write queues on the same worker"
    );
    release_tx.send(()).expect("send release");
    let outcome = handle.join().expect("worker thread joins");
    assert!(outcome.last_report.is_none());
    assert_eq!(
        *writes.lock().expect("writes lock"),
        vec!["v1".to_string(), "v2".to_string()],
        "in-flight older write lands before the newer generation"
    );
    assert_eq!(queue.pending_count(), 0);
}

#[test]
fn flush_orders_profile_scoped_writes_and_drains_newer_schedules() {
    let writes = Arc::new(Mutex::new(Vec::new()));
    let recorded = writes.clone();
    let queue_holder: Arc<Mutex<Option<PersistQueue>>> = Arc::new(Mutex::new(None));
    let holder = queue_holder.clone();
    let queue = PersistQueue::with_writer(move |ctx, payload| {
        let label = payload_label(payload);
        recorded
            .lock()
            .expect("writes lock")
            .push((ctx.slug().map(ToString::to_string), label.clone()));
        if label == "alice-v1"
            && let Some(queue) = holder.lock().expect("holder lock").as_ref()
        {
            queue.schedule(
                &test_ctx("alice", "/root-a"),
                settings("alice-v2"),
                PersistErrorReport::Silent,
            );
        }
        Ok(())
    });
    *queue_holder.lock().expect("holder lock") = Some(queue.clone());

    let alice = test_ctx("alice", "/root-a");
    let bob = test_ctx("bob", "/root-b");
    let alice_key = queue
        .schedule(&alice, settings("alice-v1"), PersistErrorReport::Silent)
        .expect("alice key");
    let bob_key = queue
        .schedule(&bob, settings("bob-final"), PersistErrorReport::Silent)
        .expect("bob key");
    assert_ne!(
        alice_key, bob_key,
        "different profiles get independent coalescing keys"
    );

    let report = queue.flush_pending(FlushMode::Write);
    assert!(report.is_none());
    assert_eq!(
        *writes.lock().expect("writes lock"),
        vec![
            (Some("alice".to_string()), "alice-v1".to_string()),
            (Some("bob".to_string()), "bob-final".to_string()),
            (Some("alice".to_string()), "alice-v2".to_string()),
        ],
        "writes preserve profile context and drain a newer schedule without loss"
    );
    assert_eq!(queue.pending_count(), 0);
}

#[test]
fn keys_isolate_state_files_and_state_roots() {
    let alice = test_ctx("alice", "/root-a");
    let alice_other_root = test_ctx("alice", "/root-b");
    let key = PersistKey::new(&alice, StateFile::Settings);
    assert_ne!(key, PersistKey::new(&alice, StateFile::Watchlist));
    assert_ne!(key, PersistKey::new(&alice_other_root, StateFile::Settings));
    assert_ne!(
        PersistKey::new(&test_ctx("alice", "/root-a"), StateFile::Settings),
        PersistKey::new(&test_ctx("bob", "/root-a"), StateFile::Settings)
    );
}

#[test]
fn blocked_flush_drops_pending_without_writing() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let queue = PersistQueue::with_writer(move |_ctx, _payload| {
        counter.fetch_add(1, Ordering::SeqCst);
        Ok(())
    });
    let ctx = test_ctx("alice", "/root-a");
    let key = queue
        .schedule(&ctx, settings("blocked"), PersistErrorReport::Silent)
        .expect("start worker");
    drop(key);

    assert!(queue.flush_pending(FlushMode::Drop).is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 0, "drop writes nothing");
    assert_eq!(queue.pending_count(), 0, "pending payload dropped");
    assert!(queue.flush_pending(FlushMode::Write).is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 0, "no later write either");
}

#[test]
fn failing_writer_is_logged_reported_and_queue_stays_usable() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let queue = PersistQueue::with_writer(move |_ctx, _payload| {
        counter.fetch_add(1, Ordering::SeqCst);
        Err(ServiceError::Validation("disk full".to_string()))
    });
    let ctx = test_ctx("alice", "/root-a");
    let key = queue
        .schedule(
            &ctx,
            PersistPayload::Watchlist(vec![WatchlistChange::Remove("x".to_string())]),
            PersistErrorReport::Watchlist,
        )
        .expect("start worker");
    let outcome = queue.run_worker(&key);
    assert_eq!(
        outcome.last_report,
        Some((PersistErrorReport::Watchlist, "disk full".to_string())),
        "explicit failures report their message without panicking"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(queue.pending_count(), 0);

    let quiet_key = queue
        .schedule(&ctx, settings("quiet"), PersistErrorReport::Silent)
        .expect("queue accepts later writes");
    let outcome = queue.run_worker(&quiet_key);
    assert!(
        outcome.last_report.is_none(),
        "silent writes only log their failure"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn history_payloads_coalesce_as_an_ordered_batch_in_one_write() {
    let writes = Arc::new(Mutex::new(Vec::new()));
    let recorded = writes.clone();
    let queue = PersistQueue::with_writer(move |_ctx, payload| {
        recorded
            .lock()
            .expect("writes lock")
            .push(payload_label(payload));
        Ok(())
    });
    let ctx = test_ctx("alice", "/root-a");
    let first = HistoryEntry::movie("First", 100);
    let second = HistoryEntry::movie("Second", 200);
    let key = queue
        .schedule(
            &ctx,
            PersistPayload::History(vec![first]),
            PersistErrorReport::Silent,
        )
        .expect("first schedule starts worker");
    assert!(
        queue
            .schedule(
                &ctx,
                PersistPayload::History(vec![second]),
                PersistErrorReport::Silent,
            )
            .is_none(),
        "second play coalesces into the pending history batch"
    );
    let outcome = queue.run_worker(&key);
    assert!(outcome.last_report.is_none());
    assert_eq!(
        *writes.lock().expect("writes lock"),
        vec!["First,Second".to_string()],
        "both plays ride one write in schedule order"
    );
}

#[test]
fn rating_payload_uses_same_latest_state_merge() {
    let media = super::super::services::MediaRef {
        id: "movie-1".to_string(),
        title: "Movie One".to_string(),
        kind: MediaKind::Movie,
        ..super::super::services::MediaRef::default()
    };
    let merged = PersistPayload::Ratings(vec![RatingChange::Set {
        media: media.clone(),
        value: RatingValue::Like,
    }])
    .merge(PersistPayload::Ratings(vec![RatingChange::Clear {
        media: media.clone(),
    }]));
    match merged {
        PersistPayload::Ratings(changes) => {
            assert_eq!(changes.len(), 2, "ordered rating batch kept");
            assert!(matches!(changes[1], RatingChange::Clear { .. }));
        }
        other => panic!("expected ratings payload, got {other:?}"),
    }
}
