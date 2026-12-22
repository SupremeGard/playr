use serde_json::json;

use super::*;

#[test]
fn parse_full_movie() {
    let value = json!({
        "id": 27205,
        "title": "Inception",
        "release_date": "2010-07-15",
        "overview": "A thief who steals corporate secrets.",
        "poster_path": "/9gk7adHYeDvHkCSEqAvQNLV5Uge.jpg",
        "backdrop_path": "/s3TBrRGB1iav7gFOCNx3H31MoES.jpg",
        "vote_average": 8.364,
        "genre_ids": [28, 878, 12]
    });
    let parsed = parse_title(&value, "movie").expect("full movie parses");
    assert_eq!(parsed.id, 27205);
    assert_eq!(parsed.media_type, "movie");
    assert_eq!(parsed.title, "Inception");
    assert_eq!(parsed.year, Some(2010));
    assert_eq!(parsed.overview, "A thief who steals corporate secrets.");
    assert_eq!(
        parsed.poster_url.as_deref(),
        Some("https://image.tmdb.org/t/p/w500/9gk7adHYeDvHkCSEqAvQNLV5Uge.jpg")
    );
    assert_eq!(
        parsed.backdrop_url.as_deref(),
        Some("https://image.tmdb.org/t/p/w780/s3TBrRGB1iav7gFOCNx3H31MoES.jpg")
    );
    assert!((parsed.rating - 8.364).abs() < f64::EPSILON);
    assert_eq!(parsed.genre_ids, vec![28, 878, 12]);
}

#[test]
fn parse_tv_uses_name_and_first_air_date() {
    let value = json!({
        "id": 1399,
        "name": "Game of Thrones",
        "first_air_date": "2011-04-17",
        "overview": "",
        "poster_path": null,
        "backdrop_path": "/suopoADq0k8YZr7dQX8bD5J9M8L.jpg",
        "genre_ids": [10765, 18]
    });
    let parsed = parse_title(&value, "series").expect("tv parses");
    assert_eq!(parsed.media_type, "tv");
    assert_eq!(parsed.title, "Game of Thrones");
    assert_eq!(parsed.year, Some(2011));
    assert_eq!(parsed.poster_url, None);
    assert_eq!(
        parsed.backdrop_url.as_deref(),
        Some("https://image.tmdb.org/t/p/w780/suopoADq0k8YZr7dQX8bD5J9M8L.jpg")
    );
    assert_eq!(parsed.rating, 0.0);
}

#[test]
fn parse_null_images_and_missing_fields_default() {
    let value = json!({
        "id": 42,
        "title": "Minimal",
        "poster_path": null,
        "backdrop_path": null
    });
    let parsed = parse_title(&value, "movie").expect("minimal movie parses");
    assert_eq!(parsed.year, None);
    assert_eq!(parsed.overview, "");
    assert_eq!(parsed.poster_url, None);
    assert_eq!(parsed.backdrop_url, None);
    assert_eq!(parsed.rating, 0.0);
    assert_eq!(parsed.genre_ids.len(), 0);
    assert_eq!(parsed.cast.len(), 0);
}

#[test]
fn parse_rejects_adult_true_but_allows_false_or_missing() {
    assert_eq!(
        parse_title(
            &json!({ "id": 7, "title": "Adult Film", "adult": true }),
            "movie"
        ),
        None
    );
    assert_eq!(
        parse_title(
            &json!({ "id": 7, "name": "Adult Show", "adult": true }),
            "tv"
        ),
        None
    );
    let parsed = parse_title(
        &json!({ "id": 7, "title": "Clean Film", "adult": false }),
        "movie",
    )
    .expect("adult=false parses");
    assert_eq!(parsed.title, "Clean Film");
    let parsed = parse_title(&json!({ "id": 8, "title": "Flagless Film" }), "movie")
        .expect("missing adult flag parses");
    assert_eq!(parsed.title, "Flagless Film");
    let parsed = parse_title(
        &json!({ "id": 9, "title": "Odd Flag Film", "adult": "true" }),
        "movie",
    )
    .expect("non-boolean adult flag does not reject");
    assert_eq!(parsed.title, "Odd Flag Film");
    assert_eq!(
        parse_title(
            &json!({ "id": 10, "title": "T", "media_type": "movie", "adult": true }),
            "all"
        ),
        None
    );
}

