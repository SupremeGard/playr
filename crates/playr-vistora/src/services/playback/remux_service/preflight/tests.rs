use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use super::*;
use playr::backend::disk_space::required_bytes;
use playr::backend::media_limit::MAX_REMOTE_VIDEO_BYTES;

fn spawn_fixture(handler: impl Fn(&str, &str) -> String + Send + Sync + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind HTTP fixture");
    let addr = listener.local_addr().expect("fixture addr");
    let handler = Arc::new(handler);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut head = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        head.extend_from_slice(&chunk[..n]);
                        if head.windows(4).any(|window| window == b"\r\n\r\n")
                            || head.len() >= 16_384
                        {
                            break;
                        }
                    }
                }
            }
            let request = String::from_utf8_lossy(&head).into_owned();
            let response = handler(&request, "");
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://127.0.0.1:{}/film.mkv", addr.port())
}

fn request_line(request: &str) -> &str {
    request.lines().next().unwrap_or("")
}

fn has_range_header(request: &str) -> bool {
    request
        .lines()
        .any(|line| line.to_ascii_lowercase().starts_with("range: bytes=0-0"))
}

fn response(status: &str, headers: &[(&str, &str)], body: &str) -> String {
    let mut out = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    for (name, value) in headers {
        let _ = write!(out, "{name}: {value}\r\n");
    }
    let _ = write!(out, "Content-Length: {}\r\n\r\n{body}", body.len());
    out
}

#[test]
fn content_length_parser_accepts_trimmed_digits_and_rejects_garbage() {
    assert_eq!(parse_content_length(" 12345 "), Some(12345));
    assert_eq!(parse_content_length("0"), Some(0));
    assert_eq!(parse_content_length(""), None);
    assert_eq!(parse_content_length("-1"), None);
    assert_eq!(parse_content_length("12, 13"), None);
}

#[test]
fn content_range_parser_reads_total_and_rejects_wildcard_or_malformed() {
    assert_eq!(parse_content_range_total("bytes 0-0/987654"), Some(987_654));
    assert_eq!(parse_content_range_total(" BYTES 0-0/42 "), Some(42));
    assert_eq!(parse_content_range_total("bytes 0-0/*"), None);
    assert_eq!(parse_content_range_total("bytes */42"), None);
    assert_eq!(parse_content_range_total("items 0-0/42"), None);
    assert_eq!(parse_content_range_total("bytes 5-1/42"), None);
}

#[test]
fn under_cap_head_length_passes_and_returns_known_size() {
    let url = spawn_fixture(|request, _| {
        assert!(request_line(request).starts_with("HEAD "), "{request}");
        response("200 OK", &[], "").replace("Content-Length: 0", "Content-Length: 1048576")
    });
    let input = RemuxInput::Url(url);
    let size = remote_size_preflight_with(&input, |_| false).expect("known under-cap size passes");
    assert_eq!(size, Some(1_048_576));
}

#[test]
fn over_cap_head_length_rejects_with_standard_limit_error() {
    let over = MAX_REMOTE_VIDEO_BYTES + 1;
    let url = spawn_fixture(move |request, _| {
        assert!(request_line(request).starts_with("HEAD "), "{request}");
        response("200 OK", &[], "").replace("Content-Length: 0", &format!("Content-Length: {over}"))
    });
    let input = RemuxInput::Url(url);
    let error =
        remote_size_preflight_with(&input, |_| false).expect_err("over-cap remote must fail");
    assert!(error.contains("too large"), "{error}");
    assert!(error.contains("30 GiB (32.2 GB)"), "{error}");
    assert!(error.contains("typical 4-hour streaming limit"), "{error}");
    assert!(!error.contains("torrent failed"), "{error}");
}

