use super::*;

#[test]
fn verdict_blocking_table() {
    assert!(!ImageVerdict::Safe.is_blocking());
    assert!(!ImageVerdict::NotConfigured.is_blocking());
    assert!(ImageVerdict::Nsfw.is_blocking());
    assert!(ImageVerdict::Uncertain.is_blocking());
}

#[test]
fn noop_moderator_is_never_configured() {
    let moderator = NoopModerator;
    assert!(!moderator.is_configured());
    assert_eq!(
        moderator.verdict_for_url("https://img.example.com/p.jpg"),
        ImageVerdict::NotConfigured
    );
    assert_eq!(
        moderator.verdict_for_image_file(Path::new("/tmp/frame.jpg")),
        ImageVerdict::NotConfigured
    );
}

#[test]
fn ssrf_guard_allows_public_urls() {
    let allowed = [
        "https://image.tmdb.org/t/p/w500/abc.jpg",
        "http://img.example.com/poster.jpg",
        "https://img.example.com:8443/poster.jpg",
        "https://img.example.com:65535/poster.jpg",
        "https://img.example.com./poster.jpg",
        "  https://img.example.com/poster.jpg  ",
        "https://example.com/poster.jpg",
        "https://user@img.example.com/poster.jpg",
        "http://8.8.8.8/poster.jpg",
        "http://172.15.0.1/poster.jpg",
        "http://172.32.0.1/poster.jpg",
        "http://192.167.0.1/poster.jpg",
        "http://169.253.0.1/poster.jpg",
        "http://11.0.0.1/poster.jpg",
        "https://[2606:4700:4700::1111]/poster.jpg",
        "https://[2606:4700:4700::1111]:443/poster.jpg",
        "https://[::ffff:808:808]/poster.jpg",
        "https://[64:ff9b::808:808]/poster.jpg",
        "https://[2002:808:808::1]/poster.jpg",
        "HTTPS://IMG.EXAMPLE.COM/poster.jpg",
    ];
    for url in allowed {
        assert!(url_is_fetchable(url), "expected allowed: {url}");
    }
}

#[test]
fn ssrf_guard_blocks_malformed_authorities() {
    let blocked = [
        "",
        "   ",
        "ftp://img.example.com/poster.jpg",
        "file:///etc/passwd",
        "//img.example.com/poster.jpg",
        "http:///poster.jpg",
        "http://img.example.com:/poster.jpg",
        "http://img.example.com:abc/poster.jpg",
        "http://img.example.com:99999/poster.jpg",
        "http://img.example.com:65536/poster.jpg",
        "http://img.example.com:0/poster.jpg",
        "http://img.example.com:80:90/poster.jpg",
        "http://img.example.com:+80/poster.jpg",
        "http://:80/poster.jpg",
        "http://user@/poster.jpg",
        "http://user@:80/poster.jpg",
        "https://[::1",
        "https://[]/poster.jpg",
        "https://[::1]]/poster.jpg",
        "https://[[::1]]/poster.jpg",
        "https://[img.example.com]/poster.jpg",
        "https://img.example.com]/poster.jpg",
        "https://[::1]:/poster.jpg",
        "https://[::1]:abc/poster.jpg",
        "https://[::1]:99999/poster.jpg",
        "https://[::1]x/poster.jpg",
        "http://::1/poster.jpg",
        "http://2606:4700:4700::1111/poster.jpg",
        "https://[fe80::1%25eth0]/poster.jpg",
        "https://[2606:4700:4700::1111%25eth0]/poster.jpg",
        "https://[::ffff:808:808%25eth0]/poster.jpg",
        "http://img.example.com /poster.jpg",
        "http://img.example.com\t/poster.jpg",
        "http://img.example.com\n/poster.jpg",
        "http://img.example.com/\rposter.jpg",
        "http://img.example.com/\u{00a0}poster.jpg",
        "http://127.0.0.1\\@evil.com/",
        "http://img.example.com\\@127.0.0.1/",
        "http://img.example.com/poster\\x.jpg",
    ];
    for url in blocked {
        assert!(!url_is_fetchable(url), "expected blocked: {url}");
    }
}

