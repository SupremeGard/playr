use std::io::Write as _;

use super::super::url::redirect_target_allowed;
use super::super::{RangeProxySession, should_proxy};
use super::fixtures::{TestUpstream, respond, send_proxy, send_to, split_url};

#[test]
fn should_proxy_only_accepts_remote_http_sources() {
    for url in [
        "https://cdn.example.com/film.mp4",
        "http://example.com/live.m3u8?token=abc",
        "HTTPS://EXAMPLE.COM/film.mkv",
        "https://cdn.example.com/video.mp4#t=10",
        "http://192.168.1.20:8000/film.mp4",
        "http://10.0.0.5/film.mp4",
        "http://[fd00::1]/film.mp4",
        "https://example.com./film.mp4",
    ] {
        assert!(should_proxy(url), "remote source must be proxied: {url}");
    }
    for url in [
        "file:///tmp/film.mp4",
        "/tmp/film.mp4",
        "film.mp4",
        "http://127.0.0.1:3347/film.mp4",
        "http://localhost:8000/film.mp4",
        "http://[::1]:8000/film.mp4",
        "http://0.0.0.0/film.mp4",
        "http://localhost./film.mp4",
        "http://127.0.0.2/film.mp4",
        "http://user@127.0.0.1/film.mp4",
        "ftp://example.com/film.mp4",
        "http:///film.mp4",
        "http://example.com:abc/film.mp4",
        "http://example.com/a b",
        "http://example.com/a\nb",
        "http://example.com\\@127.0.0.1/film.mp4",
        "http://evil.com@foo@127.0.0.1/film.mp4",
        "http://127.1/film.mp4",
        "http://127.0.1/film.mp4",
        "http://2130706433/film.mp4",
        "http://0x7f000001/film.mp4",
        "http://0177.0.0.1/film.mp4",
        "http://0/film.mp4",
        "http://127.0.0.1./film.mp4",
        "http://localhost../film.mp4",
        "http://sub.localhost/film.mp4",
        "http://sub.localhost./film.mp4",
        "http://[::]/film.mp4",
        "http://[::ffff:127.0.0.1]/film.mp4",
        "http://[::ffff:0:0]/film.mp4",
        "http://[::127.0.0.1]/film.mp4",
        "http://[::ffff:7f00:1]/film.mp4",
        "http://[::ffff:0:7f00:1]/film.mp4",
        "http://[64:ff9b::7f00:1]/film.mp4",
        "http://[0:0:0:0:0:0:0:1]/film.mp4",
        "http://127.0.0.999/film.mp4",
        "http://08.0.0.1/film.mp4",
        "http://1.2.3.4.5/film.mp4",
        "http://0x7f.0.0.1/film.mp4",
        "http://127.1./film.mp4",
        "http://256.0.0.1/film.mp4",
    ] {
        assert!(!should_proxy(url), "must not proxy: {url:?}");
    }
}

#[test]
fn redirect_target_validation_rejects_loopback_unless_fixture_same_origin() {
    let fixture = "http://127.0.0.1:9000/old.mp4";
    assert!(redirect_target_allowed(
        fixture,
        "http://127.0.0.1:9000/final.mp4",
        true
    ));
    for target in [
        "http://127.0.0.1:9001/final.mp4",
        "http://localhost:9000/final.mp4",
        "http://127.0.0.2:9000/final.mp4",
        "http://[::1]:9000/final.mp4",
        "http://127.1:9000/final.mp4",
        "http://0x7f000001:9000/final.mp4",
    ] {
        assert!(
            !redirect_target_allowed(fixture, target, true),
            "fixture loopback redirect must stay same-origin: {target}"
        );
    }
    assert!(!redirect_target_allowed(
        fixture,
        "http://127.0.0.1:9000/final.mp4",
        false
    ));
    assert!(redirect_target_allowed(
        "https://cdn.example.com/old.mp4",
        "https://cdn.example.com/new.mp4",
        false
    ));
    assert!(redirect_target_allowed(
        "https://cdn.example.com/old.mp4",
        "https://edge.example.com/new.mp4",
        false
    ));
    assert!(!redirect_target_allowed(
        "https://cdn.example.com/old.mp4",
        "http://127.0.0.1/final.mp4",
        false
    ));
    assert!(!redirect_target_allowed(
        fixture,
        "file:///etc/passwd",
        true
    ));
}

