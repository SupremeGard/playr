use super::*;

#[test]
fn title_fallback_attempts_only_matching_the_oc_hit_not_unrelated_seeded_results() {
    let matching = "The.O.C.S01E02.1080p.WEB-DL.x265-GROUP";
    let mut hits = vec![
        test_hit(
            "Unrelated Blockbuster S01E02 2160p",
            &test_magnet('a'),
            900,
            Some(1),
            Some(2),
        ),
        test_hit_with_dn(
            matching,
            'b',
            "The.O.C.S01E02.1080p.WEB-DL.x265-GROUP",
            10,
            (Some(1), Some(2)),
        ),
        test_hit(
            "Wrong Show S01E02 1080p",
            &test_magnet('c'),
            500,
            Some(1),
            Some(2),
        ),
    ];
    prepare_title_hits(&mut hits, "The O.C.", Some(1), Some(2));
    let mut attempted = Vec::new();
    let mut progress = AttemptProgress::default();
    let outcome = run_attempt_sequence(
        serve_candidates(None, hits),
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| -> AttemptOutcome<String> {
            match candidate {
                ServeCandidate::PreferredMagnet(_) => unreachable!("no preferred magnet"),
                ServeCandidate::Hit(hit) => {
                    attempted.push(hit.title);
                    AttemptOutcome::Playable("http://127.0.0.1:3347/The.OC.S01E02.mp4".to_string())
                }
            }
        },
    );
    assert_eq!(
        attempted,
        [matching],
        "only the requested The O.C. fallback hit may reach the attempt loop"
    );
    assert!(progress.fallback_url.is_none());
    assert_eq!(
        outcome.accepted.as_deref(),
        Some("http://127.0.0.1:3347/The.OC.S01E02.mp4")
    );
}

#[test]
fn title_fallback_keeps_numeric_qualifiers_and_elided_punctuation_matches() {
    let mut hits = vec![
        test_hit(
            "Blade Runner 1982 1080p BluRay",
            &test_magnet('a'),
            900,
            None,
            None,
        ),
        test_hit(
            "Blade Runner 1080p BluRay",
            &test_magnet('b'),
            800,
            None,
            None,
        ),
        test_hit(
            "Blade Runner 2049 2017 1080p BluRay",
            &test_magnet('c'),
            0,
            None,
            None,
        ),
    ];
    prepare_title_hits(&mut hits, "Blade Runner 2049", None, None);
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Blade Runner 2049 2017 1080p BluRay"],
        "a 2049 request matches only 2049 candidates, not 1982/plain Blade Runner"
    );

    let mut plain_hits = vec![
        test_hit(
            "Blade Runner 1982 1080p BluRay",
            &test_magnet('d'),
            900,
            None,
            None,
        ),
        test_hit(
            "Blade Runner 1080p BluRay",
            &test_magnet('e'),
            800,
            None,
            None,
        ),
        test_hit(
            "Blade Runner 2049 2017 1080p BluRay",
            &test_magnet('f'),
            0,
            None,
            None,
        ),
    ];
    prepare_title_hits(&mut plain_hits, "Blade Runner", None, None);
    let titles: Vec<&str> = plain_hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Blade Runner 1982 1080p BluRay",
            "Blade Runner 1080p BluRay"
        ],
        "plain Blade Runner keeps its own variants without matching 2049"
    );

    for (query, title) in [
        ("Schitt's Creek", "Schitts.Creek.S01E01.1080p.WEB-DL"),
        ("Spider-Man", "Spiderman.2002.1080p.BluRay"),
    ] {
        let mut hits = vec![test_hit(title, &test_magnet('a'), 0, None, None)];
        prepare_title_hits(&mut hits, query, None, None);
        assert_eq!(
            hits.len(),
            1,
            "elided punctuation release {title:?} must match {query:?}"
        );
    }

    let mut sintel = vec![test_hit(
        "Sintel.2010.1080p.WEBRip.x264-GROUP",
        &test_magnet('b'),
        0,
        None,
        None,
    )];
    prepare_title_hits(&mut sintel, "Sintel", None, None);
    assert_eq!(
        sintel.len(),
        1,
        "a release year (Sintel 2010) is not a numeric title qualifier"
    );
}