#[test]
fn parse_rejects_missing_id_or_title() {
    assert_eq!(parse_title(&json!({ "title": "No Id" }), "movie"), None);
    assert_eq!(parse_title(&json!({ "id": 7 }), "movie"), None);
    assert_eq!(
        parse_title(&json!({ "id": 7, "title": "  " }), "movie"),
        None
    );
    assert_eq!(
        parse_title(&json!({ "id": 7, "title": "Unknown" }), "book"),
        None
    );
}

#[test]
fn parse_details_genres_objects() {
    let value = json!({
        "id": 603,
        "title": "The Matrix",
        "release_date": "1999-03-31",
        "genres": [{ "id": 28, "name": "Action" }, { "id": 878, "name": "Science Fiction" }]
    });
    let parsed = parse_title(&value, "movie").expect("details payload parses");
    assert_eq!(parsed.genre_ids, vec![28, 878]);
    assert_eq!(parsed.year, Some(1999));
}

#[test]
fn parse_bad_year_is_none_not_panic() {
    let value = json!({ "id": 1, "title": "Dateless", "release_date": "soon" });
    assert_eq!(parse_title(&value, "movie").expect("parses").year, None);
    let empty = json!({ "id": 1, "title": "Dateless", "release_date": "" });
    assert_eq!(parse_title(&empty, "movie").expect("parses").year, None);
}

#[test]
fn parse_cast_sorts_by_order_and_skips_missing_names() {
    let value = json!({
        "id": 603,
        "title": "The Matrix",
        "credits": {
            "cast": [
                { "name": "Third", "order": 2 },
                { "order": 0 },
                { "name": "First", "order": 0 },
                { "name": "   ", "order": 0 },
                { "name": "Second", "order": 1 },
                { "name": "No Order A" },
                { "name": "No Order B" }
            ]
        }
    });
    let parsed = parse_title(&value, "movie").expect("details payload parses");
    assert_eq!(
        parsed.cast,
        vec!["First", "Second", "Third", "No Order A", "No Order B"]
    );
}

#[test]
fn parse_cast_caps_at_ten_after_sorting() {
    let cast: Vec<_> = (0..12)
        .rev()
        .map(|order| json!({ "name": format!("Actor {order:02}"), "order": order }))
        .collect();
    let value = json!({
        "id": 1,
        "title": "Ensemble",
        "credits": { "cast": cast }
    });
    let parsed = parse_title(&value, "movie").expect("details payload parses");
    assert_eq!(parsed.cast.len(), 10);
    assert_eq!(
        parsed.cast,
        (0..10)
            .map(|order| format!("Actor {order:02}"))
            .collect::<Vec<_>>()
    );
}

#[test]
fn parse_cast_missing_credits_is_empty() {
    for value in [
        json!({ "id": 1, "title": "No Credits" }),
        json!({ "id": 1, "title": "No Cast", "credits": {} }),
        json!({ "id": 1, "title": "Null Cast", "credits": { "cast": null } }),
    ] {
        let parsed = parse_title(&value, "movie").expect("payload parses");
        assert_eq!(parsed.cast.len(), 0);
    }
}

