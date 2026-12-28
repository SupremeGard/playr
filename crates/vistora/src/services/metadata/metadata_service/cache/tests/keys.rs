use super::*;

#[test]
fn with_api_key_keeps_single_question_mark_for_details_url() {
    let base = "https://api.themoviedb.org/3/movie/603?append_to_response=credits";
    let url = with_api_key(base, "KEY");
    assert_eq!(
        url,
        "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=KEY"
    );
    assert_eq!(url.matches('?').count(), 1);
}

#[test]
fn redact_api_key_table() {
    assert_eq!(
        redact_api_key("https://api.themoviedb.org/3/movie/popular?api_key=SECRET"),
        "https://api.themoviedb.org/3/movie/popular?api_key=REDACTED"
    );
    assert_eq!(
        redact_api_key(
            "https://api.themoviedb.org/3/search/movie?query=inception&api_key=SECRET&page=1"
        ),
        "https://api.themoviedb.org/3/search/movie?query=inception&api_key=REDACTED&page=1"
    );
    assert_eq!(
        redact_api_key(
            "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=SECRET"
        ),
        "https://api.themoviedb.org/3/movie/603?append_to_response=credits&api_key=REDACTED"
    );
    assert_eq!(
        redact_api_key("https://x.test/?api_key=&page=1"),
        "https://x.test/?api_key=REDACTED&page=1"
    );
    assert_eq!(
        redact_api_key("https://x.test/?api_key&page=1"),
        "https://x.test/?api_key=REDACTED&page=1"
    );
    assert_eq!(
        redact_api_key("https://x.test/?api_key=ab%2Fcd%3D%26ef&page=1"),
        "https://x.test/?api_key=REDACTED&page=1"
    );
    assert_eq!(
        redact_api_key("https://x.test/?api%5Fkey=SECRET&page=1"),
        "https://x.test/?api_key=REDACTED&page=1"
    );
    assert_eq!(
        redact_api_key("https://x.test/?API_KEY=SECRET"),
        "https://x.test/?api_key=REDACTED"
    );
    assert_eq!(
        redact_api_key("https://x.test/?api_key=a=b=c&page=1"),
        "https://x.test/?api_key=REDACTED&page=1"
    );
    assert_eq!(
        redact_api_key("https://x.test/?api_key=ONE&api_key=TWO"),
        "https://x.test/?api_key=REDACTED&api_key=REDACTED"
    );
    assert_eq!(
        redact_api_key("https://x.test/?api_key=SECRET#frag"),
        "https://x.test/?api_key=REDACTED#frag"
    );
    assert_eq!(
        redact_api_key("https://x.test/path#?api_key=SECRET"),
        "https://x.test/path#?api_key=SECRET"
    );
    for url in [
        "https://x.test/path",
        "https://x.test/path?",
        "https://x.test/?query=inception&page=1",
        "https://x.test/?api_key_extra=SECRET&my_api_key=SECRET2",
        "https://x.test/?other=api_key%3DSECRET",
        "",
    ] {
        assert_eq!(redact_api_key(url), url, "input: {url:?}");
    }
}

#[test]
fn redact_api_key_in_text_removes_key_from_error_detail() {
    assert_eq!(
        redact_api_key_in_text(
            "request to https://api.themoviedb.org/3/movie/popular?api_key=SECRET failed with HTTP 401"
        ),
        "request to https://api.themoviedb.org/3/movie/popular?api_key=REDACTED failed with HTTP 401"
    );
    assert_eq!(
        redact_api_key_in_text("request to https://x.test/?a=1&api_key=SECRET&b=2 failed: boom"),
        "request to https://x.test/?a=1&api_key=REDACTED&b=2 failed: boom"
    );
    assert_eq!(
        redact_api_key_in_text("failed ?api%5Fkey=SECRET&page=1 boom"),
        "failed ?api%5Fkey=REDACTED&page=1 boom"
    );
    for text in ["request to https://x.test/?a=1 failed", "no url at all", ""] {
        assert_eq!(redact_api_key_in_text(text), text, "input: {text:?}");
    }
}

#[test]
fn resolve_api_key_prefers_settings_then_env_and_skips_blanks() {
    let settings = "settings-key".to_string();
    assert_eq!(
        resolve_api_key(Some(&settings), Some("env-key".to_string())).as_deref(),
        Some("settings-key")
    );
    let blank = "  ".to_string();
    assert_eq!(
        resolve_api_key(Some(&blank), Some("env-key".to_string())).as_deref(),
        Some("env-key")
    );
    assert_eq!(resolve_api_key(None, None), None);
    assert_eq!(resolve_api_key(None, Some("  ".to_string())), None);
    assert_eq!(
        resolve_api_key(None, Some("  env-key  ".to_string())).as_deref(),
        Some("env-key")
    );
}

