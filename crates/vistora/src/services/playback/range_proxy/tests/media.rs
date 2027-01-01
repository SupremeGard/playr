use std::io::Write as _;
use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use super::super::RangeProxySession;
use super::fixtures::{TestUpstream, respond, send_proxy, split_url};

fn write_unknown_length_body(stream: &mut TcpStream, body: &[u8]) {
    let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: video/mp4\r\n\r\n";
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

#[test]
fn media_range_206_forwards_range_headers_and_payload() {
    let upstream = TestUpstream::start("/film.mp4", |mut stream, request| {
        assert!(
            request.to_ascii_lowercase().contains("range: bytes=0-9"),
            "{request}"
        );
        respond(
            &mut stream,
            "206 Partial Content",
            &[
                ("Content-Type", "video/mp4"),
                ("Content-Range", "bytes 0-9/100"),
                ("Accept-Ranges", "bytes"),
            ],
            b"0123456789",
        );
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let response = send_proxy(&proxy_url, "GET", &[("Range", "bytes=0-9")]);
    assert_eq!(response.status, 206);
    assert_eq!(response.body, b"0123456789");
    assert_eq!(response.header("content-range"), Some("bytes 0-9/100"));
    assert_eq!(response.header("content-type"), Some("video/mp4"));
    assert_eq!(response.header("content-length"), Some("10"));
    assert_eq!(response.header("accept-ranges"), Some("bytes"));
    assert!(response.header("access-control-allow-origin").is_some());
    assert_eq!(session.shared.budget.used(), 10);
}

#[test]
fn media_200_ignoring_range_streams_full_body() {
    let upstream = TestUpstream::start("/film.mp4", |mut stream, request| {
        assert!(
            request.to_ascii_lowercase().contains("range: bytes=0-3"),
            "{request}"
        );
        respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "video/mp4")],
            b"full-body",
        );
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let response = send_proxy(&proxy_url, "GET", &[("Range", "bytes=0-3")]);
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"full-body");
    assert_eq!(response.header("content-length"), Some("9"));
    assert_eq!(session.shared.budget.used(), 9);
}

#[test]
fn loopback_redirects_to_other_fixture_or_localhost_are_rejected_without_connecting() {
    let victim = TestUpstream::start("/victim.mp4", |mut stream, _| {
        respond(&mut stream, "200 OK", &[], b"victim-body");
    });
    let victim_url = victim.url.clone();
    let victim_port = victim
        .addr
        .rsplit_once(':')
        .expect("victim addr has port")
        .1;
    let victim_localhost = format!("http://localhost:{victim_port}/victim.mp4");
    let victim_url_for_handler = victim_url.clone();
    let victim_localhost_for_handler = victim_localhost.clone();
    let attacker = TestUpstream::start("/old.mp4", move |mut stream, request| {
        let target = request
            .lines()
            .next()
            .unwrap_or("")
            .split_whitespace()
            .nth(1);
        match target {
            Some("/old.mp4") => {
                let head = format!(
                    "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: {victim_url_for_handler}\r\nContent-Length: 0\r\n\r\n"
                );
                let _ = stream.write_all(head.as_bytes());
            }
            Some("/localhost.mp4") => {
                let head = format!(
                    "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: {victim_localhost_for_handler}\r\nContent-Length: 0\r\n\r\n"
                );
                let _ = stream.write_all(head.as_bytes());
            }
            _ => respond(&mut stream, "404 Not Found", &[], b""),
        }
    });
    let session = RangeProxySession::start_fixture(1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&attacker.url)
        .expect("register attacker");
    for method in ["GET", "HEAD"] {
        let response = send_proxy(&proxy_url, method, &[]);
        assert_eq!(response.status, 502, "{method} must reject victim redirect");
    }
    let localhost_source = attacker
        .url
        .strip_suffix("/old.mp4")
        .map(|base| format!("{base}/localhost.mp4"))
        .expect("attacker base");
    let localhost_proxy = session
        .register_fixture_source(&localhost_source)
        .expect("register localhost attacker");
    for method in ["GET", "HEAD"] {
        let response = send_proxy(&localhost_proxy, method, &[]);
        assert_eq!(
            response.status, 502,
            "{method} must reject localhost redirect"
        );
    }
    assert!(
        victim.requests().is_empty(),
        "victim server must never be contacted: {:?}",
        victim.requests()
    );
}

#[test]
fn head_follows_validated_same_origin_redirect() {
    let upstream = TestUpstream::start("/old.mp4", |mut stream, request| {
        if request.starts_with("HEAD /old.mp4 ") {
            let head = "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: /new.mp4\r\n\
                        Content-Length: 0\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
        } else {
            assert!(request.starts_with("HEAD /new.mp4 "), "{request}");
            let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: video/mp4\r\n\
                        Content-Length: 4096\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
        }
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let response = send_proxy(&proxy_url, "HEAD", &[]);
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-length"), Some("4096"));
    assert_eq!(upstream.requests().len(), 2);
}

#[test]
fn unknown_and_chunked_length_bodies_stream_without_content_length() {
    let unknown = TestUpstream::start("/unknown.mp4", |mut stream, _| {
        let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: video/mp4\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(b"streamed");
        let _ = stream.flush();
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&unknown.url)
        .expect("register fixture");
    let response = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"streamed");
    assert_eq!(response.header("content-length"), None);
    assert_eq!(session.shared.budget.used(), 8);
    drop(session);

    let chunked = TestUpstream::start("/chunked.mp4", |mut stream, _| {
        let raw = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: video/mp4\r\n\
                   Transfer-Encoding: chunked\r\n\r\n\
                   5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        let _ = stream.write_all(raw.as_bytes());
        let _ = stream.flush();
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&chunked.url)
        .expect("register fixture");
    let response = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"hello world");
    assert_eq!(response.header("content-length"), None);
    assert_eq!(session.shared.budget.used(), 11);
}

#[test]
fn media_redirects_are_followed() {
    let upstream = TestUpstream::start("/old.mp4", |mut stream, request| {
        if request.starts_with("GET /old.mp4 ") {
            let head = "HTTP/1.1 302 Found\r\nConnection: close\r\nLocation: /new.mp4\r\n\
                        Content-Length: 0\r\n\r\n";
            let _ = stream.write_all(head.as_bytes());
        } else {
            assert!(request.starts_with("GET /new.mp4 "), "{request}");
            respond(&mut stream, "200 OK", &[], b"redirected");
        }
    });
    let session = RangeProxySession::start_fixture(1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let response = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"redirected");
    assert_eq!(session.shared.budget.used(), 10);
    assert_eq!(upstream.requests().len(), 2);
}

#[test]
fn exact_cap_boundary_streams_full_body_and_next_requests_return_503() {
    let body = vec![b'x'; 64];
    let expected = body.clone();
    let upstream = TestUpstream::start("/film.mp4", move |mut stream, _| {
        let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: video/mp4\r\n\
                    Content-Length: 64\r\n\r\n";
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
    });
    let session = RangeProxySession::start_fixture(64).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let first = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(first.status, 200);
    assert_eq!(first.body, expected);
    assert_eq!(session.shared.budget.used(), 64);
    let second = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(second.status, 503);
    assert_eq!(second.body.len(), 0);
    assert_eq!(session.shared.budget.used(), 64, "cap never exceeded");
}

#[test]
fn known_length_over_remaining_returns_503_before_streaming() {
    let upstream = TestUpstream::start("/film.mp4", |mut stream, _| {
        respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "video/mp4")],
            &[b'y'; 60],
        );
    });
    let session = RangeProxySession::start_fixture(100).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let first = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(first.status, 200);
    assert_eq!(first.body.len(), 60);
    let second = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(second.status, 503);
    assert_eq!(second.body.len(), 0);
    assert_eq!(session.shared.budget.used(), 60);
}

