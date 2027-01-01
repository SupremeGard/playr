#[cfg(feature = "embedded-torrent")]
use std::net::{SocketAddr, TcpListener, TcpStream};
#[cfg(feature = "embedded-torrent")]
use std::sync::Arc;
#[cfg(feature = "embedded-torrent")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "embedded-torrent")]
use std::time::{Duration, Instant};

use super::auth::{CAPABILITY_BYTES, constant_time_eq};
#[cfg(feature = "embedded-torrent")]
use super::http::{configure_stream, read_request_head};
use super::http::{range_not_satisfiable_response, response_head};
#[cfg(feature = "embedded-torrent")]
use super::server::MAX_CONCURRENT_CONNECTIONS;
use super::*;

#[test]
fn range_parsing_covers_full_open_ended_bounded_and_suffix() {
    assert_eq!(parse_range(None, 1000), ByteRange::Full);
    assert_eq!(
        parse_range(Some("bytes=100-"), 1000),
        ByteRange::Partial {
            start: 100,
            end: 999
        }
    );
    assert_eq!(
        parse_range(Some("bytes=100-199"), 1000),
        ByteRange::Partial {
            start: 100,
            end: 199
        }
    );
    assert_eq!(
        parse_range(Some("bytes=-100"), 1000),
        ByteRange::Partial {
            start: 900,
            end: 999
        }
    );
    assert_eq!(
        parse_range(Some("bytes=900-5000"), 1000),
        ByteRange::Partial {
            start: 900,
            end: 999
        }
    );
    assert_eq!(
        parse_range(Some("bytes=-5000"), 1000),
        ByteRange::Partial { start: 0, end: 999 }
    );
}

#[test]
fn range_parsing_rejects_out_of_range_and_malformed_headers() {
    assert_eq!(parse_range(Some("bytes=1000-"), 1000), ByteRange::Invalid);
    assert_eq!(parse_range(Some("bytes=200-100"), 1000), ByteRange::Invalid);
    assert_eq!(parse_range(Some("bytes=-0"), 1000), ByteRange::Invalid);
    assert_eq!(parse_range(Some("bytes=0-"), 0), ByteRange::Invalid);
    assert_eq!(parse_range(Some("bytes=abc-def"), 1000), ByteRange::Invalid);
    assert_eq!(parse_range(Some("bytes=0-1,3-4"), 1000), ByteRange::Invalid);
    assert_eq!(parse_range(Some("items=0-1"), 1000), ByteRange::Invalid);
    assert_eq!(parse_range(Some("bytes=100"), 1000), ByteRange::Invalid);
}