#[test]
fn ssrf_guard_blocks_special_and_malformed_hostnames() {
    let blocked = [
        "https://localhost/poster.jpg",
        "https://localhost:8080/poster.jpg",
        "https://foo.localhost/poster.jpg",
        "https://LOCALHOST./poster.jpg",
        "http://intranet/poster.jpg",
        "http://printer.local/poster.jpg",
        "http://service.internal/poster.jpg",
        "http://nas.localdomain/poster.jpg",
        "http://router.lan/poster.jpg",
        "http://media.home/poster.jpg",
        "http://host.home.arpa/poster.jpg",
        "http://host.arpa/poster.jpg",
        "http://service.test/poster.jpg",
        "http://service.invalid/poster.jpg",
        "http://service.example/poster.jpg",
        "https://-bad.example.com/poster.jpg",
        "https://bad-.example.com/poster.jpg",
        "https://bad_label.example.com/poster.jpg",
        "https://bad..example.com/poster.jpg",
        "https://.example.com/poster.jpg",
        "https://example.com../poster.jpg",
        "https://ex\u{e4}mple.com/poster.jpg",
        "https://img.example.com%2e/poster.jpg",
    ];
    for url in blocked {
        assert!(!url_is_fetchable(url), "expected blocked: {url}");
    }
}

#[test]
fn ssrf_guard_blocks_private_and_reserved_addresses() {
    let blocked = [
        "http://127.0.0.1/poster.jpg",
        "http://127.1.2.3/poster.jpg",
        "http://10.0.0.5/poster.jpg",
        "http://172.16.0.1/poster.jpg",
        "http://172.31.255.255/poster.jpg",
        "http://192.168.1.1/poster.jpg",
        "http://169.254.169.254/latest/meta-data/",
        "http://0.0.0.0/poster.jpg",
        "http://100.64.0.1/poster.jpg",
        "http://192.0.0.1/poster.jpg",
        "http://192.0.2.1/poster.jpg",
        "http://192.88.99.1/poster.jpg",
        "http://198.18.0.1/poster.jpg",
        "http://198.51.100.1/poster.jpg",
        "http://203.0.113.1/poster.jpg",
        "http://224.0.0.1/poster.jpg",
        "http://240.0.0.1/poster.jpg",
        "http://255.255.255.255/poster.jpg",
        "http://user@127.0.0.1/poster.jpg",
        "https://[::1]/poster.jpg",
        "https://[::]/poster.jpg",
        "https://[fd00::1]/poster.jpg",
        "https://[fc12:3456::1]/poster.jpg",
        "https://[fe80::1]/poster.jpg",
        "https://[ff02::1]/poster.jpg",
        "https://[fec0::1]/poster.jpg",
        "https://[100::1]/poster.jpg",
        "https://[2001:2::1]/poster.jpg",
        "https://[2001:10::1]/poster.jpg",
        "https://[2001:20::1]/poster.jpg",
        "https://[2001::1]/poster.jpg",
        "https://[2001:db8::1]/poster.jpg",
        "https://[3fff::1]/poster.jpg",
        "https://[64:ff9b::7f00:1]/poster.jpg",
        "https://[64:ff9b:1::808:808]/poster.jpg",
        "https://[2002:7f00:1::1]/poster.jpg",
        "https://[::ffff:127.0.0.1]/poster.jpg",
        "https://[::ffff:10.0.0.1]/poster.jpg",
        "https://[::ffff:c000:201]/poster.jpg",
        "https://[::ffff:0:808:808]/poster.jpg",
        "https://[::8.8.8.8]/poster.jpg",
        "http://2130706433/poster.jpg",
        "http://0x7f000001/poster.jpg",
        "http://0x7f.0.0.1/poster.jpg",
        "http://0177.0.0.1/poster.jpg",
        "http://127.1/poster.jpg",
        "http://999.1.1.1/poster.jpg",
        "http://%31%32%37.0.0.1/poster.jpg",
    ];
    for url in blocked {
        assert!(!url_is_fetchable(url), "expected blocked: {url}");
    }
}

