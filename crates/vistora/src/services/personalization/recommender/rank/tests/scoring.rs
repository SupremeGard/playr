use super::*;

#[test]
fn genre_scoring_orders_by_overlap_and_drops_zero_overlap() {
    let history = vec![
        watched("Anchor One", MediaKind::Movie, &["Drama", "Sci-Fi"]),
        watched("Anchor Two", MediaKind::Movie, &["Drama"]),
    ];
    let pool = vec![
        candidate("Weak Match", MediaKind::Movie, &["Drama"]),
        candidate("No Match", MediaKind::Movie, &["Comedy"]),
        candidate("Strong Match", MediaKind::Movie, &["Drama", "Sci-Fi"]),
    ];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["Strong Match", "Weak Match"]);
    let strong = recs
        .iter()
        .find(|r| r.item.title == "Strong Match")
        .unwrap();
    let weak = recs.iter().find(|r| r.item.title == "Weak Match").unwrap();
    assert!(strong.score > weak.score, "{strong:?} vs {weak:?}");
}

#[test]
fn exclusion_by_tmdb_id_even_when_titles_differ() {
    let mut signal = watched("Watched Title", MediaKind::Movie, &["Drama"]);
    signal.tmdb_id = Some("42".to_string());
    let mut dup = candidate("Renamed Release", MediaKind::Movie, &["Drama"]);
    dup.external_ids = ExternalIds {
        tmdb: Some("42".to_string()),
        ..ExternalIds::default()
    };
    let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &[signal],
        watchlist: &[],
        ratings: &[],
        candidates: &[dup, other],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["Other Drama"]);
}

#[test]
fn exclusion_by_normalized_title_when_no_tmdb_id() {
    let history = vec![watched("Sintel", MediaKind::Movie, &["Drama"])];
    let dup = candidate("sintel!", MediaKind::Movie, &["Drama"]);
    let other = candidate("Other Drama", MediaKind::Movie, &["Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &[dup, other],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["Other Drama"]);
}

#[test]
fn watchlist_exclusion_by_id_and_by_title() {
    let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
    let saved_by_id = candidate("Saved By Id", MediaKind::Movie, &["Drama"]);
    let saved_by_title = candidate("saved by title", MediaKind::Movie, &["Drama"]);
    let keeper = candidate("Keeper", MediaKind::Movie, &["Drama"]);
    let watchlist = vec![
        WatchlistSignal {
            id: saved_by_id.id.clone(),
            title: "Unrelated Display Name".to_string(),
            tmdb_id: None,
            genres: vec![],
            episode_label: None,
        },
        WatchlistSignal {
            id: "some-other-id".to_string(),
            title: saved_by_title.title.clone(),
            tmdb_id: None,
            genres: vec![],
            episode_label: None,
        },
    ];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &watchlist,
        ratings: &[],
        candidates: &[saved_by_id, saved_by_title, keeper],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["Keeper"]);
}

#[test]
fn duplicates_within_the_pool_appear_once() {
    let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
    let first = candidate("Same Film", MediaKind::Movie, &["Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &[first.clone(), first],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(titles(&recs), ["Same Film"]);
}

#[test]
fn because_you_watched_carries_the_anchor_title_in_its_reason() {
    let history = vec![watched(
        "The Anchor Film",
        MediaKind::Movie,
        &["Drama", "Thriller"],
    )];
    let pool = vec![candidate(
        "Similar Pick",
        MediaKind::Movie,
        &["Drama", "Thriller"],
    )];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].category, RecommendationCategory::BecauseYouWatched);
    assert_eq!(recs[0].reason, "Because you watched The Anchor Film");
}

#[test]
fn recommended_for_you_reason_names_the_top_shared_genre() {
    let history = vec![
        watched("Anchor A", MediaKind::Movie, &["Drama"]),
        watched("Anchor B", MediaKind::Movie, &["Comedy"]),
    ];
    let pool = vec![candidate(
        "Crossover",
        MediaKind::Movie,
        &["Drama", "Comedy"],
    )];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].category, RecommendationCategory::RecommendedForYou);
    assert_eq!(recs[0].reason, "Because you like Comedy");
}

