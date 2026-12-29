use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use super::super::{RangeProxySession, should_proxy};
use super::fixtures::{TestUpstream, split_url};
use crate::services::playback::worker_join::GatedJoinProbe;

fn wait_until(mut condition: impl FnMut() -> bool, timeout: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    condition()
}

#[test]
fn stalled_upstream_reads_time_out_and_release_connection_slots() {
    #[derive(Default)]
    struct Gate {
        started: AtomicUsize,
        proceed: std::sync::atomic::AtomicBool,
    }
    let gate = Arc::new(Gate::default());
    let handler_gate = Arc::clone(&gate);
    let upstream = TestUpstream::start("/stall.mp4", move |mut stream, _| {
        while !handler_gate.proceed.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(2));
        }
        let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: video/mp4\r\n\
                    Content-Length: 1048576\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(b"first");
        let _ = stream.flush();
        handler_gate.started.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(1500));
        let _ = stream.write_all(b"late");
    });
    let session = RangeProxySession::start_fixture(1024 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register stalled fixture");
    let (addr, target) = split_url(&proxy_url);
    let mut clients = Vec::new();
    for _ in 0..2 {
        let mut client = TcpStream::connect(&addr).expect("connect proxy");
        let request = format!("GET {target} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
        client.write_all(request.as_bytes()).expect("write request");
        clients.push(client);
    }
    assert!(
        wait_until(|| session.active_connections() == 2, Duration::from_secs(5)),
        "both stalled connections occupy slots: {}",
        session.active_connections()
    );
    gate.proceed.store(true, Ordering::SeqCst);
    for client in &mut clients {
        let _ = client.set_read_timeout(Some(Duration::from_secs(2)));
        let mut prefix = [0_u8; 64];
        let _ = client.read(&mut prefix);
    }
    assert!(
        wait_until(
            || gate.started.load(Ordering::SeqCst) == 2,
            Duration::from_secs(2)
        ),
        "stalled upstream handlers wrote their first chunk"
    );
    assert!(
        wait_until(|| session.active_connections() == 0, Duration::from_secs(3)),
        "per-read timeout releases stalled connection slots: {}",
        session.active_connections()
    );
    let started_at = Instant::now();
    drop(clients);
    drop(session);
    assert!(
        started_at.elapsed() < Duration::from_millis(500),
        "dropping the proxy after stalled reads must not hang: {:?}",
        started_at.elapsed()
    );
}

#[test]
fn drop_closes_listener_and_does_not_wait_for_slow_upstream_read() {
    let (started_tx, started_rx) = mpsc::channel();
    let slow_body = vec![b's'; 64 * 1024];
    let upstream = TestUpstream::start("/slow.mp4", move |mut stream, _| {
        let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: video/mp4\r\n\
             Content-Length: 1048576\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(b"first");
        let _ = stream.flush();
        let _ = started_tx.send(());
        thread::sleep(Duration::from_millis(1200));
        let _ = stream.write_all(&slow_body);
    });
    let session = RangeProxySession::start_fixture(1024 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register slow fixture");
    let (addr, target) = split_url(&proxy_url);
    let mut client = TcpStream::connect(&addr).expect("connect proxy");
    let request = format!("GET {target} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    client.write_all(request.as_bytes()).expect("write request");
    started_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("slow upstream started");
    let listener_closed = session.listener_closed_flag();
    let mut prefix = [0_u8; 64];
    let _ = client.read(&mut prefix);
    let started = Instant::now();
    drop(session);
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_millis(500),
        "drop waited for slow upstream: {elapsed:?}"
    );
    listener_closed.wait_closed();
    let address = addr
        .to_socket_addrs()
        .expect("resolve proxy address")
        .next()
        .expect("proxy socket address");
    let connect = TcpStream::connect_timeout(&address, Duration::from_millis(200));
    assert!(
        connect.is_err(),
        "dropped proxy listener must refuse new connections"
    );
    assert!(!should_proxy(&format!("http://{addr}/p/x/1/media")));
}

#[test]
fn proxy_teardown_joins_accept_thread_off_ui_thread() {
    let mut session = RangeProxySession::start_fixture(1024).expect("start proxy");
    let probe = Arc::new(GatedJoinProbe::new("range proxy"));
    session.test_attach_join_probe(Arc::clone(&probe));
    let listener_closed = session.listener_closed_flag();
    let ui_thread = thread::current().id();
    let _release_gate = probe.open_on_drop();
    drop(session);
    assert!(
        probe.violations().is_empty(),
        "proxy teardown joined the accept thread on the UI thread: {:?}",
        probe.violations()
    );
    probe.wait_for_entered(1);
    assert!(
        probe.completed_threads().is_empty(),
        "accept-thread join completed before the gate was released"
    );
    probe.open_gate();
    probe.wait_for_completed(1);
    listener_closed.wait_closed();
    assert!(
        listener_closed.is_closed(),
        "proxy listener closes after teardown"
    );
    let entered = probe.entered_threads();
    let completed = probe.completed_threads();
    assert_eq!(
        entered.len(),
        1,
        "one accept-thread join attempt: {entered:?}"
    );
    assert_eq!(
        completed.len(),
        1,
        "one accept-thread join completion: {completed:?}"
    );
    assert_ne!(
        entered[0], ui_thread,
        "accept-thread join started on a background thread"
    );
    assert_ne!(
        completed[0], ui_thread,
        "accept-thread join finished on a background thread"
    );
}
