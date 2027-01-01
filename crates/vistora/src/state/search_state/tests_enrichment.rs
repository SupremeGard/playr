use super::*;

#[test]
fn plan_search_submit_trims_classifies_and_empties() {
    use super::{MediaKind, SearchSubmitPlan};
    assert_eq!(
        super::plan_search_submit("   "),
        SearchSubmitPlan::Empty,
        "a blank submit plans nothing"
    );
    assert_eq!(
        super::plan_search_submit("  sintel 2020  "),
        SearchSubmitPlan::Title {
            query: "sintel 2020".to_string()
        },
        "a plain title trims and plans a title search"
    );
    assert_eq!(
        super::plan_search_submit("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"),
        SearchSubmitPlan::Direct {
            query: "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
            label: "Stream",
            kind: MediaKind::ExternalRef,
        },
        "a magnet plans a direct stream hit without touching catalog engines"
    );
}

#[test]
fn remote_poster_requires_exact_title_kind_and_year_when_known() {
    let candidate = |id, media_type: &str, title: &str, year, poster: Option<&str>| {
        metadata_service::TmdbTitle {
            id,
            media_type: media_type.to_string(),
            title: title.to_string(),
            year,
            overview: String::new(),
            poster_url: poster.map(ToString::to_string),
            backdrop_url: None,
            rating: 0.0,
            genre_ids: Vec::new(),
            cast: Vec::new(),
        }
    };
    let results = vec![
        candidate(
            1,
            "movie",
            "Wrong Title",
            Some(2021),
            Some("wrong-title.jpg"),
        ),
        candidate(
            2,
            "movie",
            "Spider-Man: No Way Home",
            Some(2019),
            Some("wrong-year.jpg"),
        ),
        candidate(
            3,
            "tv",
            "Spider-Man: No Way Home",
            Some(2021),
            Some("wrong-kind.jpg"),
        ),
        candidate(4, "movie", "Spider-Man: No Way Home", Some(2021), None),
        candidate(
            5,
            "movie",
            "spider man no way home",
            Some(2021),
            Some("exact.jpg"),
        ),
    ];
    let picked = exact_tmdb_poster(&results, "Spider-Man: No Way Home", Some(2021), "movie")
        .expect("exact match enriches poster");
    assert_eq!(picked.id, 5);
    assert_eq!(picked.poster_url.as_deref(), Some("exact.jpg"));

    assert!(
        exact_tmdb_poster(
            &results[..3],
            "Spider-Man: No Way Home",
            Some(2021),
            "movie"
        )
        .is_none()
    );

    let undated = vec![candidate(
        6,
        "movie",
        "Spider-Man: No Way Home",
        None,
        Some("undated.jpg"),
    )];
    assert_eq!(
        exact_tmdb_poster(&undated, "Spider-Man: No Way Home", Some(2021), "movie")
            .map(|title| title.id),
        Some(6)
    );
    assert_eq!(
        exact_tmdb_poster(&results, "Spider-Man: No Way Home", None, "movie").map(|title| title.id),
        Some(2)
    );

    let series = vec![candidate(
        7,
        "series",
        "Some Show",
        Some(2020),
        Some("tv.jpg"),
    )];
    assert_eq!(
        exact_tmdb_poster(&series, "Some Show", Some(2020), "tv").map(|title| title.id),
        Some(7)
    );

    assert!(exact_tmdb_poster(&results, "  ", Some(2021), "movie").is_none());
}

#[test]
fn enrich_posters_with_stops_before_further_work_when_cancelled() {
    let cancelled = AtomicBool::new(false);
    let mut hits = vec![
        MediaRef {
            id: "one".to_string(),
            title: "One".to_string(),
            ..MediaRef::default()
        },
        MediaRef {
            id: "two".to_string(),
            title: "Two".to_string(),
            ..MediaRef::default()
        },
    ];
    let lookup_calls = std::cell::Cell::new(0);
    let fetch_calls = std::cell::Cell::new(0);
    let completed = super::enrich_posters_with(
        &mut hits,
        24,
        &|| cancelled.load(Ordering::Relaxed),
        &mut |_query, _year, _kind| {
            lookup_calls.set(lookup_calls.get() + 1);
            cancelled.store(true, Ordering::Relaxed);
            Some(("https://example.test/poster.jpg".to_string(), 8.0))
        },
        &mut |_url| {
            fetch_calls.set(fetch_calls.get() + 1);
            Some(PathBuf::from("/tmp/poster.jpg"))
        },
    );
    assert!(!completed, "cancelled enrichment reports incomplete");
    assert_eq!(lookup_calls.get(), 1, "stop before another hit lookup");
    assert_eq!(fetch_calls.get(), 0, "stop before artwork fetch");
    assert!(
        hits.iter().all(|hit| hit.poster_path.is_none()),
        "cancelled enrichment must not apply partial hit updates"
    );
}

