use super::*;

#[test]
fn disliked_title_is_always_excluded_by_title_and_tmdb() {
    let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
    let disliked_title = rating65("Blocked By Title", &[], RatingValue::Dislike);
    let mut by_tmdb = rating65("Renamed Dislike", &[], RatingValue::Dislike);
    by_tmdb.tmdb_id = Some("77".to_string());
    let mut tmdb_candidate = candidate("Totally Different", MediaKind::Movie, &["Drama"]);
    tmdb_candidate.external_ids = ExternalIds {
        tmdb: Some("77".to_string()),
        ..ExternalIds::default()
    };
    let pool = vec![
        candidate("Blocked By Title", MediaKind::Movie, &["Drama"]),
        tmdb_candidate,
        candidate("Keeper Drama", MediaKind::Movie, &["Drama"]),
    ];
    let ratings = vec![disliked_title, by_tmdb];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &ratings,
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["Keeper Drama"]);
}

#[test]
fn disliked_genre_contributes_zero_so_only_overlap_candidates_drop() {
    let history = vec![
        watched("Drama Anchor", MediaKind::Movie, &["Drama"]),
        watched("Comedy Anchor", MediaKind::Movie, &["Comedy"]),
    ];
    let ratings = vec![rating65(
        "Disliked Comedy",
        &["Comedy"],
        RatingValue::Dislike,
    )];
    let pool = vec![
        candidate("ComedyOnly", MediaKind::Movie, &["Comedy"]),
        candidate("DramaComedy", MediaKind::Movie, &["Drama", "Comedy"]),
        candidate("DramaOnly", MediaKind::Movie, &["Drama"]),
    ];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &ratings,
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let names = titles(&recs);
    assert!(!names.contains(&"ComedyOnly"), "{names:?}");
    assert!(names.contains(&"DramaComedy"), "{names:?}");
    assert!(names.contains(&"DramaOnly"), "{names:?}");
    let crossover = recs.iter().find(|r| r.item.title == "DramaComedy").unwrap();
    assert_eq!(crossover.reason, "Because you watched Drama Anchor");
}

