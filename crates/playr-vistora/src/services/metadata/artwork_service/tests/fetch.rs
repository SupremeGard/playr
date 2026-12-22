use super::*;

#[test]
fn can_fetch_matches_ssrf_guard_table() {
    let allowed = [
        "https://image.tmdb.org/t/p/w500/abc.jpg",
        "http://img.example.com/poster.jpg",
        "https://upload.wikimedia.org/wikipedia/en/thumb/poster.jpg",
        "http://8.8.8.8/poster.jpg",
        "https://[::ffff:808:808]/poster.jpg",
    ];
    for url in allowed {
        assert!(can_fetch(url), "expected allowed: {url}");
    }
    let blocked = [
        "",
        "poster.jpg",
        "/home/user/poster.jpg",
        "ftp://img.example.com/poster.jpg",
        "file:///etc/passwd",
        "http://127.0.0.1/x.jpg",
        "http://127.1.2.3/poster.jpg",
        "http://10.0.0.5/poster.jpg",
        "http://172.16.0.1/poster.jpg",
        "http://192.168.1.1/poster.jpg",
        "http://169.254.169.254/latest/meta-data/",
        "http://0.0.0.0/poster.jpg",
        "https://localhost/poster.jpg",
        "https://foo.localhost/poster.jpg",
        "http://intranet/poster.jpg",
        "http://printer.local/poster.jpg",
        "https://[::1]/poster.jpg",
        "https://[fe80::1]/poster.jpg",
        "https://[fd00::1]/poster.jpg",
        "https://[::ffff:127.0.0.1]/poster.jpg",
        "http://2130706433/poster.jpg",
        "http://0x7f000001/poster.jpg",
        "http://0x7f.0.0.1/poster.jpg",
        "http://0177.0.0.1/poster.jpg",
        "http://127.1/poster.jpg",
    ];
    for url in blocked {
        assert!(!can_fetch(url), "expected blocked: {url}");
    }
}

#[test]
fn fetch_refuses_unfetchable_urls_without_cache_write() {
    let blocked = [
        "http://127.0.0.1/x.jpg",
        "http://169.254.169.254/latest/meta-data/issue13-ssrf-test",
        "http://192.168.1.1/issue13-ssrf-test.jpg",
        "http://10.0.0.5/issue13-ssrf-test.jpg",
        "https://[::1]/issue13-ssrf-test.jpg",
        "https://[::ffff:127.0.0.1]/issue13-ssrf-test.jpg",
        "http://2130706433/issue13-ssrf-test.jpg",
        "http://0x7f000001/issue13-ssrf-test.jpg",
        "http://0177.0.0.1/issue13-ssrf-test.jpg",
        "https://localhost/issue13-ssrf-test.jpg",
        "http://printer.local/issue13-ssrf-test.jpg",
    ];
    let ctx = ProfileContext::from_validated_slug(None);
    for url in blocked {
        assert_eq!(fetch(&ctx, url), None, "fetch must refuse: {url}");
        assert_eq!(cached(url), None, "no cache file may be written: {url}");
        assert!(
            !local_path_for(url).exists(),
            "cache path must not exist: {url}"
        );
    }
}

#[test]
fn resolve_redirect_table_and_target_validation() {
    let cases = [
        (
            "https://img.example.com/a/b/poster.jpg",
            "https://upload.wikimedia.org/x.jpg",
            Some("https://upload.wikimedia.org/x.jpg"),
        ),
        (
            "http://img.example.com/a/b.jpg",
            "//cdn.example.com/x.jpg",
            Some("http://cdn.example.com/x.jpg"),
        ),
        (
            "https://img.example.com/a/b.jpg?z=1",
            "/t/p/w500/x.jpg",
            Some("https://img.example.com/t/p/w500/x.jpg"),
        ),
        (
            "https://img.example.com/a/b/poster.jpg",
            "next.jpg?size=2",
            Some("https://img.example.com/a/b/next.jpg?size=2"),
        ),
        (
            "https://img.example.com/a/b/poster.jpg",
            "./sibling.jpg",
            Some("https://img.example.com/a/b/sibling.jpg"),
        ),
        (
            "https://img.example.com/a/b/poster.jpg",
            "../other.jpg",
            Some("https://img.example.com/a/other.jpg"),
        ),
        (
            "https://img.example.com/a/",
            "../../etc.jpg",
            Some("https://img.example.com/etc.jpg"),
        ),
        (
            "https://img.example.com",
            "poster.jpg",
            Some("https://img.example.com/poster.jpg"),
        ),
        (
            "https://img.example.com/a/b/poster.jpg?old=1",
            "?new=2",
            Some("https://img.example.com/a/b/poster.jpg?new=2"),
        ),
        (
            "https://img.example.com/a/b.jpg",
            "http://169.254.169.254/latest/meta-data/",
            Some("http://169.254.169.254/latest/meta-data/"),
        ),
        (
            "https://img.example.com/a/b.jpg",
            "//127.0.0.1/admin",
            Some("https://127.0.0.1/admin"),
        ),
        ("https://img.example.com/a/b.jpg", "", None),
        ("https://img.example.com/a/b.jpg", "#frag", None),
    ];
    for (current, location, expected) in cases {
        assert_eq!(
            resolve_redirect(current, location),
            expected.map(str::to_string),
            "{current} + {location:?}"
        );
    }
    for location in [
        "http://169.254.169.254/latest/meta-data/",
        "//127.0.0.1/admin",
    ] {
        let resolved = resolve_redirect("https://img.example.com/a/b.jpg", location)
            .expect("redirect resolves");
        assert!(!can_fetch(&resolved), "redirect target refused: {resolved}");
    }
    let resolved = resolve_redirect(
        "https://img.example.com/a/b.jpg",
        "https://upload.wikimedia.org/x.jpg",
    )
    .expect("redirect resolves");
    assert!(
        can_fetch(&resolved),
        "CDN redirect target allowed: {resolved}"
    );
}

#[test]
fn fetch_with_cancel_skips_pre_cancelled_artwork_work() {
    let ctx = ProfileContext::from_validated_slug(None);
    let cancelled = true;
    let result = fetch_with_cancel(
        &ctx,
        "https://upload.wikimedia.org/wikipedia/commons/thumb/cancel-test.jpg",
        &|| cancelled,
    );
    assert!(
        result.is_none(),
        "a pre-cancelled fetch must not touch cache or network"
    );
}
