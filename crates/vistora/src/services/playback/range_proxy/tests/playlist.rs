use std::io::Write as _;

use super::super::RangeProxySession;
use super::super::playlist::{PlaylistRewriteError, rewrite_playlist};
use super::super::url::{ReferenceResolution, resolve_reference};
use super::fixtures::{TestUpstream, respond, send_proxy, split_url};

fn request_path(request: &str) -> &str {
    request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("")
}

fn strip_query(path: &str) -> &str {
    path.split('?').next().unwrap_or(path)
}

fn first_uri_line(body: &str) -> &str {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .expect("playlist URI line")
}

fn attribute_uri<'a>(body: &'a str, tag_prefix: &str) -> &'a str {
    let line = body
        .lines()
        .find(|line| line.starts_with(tag_prefix))
        .expect("playlist attribute tag");
    let start = line.find("URI=\"").expect("URI attribute") + 5;
    let rest = &line[start..];
    let end = rest.find('"').expect("closing URI quote");
    &rest[..end]
}

#[test]
fn resolve_reference_handles_absolute_relative_root_query_and_non_http() {
    let base = "https://cdn.example.com/hls/v1/master.m3u8?auth=1";
    for (reference, expected) in [
        (
            "variant.m3u8",
            "https://cdn.example.com/hls/v1/variant.m3u8",
        ),
        (
            "./variant.m3u8",
            "https://cdn.example.com/hls/v1/variant.m3u8",
        ),
        ("../root.m3u8", "https://cdn.example.com/hls/root.m3u8"),
        ("../../top.m3u8", "https://cdn.example.com/top.m3u8"),
        ("/abs/seg.ts", "https://cdn.example.com/abs/seg.ts"),
        (
            "seg.ts?token=abc&x=1",
            "https://cdn.example.com/hls/v1/seg.ts?token=abc&x=1",
        ),
        (
            "?auth=2",
            "https://cdn.example.com/hls/v1/master.m3u8?auth=2",
        ),
        (
            "#frag",
            "https://cdn.example.com/hls/v1/master.m3u8?auth=1#frag",
        ),
        (
            "https://other.example.com/x.ts?token=2#f",
            "https://other.example.com/x.ts?token=2#f",
        ),
        ("//edge.example.com/y.ts", "https://edge.example.com/y.ts"),
    ] {
        assert_eq!(
            resolve_reference(base, reference),
            ReferenceResolution::Http(expected.to_string()),
            "reference {reference:?}"
        );
    }
    let double_slash_base = "https://cdn.example.com/hls//v1/master.m3u8";
    for (reference, expected) in [
        ("seg.ts", "https://cdn.example.com/hls//v1/seg.ts"),
        ("../x.ts", "https://cdn.example.com/hls//x.ts"),
        ("./", "https://cdn.example.com/hls//v1/"),
        ("/abs//seg.ts", "https://cdn.example.com/abs//seg.ts"),
    ] {
        assert_eq!(
            resolve_reference(double_slash_base, reference),
            ReferenceResolution::Http(expected.to_string()),
            "double-slash reference {reference:?}"
        );
    }
    for reference in ["skd://key", "data:text/plain,abc", "file:///etc/passwd"] {
        assert_eq!(
            resolve_reference(base, reference),
            ReferenceResolution::NonHttp,
            "reference {reference:?}"
        );
    }
    for reference in ["", "https://", "seg.ts\n", "http://bad host/x"] {
        assert_eq!(
            resolve_reference(base, reference),
            ReferenceResolution::Invalid,
            "reference {reference:?}"
        );
    }
}