#[test]
fn title_fallback_drops_unrelated_archive_and_seasonless_hits_and_accepts_the_oc_variants() {
    let mut unrelated = vec![
        test_archive_hit("Some Other Old Movie", "other"),
        test_hit(
            "Completely Different Film 2160p",
            &test_magnet('a'),
            9000,
            None,
            None,
        ),
    ];
    prepare_title_hits(&mut unrelated, "The O.C.", None, None);
    assert!(
        unrelated.is_empty(),
        "unrelated archive/movie fallback hits are rejected: {unrelated:?}"
    );

    let mut archive = vec![test_archive_hit("The O.C.", "the-oc")];
    prepare_title_hits(&mut archive, "The O.C.", None, None);
    assert_eq!(archive.len(), 1, "matching archive hit survives");

    for (ch, title) in [
        ('b', "The.O.C.S01E02.1080p.WEB-DL"),
        ('c', "The OC S01E02 720p"),
        ('d', "The.O.C.Complete.Series.1080p"),
    ] {
        let mut hits = vec![test_hit(title, &test_magnet(ch), 0, None, None)];
        prepare_title_hits(&mut hits, "The O.C.", None, None);
        assert_eq!(hits.len(), 1, "title variant {title:?} must match The O.C.");
    }
}

#[test]
fn title_fallback_keeps_matching_complete_and_untagged_last_resorts_and_rejects_wrong_magnet_dn() {
    let mut hits = vec![
        test_hit_shape(
            "Unrelated Show Complete Series",
            &test_magnet('a'),
            99,
            (None, None),
            (None, false),
        ),
        test_hit_with_dn(
            "The.O.C.S01E02.720p.WEB-DL",
            'b',
            "Other.Show.S01E02.720p.WEB-DL",
            50,
            (Some(1), Some(2)),
        ),
        test_hit_shape(
            "The.O.C.Complete.Series.1080p.WEB-DL",
            &test_magnet('c'),
            0,
            (None, None),
            (None, false),
        ),
        test_hit(
            "The.O.C.S01E02.1080p.WEB-DL",
            &test_magnet('d'),
            0,
            Some(1),
            Some(2),
        ),
    ];
    prepare_title_hits(&mut hits, "The O.C.", Some(1), Some(2));
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "The.O.C.S01E02.1080p.WEB-DL",
            "The.O.C.Complete.Series.1080p.WEB-DL"
        ],
        "unrelated and wrong-magnet-dn hits are dropped while matching complete/untagged last resorts remain"
    );
}

#[test]
fn serve_title_request_preserves_the_oc_punctuation_from_raw_magnet_dn_and_release_target() {
    let magnet = format!(
        "{}&dn=The.O.C.S01E02.1080p.WEB-DL.x265-GROUP",
        test_magnet('a')
    );
    let media = test_media(
        MediaKind::Episode,
        "The O.C.",
        Some(&magnet),
        Some("S01E02"),
    );
    let request = serve_title_request_for_media(&media);
    assert_eq!(
        serve_title_query(&request),
        ("The O.C.".to_string(), Some(1), Some(2))
    );
    assert_eq!(request.preferred_magnet.as_deref(), Some(magnet.as_str()));

    let pasted = test_media(MediaKind::ExternalRef, "", Some(&magnet), None);
    let pasted_request = serve_title_request_for_media(&pasted);
    assert_eq!(
        serve_title_query(&pasted_request),
        ("The O.C.".to_string(), Some(1), Some(2))
    );
}

#[test]
fn serve_title_request_for_media_never_searches_pasted_magnet_uris() {
    let magnet_with_dn = format!("{}&dn=Sintel", test_magnet('a'));
    let pasted_with_dn = test_media(
        MediaKind::ExternalRef,
        &magnet_with_dn,
        Some(&magnet_with_dn),
        None,
    );
    let request = serve_title_request_for_media(&pasted_with_dn);
    assert_eq!(
        request.target, "Sintel",
        "pasted magnet with dn uses only the cleaned dn name"
    );
    assert_eq!(
        serve_title_query(&request),
        ("Sintel".to_string(), None, None),
        "query is clean and never the magnet URI"
    );
    assert!(
        !request.title.contains("magnet:"),
        "display title is not a magnet URI"
    );
    assert_eq!(
        request.preferred_magnet.as_deref(),
        Some(magnet_with_dn.as_str())
    );

    let magnet_no_dn = test_magnet('b');
    let pasted_no_dn = test_media(
        MediaKind::ExternalRef,
        &magnet_no_dn,
        Some(&magnet_no_dn),
        None,
    );
    let request_no_dn = serve_title_request_for_media(&pasted_no_dn);
    assert_eq!(
        request_no_dn.target, "",
        "pasted magnet without dn has no searchable fallback title"
    );
    assert_eq!(
        serve_title_query(&request_no_dn),
        (String::new(), None, None),
        "serve_title_query never turns a magnet URI into a query"
    );
    assert_eq!(
        request_no_dn.preferred_magnet.as_deref(),
        Some(magnet_no_dn.as_str())
    );
    let direct = super::ServeTitleRequest::new(&magnet_no_dn, &magnet_no_dn);
    assert_eq!(
        serve_title_query(&direct),
        (String::new(), None, None),
        "magnet target and magnet title are both unusable as a search query"
    );
}