#[test]
fn parse_person_results_flattens_known_for_and_rejects_adult() {
    let value = json!({
        "results": [
            {
                "id": 1_190_668,
                "name": "Timothee Chalamet",
                "known_for": [
                    {"id": 693_134, "media_type": "movie", "title": "Dune: Part Two", "release_date": "2024-03-01", "genre_ids": [878, 12]},
                    {"id": 999, "media_type": "movie", "title": "Hot.Porn.Stars.XXX.2023", "adult": true, "release_date": "2023-01-01"},
                    {"id": 693_134, "media_type": "movie", "title": "Dune: Part Two", "release_date": "2024-03-01"}
                ]
            },
            {
                "id": 500,
                "name": "Timothee Chalamet",
                "known_for": [
                    {"id": 1399, "media_type": "tv", "name": "Call My Agent", "first_air_date": "2015-10-14"}
                ]
            },
            {"id": 501, "name": "No Known For"}
        ]
    });
    let titles = parse_person_results(&value);
    let names: Vec<&str> = titles.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(names, ["Dune: Part Two", "Call My Agent"]);
    assert!(titles.iter().all(|t| t.title != "Hot.Porn.Stars.XXX.2023"));
    assert_eq!(titles[0].media_type, "movie");
    assert_eq!(titles[1].media_type, "tv");
    assert_eq!(titles[1].year, Some(2015));
}

#[test]
fn parse_person_results_tolerates_junk_payloads() {
    for value in [
        json!({}),
        json!({"results": null}),
        json!({"results": [42, "x"]}),
    ] {
        assert!(parse_person_results(&value).is_empty(), "{value}");
    }
}

#[test]
fn parse_page_reads_total_pages_and_filters_adult() {
    let value = json!({
        "page": 2,
        "total_pages": 7,
        "total_results": 140,
        "results": [
            { "id": 1, "title": "Keep", "release_date": "2020-01-01" },
            { "id": 2, "title": "Drop", "adult": true }
        ]
    });
    let page = parse_page(&value, "movie");
    assert_eq!(page.page, 2);
    assert_eq!(page.total_pages, 7);
    assert_eq!(page.titles.len(), 1, "adult=true rejected at parse");
    assert_eq!(page.titles[0].title, "Keep");
    assert!(page.has_next());
}

#[test]
fn parse_page_defaults_when_paging_fields_missing() {
    let value = json!({ "results": [{ "id": 1, "title": "Only" }] });
    let page = parse_page(&value, "movie");
    assert_eq!(page.page, 1);
    assert_eq!(page.total_pages, 1);
    assert!(!page.has_next());
    let last = TmdbPage {
        titles: Vec::new(),
        page: 3,
        total_pages: 3,
    };
    assert!(!last.has_next());
}

#[test]
fn popular_parse_path_via_parse_results() {
    let value = json!({
        "results": [
            { "id": 1399, "name": "Game of Thrones", "first_air_date": "2011-04-17" },
            { "id": 42, "name": "Second Show", "genre_ids": [18] }
        ]
    });
    let parsed = parse_results(&value, "series");
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].media_type, "tv");
    assert_eq!(parsed[0].title, "Game of Thrones");
    assert_eq!(parsed[1].genre_ids, vec![18]);
    assert!(parsed.iter().all(|title| title.cast.is_empty()));
}

#[test]
fn genre_names_resolve_and_unknown_is_none() {
    assert_eq!(genre_name(28, "movie"), Some("Action"));
    assert_eq!(genre_name(10765, "tv"), Some("Sci-Fi & Fantasy"));
    assert_eq!(genre_name(878, "movie"), Some("Science Fiction"));
    assert_eq!(genre_name(16, "series"), Some("Animation"));
    assert_eq!(genre_name(999_999, "movie"), None);
    assert_eq!(genre_name(-1, "tv"), None);
}

#[cfg(not(feature = "vistora-tests"))]
#[test]
fn tmdb_api_base_production_ignores_test_override_argument() {
    assert_eq!(
        api_base_with_override(Some("http://attacker.invalid/tmdb")),
        API_BASE,
        "production Vistora builds ignore any test override argument"
    );
    assert_eq!(api_base_with_override(None), API_BASE);
    assert_eq!(api_base(), API_BASE);
}

#[cfg(feature = "vistora-tests")]
#[test]
fn tmdb_api_base_test_override_argument_is_used_by_test_builds() {
    assert_eq!(
        api_base_with_override(Some("http://127.0.0.1:9/tmdb/3")),
        "http://127.0.0.1:9/tmdb/3"
    );
    assert_eq!(api_base_with_override(None), API_BASE);
    assert_eq!(api_base_with_override(Some("  ")), API_BASE);
}