#[test]
fn rewrite_playlist_rewrites_lines_and_uri_attributes_preserving_tags_and_endings() {
    let base = "https://cdn.example.com/hls/v1/master.m3u8?auth=1";
    let body = "#EXTM3U\r\n\
                #EXT-X-VERSION:3\n\
                #EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x1\r\n\
                #EXT-X-MAP:URI=\"../init.mp4\"\n\
                #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Audio, Main\",URI=\"audio.m3u8\"\r\n\
                #EXT-X-I-FRAME-STREAM-INF:BANDWIDTH=1,URI=\"/iframe.m3u8\"\n\
                #EXT-X-SESSION-KEY:METHOD=AES-128,URI=\"skd://key\"\r\n\
                variant.m3u8?token=7\r\n\
                ../up.m3u8?token=8\n\
                https://other.example.com/abs.m3u8\n\
                #EXT-X-PROGRAM-DATE-TIME:2026-01-01T00:00:00Z\r\n\
                #EXT-X-ENDLIST\r\n";
    let mut seen = Vec::new();
    let rewritten = rewrite_playlist(base, body.as_bytes(), |resolved| {
        seen.push(resolved.to_string());
        let id = seen.len();
        if resolved.contains("127.0.0.1") {
            return Err(PlaylistRewriteError::LoopbackReference);
        }
        Ok(format!("http://127.0.0.1:9/p/token/{id}/file"))
    })
    .expect("rewrite playlist");
    let text = String::from_utf8(rewritten).expect("UTF-8 playlist");
    assert_eq!(seen.len(), 7, "seen references: {seen:?}");
    assert!(seen.iter().all(|resolved| resolved.starts_with("https://")));
    assert!(seen.contains(&"https://cdn.example.com/hls/v1/variant.m3u8?token=7".to_string()));
    assert!(seen.contains(&"https://cdn.example.com/hls/up.m3u8?token=8".to_string()));
    assert!(seen.contains(&"https://cdn.example.com/hls/init.mp4".to_string()));
    assert!(seen.contains(&"https://other.example.com/abs.m3u8".to_string()));
    assert!(text.contains("URI=\"http://127.0.0.1:9/p/token/1/file\""));
    assert!(
        text.contains(
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"Audio, Main\",URI=\"http://127.0.0.1:9/p/token/3/file\""
        )
    );
    assert!(
        text.contains("URI=\"skd://key\""),
        "non-http scheme kept: {text}"
    );
    assert!(!text.contains("cdn.example.com"), "{text}");
    assert!(
        text.contains("#EXT-X-PROGRAM-DATE-TIME:2026-01-01T00:00:00Z\r\n"),
        "untouched tags and CRLF preserved"
    );
    assert!(text.contains("#EXT-X-VERSION:3\n"), "LF preserved");
    assert!(text.ends_with("#EXT-X-ENDLIST\r\n"), "ending preserved");
}

#[test]
fn rewrite_playlist_preserves_utf8_bom_and_keeps_extm3u_untouched() {
    let mut body = vec![0xEF, 0xBB, 0xBF];
    body.extend_from_slice(b"#EXTM3U\n#EXTINF:1.0,\nseg.ts\n");
    let mut seen = Vec::new();
    let rewritten = rewrite_playlist(
        "https://cdn.example.com/hls/master.m3u8",
        &body,
        |resolved| {
            seen.push(resolved.to_string());
            Ok(format!("http://127.0.0.1:9/p/token/{}/file", seen.len()))
        },
    )
    .expect("rewrite BOM playlist");
    assert_eq!(seen, ["https://cdn.example.com/hls/seg.ts"]);
    let text = std::str::from_utf8(&rewritten).expect("UTF-8 playlist");
    assert!(
        text.starts_with("\u{feff}#EXTM3U\n"),
        "BOM and EXT header preserved: {text:?}"
    );
    assert!(
        text.contains("http://127.0.0.1:9/p/token/1/file"),
        "segment reference rewritten: {text:?}"
    );
}

