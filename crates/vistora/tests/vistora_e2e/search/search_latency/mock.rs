use crate::harness::support::set_process_env;

pub(super) use crate::harness::mock_http::MockServer;

pub(super) const KNABEN_ONE_HIT: &str = r#"{"hits":[{"title":"Latency Film 2020 1080p","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","magnetUrl":"magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Latency+Film","seeders":42,"tracker":"1337x"}]}"#;
pub(super) const KNABEN_EMPTY: &str = r#"{"hits":[]}"#;
pub(super) const YTS_EMPTY: &str = r#"{"status":"ok","data":{"movie_count":0}}"#;
pub(super) const WIKI_SEARCH: &str = r#"{"query":{"search":[{"title":"Placeholder"}]}}"#;
pub(super) const WIKI_NO_IMAGE: &str = r#"{"query":{"pages":{}}}"#;
pub(super) const NOT_JSON: &str = "not json";

pub(super) fn tmdb_page_json(prefix: &str) -> String {
    tmdb_page_json_count(prefix, 20)
}

pub(super) fn tmdb_page_json_count(prefix: &str, count: usize) -> String {
    let results: Vec<String> = (0..count)
        .map(|index| {
            format!(
                r#"{{"id":{},"title":"{prefix} {}","release_date":"2020-01-01","poster_path":"/poster{index}.jpg","vote_average":7.0}}"#,
                1000 + index,
                index
            )
        })
        .collect();
    format!(
        r#"{{"page":1,"total_pages":1,"results":[{}]}}"#,
        results.join(",")
    )
}

pub(super) fn set_search_env(base: &str) {
    set_process_env(
        "PLAYR_KNABEN_URL",
        Some(&format!("{base}/knaben/v2/search")),
    );
    set_process_env(
        "PLAYR_YTS_URL",
        Some(&format!("{base}/yts/list_movies.json")),
    );
    set_process_env(
        "PLAYR_ARCHIVE_API",
        Some(&format!("{base}/archive/advancedsearch.php")),
    );
    set_process_env(
        "PLAYR_ARCHIVE_METADATA",
        Some(&format!("{base}/archive/metadata")),
    );
    set_process_env("PLAYR_TMDB_API", Some(&format!("{base}/tmdb/3")));
    set_process_env(
        "PLAYR_WIKIPEDIA_API",
        Some(&format!("{base}/wiki/w/api.php")),
    );
}

pub(super) fn clear_search_env() {
    for key in [
        "PLAYR_KNABEN_URL",
        "PLAYR_YTS_URL",
        "PLAYR_ARCHIVE_API",
        "PLAYR_ARCHIVE_METADATA",
        "PLAYR_TMDB_API",
        "PLAYR_WIKIPEDIA_API",
        "PLAYR_TEST_ARTWORK_HOOK",
        "PLAYR_TEST_ARTWORK_DELAY_MS",
        "PLAYR_TEST_ENRICH_HOLD_FILE",
    ] {
        set_process_env(key, None);
    }
}
