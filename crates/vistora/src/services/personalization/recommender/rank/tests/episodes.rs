use super::*;

#[test]
fn allow_predicate_blocks_candidate_with_perfect_overlap() {
    let history = vec![watched("Anchor", MediaKind::Movie, &["Drama", "Thriller"])];
    let blocked = candidate(
        "Hot.Porn.Stars.XXX.2023",
        MediaKind::Movie,
        &["Drama", "Thriller"],
    );
    let allowed = candidate("Allowed Drama", MediaKind::Movie, &["Drama", "Thriller"]);
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &[blocked, allowed],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Enforce),
    });
    assert_eq!(titles(&recs), ["Allowed Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &[candidate(
            "Hot.Porn.Stars.XXX.2023",
            MediaKind::Movie,
            &["Drama"],
        )],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Enforce),
    });
    assert_eq!(recs, [] as [Recommendation; 0]);
}

#[test]
fn play_count_weighting_shifts_ranking_and_legacy_zero_weights_one() {
    let legacy = vec![
        watched65("Drama Anchor", MediaKind::Movie, &["Drama"], 0, 0, None),
        watched65("Comedy Anchor", MediaKind::Movie, &["Comedy"], 0, 0, None),
    ];
    let pool = vec![
        candidate("DramaPick", MediaKind::Movie, &["Drama"]),
        candidate("ComedyPick", MediaKind::Movie, &["Comedy"]),
    ];
    let recs = recommend(RecommendationInputs {
        history: &legacy,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["ComedyPick", "DramaPick"]);
    assert_eq!(recs[0].score, recs[1].score);

    let rewatched = vec![
        watched65("Drama Anchor", MediaKind::Movie, &["Drama"], 9, 0, None),
        watched65("Comedy Anchor", MediaKind::Movie, &["Comedy"], 1, 0, None),
    ];
    let recs = recommend(RecommendationInputs {
        history: &rewatched,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["DramaPick", "ComedyPick"]);
    assert!(recs[0].score > recs[1].score);
}

#[test]
fn recency_is_only_a_tie_break() {
    let history = vec![
        watched65("Old Drama", MediaKind::Movie, &["Drama"], 0, 100, None),
        watched65("New Comedy", MediaKind::Movie, &["Comedy"], 0, 200, None),
    ];
    let pool = vec![
        candidate("Zebra Comedy", MediaKind::Movie, &["Comedy"]),
        candidate("Aardvark Drama", MediaKind::Movie, &["Drama"]),
    ];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(recs[0].score, recs[1].score);
    assert_eq!(titles(&recs), ["Zebra Comedy", "Aardvark Drama"]);
}

#[test]
fn episode_history_counts_once_per_series_for_the_genre_profile() {
    let history = vec![
        watched65(
            "Dark",
            MediaKind::Episode,
            &["Drama"],
            0,
            300,
            Some("S01E03"),
        ),
        watched65(
            "Dark",
            MediaKind::Episode,
            &["Drama"],
            0,
            200,
            Some("S01E02"),
        ),
        watched65(
            "Dark",
            MediaKind::Episode,
            &["Drama"],
            0,
            100,
            Some("S01E01"),
        ),
        watched65(
            "Solo",
            MediaKind::Movie,
            &["Comedy", "Thriller"],
            0,
            50,
            None,
        ),
    ];
    let pool = vec![
        candidate("DramaPick", MediaKind::Movie, &["Drama"]),
        candidate(
            "ComedyThrillerPick",
            MediaKind::Movie,
            &["Comedy", "Thriller"],
        ),
    ];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["ComedyThrillerPick", "DramaPick"]);
    let comedy_score = recs
        .iter()
        .find(|r| r.item.title == "ComedyThrillerPick")
        .unwrap()
        .score;
    let drama_score = recs
        .iter()
        .find(|r| r.item.title == "DramaPick")
        .unwrap()
        .score;
    assert!(comedy_score > drama_score, "{recs:?}");
}

#[test]
fn continue_your_series_row_holds_only_unwatched_pool_episodes() {
    let history = vec![
        watched65(
            "Dark",
            MediaKind::Episode,
            &["Drama"],
            0,
            200,
            Some("S01E02"),
        ),
        watched65(
            "Dark",
            MediaKind::Episode,
            &["Drama"],
            0,
            100,
            Some("S01E01"),
        ),
    ];
    let next_ep = episode_candidate("Dark", "S01E03", &[], "3");
    let watched_ep = episode_candidate("Dark", "S01E02", &["Drama"], "2");
    let whole_series = candidate("Dark", MediaKind::Series, &["Drama"]);
    let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &[watched_ep, whole_series, other, next_ep],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let continue_recs: Vec<&Recommendation> = recs
        .iter()
        .filter(|r| r.category == RecommendationCategory::ContinueYourSeries)
        .collect();
    assert_eq!(continue_recs.len(), 1);
    assert_eq!(
        continue_recs[0].item.episode_label.as_deref(),
        Some("S01E03")
    );
    assert!(
        continue_recs[0].reason.contains("Dark"),
        "{}",
        continue_recs[0].reason
    );
    assert_eq!(
        recs.iter().filter(|r| r.item.title == "Dark").count(),
        1,
        "{recs:?}"
    );
    assert!(
        recs.iter()
            .all(|r| r.item.episode_label.as_deref() != Some("S01E02"))
    );
    let pool = vec![candidate("Dark", MediaKind::Series, &["Drama"])];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert!(
        recs.iter()
            .all(|r| r.category != RecommendationCategory::ContinueYourSeries)
    );
}

#[test]
fn episode_kind_continues_and_recency_matches() {
    let zebra = watched65(
        "Zebra",
        MediaKind::Episode,
        &["Drama"],
        0,
        300,
        Some("S01E02"),
    );
    let alpha = watched65(
        "Alpha",
        MediaKind::Episode,
        &["Drama"],
        0,
        100,
        Some("S01E02"),
    );
    assert_eq!(
        continue_recency(
            std::slice::from_ref(&zebra),
            &candidate("Zebra", MediaKind::Series, &[])
        ),
        300
    );
    let history = vec![alpha, zebra];
    let pool = vec![
        episode_candidate("Alpha", "S01E03", &[], "a3"),
        episode_candidate("Zebra", "S01E03", &[], "z3"),
    ];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert!(
        recs.iter()
            .all(|r| r.category == RecommendationCategory::ContinueYourSeries)
    );
    assert_eq!(titles(&recs), ["Zebra", "Alpha"]);
}

#[test]
fn series_kind_neither_continues_nor_groups() {
    let series = watched65(
        "Dark",
        MediaKind::Series,
        &["Drama"],
        0,
        200,
        Some("S01E02"),
    );
    assert_eq!(
        continue_recency(
            std::slice::from_ref(&series),
            &candidate("Dark", MediaKind::Series, &[])
        ),
        0
    );
    let recs = recommend(RecommendationInputs {
        history: std::slice::from_ref(&series),
        watchlist: &[],
        ratings: &[],
        candidates: &[episode_candidate("Dark", "S01E03", &[], "3")],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert!(recs.is_empty(), "{recs:?}");

    let mut history: Vec<WatchedSignal> = (0..3).map(|_| series.clone()).collect();
    history.push(watched65(
        "Solo",
        MediaKind::Movie,
        &["Comedy", "Thriller"],
        0,
        50,
        None,
    ));
    let pool = vec![
        candidate("DramaPick", MediaKind::Movie, &["Drama"]),
        candidate(
            "ComedyThrillerPick",
            MediaKind::Movie,
            &["Comedy", "Thriller"],
        ),
    ];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let drama_score = recs
        .iter()
        .find(|r| r.item.title == "DramaPick")
        .unwrap()
        .score;
    let comedy_score = recs
        .iter()
        .find(|r| r.item.title == "ComedyThrillerPick")
        .unwrap()
        .score;
    assert!(drama_score > comedy_score, "{recs:?}");
}

#[test]
fn liked_title_anchors_similar_to_your_favorites_and_is_itself_excluded() {
    let ratings = vec![rating65("Fav Drama", &["Drama"], RatingValue::Like)];
    let fav_itself = candidate("Fav Drama", MediaKind::Movie, &["Drama"]);
    let pick = candidate("Drama Pick", MediaKind::Movie, &["Drama"]);
    let comedy = candidate("Comedy Pick", MediaKind::Movie, &["Comedy"]);
    let recs = recommend(RecommendationInputs {
        history: &[],
        watchlist: &[],
        ratings: &ratings,
        candidates: &[fav_itself, pick, comedy],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["Drama Pick"]);
    assert_eq!(
        recs[0].category,
        RecommendationCategory::SimilarToYourFavorites
    );
    assert_eq!(recs[0].reason, "Because you liked Fav Drama");
    assert_eq!(recs[0].category.heading(), "Similar to your favorites");
}