#[test]
fn range_responses_preserve_200_206_416_status_and_headers() {
    let full = response_head("200 OK", 0, 4096, 4096);
    assert!(full.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(full.contains("Content-Length: 4096\r\n"));
    assert!(!full.contains("Content-Range:"));

    let partial = response_head("206 Partial Content", 10, 20, 4096);
    assert!(partial.starts_with("HTTP/1.1 206 Partial Content\r\n"));
    assert!(partial.contains("Content-Length: 10\r\n"));
    assert!(partial.contains("Content-Range: bytes 10-19/4096\r\n"));

    let unsat = range_not_satisfiable_response(4096);
    assert!(unsat.starts_with("HTTP/1.1 416 Range Not Satisfiable\r\n"));
    assert!(unsat.contains("Content-Range: bytes */4096\r\n"));
    assert!(unsat.contains("Content-Length: 0\r\n"));
}

#[test]
fn request_head_yields_method_target_host_and_range_case_insensitively() {
    let head = "GET /Sintel.mkv HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=10-20\r\n\r\n";
    let request = parse_request_head(head).expect("request line");
    assert_eq!(request.method, "GET");
    assert_eq!(request.target, "/Sintel.mkv");
    assert_eq!(request.host.as_deref(), Some("127.0.0.1"));
    assert_eq!(request.range.as_deref(), Some("bytes=10-20"));

    let request = parse_request_head("HEAD /x HTTP/1.1\r\n\r\n").expect("request line");
    assert_eq!(request.method, "HEAD");
    assert_eq!(request.target, "/x");
    assert_eq!(request.host, None);
    assert_eq!(request.range, None);
    assert_eq!(parse_request_head(""), None);
    assert_eq!(
        parse_request_head("GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n"),
        None
    );
}

fn test_auth() -> RangeAuth {
    RangeAuth::with_token(3347, "ab".repeat(CAPABILITY_BYTES))
}

fn request(target: &str, host: Option<&str>) -> RequestHead {
    RequestHead {
        method: "GET".to_string(),
        target: target.to_string(),
        host: host.map(str::to_string),
        range: None,
    }
}

#[test]
fn range_auth_url_and_requests_require_exact_token_and_host() {
    let auth = test_auth();
    let url = auth.url("My Film.mkv");
    let token = "ab".repeat(CAPABILITY_BYTES);
    assert!(url.starts_with(&format!("http://127.0.0.1:3347/s/{token}/")));
    assert!(url.ends_with("My%20Film.mkv"));

    let valid_target = format!("/s/{token}/My%20Film.mkv");
    assert_eq!(
        auth.authorize(&request(&valid_target, Some("127.0.0.1:3347"))),
        Ok(())
    );
    assert_eq!(
        auth.authorize(&request(&format!("/s/{token}"), Some("127.0.0.1:3347"))),
        Ok(())
    );
    assert_eq!(
        auth.authorize(&request(
            &format!("/s/{token}/other?x=1"),
            Some("127.0.0.1:3347")
        )),
        Ok(())
    );

    assert_eq!(
        auth.authorize(&request(&valid_target, None)),
        Err("403 Forbidden")
    );
    assert_eq!(
        auth.authorize(&request(&valid_target, Some("localhost:3347"))),
        Err("403 Forbidden")
    );
    assert_eq!(
        auth.authorize(&request(&valid_target, Some("127.0.0.1:9999"))),
        Err("403 Forbidden")
    );

    let host = Some("127.0.0.1:3347");
    assert_eq!(
        auth.authorize(&request("/My%20Film.mkv", host)),
        Err("404 Not Found")
    );
    let wrong = "cd".repeat(CAPABILITY_BYTES);
    assert_eq!(
        auth.authorize(&request(&format!("/s/{wrong}/file"), host)),
        Err("404 Not Found")
    );
    assert_eq!(
        auth.authorize(&request(&format!("/other/{token}/file"), host)),
        Err("404 Not Found")
    );
    assert_eq!(
        auth.authorize(&request(&format!("/s/{token}x/file"), host)),
        Err("404 Not Found")
    );
}

#[test]
fn generated_capabilities_are_unique_and_hex_encoded() {
    let first = RangeAuth::for_loopback_port(1001).expect("first capability");
    let second = RangeAuth::for_loopback_port(1001).expect("second capability");
    assert_eq!(first.token.len(), CAPABILITY_BYTES * 2);
    assert!(first.token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(first.token, second.token);
    assert!(first.url("x.mkv").contains(&first.token));
    assert!(!first.url("x.mkv").contains(&second.token));
}

#[test]
fn constant_time_eq_matches_equality() {
    assert!(constant_time_eq(b"abc", b"abc"));
    assert!(!constant_time_eq(b"abc", b"abd"));
    assert!(!constant_time_eq(b"abc", b"ab"));
    assert!(constant_time_eq(b"", b""));
}

#[cfg(feature = "embedded-torrent")]
fn wait_for(label: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(Instant::now() < deadline, "{label} not met before deadline");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(feature = "embedded-torrent")]
fn wait_for_client_close(stream: &mut TcpStream, shutdown: &AtomicBool) {
    use std::io::Read as _;

    stream
        .set_read_timeout(Some(Duration::from_millis(100)))
        .expect("set test stream read timeout");
    let mut byte = [0u8; 1];
    loop {
        if shutdown.load(Ordering::Acquire) {
            return;
        }
        match stream.read(&mut byte) {
            Ok(0) => return,
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return,
        }
    }
}

#[cfg(feature = "embedded-torrent")]
fn spawn_test_server<F>(handler: F) -> (RangeServer, SocketAddr, Arc<AtomicBool>)
where
    F: Fn(TcpStream, Arc<AtomicBool>) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
    let addr = listener.local_addr().expect("test listener addr");
    let shutdown = Arc::new(AtomicBool::new(false));
    let handler_shutdown = Arc::clone(&shutdown);
    let server = RangeServer::spawn_with_handler(listener, Arc::clone(&shutdown), move |stream| {
        handler(stream, Arc::clone(&handler_shutdown));
    })
    .expect("spawn test range server");
    (server, addr, shutdown)
}

#[cfg(feature = "embedded-torrent")]
#[test]
fn range_server_caps_connections_and_rejects_excess_without_spawning_workers() {
    use std::io::Read as _;

    let entered = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let exited = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let handler_entered = Arc::clone(&entered);
    let handler_exited = Arc::clone(&exited);
    let (mut server, addr, _shutdown) = spawn_test_server(move |mut stream, shutdown| {
        handler_entered.fetch_add(1, Ordering::AcqRel);
        wait_for_client_close(&mut stream, &shutdown);
        handler_exited.fetch_add(1, Ordering::AcqRel);
    });
    let mut clients: Vec<TcpStream> = (0..MAX_CONCURRENT_CONNECTIONS)
        .map(|_| TcpStream::connect(addr).expect("connect within cap"))
        .collect();
    wait_for("initial range workers enter", || {
        entered.load(Ordering::Acquire) == MAX_CONCURRENT_CONNECTIONS
    });

    let mut excess = TcpStream::connect(addr).expect("connect excess");
    excess
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("set excess read timeout");
    let mut buf = [0u8; 1];
    match excess.read(&mut buf) {
        Ok(0) => {}
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::ConnectionReset
                    | std::io::ErrorKind::ConnectionAborted
                    | std::io::ErrorKind::BrokenPipe
                    | std::io::ErrorKind::UnexpectedEof
            ) => {}
        other => panic!("excess connection was not rejected promptly: {other:?}"),
    }
    assert_eq!(entered.load(Ordering::Acquire), MAX_CONCURRENT_CONNECTIONS);

    clients.pop();
    wait_for("range worker exits after client close", || {
        exited.load(Ordering::Acquire) >= 1
    });
    wait_for("range worker releases its slot", || {
        server.active_connections() < MAX_CONCURRENT_CONNECTIONS
    });
    let _replacement = TcpStream::connect(addr).expect("connect replacement");
    wait_for("replacement range worker enters", || {
        entered.load(Ordering::Acquire) == MAX_CONCURRENT_CONNECTIONS + 1
    });
    assert_eq!(
        entered.load(Ordering::Acquire),
        MAX_CONCURRENT_CONNECTIONS + 1
    );
    let started = Instant::now();
    server.stop();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "stop should cancel and join workers promptly"
    );
    assert_eq!(
        exited.load(Ordering::Acquire),
        MAX_CONCURRENT_CONNECTIONS + 1
    );
}