#[test]
fn filter_new_tmdb_rows_dedups_core_but_keeps_distinct_playable_ids() {
    let existing = vec![MediaRef {
        id: "local-one".to_string(),
        title: "Alpha One".to_string(),
        year: Some(2001),
        kind: MediaKind::LocalVideo,
        play_target: Some("/library/alpha.mp4".to_string()),
        ..MediaRef::default()
    }];
    let incoming = vec![
        MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Alpha One".to_string(),
            year: Some(2001),
            kind: MediaKind::Movie,
            play_target: Some("magnet:?xt=urn:btih:one".to_string()),
            ..MediaRef::default()
        },
        MediaRef {
            id: "tmdb-movie-2".to_string(),
            title: "Beta".to_string(),
            year: Some(2002),
            kind: MediaKind::Movie,
            play_target: Some("magnet:?xt=urn:btih:two".to_string()),
            ..MediaRef::default()
        },
        MediaRef {
            id: "tmdb-movie-3".to_string(),
            title: "Beta".to_string(),
            year: Some(2002),
            kind: MediaKind::Movie,
            play_target: Some("magnet:?xt=urn:btih:three".to_string()),
            ..MediaRef::default()
        },
    ];
    let kept = super::filter_new_tmdb_rows(&existing, incoming);
    let ids: Vec<&str> = kept.iter().map(|media| media.id.as_str()).collect();
    assert_eq!(
        ids,
        ["tmdb-movie-2", "tmdb-movie-3"],
        "core duplicates drop while distinct playable ids stay"
    );
}

#[test]
fn filter_new_tmdb_rows_never_publishes_targetless_rows() {
    let existing = vec![MediaRef {
        id: "local-one".to_string(),
        title: "Alpha One".to_string(),
        year: Some(2001),
        kind: MediaKind::LocalVideo,
        play_target: Some("/library/alpha.mp4".to_string()),
        ..MediaRef::default()
    }];
    let incoming = vec![
        MediaRef {
            id: "tmdb-movie-4".to_string(),
            title: "Gamma".to_string(),
            year: Some(2003),
            kind: MediaKind::Movie,
            play_target: None,
            ..MediaRef::default()
        },
        MediaRef {
            id: "playable-1".to_string(),
            title: "Delta".to_string(),
            year: Some(2004),
            kind: MediaKind::ExternalRef,
            play_target: Some("magnet:?xt=urn:btih:delta".to_string()),
            ..MediaRef::default()
        },
    ];
    let kept = super::filter_new_tmdb_rows(&existing, incoming);
    let ids: Vec<&str> = kept.iter().map(|media| media.id.as_str()).collect();
    assert_eq!(
        ids,
        ["playable-1"],
        "targetless metadata rows are never published"
    );
}

#[test]
fn cancelled_enrichment_returns_none_before_any_provider_work() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = ProfileContext::with_state_root(None, Some(dir.path().to_path_buf()));
    let cancelled = AtomicBool::new(true);
    let core = vec![MediaRef {
        id: "core".to_string(),
        title: "Latency Film".to_string(),
        ..MediaRef::default()
    }];
    assert!(
        enrich_title_search(&ctx, &core, &cancelled).is_none(),
        "a pre-cancelled search runs no metadata or artwork work"
    );
}

#[test]
fn cancelled_local_title_search_skips_library_work() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("Harbor.Light.2024.mp4"), b"video")
        .expect("write local fixture");
    let dirs = vec![dir.path().display().to_string()];
    let cancelled = AtomicBool::new(true);
    let hits = super::run_title_search_local_with_cancel("Harbor", true, &dirs, Some(&cancelled));
    assert_eq!(
        hits,
        Vec::new(),
        "a pre-cancelled local phase must not return library matches"
    );
}

#[cfg(feature = "vistora-tests")]
#[test]
fn title_catalog_failure_decision_surfaces_error_but_keeps_local() {
    let local = vec![explore_test_media("local", "Local")];
    let error = || crate::services::error::ServiceError::External("archive down".to_string());
    match super::resolve_title_catalog(Vec::new(), false, Err(error())) {
        super::CatalogResolution::Fail { message, core_hits } => {
            assert_eq!(message, "archive down");
            assert_eq!(core_hits, Vec::new());
        }
        other => panic!("expected Fail, got {other:?}"),
    }
    match super::resolve_title_catalog(local.clone(), true, Err(error())) {
        super::CatalogResolution::KeepLocal(hits) => {
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].id, "local");
        }
        other => panic!("expected KeepLocal, got {other:?}"),
    }
    match super::resolve_title_catalog(
        local.clone(),
        true,
        Ok(vec![explore_test_media("catalog", "Catalog")]),
    ) {
        super::CatalogResolution::PublishReady(hits) => {
            assert!(hits.iter().any(|media| media.id == "local"));
            assert!(hits.iter().any(|media| media.id == "catalog"));
        }
        other => panic!("expected PublishReady, got {other:?}"),
    }
    match super::resolve_title_catalog(local, true, Ok(Vec::new())) {
        super::CatalogResolution::KeepLocal(hits) => assert_eq!(hits.len(), 1),
        other => panic!("expected KeepLocal on empty catalog, got {other:?}"),
    }
}