#[test]
fn serve_title_without_clean_query_reports_meaningful_failure() {
    let magnet = test_magnet('c');
    let request = super::ServeTitleRequest::new(&magnet, &magnet);
    let (tx, rx) = std::sync::mpsc::channel();
    super::serve_title(request, ServeCancel::new(), move |outcome| {
        let _ = tx.send(outcome);
    });
    match rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("serve outcome without network fallback")
    {
        ServeOutcome::Failed { failure } => {
            assert!(
                failure
                    .error
                    .contains("no clean title available for fallback search")
            );
            assert!(!failure.error.contains("magnet:"));
        }
        other => panic!("expected Failed, got {other:?}"),
    }
}

#[test]
fn cancelled_serve_title_returns_without_delivering_an_outcome() {
    let magnet = test_magnet('c');
    let request = super::ServeTitleRequest::new(&magnet, &magnet);
    let cancel = ServeCancel::new();
    cancel.cancel();
    let (tx, rx) = std::sync::mpsc::channel();
    super::serve_title(request, cancel, move |outcome| {
        let _ = tx.send(outcome);
    });
    match rx.recv_timeout(std::time::Duration::from_secs(2)) {
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {}
        other => panic!("cancelled serve must not invoke the callback: {other:?}"),
    }
}

#[test]
fn metadata_only_title_requests_match_clean_titles_and_explicit_coords() {
    let resolution = crate::services::playback::metadata_resolution::resolve_metadata_media;
    let resolve_episode = crate::services::playback::metadata_resolution::resolve_metadata_episode;
    let series = test_media(MediaKind::Series, "Eshref Tek", None, None);
    let resolved = resolution(&series, None).expect("metadata series resolves");
    let request = serve_title_request_for_media(&resolved);
    assert_eq!(
        serve_title_query(&request),
        ("Eshref Tek".to_string(), Some(1), Some(1)),
        "metadata series derives default S01E01 coordinates from the clean title"
    );
    assert_eq!(request.preferred_magnet, None);

    let mut hits = vec![
        test_hit_shape(
            "Eshref.Tek.S01E01.1080p.WEB-DL",
            &test_magnet('a'),
            0,
            (Some(1), Some(1)),
            (None, false),
        ),
        test_hit_shape(
            "Eshref.Tek.S02E01.1080p.WEB-DL",
            &test_magnet('b'),
            10,
            (Some(2), Some(1)),
            (None, false),
        ),
        test_hit_shape(
            "Other.Show.S01E01.1080p.WEB-DL",
            &test_magnet('c'),
            20,
            (Some(1), Some(1)),
            (None, false),
        ),
    ];
    let (query, season, episode) = serve_title_query(&request);
    prepare_title_hits(&mut hits, &query, season, episode);
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Eshref.Tek.S01E01.1080p.WEB-DL"],
        "metadata request matching rejects unrelated titles and conflicting seasons"
    );

    let ep_media = resolve_episode(&series, 2, 3).expect("metadata episode resolves");
    let ep_request = serve_title_request_for_media(&ep_media);
    assert_eq!(
        serve_title_query(&ep_request),
        ("Eshref Tek".to_string(), Some(2), Some(3)),
        "explicit episode coordinates ride in episode_label"
    );

    let movie = test_media(MediaKind::Movie, "Blade Runner 2049", None, None);
    let resolved_movie = resolution(&movie, None).expect("metadata movie resolves");
    let movie_request = serve_title_request_for_media(&resolved_movie);
    assert_eq!(movie_request.target, "Blade Runner 2049");
    assert_eq!(
        serve_title_query(&movie_request),
        ("Blade Runner 2049".to_string(), None, None),
        "raw numeric title qualifier is preserved"
    );
    let mut movie_hits = vec![
        test_hit(
            "Blade.Runner.2049.2017.1080p.BluRay",
            &test_magnet('d'),
            0,
            None,
            None,
        ),
        test_hit(
            "Blade.Runner.1982.1080p.BluRay",
            &test_magnet('e'),
            10,
            None,
            None,
        ),
    ];
    prepare_title_hits(&mut movie_hits, "Blade Runner 2049", None, None);
    let titles: Vec<&str> = movie_hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Blade.Runner.2049.2017.1080p.BluRay"],
        "numeric qualifier selects the right film and rejects the wrong year"
    );
}