#[test]
fn unknown_length_stream_truncates_cleanly_at_budget() {
    let upstream = TestUpstream::start("/live.mp4", |mut stream, _| {
        write_unknown_length_body(&mut stream, &[b'z'; 200]);
    });
    let session = RangeProxySession::start_fixture(100).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let response = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-length"), None);
    assert_eq!(response.body.len(), 100);
    assert_eq!(session.shared.budget.used(), 100, "no overshoot at cap");
}

#[test]
fn exhausted_budget_rejects_unknown_and_zero_length_get_with_503() {
    let upstream = TestUpstream::start("/live.mp4", |mut stream, request| {
        let target = request
            .lines()
            .next()
            .unwrap_or("")
            .split_whitespace()
            .nth(1);
        match target {
            Some("/chunked.mp4") => {
                let raw = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: video/mp4\r\n\
                           Transfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n";
                let _ = stream.write_all(raw.as_bytes());
            }
            Some("/zero.mp4") => {
                respond(&mut stream, "200 OK", &[("Content-Type", "video/mp4")], b"");
            }
            _ => write_unknown_length_body(&mut stream, b"12345678"),
        }
    });
    let session = RangeProxySession::start_fixture(8).expect("start proxy");
    let base = upstream.url.strip_suffix("/live.mp4").expect("base");
    let live = session
        .register_fixture_source(&upstream.url)
        .expect("register live");
    let chunked = session
        .register_fixture_source(&format!("{base}/chunked.mp4"))
        .expect("register chunked");
    let zero = session
        .register_fixture_source(&format!("{base}/zero.mp4"))
        .expect("register zero");
    let first = send_proxy(&live, "GET", &[]);
    assert_eq!(first.status, 200);
    assert_eq!(first.body, b"12345678");
    assert_eq!(session.shared.budget.used(), 8);
    for proxy_url in [&live, &chunked, &zero] {
        let response = send_proxy(proxy_url, "GET", &[]);
        assert_eq!(response.status, 503, "{proxy_url}");
        assert_eq!(response.body.len(), 0, "{proxy_url}");
        assert_eq!(response.header("content-length"), Some("0"), "{proxy_url}");
    }
    assert_eq!(session.shared.budget.used(), 8);
}