#[test]
fn register_source_returns_loopback_url_without_leaking_upstream() {
    let session = RangeProxySession::start(64 * 1024).expect("start proxy");
    for rejected in [
        "file:///tmp/film.mp4",
        "http://127.0.0.1:9/film.mp4",
        "http://localhost:9/film.mp4",
        "https://example.com/bad url",
    ] {
        assert!(
            session.register_source(rejected).is_err(),
            "must reject source: {rejected:?}"
        );
    }
    let proxy = session
        .register_source("https://cdn.example.com/dir/movie.m3u8?token=secret#frag")
        .expect("register remote source");
    let (addr, target) = split_url(&proxy);
    assert_eq!(addr, format!("127.0.0.1:{}", session.shared.port));
    assert!(target.starts_with(&format!("/p/{}/", session.shared.token)));
    assert!(target.ends_with("/movie.m3u8"), "{target}");
    for leaked in ["secret", "cdn.example", "?", "#", "token="] {
        assert!(!proxy.contains(leaked), "proxy leaked {leaked}: {proxy}");
    }
    let fallback = session
        .register_source("https://example.com/weird%20name.mp4")
        .expect("register encoded name");
    assert!(fallback.ends_with("/media.mp4"), "{fallback}");
    let bare = session
        .register_source("https://example.com/")
        .expect("register bare path");
    assert!(bare.ends_with("/media"), "{bare}");
    let debug = format!("{session:?}");
    assert!(!debug.contains(&session.shared.token), "{debug}");
    assert!(!debug.contains("cdn.example.com"), "{debug}");
}