#[test]
fn ssrf_guard_enforces_label_and_hostname_lengths() {
    let max_label = format!("http://{}.example.com/poster.jpg", "a".repeat(63));
    assert!(
        url_is_fetchable(&max_label),
        "63-character label must be allowed"
    );
    let long_label = format!("http://{}.example.com/poster.jpg", "a".repeat(64));
    assert!(
        !url_is_fetchable(&long_label),
        "64-character label must be blocked"
    );
    let long_name = format!(
        "http://{}.{}.{}.{}.example.com/poster.jpg",
        "a".repeat(63),
        "b".repeat(63),
        "c".repeat(63),
        "d".repeat(63)
    );
    assert!(
        !url_is_fetchable(&long_name),
        "hostname over 253 characters must be blocked"
    );
}

#[test]
fn ip_is_blocked_matches_ipv4_ranges() {
    let blocked = [
        "0.0.0.0",
        "0.255.255.255",
        "10.0.0.5",
        "10.255.255.255",
        "100.64.0.0",
        "100.64.0.1",
        "100.127.255.255",
        "127.0.0.1",
        "127.255.255.255",
        "169.254.0.0",
        "169.254.169.254",
        "172.16.0.0",
        "172.16.0.1",
        "172.31.255.255",
        "192.0.0.0",
        "192.0.0.255",
        "192.0.2.0",
        "192.0.2.255",
        "192.88.99.0",
        "192.88.99.255",
        "192.168.0.0",
        "192.168.1.1",
        "192.168.255.255",
        "198.18.0.0",
        "198.18.0.1",
        "198.19.255.255",
        "198.51.100.0",
        "198.51.100.255",
        "203.0.113.0",
        "203.0.113.255",
        "224.0.0.0",
        "224.0.0.1",
        "239.255.255.255",
        "240.0.0.0",
        "240.0.0.1",
        "255.255.255.255",
    ];
    for raw in blocked {
        let ip = raw.parse().expect("valid IP");
        assert!(ip_is_blocked(ip), "expected blocked: {raw}");
    }
    let allowed = [
        "1.1.1.1",
        "8.8.8.8",
        "11.0.0.1",
        "11.255.255.255",
        "100.63.255.255",
        "100.128.0.0",
        "169.253.0.1",
        "172.15.0.1",
        "172.32.0.1",
        "192.0.3.1",
        "192.88.100.1",
        "192.167.0.1",
        "198.17.255.255",
        "198.20.0.0",
        "198.51.99.255",
        "198.51.101.1",
        "203.0.112.1",
        "203.0.114.1",
        "223.255.255.255",
    ];
    for raw in allowed {
        let ip = raw.parse().expect("valid IP");
        assert!(!ip_is_blocked(ip), "expected allowed: {raw}");
    }
}

#[test]
fn ip_is_blocked_matches_ipv6_ranges() {
    let blocked = [
        "::",
        "::1",
        "fc00::1",
        "fd00::1",
        "fe80::1",
        "febf::1",
        "fec0::1",
        "feff::1",
        "ff00::",
        "ff02::1",
        "100::1",
        "100::ffff:ffff:ffff:ffff",
        "2001::1",
        "2001:0:ffff::1",
        "2001:2::1",
        "2001:2:0:ffff:ffff:ffff:ffff:ffff",
        "2001:10::1",
        "2001:1f:ffff:ffff:ffff:ffff:ffff:ffff",
        "2001:20::1",
        "2001:2f:ffff:ffff:ffff:ffff:ffff:ffff",
        "2001:db8::1",
        "2001:db8:ffff:ffff:ffff:ffff:ffff:ffff",
        "3fff::1",
        "3fff:0fff:ffff:ffff:ffff:ffff:ffff:ffff",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::ffff:100.64.0.1",
        "::ffff:c000:201",
        "::127.0.0.1",
        "::8.8.8.8",
        "::ffff:0:7f00:1",
        "::ffff:0:808:808",
        "64:ff9b::7f00:1",
        "64:ff9b::c000:201",
        "64:ff9b:1::1",
        "64:ff9b:1::808:808",
        "2002:7f00:1::1",
        "2002:a00:1::1",
    ];
    for raw in blocked {
        let ip = raw.parse().expect("valid IP");
        assert!(ip_is_blocked(ip), "expected blocked: {raw}");
    }
    let allowed = [
        "2606:4700:4700::1111",
        "2001:4860:4860::8888",
        "::ffff:8.8.8.8",
        "::ffff:808:808",
        "64:ff9b::8.8.8.8",
        "2002:808:808::1",
    ];
    for raw in allowed {
        let ip = raw.parse().expect("valid IP");
        assert!(!ip_is_blocked(ip), "expected allowed: {raw}");
    }
}