#[test]
fn untagged_retry_recovers_a_pack_after_empty_tagged_torrent_search() {
    use playr::backend::engine::SearchContext;

    let context = SearchContext {
        quality: None,
        limit: 10,
        season: Some(1),
        episode: Some(2),
        allow_adult: false,
    };
    let pack = test_hit_shape(
        "The.O.C.S01.1080p.WEB-DL",
        &test_magnet('a'),
        10,
        (Some(1), None),
        (None, true),
    );
    let mut calls = Vec::new();
    let (hits, had_torrent_hits) = search_torrent_title_hits(&context, "The O.C.", |ctx, query| {
        calls.push((ctx.season, ctx.episode, query.to_string()));
        if ctx.season.is_none() && ctx.episode.is_none() {
            vec![pack.clone()]
        } else {
            Vec::new()
        }
    });
    assert_eq!(
        calls,
        [
            (Some(1), Some(2), "The O.C.".to_string()),
            (None, None, "The O.C.".to_string())
        ],
        "one untagged retry follows the empty tagged torrent search"
    );
    assert!(
        had_torrent_hits,
        "the untagged pack hit counts as a raw torrent hit"
    );
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(titles, ["The.O.C.S01.1080p.WEB-DL"]);
    let candidates = serve_candidates(None, hits);
    assert!(
        matches!(
            candidates.as_slice(),
            [ServeCandidate::Hit(hit)] if hit.title == "The.O.C.S01.1080p.WEB-DL"
        ),
        "the surviving season pack is the candidate that gets chosen"
    );
}

#[test]
fn tagged_surviving_hit_does_not_trigger_untagged_retry() {
    use playr::backend::engine::SearchContext;

    let context = SearchContext {
        quality: None,
        limit: 10,
        season: Some(1),
        episode: Some(2),
        allow_adult: false,
    };
    let exact = test_hit(
        "The.O.C.S01E02.1080p.WEB-DL",
        &test_magnet('b'),
        5,
        Some(1),
        Some(2),
    );
    let mut calls = Vec::new();
    let (hits, had_torrent_hits) = search_torrent_title_hits(&context, "The O.C.", |ctx, query| {
        calls.push((ctx.season, ctx.episode, query.to_string()));
        vec![exact.clone()]
    });
    assert_eq!(
        calls,
        [(Some(1), Some(2), "The O.C.".to_string())],
        "a tagged hit that survives filtering never retries untagged"
    );
    assert!(had_torrent_hits);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].title, "The.O.C.S01E02.1080p.WEB-DL");
}