#[test]
fn repeated_playlist_reloads_reuse_registered_urls_without_growing_registry() {
    const MASTER: &[u8] =
        b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvariant.m3u8\nvariant.m3u8\n";
    let upstream = TestUpstream::start("/reload/master.m3u8", |mut stream, request| {
        let path = strip_query(request_path(&request));
        match path {
            "/reload/master.m3u8" => respond(
                &mut stream,
                "200 OK",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                MASTER,
            ),
            "/reload/variant.m3u8" => respond(
                &mut stream,
                "200 OK",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                b"#EXTM3U\n#EXT-X-ENDLIST\n",
            ),
            _ => respond(&mut stream, "404 Not Found", &[], b""),
        }
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register master");
    let mut first_variant: Option<String> = None;
    for reload in 0..10 {
        let master = send_proxy(&proxy_url, "GET", &[]);
        assert_eq!(master.status, 200, "reload {reload}");
        let text = String::from_utf8(master.body).expect("master UTF-8");
        let uris: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect();
        assert_eq!(uris.len(), 2, "both duplicate references rewritten");
        assert_eq!(
            uris[0], uris[1],
            "duplicate references share one capability URL"
        );
        match &first_variant {
            Some(first) => assert_eq!(uris[0], first, "reload {reload} keeps stable URL"),
            None => first_variant = Some(uris[0].to_string()),
        }
        assert!(
            session.upstream_count() <= 2,
            "registry must stay bounded: {}",
            session.upstream_count()
        );
    }
    assert_eq!(
        session.upstream_count(),
        2,
        "master plus one deduplicated variant source"
    );
    let variant = send_proxy(
        first_variant.as_deref().expect("first variant URL"),
        "GET",
        &[],
    );
    assert_eq!(variant.status, 200);
    assert_eq!(session.upstream_count(), 2);
}

#[test]
fn client_range_on_extensionless_playlist_retries_without_range_for_full_playlist() {
    const FULL: &[u8] = b"#EXTM3U\n#EXTINF:1.0,\nsegment.ts\n";
    let upstream = TestUpstream::start("/stream", |mut stream, request| {
        if request.to_ascii_lowercase().contains("range:") {
            respond(
                &mut stream,
                "206 Partial Content",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                b"#EXTM3U",
            );
        } else {
            respond(
                &mut stream,
                "200 OK",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                FULL,
            );
        }
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register extensionless playlist");
    let response = send_proxy(&proxy_url, "GET", &[("Range", "bytes=0-5")]);
    assert_eq!(response.status, 200);
    assert_eq!(
        response.header("content-type"),
        Some("application/vnd.apple.mpegurl")
    );
    let text = String::from_utf8(response.body).expect("rewritten playlist");
    assert!(
        text.contains("#EXTM3U"),
        "full playlist body returned: {text}"
    );
    assert!(
        first_uri_line(&text).ends_with("/segment.ts"),
        "segment rewritten: {text}"
    );
    let requests = upstream.requests();
    assert_eq!(requests.len(), 2, "{requests:?}");
    assert!(
        requests[0]
            .to_ascii_lowercase()
            .contains("range: bytes=0-5"),
        "{:?}",
        requests[0]
    );
    assert!(
        !requests[1].to_ascii_lowercase().contains("range:"),
        "retry drops Range: {:?}",
        requests[1]
    );
    assert_eq!(
        session.shared.budget.used(),
        u64::try_from(FULL.len()).expect("playlist length")
    );
}

#[test]
fn client_range_on_redirected_playlist_retries_from_original_url_without_range() {
    const FULL: &[u8] = b"#EXTM3U\n#EXTINF:1.0,\nsegment.ts\n";
    let upstream = TestUpstream::start("/watch", |mut stream, request| {
        let path = strip_query(request_path(&request));
        let has_range = request.to_ascii_lowercase().contains("range:");
        match path {
            "/watch" => {
                let head = "HTTP/1.1 302 Found\r\nConnection: close\r\n\
                            Location: /hls/master.m3u8\r\nContent-Length: 0\r\n\r\n";
                let _ = stream.write_all(head.as_bytes());
            }
            "/hls/master.m3u8" if has_range => respond(
                &mut stream,
                "206 Partial Content",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                b"#EXTM3U",
            ),
            "/hls/master.m3u8" => respond(
                &mut stream,
                "200 OK",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                FULL,
            ),
            _ => respond(&mut stream, "404 Not Found", &[], b""),
        }
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register redirected playlist");
    let response = send_proxy(&proxy_url, "GET", &[("Range", "bytes=0-5")]);
    assert_eq!(response.status, 200);
    let text = String::from_utf8(response.body).expect("rewritten playlist");
    assert!(
        text.contains("#EXTM3U"),
        "full playlist body returned: {text}"
    );
    assert!(
        first_uri_line(&text).ends_with("/segment.ts"),
        "segment rewritten: {text}"
    );
    let requests = upstream.requests();
    assert_eq!(requests.len(), 4, "{requests:?}");
    assert_eq!(request_path(&requests[0]), "/watch");
    assert!(requests[0].to_ascii_lowercase().contains("range:"));
    assert_eq!(request_path(&requests[1]), "/hls/master.m3u8");
    assert!(requests[1].to_ascii_lowercase().contains("range:"));
    assert_eq!(request_path(&requests[2]), "/watch");
    assert!(!requests[2].to_ascii_lowercase().contains("range:"));
    assert_eq!(request_path(&requests[3]), "/hls/master.m3u8");
    assert!(!requests[3].to_ascii_lowercase().contains("range:"));
    assert_eq!(
        session.shared.budget.used(),
        u64::try_from(FULL.len()).expect("playlist length")
    );
}

#[test]
fn client_range_playlist_retry_requires_full_200_playlist() {
    let upstream = TestUpstream::start("/stream", |mut stream, _| {
        respond(
            &mut stream,
            "206 Partial Content",
            &[("Content-Type", "application/vnd.apple.mpegurl")],
            b"#EXTM3U",
        );
    });
    let session = RangeProxySession::start_fixture(8 * 1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register always-206 playlist");
    let response = send_proxy(&proxy_url, "GET", &[("Range", "bytes=0-5")]);
    assert_eq!(response.status, 502);
    assert_eq!(response.body.len(), 0);
    assert_eq!(upstream.requests().len(), 2);
}

#[test]
fn playlist_exact_budget_succeeds_and_over_budget_returns_503() {
    const FULL: &[u8] = b"#EXTM3U\n#EXTINF:1.0,\nsegment.ts\n";
    let upstream = TestUpstream::start("/exact.m3u8", |mut stream, _| {
        respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "application/vnd.apple.mpegurl")],
            FULL,
        );
    });
    let exact = u64::try_from(FULL.len()).expect("playlist length");
    let session = RangeProxySession::start_fixture(exact).expect("start exact-budget proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register exact-budget playlist");
    let response = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(
        response.status, 200,
        "a playlist filling the remaining budget exactly succeeds"
    );
    let text = String::from_utf8(response.body).expect("rewritten playlist");
    assert!(
        first_uri_line(&text).ends_with("/segment.ts"),
        "segment rewritten: {text}"
    );
    assert_eq!(session.shared.budget.used(), exact);
    let exhausted = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(exhausted.status, 503);
    assert_eq!(session.shared.budget.used(), exact);
    drop(session);

    let over = RangeProxySession::start_fixture(exact - 1).expect("start over-budget proxy");
    let over_url = over
        .register_fixture_source(&upstream.url)
        .expect("register over-budget playlist");
    let rejected = send_proxy(&over_url, "GET", &[]);
    assert_eq!(
        rejected.status, 503,
        "an over-budget known-length playlist is refused before reading"
    );
    assert_eq!(rejected.body.len(), 0);
    assert_eq!(over.shared.budget.used(), 0);
}

#[test]
fn rewrite_playlist_rejects_loopback_references() {
    let body = "#EXTM3U\n#EXTINF:1.0,\nhttp://127.0.0.1:9000/segment.ts\n";
    let error = rewrite_playlist(
        "https://cdn.example.com/master.m3u8",
        body.as_bytes(),
        |resolved| {
            if is_loopback_reference(resolved) {
                Err(PlaylistRewriteError::LoopbackReference)
            } else {
                Ok("http://127.0.0.1:9/p/token/1/file".to_string())
            }
        },
    )
    .expect_err("loopback reference must be rejected");
    assert_eq!(error, PlaylistRewriteError::LoopbackReference);
}

fn is_loopback_reference(resolved: &str) -> bool {
    resolved.contains("127.0.0.1")
}

#[test]
fn hls_master_variant_and_segment_stream_through_proxy_with_shared_budget() {
    const MASTER: &[u8] =
        b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvariant.m3u8?token=1\n";
    const VARIANT: &[u8] = b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\"\n#EXT-X-MAP:URI=\"../init.mp4\"\n#EXTINF:1.0,\nsegment.ts?part=1\n";
    const SEGMENT: &[u8] = b"segment-bytes";
    let upstream = TestUpstream::start("/hls/master.m3u8", |mut stream, request| {
        let path = request_path(&request);
        match strip_query(path) {
            "/hls/master.m3u8" => respond(
                &mut stream,
                "200 OK",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                MASTER,
            ),
            "/hls/variant.m3u8" => respond(
                &mut stream,
                "200 OK",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                VARIANT,
            ),
            "/hls/segment.ts" => respond(
                &mut stream,
                "200 OK",
                &[("Content-Type", "video/mp2t")],
                SEGMENT,
            ),
            _ => respond(&mut stream, "404 Not Found", &[], b""),
        }
    });
    let cap = u64::try_from(MASTER.len() + VARIANT.len() + SEGMENT.len()).expect("cap");
    let session = RangeProxySession::start_fixture(cap).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register master playlist");

    let master_response = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(master_response.status, 200);
    assert_eq!(
        master_response.header("content-type"),
        Some("application/vnd.apple.mpegurl")
    );
    let expected_length = master_response.body.len().to_string();
    assert_eq!(
        master_response.header("content-length"),
        Some(expected_length.as_str())
    );
    assert_eq!(master_response.header("cache-control"), Some("no-store"));
    assert_eq!(
        master_response.header("access-control-allow-origin"),
        Some("*")
    );
    let master_text = String::from_utf8(master_response.body).expect("master UTF-8");
    let (proxy_addr, _) = split_url(&proxy_url);
    let proxy_prefix = format!("http://{proxy_addr}/p/{}/", session.shared.token);
    assert!(!master_text.contains(&upstream.addr), "{master_text}");
    assert!(!master_text.contains("token=1"), "{master_text}");
    let variant_url = first_uri_line(&master_text).to_string();
    assert!(variant_url.starts_with(&proxy_prefix), "{variant_url}");
    assert!(variant_url.ends_with("/variant.m3u8"), "{variant_url}");
    assert_eq!(
        session.shared.budget.used(),
        u64::try_from(MASTER.len()).expect("master len")
    );

    let variant_response = send_proxy(&variant_url, "GET", &[]);
    assert_eq!(variant_response.status, 200);
    assert_eq!(
        variant_response.header("content-type"),
        Some("application/vnd.apple.mpegurl")
    );
    let variant_text = String::from_utf8(variant_response.body).expect("variant UTF-8");
    assert!(!variant_text.contains(&upstream.addr), "{variant_text}");
    assert!(!variant_text.contains("part=1"), "{variant_text}");
    let key_url = attribute_uri(&variant_text, "#EXT-X-KEY");
    let map_url = attribute_uri(&variant_text, "#EXT-X-MAP");
    assert!(key_url.starts_with(&proxy_prefix), "{key_url}");
    assert!(map_url.starts_with(&proxy_prefix), "{map_url}");
    assert!(key_url.ends_with("/key.bin"), "{key_url}");
    assert!(map_url.ends_with("/init.mp4"), "{map_url}");
    let segment_url = first_uri_line(&variant_text).to_string();
    assert!(segment_url.starts_with(&proxy_prefix), "{segment_url}");
    assert!(segment_url.ends_with("/segment.ts"), "{segment_url}");
    assert_eq!(
        session.shared.budget.used(),
        u64::try_from(MASTER.len() + VARIANT.len()).expect("playlist lens")
    );

    let segment_response = send_proxy(&segment_url, "GET", &[]);
    assert_eq!(segment_response.status, 200);
    assert_eq!(segment_response.body, SEGMENT);
    assert_eq!(
        session.shared.budget.used(),
        u64::try_from(MASTER.len() + VARIANT.len() + SEGMENT.len()).expect("media lens")
    );

    let exhausted = send_proxy(&segment_url, "GET", &[]);
    assert_eq!(exhausted.status, 503);
    assert_eq!(exhausted.body.len(), 0);
    assert!(
        !upstream
            .requests()
            .iter()
            .any(|request| request.to_ascii_lowercase().contains("range:")),
        "playlist GETs do not forward Range"
    );
}

#[test]
fn hls_redirect_rewrites_against_final_upstream_url() {
    const REDIRECT_MASTER: &[u8] = b"#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nvariant.m3u8\n";
    const NESTED_VARIANT: &[u8] = b"#EXTM3U\n#EXT-X-ENDLIST\n";
    let upstream = TestUpstream::start("/redirect.m3u8", |mut stream, request| {
        let path = request_path(&request);
        match strip_query(path) {
            "/redirect.m3u8" => {
                let head = "HTTP/1.1 302 Found\r\nConnection: close\r\n\
                            Location: /nested/master.m3u8\r\nContent-Length: 0\r\n\r\n";
                let _ = stream.write_all(head.as_bytes());
            }
            "/nested/master.m3u8" => respond(
                &mut stream,
                "200 OK",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                REDIRECT_MASTER,
            ),
            "/nested/variant.m3u8" => respond(
                &mut stream,
                "200 OK",
                &[("Content-Type", "application/vnd.apple.mpegurl")],
                NESTED_VARIANT,
            ),
            _ => respond(&mut stream, "404 Not Found", &[], b""),
        }
    });
    let session = RangeProxySession::start_fixture(1024).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register redirect playlist");
    let master = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(master.status, 200);
    let master_text = String::from_utf8(master.body).expect("master UTF-8");
    let variant_url = first_uri_line(&master_text).to_string();
    let variant = send_proxy(&variant_url, "GET", &[]);
    assert_eq!(
        variant.status, 200,
        "relative reference must resolve against redirected final URL"
    );
    assert_eq!(variant.body, NESTED_VARIANT);
}

#[test]
fn hls_playlist_with_cross_origin_loopback_segment_is_rejected() {
    const BODY: &[u8] = b"#EXTM3U\n#EXTINF:1.0,\nhttp://127.0.0.1:9999/segment.ts\n";
    let upstream = TestUpstream::start("/film.m3u8", |mut stream, _| {
        respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "application/vnd.apple.mpegurl")],
            BODY,
        );
    });
    let session = RangeProxySession::start_fixture(4096).expect("start proxy");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture playlist");
    let response = send_proxy(&proxy_url, "GET", &[]);
    assert_eq!(response.status, 502);
    assert_eq!(response.body.len(), 0);
    assert_eq!(
        session.shared.budget.used(),
        u64::try_from(BODY.len()).expect("playlist len")
    );
}

#[test]
fn production_playlist_reference_validation_rejects_loopback_host_forms() {
    let session = RangeProxySession::start(4096).expect("start proxy");
    let base = "https://cdn.example.com/master.m3u8";
    for reference in [
        "http://127.0.0.1:9999/segment.ts",
        "http://localhost:9999/segment.ts",
        "http://sub.localhost/segment.ts",
        "http://127.1/segment.ts",
        "http://2130706433/segment.ts",
        "http://0x7f000001/segment.ts",
        "http://0177.0.0.1/segment.ts",
        "http://[::1]/segment.ts",
        "http://[::ffff:127.0.0.1]/segment.ts",
    ] {
        assert!(
            session
                .shared
                .register_playlist_reference(base, reference)
                .is_err(),
            "production playlist reference must reject {reference}"
        );
    }
}