#[test]
fn is_http_url_scheme_table() {
    assert!(is_http_url("http://img.example.com/x.jpg"));
    assert!(is_http_url("HTTPS://img.example.com/x.jpg"));
    assert!(!is_http_url("/home/user/poster.jpg"));
    assert!(!is_http_url("poster.jpg"));
    assert!(!is_http_url("ftp://img.example.com/x.jpg"));
    assert!(!is_http_url(""));
}

#[test]
fn parse_verdict_table() {
    let cases: &[(&str, f64, ImageVerdict)] = &[
        (r#"{"verdict":"safe"}"#, 0.5, ImageVerdict::Safe),
        (r#"{"verdict":"nsfw"}"#, 0.5, ImageVerdict::Nsfw),
        (r#"{"verdict":"uncertain"}"#, 0.5, ImageVerdict::Uncertain),
        (r#"{"verdict":"SAFE"}"#, 0.5, ImageVerdict::Safe),
        (r#"{"verdict":" Nsfw "}"#, 0.5, ImageVerdict::Nsfw),
        (
            r#"{"verdict":"safe","score":0.99}"#,
            0.5,
            ImageVerdict::Safe,
        ),
        (
            r#"{"verdict":"nsfw","score":0.01}"#,
            0.5,
            ImageVerdict::Nsfw,
        ),
        (
            r#"{"verdict":"maybe","score":0.9}"#,
            0.5,
            ImageVerdict::Nsfw,
        ),
        (r#"{"verdict":"maybe"}"#, 0.5, ImageVerdict::Uncertain),
        (r#"{"nsfw":true,"score":0.9}"#, 0.5, ImageVerdict::Nsfw),
        (r#"{"nsfw":true}"#, 0.5, ImageVerdict::Nsfw),
        (r#"{"nsfw":true,"score":0.1}"#, 0.5, ImageVerdict::Nsfw),
        (r#"{"nsfw":false,"score":0.2}"#, 0.5, ImageVerdict::Safe),
        (r#"{"nsfw":false,"score":0.9}"#, 0.5, ImageVerdict::Nsfw),
        (r#"{"nsfw":false}"#, 0.5, ImageVerdict::Safe),
        (r#"{"score":0.9}"#, 0.5, ImageVerdict::Nsfw),
        (r#"{"score":0.1}"#, 0.5, ImageVerdict::Safe),
        (r#"{"score":0.5}"#, 0.5, ImageVerdict::Nsfw),
        (r#"{"score":0.49}"#, 0.5, ImageVerdict::Safe),
        (r#"{"score":0.8}"#, 0.9, ImageVerdict::Safe),
        (r#"{"score":0.95}"#, 0.9, ImageVerdict::Nsfw),
        ("", 0.5, ImageVerdict::Uncertain),
        ("not json", 0.5, ImageVerdict::Uncertain),
        ("[]", 0.5, ImageVerdict::Uncertain),
        ("{}", 0.5, ImageVerdict::Uncertain),
        (r#"{"score":"high"}"#, 0.5, ImageVerdict::Uncertain),
        (r#"{"nsfw":"yes"}"#, 0.5, ImageVerdict::Uncertain),
        (r#"{"unrelated":1}"#, 0.5, ImageVerdict::Uncertain),
    ];
    for (body, threshold, expected) in cases {
        assert_eq!(
            parse_verdict(body, *threshold),
            *expected,
            "body={body} threshold={threshold}"
        );
    }
    assert_eq!(
        parse_verdict(r#"{"score":0.4}"#, f64::NAN),
        ImageVerdict::Safe
    );
    assert_eq!(
        parse_verdict(r#"{"score":0.6}"#, f64::INFINITY),
        ImageVerdict::Nsfw
    );
}

#[test]
fn cache_key_is_stable_sha256_hex() {
    assert_eq!(
        cache_key("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let url = "https://img.example.com/poster.jpg";
    let key = cache_key(url);
    assert_eq!(key.len(), 64);
    assert_eq!(key, cache_key(url), "same URL, same key");
    assert_ne!(key, cache_key("https://img.example.com/other.jpg"));
}

#[test]
fn verdict_cache_roundtrips_by_url() {
    let url_a = "https://img.example.com/cache-test-a-9f3b7c.jpg";
    let url_b = "https://img.example.com/cache-test-b-9f3b7c.jpg";
    assert_eq!(cache_get(url_a), None);
    cache_put(url_a, ImageVerdict::Nsfw);
    assert_eq!(cache_get(url_a), Some(ImageVerdict::Nsfw));
    cache_put(url_a, ImageVerdict::Safe);
    assert_eq!(cache_get(url_a), Some(ImageVerdict::Safe));
    assert_eq!(cache_get(url_b), None);
}

#[test]
fn moderation_shared_agent_is_process_wide_singleton() {
    assert!(
        std::ptr::eq(shared_agent(), shared_agent()),
        "shared_agent() must return the same process-wide Agent (connection reuse)"
    );
}

#[test]
fn verdict_cache_evicts_oldest_entry_at_cap() {
    let mut cache = VerdictCache::new();
    let oldest = "https://img.example.com/cap-test-0.jpg";
    for index in 0..MAX_CACHE_ENTRIES {
        let url = format!("https://img.example.com/cap-test-{index}.jpg");
        cache.insert(&url, ImageVerdict::Safe);
    }
    let newest = format!(
        "https://img.example.com/cap-test-{}.jpg",
        MAX_CACHE_ENTRIES - 1
    );
    assert_eq!(cache.entries.len(), MAX_CACHE_ENTRIES);
    assert_eq!(cache.order.len(), MAX_CACHE_ENTRIES);
    assert_eq!(cache.get(oldest), Some(ImageVerdict::Safe));
    assert_eq!(cache.get(&newest), Some(ImageVerdict::Safe));

    cache.insert(&newest, ImageVerdict::Nsfw);
    assert_eq!(cache.entries.len(), MAX_CACHE_ENTRIES);
    assert_eq!(cache.get(&newest), Some(ImageVerdict::Nsfw));
    assert_eq!(cache.get(oldest), Some(ImageVerdict::Safe));

    let overflow = "https://img.example.com/cap-test-overflow.jpg";
    cache.insert(overflow, ImageVerdict::Nsfw);
    assert_eq!(
        cache.entries.len(),
        MAX_CACHE_ENTRIES,
        "cache stays bounded"
    );
    assert_eq!(
        cache.order.len(),
        MAX_CACHE_ENTRIES,
        "eviction order stays bounded"
    );
    assert_eq!(cache.get(oldest), None, "oldest entry evicted first");
    assert_eq!(cache.get(overflow), Some(ImageVerdict::Nsfw));
    assert_eq!(
        cache.get(&newest),
        Some(ImageVerdict::Nsfw),
        "newer entries are retained"
    );
}

#[test]
fn ssrf_refused_url_is_never_cached() {
    let url = "http://127.0.0.1/ssrf-cache-test-114.jpg";
    let http = HttpModerator::new("https://mod.example.com/check", None, 0.5);
    assert_eq!(http.verdict_for_url(url), ImageVerdict::Uncertain);
    assert_eq!(cache_get(url), None, "refused URLs are never cached");
}

#[test]
fn parse_threshold_table() {
    assert_eq!(parse_threshold(None), 0.5);
    assert_eq!(parse_threshold(Some("")), 0.5);
    assert_eq!(parse_threshold(Some("junk")), 0.5);
    assert_eq!(parse_threshold(Some("NaN")), 0.5);
    assert_eq!(parse_threshold(Some("inf")), 0.5);
    assert_eq!(parse_threshold(Some("0.9")), 0.9);
    assert_eq!(parse_threshold(Some(" 0.25 ")), 0.25);
    assert_eq!(parse_threshold(Some("0")), 0.0);
    assert_eq!(parse_threshold(Some("1")), 1.0);
    assert_eq!(parse_threshold(Some("2.5")), 1.0, "clamped above");
    assert_eq!(parse_threshold(Some("-1")), 0.0, "clamped below");
}

#[test]
fn moderator_from_env_pure_helper() {
    assert!(!moderator_from(None, None, None).is_configured());
    assert!(!moderator_from(Some(""), None, None).is_configured());
    assert!(!moderator_from(Some("   "), Some("key"), Some("0.9")).is_configured());
    let absent = moderator_from(None, Some("key"), Some("0.9"));
    assert_eq!(
        absent.verdict_for_url("https://img.example.com/p.jpg"),
        ImageVerdict::NotConfigured
    );

    let http = moderator_from(
        Some(" https://mod.example.com/check "),
        Some(" secret "),
        Some("0.9"),
    );
    assert!(http.is_configured());

    let built = HttpModerator::new(" https://mod.example.com/check ", Some("  "), 0.75);
    assert_eq!(built.endpoint, "https://mod.example.com/check");
    assert_eq!(built.api_key, None);
    assert_eq!(built.threshold, 0.75);
    let built = HttpModerator::new("https://mod.example.com/check", Some(" k "), f64::NAN);
    assert_eq!(built.api_key.as_deref(), Some("k"));
    assert_eq!(built.threshold, 0.5);
}

#[test]
fn http_moderator_file_verdict_is_honest_uncertain() {
    let http = HttpModerator::new("https://mod.example.com/check", None, 0.5);
    assert!(http.is_configured());
    assert_eq!(
        http.verdict_for_image_file(Path::new("/tmp/frame.jpg")),
        ImageVerdict::Uncertain
    );
    assert_eq!(
        http.verdict_for_url("http://127.0.0.1/poster.jpg"),
        ImageVerdict::Uncertain
    );
    assert_eq!(
        http.verdict_for_url("ftp://img.example.com/poster.jpg"),
        ImageVerdict::Uncertain
    );
}

#[test]
fn frame_command_argv_exact() {
    let argv = frame_command(
        "ffmpeg",
        "/films/My Movie (2020).mkv",
        12.5,
        "/tmp/playr-moderation/frame-1-2.jpg",
    );
    assert_eq!(
        argv,
        vec![
            "ffmpeg".to_string(),
            "-ss".to_string(),
            "12.5".to_string(),
            "-i".to_string(),
            "/films/My Movie (2020).mkv".to_string(),
            "-frames:v".to_string(),
            "1".to_string(),
            "-q:v".to_string(),
            "3".to_string(),
            "/tmp/playr-moderation/frame-1-2.jpg".to_string(),
        ]
    );
    let argv = frame_command("/opt/tools/ffmpeg", "in.mkv", 90.0, "out.jpg");
    assert_eq!(argv[0], "/opt/tools/ffmpeg");
    assert_eq!(argv[2], "90");
}

#[test]
fn format_seek_clamps_bad_positions() {
    assert_eq!(format_seek(0.0), "0");
    assert_eq!(format_seek(-5.0), "0");
    assert_eq!(format_seek(f64::NAN), "0");
    assert_eq!(format_seek(f64::INFINITY), "0");
    assert_eq!(format_seek(12.5), "12.5");
    assert_eq!(format_seek(90.0), "90");
}

#[test]
fn extract_frame_fails_cleanly_for_missing_input() {
    assert!(extract_frame("/nonexistent/playr-moderation/nope.mkv", 1.0).is_err());
}

struct FileVerdictModerator(ImageVerdict);

impl ImageModerator for FileVerdictModerator {
    fn verdict_for_url(&self, _url: &str) -> ImageVerdict {
        ImageVerdict::Uncertain
    }

    fn verdict_for_image_file(&self, _path: &Path) -> ImageVerdict {
        self.0
    }

    fn is_configured(&self) -> bool {
        true
    }
}

#[test]
fn verdict_for_video_frame_fail_closed_ordering() {
    assert_eq!(
        verdict_for_video_frame(&NoopModerator, "/nonexistent/nope.mkv", 5.0),
        ImageVerdict::NotConfigured
    );
    let eager = FileVerdictModerator(ImageVerdict::Safe);
    assert_eq!(
        verdict_for_video_frame(&eager, "/nonexistent/nope.mkv", 5.0),
        ImageVerdict::Uncertain
    );
}