#[test]
fn head_405_with_range_fallback_returns_content_range_total() {
    let url = spawn_fixture(|request, _| {
        if request_line(request).starts_with("HEAD ") {
            response("405 Method Not Allowed", &[], "")
        } else {
            assert!(has_range_header(request), "{request}");
            response(
                "206 Partial Content",
                &[("Content-Range", "bytes 0-0/12345")],
                "x",
            )
        }
    });
    let input = RemuxInput::Url(url);
    assert_eq!(
        remote_size_preflight_with(&input, |_| false).expect("range fallback size"),
        Some(12_345)
    );
}

#[test]
fn unknown_size_after_head_405_and_bodyless_range_fails_closed() {
    let url = spawn_fixture(|request, _| {
        if request_line(request).starts_with("HEAD ") {
            response("405 Method Not Allowed", &[], "")
        } else {
            response("206 Partial Content", &[], "x")
        }
    });
    let input = RemuxInput::Url(url);
    let error = remote_size_preflight_with(&input, |_| false)
        .expect_err("unknown remote size must fail closed");
    assert!(
        error.contains("could not determine remote file size"),
        "{error}"
    );
    assert!(
        error.contains("refusing to remux an unbounded remote source"),
        "{error}"
    );
}

#[test]
fn loopback_localhost_urls_skip_the_size_probe_without_network() {
    for url in [
        "http://localhost:1/never.mkv",
        "http://127.0.0.1:1/never.mkv",
        "http://[::1]:1/never.mkv",
    ] {
        let input = RemuxInput::Url(url.to_string());
        assert_eq!(
            remote_size_preflight(&input).expect("loopback is exempt"),
            None,
            "{url}"
        );
    }
}

#[test]
fn spoofed_backslash_authority_urls_are_not_exempt_from_remote_size_preflight() {
    for url in [
        "http://evil.com\\@127.0.0.1/film.mkv",
        "http://127.0.0.1\\@evil.com/",
    ] {
        let input = RemuxInput::Url(url.to_string());
        let probed = std::cell::Cell::new(false);
        let result = remote_size_preflight_with_probe(&input, is_local_host, |probed_url| {
            probed.set(true);
            assert_eq!(probed_url, url);
            Ok(MAX_REMOTE_VIDEO_BYTES + 1)
        });
        assert!(probed.get(), "authority must be probed, not exempt: {url}");
        let error = result.expect_err("probed over-cap source must fail closed");
        assert!(error.contains("too large"), "{url}: {error}");
    }
}

#[test]
fn local_input_skips_remote_probe_and_uses_metadata_for_disk_guard() {
    let input = RemuxInput::Local(PathBuf::from("/definitely/missing/film.mkv"));
    assert_eq!(
        remote_size_preflight(&input).expect("local is exempt from remote probe"),
        None
    );

    let dir = tempfile::tempdir().expect("tempdir");
    let film = dir.path().join("film.mkv");
    std::fs::write(&film, b"small test payload").expect("write fixture film");
    ensure_local_complete_space(&film).expect("tiny local file fits temp space");
    assert_eq!(local_file_bytes(&film).expect("local metadata len"), 18);

    let missing_error = ensure_local_complete_space(&dir.path().join("missing.mkv"))
        .expect_err("missing local metadata must fail clearly");
    assert!(
        missing_error.contains("could not read local file size"),
        "{missing_error}"
    );
}

#[test]
fn complete_output_requirement_adds_headroom_and_guard_propagates_shortfall() {
    assert_eq!(
        required_complete_output_bytes(1_000),
        required_bytes(1_000, 0)
    );
    assert!(required_complete_output_bytes(1_000) > 1_000);

    let dir = tempfile::tempdir().expect("tempdir");
    let error = ensure_complete_space_at(dir.path(), u64::MAX)
        .expect_err("impossible requirement must fail without writing a temp file");
    assert!(error.contains("not enough disk space"), "{error}");
    assert!(error.contains("needed"), "{error}");
    assert!(error.contains("available"), "{error}");
}