#[test]
fn invalid_range_header_is_rejected_without_upstream_request() {
    let upstream = TestUpstream::start("/film.mp4", |mut stream, _| {
        respond(&mut stream, "200 OK", &[], b"unused");
    });
    let session = RangeProxySession::start_fixture(1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let response = send_proxy(&proxy_url, "GET", &[("Range", "items=0-1")]);
    assert_eq!(response.status, 400);
    assert_eq!(upstream.requests().len(), 0);
    assert_eq!(session.shared.budget.used(), 0);
}

#[test]
fn client_abort_keeps_bytes_charged_and_cap_is_not_exceeded() {
    const CAP: u64 = 64 * 1024;
    let body = vec![b'a'; 1024 * 1024];
    let upstream = TestUpstream::start("/live.mp4", move |mut stream, _| {
        write_unknown_length_body(&mut stream, &body);
    });
    let session = RangeProxySession::start_fixture(CAP).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let (addr, target) = split_url(&proxy_url);
    let mut stream = TcpStream::connect(&addr).expect("connect proxy");
    let request = format!("GET {target} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).expect("write request");
    let mut prefix = [0_u8; 128];
    let mut read = 0;
    while read < prefix.len() {
        let Ok(count) = std::io::Read::read(&mut stream, &mut prefix[read..]) else {
            break;
        };
        if count == 0 {
            break;
        }
        read += count;
    }
    drop(stream);
    thread::sleep(Duration::from_millis(80));
    let used = session.shared.budget.used();
    assert!(used > 0, "bytes read before abort are charged");
    assert!(used <= CAP, "client abort cannot exceed cap: {used}");
    thread::sleep(Duration::from_millis(40));
    assert!(
        session.shared.budget.used() <= CAP,
        "cap stays bounded after abort"
    );
}

#[test]
fn concurrent_requests_share_budget_and_never_exceed_cap() {
    const CAP: u64 = 128 * 1024;
    let body = vec![b'c'; 300 * 1024];
    let upstream = TestUpstream::start("/live.mp4", move |mut stream, _| {
        write_unknown_length_body(&mut stream, &body);
    });
    let session = RangeProxySession::start_fixture(CAP).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let mut handles = Vec::new();
    for _ in 0..4 {
        let proxy_url = proxy_url.clone();
        handles.push(thread::spawn(move || {
            let response = send_proxy(&proxy_url, "GET", &[]);
            assert!(
                matches!(response.status, 200 | 503),
                "status {}",
                response.status
            );
            if response.status == 503 {
                assert_eq!(response.body.len(), 0);
                0
            } else {
                response.body.len()
            }
        }));
    }
    let bodies: Vec<usize> = handles
        .into_iter()
        .map(|handle| handle.join().expect("client thread"))
        .collect();
    let total: usize = bodies.iter().sum();
    let used = session.shared.budget.used();
    assert!(bodies.iter().any(|&len| len > 0), "at least one stream ran");
    assert_eq!(used, CAP, "budget fully consumed by concurrent readers");
    assert!(
        u64::try_from(total).expect("body len") <= CAP,
        "total streamed bodies stay within cap: {total} vs {used}"
    );
}