#[test]
fn tagged_raw_hits_filtered_out_retry_untagged_once_with_original_coords() {
    use playr::backend::engine::SearchContext;

    let context = SearchContext {
        quality: None,
        limit: 10,
        season: Some(1),
        episode: Some(2),
        allow_adult: false,
    };
    let wrong_season = test_hit(
        "The.O.C.S02E02.1080p.WEB-DL",
        &test_magnet('c'),
        100,
        Some(2),
        Some(2),
    );
    let wrong_episode = test_hit(
        "The.O.C.S01E03.1080p.WEB-DL",
        &test_magnet('d'),
        90,
        Some(1),
        Some(3),
    );
    let exact = test_hit(
        "The.O.C.S01E02.1080p.WEB-DL",
        &test_magnet('e'),
        1,
        Some(1),
        Some(2),
    );
    let mut calls = Vec::new();
    let (hits, had_torrent_hits) = search_torrent_title_hits(&context, "The O.C.", |ctx, query| {
        calls.push((ctx.season, ctx.episode, query.to_string()));
        if ctx.season == Some(1) && ctx.episode == Some(2) {
            vec![test_hit(
                "Unrelated.Show.S01E02.1080p.WEB-DL",
                &test_magnet('a'),
                999,
                Some(1),
                Some(2),
            )]
        } else {
            vec![wrong_season.clone(), wrong_episode.clone(), exact.clone()]
        }
    });
    assert_eq!(
        calls,
        [
            (Some(1), Some(2), "The O.C.".to_string()),
            (None, None, "The O.C.".to_string())
        ],
        "raw tagged hits fully filtered out still retry exactly once"
    );
    assert!(
        had_torrent_hits,
        "raw tagged hits keep archive fallback semantics even when filtered out"
    );
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        ["The.O.C.S01E02.1080p.WEB-DL"],
        "original S01E02 coordinates filter wrong season and wrong episode after retry"
    );

    let mut exhausted_calls = Vec::new();
    let (exhausted_hits, exhausted_raw) =
        search_torrent_title_hits(&context, "The O.C.", |ctx, query| {
            exhausted_calls.push((ctx.season, ctx.episode, query.to_string()));
            if ctx.season.is_none() {
                vec![wrong_episode.clone()]
            } else {
                vec![wrong_season.clone()]
            }
        });
    assert_eq!(exhausted_calls.len(), 2, "at most one untagged retry");
    assert!(
        exhausted_raw,
        "raw hits from either torrent attempt keep archive-fallback semantics"
    );
    assert_eq!(
        exhausted_hits.len(),
        0,
        "untagged retry hits that still fail original coordinates are dropped"
    );
}

#[test]
fn resolved_season_pack_magnet_request_keeps_clean_query_and_explicit_coords() {
    let magnet = format!("{}&dn=The.O.C.S01.1080p.WEB-DL", test_magnet('a'));
    let pack = test_media(MediaKind::Season, "The O.C.", Some(&magnet), Some("S01"));
    let resolved =
        crate::services::playback::metadata_resolution::resolve_metadata_pack(&pack, None)
            .expect("season pack resolves");
    let request = serve_title_request_for_media(&resolved);
    assert_eq!(
        serve_title_query(&request),
        ("The O.C.".to_string(), Some(1), Some(1))
    );
    assert_eq!(request.target, "The O.C.");
    assert_eq!(request.title, "The O.C.");
    assert_eq!((request.season, request.episode), (Some(1), Some(1)));
    assert_eq!(request.preferred_magnet.as_deref(), Some(magnet.as_str()));
}

fn dexter_spin_off_hits(
    count: u8,
    season: Option<u32>,
    episode: Option<u32>,
) -> Vec<playr::backend::search::Hit> {
    let spin_offs = [
        "Dexter.Resurrection",
        "Dexter.New.Blood",
        "Dexter.Original.Sin",
    ];
    (0..count)
        .map(|index| {
            let show = spin_offs[usize::from(index) % spin_offs.len()];
            test_hit(
                &format!("{show}.S01E01.1080p.WEB-DL"),
                &test_magnet(char::from(b'a' + index)),
                100 - i64::from(index),
                season,
                episode,
            )
        })
        .collect()
}

#[test]
fn broad_title_wide_candidate_window_keeps_exact_season_pack_past_spin_offs() {
    use playr::backend::engine::SearchContext;

    let context = SearchContext {
        quality: None,
        limit: 10,
        season: Some(1),
        episode: Some(1),
        allow_adult: false,
    };
    let mut candidates = dexter_spin_off_hits(12, Some(1), Some(1));
    candidates.push(test_hit_shape(
        "Dexter.S01.1080p.BluRay.x264-GROUP",
        &test_magnet('z'),
        50,
        (Some(1), None),
        (None, true),
    ));
    let mut calls = Vec::new();
    let (hits, had_torrent_hits) = search_torrent_title_hits(&context, "Dexter", |ctx, query| {
        calls.push((ctx.limit, ctx.season, ctx.episode, query.to_string()));
        candidates.iter().take(ctx.limit).cloned().collect()
    });
    assert_eq!(
        calls.len(),
        1,
        "a surviving tagged pack skips the untagged retry"
    );
    assert_eq!(calls[0].1, Some(1));
    assert_eq!(calls[0].2, Some(1));
    assert_eq!(calls[0].3, "Dexter");
    assert!(
        calls[0].0 > context.limit,
        "candidate query uses a wider window than the requested limit: {}",
        calls[0].0
    );
    assert!(had_torrent_hits);
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Dexter.S01.1080p.BluRay.x264-GROUP"],
        "spin-offs are filtered out and the exact-title season pack past index 10 survives"
    );
}