#[test]
fn resolve_api_key_from_precedence_table() {
    let s = |v: &str| Some(v.to_string());
    assert_eq!(
        resolve_api_key_from(s("settings").as_ref(), s("tmdb"), s("playr")).as_deref(),
        Some("settings")
    );
    assert_eq!(
        resolve_api_key_from(s("  ").as_ref(), s("tmdb"), s("playr")).as_deref(),
        Some("tmdb")
    );
    assert_eq!(
        resolve_api_key_from(None, s("tmdb"), s("playr")).as_deref(),
        Some("tmdb")
    );
    assert_eq!(
        resolve_api_key_from(None, None, s("playr")).as_deref(),
        Some("playr")
    );
    assert_eq!(resolve_api_key_from(s("").as_ref(), None, None), None);
    assert_eq!(resolve_api_key_from(s("  ").as_ref(), s(""), s("  ")), None);
    assert_eq!(resolve_api_key_from(None, None, None), None);
    assert_eq!(resolve_api_key_from(None, s("  "), s("playr")), None);
    assert_eq!(
        resolve_api_key_from(s("  settings  ").as_ref(), s("tmdb"), s("playr")).as_deref(),
        Some("settings")
    );
    assert_eq!(
        resolve_api_key_from(None, s("  tmdb  "), s("playr")).as_deref(),
        Some("tmdb")
    );
}

#[test]
fn has_api_key_from_settings_and_env_is_pure_memory_lookup() {
    assert!(has_api_key_from(Some("settings"), None, None));
    assert!(has_api_key_from(None, Some("tmdb"), None));
    assert!(has_api_key_from(None, None, Some("playr")));
    assert!(has_api_key_from(Some(" settings "), None, None));
    assert!(!has_api_key_from(None, None, None));
    assert!(!has_api_key_from(Some("  "), None, None));
    assert!(!has_api_key_from(None, Some(" "), None));
    assert!(!has_api_key_from(None, Some("  "), Some("playr")));
    assert!(has_api_key_from(Some("  "), Some("tmdb"), None));
}

#[test]
fn api_key_cache_hit_avoids_second_load_and_invalidate_reloads() {
    use std::cell::Cell;

    let cache = ApiKeyCache::default();
    let calls = Cell::new(0_usize);
    let first = cache.get_or_load_for(None, || {
        calls.set(calls.get() + 1);
        Some(format!("key-{}", calls.get()))
    });
    assert_eq!(first.as_deref(), Some("key-1"));
    let second = cache.get_or_load_for(None, || {
        calls.set(calls.get() + 1);
        Some(format!("key-{}", calls.get()))
    });
    assert_eq!(second.as_deref(), Some("key-1"));
    assert_eq!(calls.get(), 1);

    cache.invalidate();
    let third = cache.get_or_load_for(None, || {
        calls.set(calls.get() + 1);
        Some(format!("key-{}", calls.get()))
    });
    assert_eq!(third.as_deref(), Some("key-2"));
    assert_eq!(calls.get(), 2);
}

#[test]
fn api_key_cache_caches_none_without_reloading() {
    use std::cell::Cell;

    let cache = ApiKeyCache::default();
    let calls = Cell::new(0_usize);
    for _ in 0..3 {
        assert_eq!(
            cache.get_or_load_for(None, || {
                calls.set(calls.get() + 1);
                None
            }),
            None
        );
    }
    assert_eq!(calls.get(), 1);
    cache.invalidate();
    assert_eq!(
        cache.get_or_load_for(None, || {
            calls.set(calls.get() + 1);
            None
        }),
        None
    );
    assert_eq!(calls.get(), 2);
}

#[test]
fn api_key_cache_reloads_when_slug_changes() {
    use std::cell::Cell;

    let cache = ApiKeyCache::default();
    let calls = Cell::new(0_usize);
    let load = |calls: &Cell<usize>, label: &str| {
        calls.set(calls.get() + 1);
        Some(format!("{label}-{}", calls.get()))
    };

    assert_eq!(
        cache
            .get_or_load_for(Some("alice"), || load(&calls, "alice"))
            .as_deref(),
        Some("alice-1")
    );
    assert_eq!(
        cache
            .get_or_load_for(Some("alice"), || load(&calls, "alice"))
            .as_deref(),
        Some("alice-1")
    );
    assert_eq!(calls.get(), 1);
    assert_eq!(
        cache
            .get_or_load_for(Some("bob"), || load(&calls, "bob"))
            .as_deref(),
        Some("bob-2")
    );
    assert_eq!(
        cache
            .get_or_load_for(None, || load(&calls, "default"))
            .as_deref(),
        Some("default-3")
    );
    assert_eq!(
        cache
            .get_or_load_for(None, || load(&calls, "default"))
            .as_deref(),
        Some("default-3")
    );
    assert_eq!(calls.get(), 3);
    assert_eq!(
        cache
            .get_or_load_for(Some("alice"), || load(&calls, "alice"))
            .as_deref(),
        Some("alice-4")
    );
    assert_eq!(calls.get(), 4);
}