#[test]
fn host_token_id_and_method_errors_are_rejected_with_cors() {
    let upstream = TestUpstream::start("/film.mp4", |mut stream, _| {
        respond(&mut stream, "200 OK", &[], b"ok");
    });
    let session = RangeProxySession::start_fixture(64 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture source");
    let (addr, target) = split_url(&proxy_url);
    let token = session.shared.token.clone();

    let missing_host = send_to(&addr, "GET", &target, None, &[]);
    assert_eq!(missing_host.status, 403);
    assert_eq!(
        missing_host.header("access-control-allow-origin"),
        Some("*")
    );
    let wrong_host = send_to(&addr, "GET", &target, Some("127.0.0.1:1"), &[]);
    assert_eq!(wrong_host.status, 403);

    let wrong_token = send_to(
        &addr,
        "GET",
        &format!("/p/{}/1/film.mp4", "0".repeat(token.len())),
        Some(&addr),
        &[],
    );
    assert_eq!(wrong_token.status, 403);
    let unknown_id = send_to(
        &addr,
        "GET",
        &format!("/p/{token}/999/film.mp4"),
        Some(&addr),
        &[],
    );
    assert_eq!(unknown_id.status, 404);
    let malformed_id = send_to(
        &addr,
        "GET",
        &format!("/p/{token}/abc/film.mp4"),
        Some(&addr),
        &[],
    );
    assert_eq!(malformed_id.status, 404);
    let query_target = send_to(&addr, "GET", &format!("{target}?extra=1"), Some(&addr), &[]);
    assert_eq!(query_target.status, 400);
    let post = send_to(&addr, "POST", &target, Some(&addr), &[]);
    assert_eq!(post.status, 405);
    assert!(
        post.header("allow")
            .is_some_and(|value| value.contains("GET") && value.contains("HEAD")),
        "{post:?}"
    );
    assert!(
        post.header("access-control-allow-methods").is_some(),
        "{post:?}"
    );

    let options = send_proxy(&proxy_url, "OPTIONS", &[]);
    assert_eq!(options.status, 204);
    assert_eq!(options.body.len(), 0);
    assert_eq!(options.header("access-control-allow-origin"), Some("*"));
    assert!(
        options
            .header("access-control-allow-methods")
            .is_some_and(|value| value.contains("GET") && value.contains("HEAD"))
    );
    assert!(
        options
            .header("access-control-allow-headers")
            .is_some_and(|value| value.contains("Range") && value.contains("Content-Type"))
    );
    assert!(
        options
            .header("access-control-expose-headers")
            .is_some_and(|value| {
                value.contains("Content-Length")
                    && value.contains("Content-Range")
                    && value.contains("Content-Type")
                    && value.contains("Accept-Ranges")
            })
    );
    assert!(upstream.requests().is_empty(), "OPTIONS hits no upstream");
    assert_eq!(session.shared.budget.used(), 0);
}

#[test]
fn head_costs_no_budget_and_forwards_upstream_headers_with_identity_agent() {
    let upstream = TestUpstream::start("/film.mp4", |mut stream, request| {
        assert!(request.starts_with("HEAD "), "{request}");
        let lower = request.to_ascii_lowercase();
        assert!(lower.contains("user-agent: mozilla/5.0"), "{request}");
        assert!(lower.contains("accept-encoding: identity"), "{request}");
        let head = "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: video/mp4\r\n\
                    Content-Length: 4096\r\nETag: \"v1\"\r\n\r\n";
        stream
            .write_all(head.as_bytes())
            .expect("write HEAD response");
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");
    let response = send_proxy(&proxy_url, "HEAD", &[]);
    assert_eq!(response.status, 200);
    assert_eq!(response.body.len(), 0);
    assert_eq!(response.header("content-type"), Some("video/mp4"));
    assert_eq!(response.header("content-length"), Some("4096"));
    assert_eq!(response.header("etag"), Some("\"v1\""));
    assert_eq!(session.shared.budget.used(), 0, "HEAD costs zero bytes");
    assert_eq!(upstream.requests().len(), 1);
}

#[test]
fn upstream_404_and_416_forward_status_and_safe_headers_without_charging() {
    let upstream = TestUpstream::start("/film.mp4", |mut stream, request| {
        if request
            .to_ascii_lowercase()
            .contains("range: bytes=999999-")
        {
            respond(
                &mut stream,
                "416 Range Not Satisfiable",
                &[
                    ("Content-Range", "bytes */12345"),
                    ("Accept-Ranges", "bytes"),
                    ("X-Secret", "hidden"),
                ],
                b"range error body",
            );
        } else {
            respond(
                &mut stream,
                "404 Not Found",
                &[("Content-Type", "text/plain"), ("X-Secret", "hidden")],
                b"missing body",
            );
        }
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture");

    let not_found = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(not_found.status, 404);
    assert_eq!(not_found.body.len(), 0);
    assert_eq!(not_found.header("content-length"), Some("0"));
    assert_eq!(not_found.header("x-secret"), None);
    assert_eq!(session.shared.budget.used(), 0, "error status costs zero");

    let unsatisfiable = send_proxy(&proxy_url, "GET", &[("Range", "bytes=999999-")]);
    assert_eq!(unsatisfiable.status, 416);
    assert_eq!(unsatisfiable.body.len(), 0);
    assert_eq!(unsatisfiable.header("content-range"), Some("bytes */12345"));
    assert_eq!(unsatisfiable.header("accept-ranges"), Some("bytes"));
    assert_eq!(unsatisfiable.header("content-length"), Some("0"));
    assert_eq!(unsatisfiable.header("x-secret"), None);
    assert_eq!(session.shared.budget.used(), 0, "416 costs zero");
}