#[test]
fn surviving_title_hits_are_truncated_to_the_requested_limit_after_filtering() {
    use playr::backend::engine::SearchContext;

    let context = SearchContext {
        quality: None,
        limit: 2,
        season: Some(1),
        episode: Some(2),
        allow_adult: false,
    };
    let exact_titles = [
        "Dexter.S01E02.1080p.WEB-DL",
        "Dexter.S01E02.720p.WEB-DL",
        "Dexter.S01E02.1080p.BluRay",
    ];
    let mut candidates = vec![test_hit(
        "Dexter.New.Blood.S01E02.1080p.WEB-DL",
        &test_magnet('a'),
        100,
        Some(1),
        Some(2),
    )];
    for (title, ch) in exact_titles.iter().copied().zip(['b', 'c', 'd']) {
        candidates.push(test_hit(title, &test_magnet(ch), 50, Some(1), Some(2)));
    }
    let mut calls = Vec::new();
    let (hits, had_torrent_hits) = search_torrent_title_hits(&context, "Dexter", |ctx, query| {
        calls.push((ctx.limit, ctx.season, ctx.episode, query.to_string()));
        candidates.iter().take(ctx.limit).cloned().collect()
    });
    assert_eq!(
        calls.len(),
        1,
        "tagged exact-title survivors skip the untagged retry"
    );
    assert_eq!(calls[0].1, Some(1));
    assert_eq!(calls[0].2, Some(2));
    assert_eq!(calls[0].3, "Dexter");
    assert!(had_torrent_hits);
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        [exact_titles[0], exact_titles[1]],
        "filtering runs on the wider window before capping to the requested limit"
    );

    let zero_limit_context = SearchContext {
        limit: 0,
        ..context
    };
    let (zero_hits, _) = search_torrent_title_hits(&zero_limit_context, "Dexter", |ctx, _| {
        candidates.iter().take(ctx.limit).cloned().collect()
    });
    assert_eq!(
        zero_hits.len(),
        1,
        "a zero request limit still returns one hit"
    );
}

#[test]
fn untagged_retry_uses_wide_candidate_window_before_filtering() {
    use playr::backend::engine::SearchContext;

    let context = SearchContext {
        quality: None,
        limit: 10,
        season: Some(1),
        episode: Some(1),
        allow_adult: false,
    };
    let mut untagged_candidates = dexter_spin_off_hits(12, None, None);
    untagged_candidates.push(test_hit_shape(
        "Dexter.S01.1080p.BluRay.x264-GROUP",
        &test_magnet('z'),
        50,
        (Some(1), None),
        (None, true),
    ));
    let mut calls = Vec::new();
    let (hits, had_torrent_hits) = search_torrent_title_hits(&context, "Dexter", |ctx, query| {
        calls.push((ctx.limit, ctx.season, ctx.episode, query.to_string()));
        if ctx.season.is_some() {
            vec![test_hit(
                "Dexter.Resurrection.S01E01.1080p.WEB-DL",
                &test_magnet('y'),
                100,
                Some(1),
                Some(1),
            )]
        } else {
            untagged_candidates
                .iter()
                .take(ctx.limit)
                .cloned()
                .collect()
        }
    });
    assert_eq!(
        calls.len(),
        2,
        "tagged raw hits filtered out still retry untagged once"
    );
    assert_eq!(calls[0].1, Some(1));
    assert_eq!(calls[0].2, Some(1));
    assert_eq!(calls[1].1, None);
    assert_eq!(calls[1].2, None);
    assert_eq!(calls[1].3, "Dexter");
    assert!(
        calls[1].0 > context.limit,
        "untagged retry uses the wider candidate window: {}",
        calls[1].0
    );
    assert!(had_torrent_hits);
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Dexter.S01.1080p.BluRay.x264-GROUP"],
        "untagged retry keeps the exact-title season pack past index 10"
    );
}
