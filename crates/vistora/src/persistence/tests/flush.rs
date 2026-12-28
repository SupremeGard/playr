use super::*;

#[test]
fn flush_failure_surfaces_report_and_preserves_pending_write() {
    let failing = Arc::new(AtomicBool::new(true));
    let fail_flag = failing.clone();
    let writes = Arc::new(Mutex::new(Vec::new()));
    let recorded = writes.clone();
    let queue = PersistQueue::with_writer(move |_ctx, payload| {
        if fail_flag.load(Ordering::SeqCst) {
            return Err(ServiceError::Validation("disk full".to_string()));
        }
        recorded
            .lock()
            .expect("writes lock")
            .push(payload_label(payload));
        Ok(())
    });
    let ctx = test_ctx("alice", "/root-a");
    queue
        .schedule(&ctx, settings("must-survive"), PersistErrorReport::Silent)
        .expect("schedule pending write");

    let report = queue.flush_pending(FlushMode::Write);
    assert_eq!(
        report,
        Some((PersistErrorReport::Flush, "disk full".to_string())),
        "a flush writer failure is surfaced even for a silent payload"
    );
    assert_eq!(
        queue.pending_count(),
        1,
        "the failed flush keeps the pending write for retry"
    );

    failing.store(false, Ordering::SeqCst);
    assert!(
        queue.flush_pending(FlushMode::Write).is_none(),
        "retry succeeds after the writer recovers"
    );
    assert_eq!(
        *writes.lock().expect("writes lock"),
        vec!["must-survive".to_string()],
        "preserved payload is written on the retry"
    );
    assert_eq!(queue.pending_count(), 0);
}

#[test]
fn flush_wait_is_bounded_and_keeps_pending_on_timeout() {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let writes = Arc::new(Mutex::new(Vec::new()));
    let recorded = writes.clone();
    let queue = PersistQueue::with_writer_timeout(
        move |_ctx, payload| {
            let label = payload_label(payload);
            if label == "blocked" {
                entered_tx.send(()).expect("send entered");
                release_rx
                    .lock()
                    .expect("release lock")
                    .recv()
                    .expect("recv release");
            }
            recorded.lock().expect("writes lock").push(label);
            Ok(())
        },
        Duration::from_millis(80),
    );
    let ctx = test_ctx("alice", "/root-a");
    let key = queue
        .schedule(&ctx, settings("blocked"), PersistErrorReport::Silent)
        .expect("start worker");
    let worker_queue = queue.clone();
    let worker = std::thread::spawn(move || worker_queue.run_worker(&key));
    entered_rx.recv().expect("worker entered writer");
    assert!(
        queue
            .schedule(&ctx, settings("later"), PersistErrorReport::Silent)
            .is_none(),
        "later write queues behind the in-flight worker"
    );

    let started = Instant::now();
    let report = queue.flush_pending(FlushMode::Write);
    assert!(
        matches!(
            report,
            Some((PersistErrorReport::Flush, ref message)) if message.contains("timed out")
        ),
        "blocked in-flight writer times out instead of hanging: {report:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "flush timeout is bounded"
    );
    assert_eq!(
        queue.pending_count(),
        1,
        "timed-out flush must not drop pending writes"
    );

    release_tx.send(()).expect("release writer");
    let outcome = worker.join().expect("worker thread joins");
    assert!(outcome.last_report.is_none());
    assert_eq!(
        *writes.lock().expect("writes lock"),
        vec!["blocked".to_string(), "later".to_string()],
        "both the in-flight and preserved pending writes complete in order"
    );
    assert_eq!(queue.pending_count(), 0);
}

#[test]
fn flush_observes_in_flight_worker_failure() {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let queue = PersistQueue::with_writer_timeout(
        move |_ctx, _payload| {
            entered_tx.send(()).expect("send entered");
            release_rx
                .lock()
                .expect("release lock")
                .recv()
                .expect("recv release");
            Err(ServiceError::Validation("disk full".to_string()))
        },
        Duration::from_millis(300),
    );
    let ctx = test_ctx("alice", "/root-a");
    let key = queue
        .schedule(&ctx, settings("in-flight"), PersistErrorReport::Silent)
        .expect("start worker");
    let worker_queue = queue.clone();
    let worker = std::thread::spawn(move || worker_queue.run_worker(&key));
    entered_rx.recv().expect("writer entered");

    let flush_queue = queue.clone();
    let (flush_started_tx, flush_started_rx) = std::sync::mpsc::channel();
    let flush = std::thread::spawn(move || {
        flush_started_tx.send(()).expect("send flush start");
        flush_queue.flush_pending(FlushMode::Write)
    });
    flush_started_rx.recv().expect("flush started");
    release_tx.send(()).expect("release writer");

    let outcome = worker.join().expect("worker thread joins");
    assert!(outcome.last_report.is_none());
    let report = flush.join().expect("flush thread joins");
    assert_eq!(
        report,
        Some((PersistErrorReport::Flush, "disk full".to_string())),
        "flush surfaces the in-flight worker failure instead of reporting success"
    );
}

#[test]
fn writer_panic_requeues_job_and_wakes_flush_waiter() {
    let panic_once = Arc::new(AtomicBool::new(true));
    let flag = panic_once.clone();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let release_rx = Mutex::new(release_rx);
    let queue = PersistQueue::with_writer_timeout(
        move |_ctx, _payload| {
            if flag.swap(false, Ordering::SeqCst) {
                entered_tx.send(()).expect("send entered");
                release_rx
                    .lock()
                    .expect("release lock")
                    .recv()
                    .expect("recv release");
                panic!("writer boom");
            }
            Ok(())
        },
        Duration::from_millis(150),
    );
    let ctx = test_ctx("alice", "/root-a");
    let key = queue
        .schedule(&ctx, settings("panic-survivor"), PersistErrorReport::Silent)
        .expect("start worker");
    let worker_queue = queue.clone();
    let worker = std::thread::spawn(move || worker_queue.run_worker(&key));
    entered_rx.recv().expect("writer entered");

    let flush_queue = queue.clone();
    let (flush_started_tx, flush_started_rx) = std::sync::mpsc::channel();
    let flush = std::thread::spawn(move || {
        flush_started_tx.send(()).expect("send flush start");
        flush_queue.flush_pending(FlushMode::Write)
    });
    flush_started_rx.recv().expect("flush started");
    release_tx.send(()).expect("release writer");
    assert!(worker.join().is_err(), "writer panic unwinds its worker");
    let report = flush.join().expect("flush thread joins");
    assert!(
        report.is_none(),
        "in-flight guard woke the flush and requeued the panicked job: {report:?}"
    );
    assert_eq!(
        queue.pending_count(),
        0,
        "requeued job drained successfully after the panic"
    );
}