#[cfg(feature = "embedded-torrent")]
#[test]
fn slowloris_request_head_is_bounded_by_overall_deadline() {
    use std::io::Write as _;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
    let addr = listener.local_addr().expect("listener addr");
    let mut writer = TcpStream::connect(addr).expect("connect client");
    let (mut server_stream, _) = listener.accept().expect("accept server");
    let stop = Arc::new(AtomicBool::new(false));
    let writer_stop = Arc::clone(&stop);
    let writer_thread = std::thread::spawn(move || {
        let partial = b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n";
        for byte in partial.iter().cycle().take(4096) {
            if writer_stop.load(Ordering::Acquire) {
                break;
            }
            if writer.write_all(&[*byte]).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    let shutdown = AtomicBool::new(false);
    let timeout = Duration::from_millis(200);
    let started = Instant::now();
    let result = read_request_head(&mut server_stream, &shutdown, timeout);
    let elapsed = started.elapsed();
    stop.store(true, Ordering::Release);
    let _ = writer_thread.join();
    assert!(result.is_none(), "slowloris head must time out");
    assert!(
        elapsed >= Duration::from_millis(150),
        "returned too early: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "slowloris pinned reader for {elapsed:?}"
    );
}

#[cfg(feature = "embedded-torrent")]
#[test]
fn non_reading_client_cannot_pin_blocked_socket_writes() {
    use std::io::Write as _;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
    let addr = listener.local_addr().expect("listener addr");
    let _client = TcpStream::connect(addr).expect("connect non-reading client");
    let (mut server_stream, _) = listener.accept().expect("accept server");
    configure_stream(
        &server_stream,
        Duration::from_millis(100),
        Duration::from_millis(150),
    )
    .expect("configure bounded socket timeouts");
    let started = Instant::now();
    let chunk = vec![0u8; CHUNK_BYTES];
    let mut timed_out = false;
    for _ in 0..4096 {
        match server_stream.write(&chunk) {
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                timed_out = true;
                break;
            }
            Err(error) => panic!("unexpected write error: {error}"),
        }
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "write stayed blocked despite configured timeout"
        );
    }
    assert!(timed_out, "non-reading client must trigger write timeout");
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[cfg(feature = "embedded-torrent")]
#[test]
fn range_server_stop_wakes_accept_and_cancels_active_worker() {
    let entered = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let finished = Arc::new(AtomicBool::new(false));
    let handler_entered = Arc::clone(&entered);
    let handler_finished = Arc::clone(&finished);
    let (mut server, addr, _shutdown) = spawn_test_server(move |mut stream, shutdown| {
        handler_entered.fetch_add(1, Ordering::AcqRel);
        wait_for_client_close(&mut stream, &shutdown);
        handler_finished.store(true, Ordering::Release);
    });
    let _client = TcpStream::connect(addr).expect("connect active client");
    wait_for("active range worker enters", || {
        entered.load(Ordering::Acquire) == 1
    });
    assert!(!server.listener_closed());
    let started = Instant::now();
    server.stop();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "stop should wake accept and cancel active worker promptly"
    );
    assert!(finished.load(Ordering::Acquire));
    assert!(
        server.listener_closed(),
        "accept loop must drop listener before stop returns"
    );
}

#[cfg(feature = "embedded-torrent")]
#[test]
fn range_server_stop_reports_listener_drop_with_unrelated_listener_live() {
    let unrelated = TcpListener::bind("127.0.0.1:0").expect("bind unrelated listener");
    let unrelated_addr = unrelated.local_addr().expect("unrelated addr");
    let unrelated_client = TcpStream::connect(unrelated_addr).expect("connect unrelated client");
    let (unrelated_stream, _) = unrelated.accept().expect("accept unrelated client");
    let (mut server, addr, _shutdown) = spawn_test_server(move |_stream, _shutdown| {});
    let _client = TcpStream::connect(addr).expect("connect server client");
    server.stop();
    assert!(
        server.listener_closed(),
        "server listener must be closed despite a live unrelated listener"
    );
    drop(unrelated_stream);
    drop(unrelated_client);
}

#[cfg(feature = "embedded-torrent")]
#[test]
fn range_server_retries_transient_accept_errors() {
    use std::io::{Read as _, Write as _};
    use std::sync::mpsc;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind nonblocking listener");
    listener
        .set_nonblocking(true)
        .expect("set listener nonblocking");
    let addr = listener.local_addr().expect("listener addr");
    let shutdown = Arc::new(AtomicBool::new(false));
    let (handled_tx, handled_rx) = mpsc::channel();
    let server =
        RangeServer::spawn_with_handler(listener, Arc::clone(&shutdown), move |mut stream| {
            let _ = stream.write_all(b"ok");
            let _ = handled_tx.send(());
        })
        .expect("spawn range server over nonblocking listener");

    let mut client = TcpStream::connect(addr).expect("connect nonblocking listener");
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("client read timeout");
    let mut response = Vec::new();
    client
        .read_to_end(&mut response)
        .expect("read handler response");
    assert_eq!(response, b"ok");
    handled_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("handler ran after transient WouldBlock accept errors");
    drop(server);
}