#[test]
fn watchlist_exclusion_by_tmdb_even_when_id_and_title_differ() {
    let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
    let saved = WatchlistSignal {
        id: "saved-local-id".to_string(),
        title: "Display Name Unrelated".to_string(),
        tmdb_id: Some("42".to_string()),
        genres: genre_vec(&["Drama"]),
        episode_label: None,
    };
    let mut dup = candidate("Renamed Release", MediaKind::Movie, &["Drama"]);
    dup.external_ids = ExternalIds {
        tmdb: Some("42".to_string()),
        ..ExternalIds::default()
    };
    let keeper = candidate("Keeper", MediaKind::Movie, &["Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[saved],
        ratings: &[],
        candidates: &[dup, keeper],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["Keeper"]);
}

#[test]
fn watchlist_anchored_reason_names_the_saved_title() {
    let watchlist = vec![WatchlistSignal {
        id: "w1".to_string(),
        title: "Saved Drama".to_string(),
        tmdb_id: None,
        genres: genre_vec(&["Drama"]),
        episode_label: None,
    }];
    let pool = vec![candidate("Drama Pick", MediaKind::Movie, &["Drama"])];
    let recs = recommend(RecommendationInputs {
        history: &[],
        watchlist: &watchlist,
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["Drama Pick"]);
    assert_eq!(recs[0].category, RecommendationCategory::RecommendedForYou);
    assert_eq!(recs[0].reason, "Because you saved Saved Drama");
}

#[test]
fn determinism_holds_with_all_new_signals() {
    let history = vec![
        watched65(
            "Dark",
            MediaKind::Episode,
            &["Drama", "Sci-Fi"],
            3,
            300,
            Some("S01E02"),
        ),
        watched65(
            "Dark",
            MediaKind::Episode,
            &["Drama", "Sci-Fi"],
            2,
            200,
            Some("S01E01"),
        ),
        watched65("Anchor", MediaKind::Movie, &["Drama"], 2, 100, None),
    ];
    let watchlist = vec![WatchlistSignal {
        id: "w1".to_string(),
        title: "Saved Comedy".to_string(),
        tmdb_id: None,
        genres: genre_vec(&["Comedy"]),
        episode_label: None,
    }];
    let ratings = vec![
        rating65("Fav Thriller", &["Thriller"], RatingValue::Like),
        rating65("Hated Horror", &["Horror"], RatingValue::Dislike),
    ];
    let pool = vec![
        episode_candidate("Dark", "S01E03", &["Drama"], "next"),
        candidate("Drama Pick", MediaKind::Movie, &["Drama"]),
        candidate("Thriller Pick", MediaKind::Movie, &["Thriller"]),
        candidate("Comedy Pick", MediaKind::Movie, &["Comedy"]),
        candidate("Horror Pick", MediaKind::Movie, &["Horror"]),
    ];
    let first = recommend(RecommendationInputs {
        history: &history,
        watchlist: &watchlist,
        ratings: &ratings,
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let second = recommend(RecommendationInputs {
        history: &history,
        watchlist: &watchlist,
        ratings: &ratings,
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(first, second);
    assert!(!titles(&first).contains(&"Horror Pick"));
    assert_eq!(
        first[0].category,
        RecommendationCategory::ContinueYourSeries
    );
}

#[test]
fn candidate_pool_drops_policy_blocked_disliked_and_duplicate_candidates() {
    let disliked_signal = rating65("Disliked Drama", &["Drama"], RatingValue::Dislike);
    let disliked: Vec<&RatingSignal> = vec![&disliked_signal];
    let disliked_genres = genre_keys(&disliked_signal.genres);
    let blocked = candidate("Hot.Porn.Stars.XXX.2023", MediaKind::Movie, &["Drama"]);
    let dup = candidate("Keeper", MediaKind::Movie, &["Drama", "Comedy"]);
    let other = candidate("Disliked Drama", MediaKind::Movie, &["Drama"]);
    let candidates = [blocked, dup.clone(), dup, other];
    let pool = candidate_pool(
        &candidates,
        VisibilityPolicy::new(Visibility::Enforce),
        &disliked,
        &disliked_genres,
    );
    assert_eq!(pool.len(), 1, "only the keeper survives");
    assert_eq!(pool[0].media.title, "Keeper");
    assert!(!pool[0].candidate_genres.contains("drama"));
    assert!(pool[0].candidate_genres.contains("comedy"));
}

#[test]
fn score_watched_weights_anchor_and_same_kind() {
    let history = vec![watched65(
        "Anchor",
        MediaKind::Movie,
        &["Drama", "Thriller"],
        2,
        50,
        None,
    )];
    let prepared_pool = {
        let cand = candidate("Pick", MediaKind::Movie, &["Drama", "Thriller"]);
        candidate_pool(
            std::slice::from_ref(&cand),
            VisibilityPolicy::new(Visibility::Allow),
            &[],
            &HashSet::new(),
        )
        .pop()
        .expect("prepared")
        .media
        .clone()
    };
    let cand = prepared_pool;
    let pool = candidate_pool(
        std::slice::from_ref(&cand),
        VisibilityPolicy::new(Visibility::Allow),
        &[],
        &HashSet::new(),
    );
    let ctx = ScoringContext::new(&history, &[], Vec::new(), &[], &HashSet::new());
    let score = score_watched(&ctx, &pool[0]);
    assert_eq!(score.weighted, 4, "weight 2 x 2 shared genres");
    assert_eq!(score.unweighted, 2);
    assert_eq!(score.anchor, Some((2, "Anchor")));
    assert!(score.same_kind);
    assert_eq!(score.recency, 50);
}

#[test]
fn score_watchlist_and_score_ratings_count_overlap_and_anchor() {
    let watchlist = vec![WatchlistSignal {
        id: "w1".to_string(),
        title: "Saved Drama".to_string(),
        tmdb_id: None,
        genres: genre_vec(&["Drama"]),
        episode_label: None,
    }];
    let liked_signal = rating65("Liked Drama", &["Drama", "Thriller"], RatingValue::Like);
    let liked = vec![&liked_signal];
    let cand = candidate("Pick", MediaKind::Movie, &["Drama", "Thriller"]);
    let pool = candidate_pool(
        std::slice::from_ref(&cand),
        VisibilityPolicy::new(Visibility::Allow),
        &[],
        &HashSet::new(),
    );
    let ctx = ScoringContext::new(&[], &watchlist, liked, &[], &HashSet::new());
    let watchlist_score = score_watchlist(&ctx, &pool[0]);
    assert_eq!(watchlist_score.overlap, 1);
    assert_eq!(watchlist_score.anchor, Some((1, "Saved Drama")));
    let ratings_score = score_ratings(&ctx, &pool[0]);
    assert_eq!(ratings_score.overlap, 2);
    assert_eq!(ratings_score.anchor, Some((2, "Liked Drama")));
}

#[test]
fn merge_categories_continue_episode_precedes_exclusion() {
    let history = vec![watched65(
        "Some Series",
        MediaKind::Episode,
        &["Drama"],
        0,
        10,
        Some("S01E01"),
    )];
    let cand = episode_candidate("Some Series", "S01E02", &["Comedy"], "next");
    let pool = candidate_pool(
        std::slice::from_ref(&cand),
        VisibilityPolicy::new(Visibility::Allow),
        &[],
        &HashSet::new(),
    );
    let ctx = ScoringContext::new(&history, &[], Vec::new(), &[], &HashSet::new());
    let scores = CandidateScores {
        watched: score_watched(&ctx, &pool[0]),
        watchlist: score_watchlist(&ctx, &pool[0]),
        ratings: score_ratings(&ctx, &pool[0]),
    };
    let merged = merge_categories(&pool[0], &scores, &ctx).expect("continue pick");
    assert_eq!(
        merged.0.category,
        RecommendationCategory::ContinueYourSeries
    );
    assert_eq!(merged.0.reason, "Continue watching Some Series");
    assert!(merged.0.score >= 50, "continue bonus: {}", merged.0.score);
    assert_eq!(merged.1, 10);
}

#[test]
fn merge_categories_drops_zero_overlap_candidate() {
    let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
    let cand = candidate("Comedy Pick", MediaKind::Movie, &["Comedy"]);
    let pool = candidate_pool(
        std::slice::from_ref(&cand),
        VisibilityPolicy::new(Visibility::Allow),
        &[],
        &HashSet::new(),
    );
    let ctx = ScoringContext::new(&history, &[], Vec::new(), &[], &HashSet::new());
    let scores = CandidateScores {
        watched: score_watched(&ctx, &pool[0]),
        watchlist: score_watchlist(&ctx, &pool[0]),
        ratings: score_ratings(&ctx, &pool[0]),
    };
    assert!(merge_categories(&pool[0], &scores, &ctx).is_none());
}