#[test]
fn known_remote_size_guards_temp_space_without_reprobing() {
    let url = "https://example.invalid/film.mkv";
    let input = RemuxInput::Url(url.to_string());
    let error = ensure_complete_remux_space(&input, Some(u64::MAX))
        .expect_err("known huge source must fail the disk guard");
    assert!(error.contains("not enough disk space"), "{error}");
}

#[test]
fn loopback_served_torrent_complete_guard_uses_content_length() {
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_for_handler = Arc::clone(&hits);
    let url = spawn_fixture(move |request, _| {
        hits_for_handler.fetch_add(1, Ordering::SeqCst);
        assert!(request_line(request).starts_with("HEAD "), "{request}");
        response("200 OK", &[], "").replace("Content-Length: 0", "Content-Length: 64")
    });
    let input = RemuxInput::Url(url);
    assert_eq!(
        ensure_complete_remux_space(&input, None),
        Ok(CompleteRemuxSpace::Verified),
        "tiny served stream fits temp space"
    );
    assert!(
        hits.load(Ordering::SeqCst) >= 1,
        "loopback complete guard should query Content-Length"
    );
}

#[test]
fn direct_remote_size_check_accepts_known_under_cap_and_unknown_sizes() {
    let under = spawn_fixture(|request, _| {
        assert!(request_line(request).starts_with("HEAD "), "{request}");
        response("200 OK", &[], "").replace("Content-Length: 0", "Content-Length: 4096")
    });
    assert_eq!(
        direct_remote_size_check_with(&RemuxInput::Url(under), |_| false, probe_remote_size),
        Ok(())
    );
    let unknown = spawn_fixture(|request, _| {
        if request_line(request).starts_with("HEAD ") {
            response("405 Method Not Allowed", &[], "")
        } else {
            response("206 Partial Content", &[], "x")
        }
    });
    assert_eq!(
        direct_remote_size_check_with(&RemuxInput::Url(unknown), |_| false, probe_remote_size),
        Ok(()),
        "unknown size stays allowed because the proxy caps actual bytes"
    );
}

#[test]
fn direct_remote_size_check_rejects_known_over_cap_with_standard_error() {
    let over = MAX_REMOTE_VIDEO_BYTES + 1;
    let url = spawn_fixture(move |request, _| {
        assert!(request_line(request).starts_with("HEAD "), "{request}");
        response("200 OK", &[], "").replace("Content-Length: 0", &format!("Content-Length: {over}"))
    });
    let error = direct_remote_size_check_with(&RemuxInput::Url(url), |_| false, probe_remote_size)
        .expect_err("known over-cap direct source must fail");
    assert!(error.contains("too large"), "{error}");
    assert!(error.contains("30 GiB (32.2 GB)"), "{error}");
    assert!(error.contains("typical 4-hour streaming limit"), "{error}");
}

#[test]
fn direct_remote_size_check_exempts_local_and_loopback_without_network() {
    assert_eq!(
        direct_remote_size_check(&RemuxInput::Local(PathBuf::from(
            "/definitely/missing/film.mp4"
        ))),
        Ok(())
    );
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_for_handler = Arc::clone(&hits);
    let url = spawn_fixture(move |_, _| {
        hits_for_handler.fetch_add(1, Ordering::SeqCst);
        response("200 OK", &[], "")
    });
    assert_eq!(direct_remote_size_check(&RemuxInput::Url(url)), Ok(()));
    assert_eq!(
        hits.load(Ordering::SeqCst),
        0,
        "loopback source is exempt without probing"
    );
}

#[test]
fn loopback_unavailable_size_complete_guard_reports_typed_skip() {
    let url = spawn_fixture(|request, _| {
        if request_line(request).starts_with("HEAD ") {
            response("405 Method Not Allowed", &[], "")
        } else {
            response("206 Partial Content", &[], "x")
        }
    });
    let input = RemuxInput::Url(url);
    assert_eq!(
        ensure_complete_remux_space(&input, None),
        Ok(CompleteRemuxSpace::SkippedUnknownSourceSize)
    );
}