#[test]
fn popular_in_your_genres_for_popular_pool_matching_the_top_genre() {
    let history = vec![
        watched("Anchor A", MediaKind::Movie, &["Drama"]),
        watched("Anchor B", MediaKind::Movie, &["Drama"]),
    ];
    let popular_pick = candidate("Popular Drama", MediaKind::Movie, &["Drama"]);
    let popular_pool = [popular_pick.clone()];
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &popular_pool,
        popular: &[popular_pick],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(recs.len(), 1);
    assert_eq!(
        recs[0].category,
        RecommendationCategory::PopularInYourGenres("Drama".to_string())
    );
    assert_eq!(recs[0].reason, "Popular in Drama");
}

#[test]
fn empty_history_and_watchlist_yields_no_recommendations() {
    let pool = vec![candidate("Anything", MediaKind::Movie, &["Drama"])];
    assert_eq!(
        recommend(RecommendationInputs {
            history: &[],
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow)
        })
        .len(),
        0
    );
    let bare = vec![watched("Bare Anchor", MediaKind::Movie, &[])];
    assert_eq!(
        recommend(RecommendationInputs {
            history: &bare,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow)
        })
        .len(),
        0
    );
}

#[test]
fn watchlist_only_evidence_still_recommends() {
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
}

#[test]
fn ties_break_by_title_ascending_and_output_is_deterministic() {
    let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
    let pool = vec![
        candidate("Zulu Drama", MediaKind::Movie, &["Drama"]),
        candidate("Alpha Drama", MediaKind::Movie, &["Drama"]),
    ];
    let first = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let second = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(first, second);
    assert_eq!(titles(&first), ["Alpha Drama", "Zulu Drama"]);
    assert_eq!(first[0].score, first[1].score);
}

#[test]
fn same_kind_family_scores_above_other_kind_at_equal_genres() {
    let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
    let movie = candidate("Movie Drama", MediaKind::Movie, &["Drama"]);
    let series = candidate("Series Drama", MediaKind::Series, &["Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &[series, movie],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let movie_score = recs
        .iter()
        .find(|r| r.item.title == "Movie Drama")
        .unwrap()
        .score;
    let series_score = recs
        .iter()
        .find(|r| r.item.title == "Series Drama")
        .unwrap()
        .score;
    assert_eq!(movie_score - series_score, SAME_KIND_BONUS);

    let generic = watched("Generic Anchor", MediaKind::Generic, &["Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &[generic],
        watchlist: &[],
        ratings: &[],
        candidates: &[
            candidate("Series Drama", MediaKind::Series, &["Drama"]),
            candidate("Movie Drama", MediaKind::Movie, &["Drama"]),
        ],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let movie_score = recs
        .iter()
        .find(|r| r.item.title == "Movie Drama")
        .unwrap()
        .score;
    let series_score = recs
        .iter()
        .find(|r| r.item.title == "Series Drama")
        .unwrap()
        .score;
    assert_eq!(
        movie_score - series_score,
        0,
        "generic signal earns no same-kind bonus: {recs:?}"
    );
}

#[test]
fn generic_signal_earns_no_same_kind_bonus_against_series_either() {
    let generic = watched("Generic Anchor", MediaKind::Generic, &["Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &[generic],
        watchlist: &[],
        ratings: &[],
        candidates: &[
            candidate("Movie Drama", MediaKind::Movie, &["Drama"]),
            candidate("Series Drama", MediaKind::Series, &["Drama"]),
        ],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let movie_score = recs
        .iter()
        .find(|r| r.item.title == "Movie Drama")
        .unwrap()
        .score;
    let series_score = recs
        .iter()
        .find(|r| r.item.title == "Series Drama")
        .unwrap()
        .score;
    assert_eq!(series_score - movie_score, 0, "generic signal: {recs:?}");
}

#[test]
fn generic_candidate_earns_no_same_kind_bonus() {
    let history = vec![watched("Anchor", MediaKind::Movie, &["Drama"])];
    let generic = candidate("Generic Drama", MediaKind::Generic, &["Drama"]);
    assert_eq!(generic.kind, MediaKind::Generic);
    let series = candidate("Series Drama", MediaKind::Series, &["Drama"]);
    let recs = recommend(RecommendationInputs {
        history: &history,
        watchlist: &[],
        ratings: &[],
        candidates: &[series, generic],
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let generic_score = recs
        .iter()
        .find(|r| r.item.title == "Generic Drama")
        .unwrap()
        .score;
    let series_score = recs
        .iter()
        .find(|r| r.item.title == "Series Drama")
        .unwrap()
        .score;
    assert_eq!(generic_score - series_score, 0);
}
