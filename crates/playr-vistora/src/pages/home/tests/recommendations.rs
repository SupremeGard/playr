use super::*;

#[test]
fn history_signals_enrich_genres_from_a_pool_match() {
    let pool = vec![
        media("Anchor Film", &["Drama", "Thriller"]),
        media("Other", &["Comedy"]),
    ];
    let signals = history_signals(&[history_item("anchor film!")], &pool);
    assert_eq!(signals.len(), 1);
    assert_eq!(signals[0].genres, ["Drama", "Thriller"]);
    let signals = history_signals(&[history_item("Unmatched")], &pool);
    assert_eq!(signals[0].genres.len(), 0);
    assert_eq!(signals[0].tmdb_id, None);

    let mut generic = history_item("Series Anchor");
    generic.kind = MediaKind::Generic;
    let pool = vec![MediaRef {
        id: "cand-Series Anchor".to_string(),
        title: "Series Anchor".to_string(),
        kind: MediaKind::Series,
        genres: vec!["Drama".to_string()],
        ..MediaRef::default()
    }];
    let signals = history_signals(&[generic], &pool);
    assert_eq!(signals[0].kind, MediaKind::Series);
    let signals = history_signals(&[history_item("Series Anchor")], &pool);
    assert_eq!(signals[0].kind, MediaKind::Movie);
}

#[test]
fn recommendation_rows_group_by_category_heading_in_order() {
    use crate::services::recommender::{Recommendation, RecommendationCategory};
    let rec = |title: &str, category: RecommendationCategory| Recommendation {
        item: media(title, &[]),
        reason: String::new(),
        category,
        score: 10,
    };
    let recs = vec![
        rec("A", RecommendationCategory::BecauseYouWatched),
        rec("B", RecommendationCategory::BecauseYouWatched),
        rec(
            "C",
            RecommendationCategory::PopularInYourGenres("Drama".to_string()),
        ),
        rec("D", RecommendationCategory::RecommendedForYou),
    ];
    let rows = recommendation_rows(&recs);
    let headings: Vec<&str> = rows.iter().map(|(heading, _)| heading.as_str()).collect();
    assert_eq!(
        headings,
        [
            "Because you watched",
            "Popular in Drama",
            "Recommended for you"
        ]
    );
    assert_eq!(rows[0].1.len(), 2);
    assert_eq!(recommendation_rows(&[]).len(), 0);
}

#[test]
fn recommendation_rows_heading_names_anchor_from_first_reason() {
    use crate::services::recommender::{Recommendation, RecommendationCategory};
    let first = Recommendation {
        item: media("A", &[]),
        reason: "Because you watched Anchor Film".to_string(),
        category: RecommendationCategory::BecauseYouWatched,
        score: 10,
    };
    let second = Recommendation {
        item: media("B", &[]),
        reason: "Because you watched Other Film".to_string(),
        category: RecommendationCategory::BecauseYouWatched,
        score: 9,
    };
    let rows = recommendation_rows(&[first, second]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "Because you watched Anchor Film");
    assert_eq!(rows[0].1.len(), 2);
}

#[test]
fn flatten_recommendation_rows_preserves_order_and_dedups() {
    let rows = vec![
        (
            "Because you watched A".to_string(),
            vec![media("One", &[]), media("Two", &[])],
        ),
        (
            "Popular in Drama".to_string(),
            vec![media("Two", &[]), media("Three", &[])],
        ),
    ];
    let ids: Vec<String> = flatten_recommendation_rows(&rows)
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(ids, ["cand-One", "cand-Two", "cand-Three"]);
    assert_eq!(flatten_recommendation_rows(&[]).len(), 0);
}

#[test]
fn watchlist_only_user_gets_recommendations_via_enriched_signals() {
    use crate::services::watchlist_service::WatchlistItem;
    let pool = vec![
        MediaRef {
            id: "tmdb-tv-1399".to_string(),
            title: "Dark".to_string(),
            kind: MediaKind::Series,
            genres: vec!["Drama".to_string(), "Sci-Fi".to_string()],
            ..MediaRef::default()
        },
        media("Drama Pick", &["Drama"]),
    ];
    let saved = vec![WatchlistItem {
        id: "tmdb-tv-1399".to_string(),
        title: "Dark".to_string(),
        kind_label: "series".to_string(),
        kind: MediaKind::Series,
        year: Some(2017),
        play_target: Some("Dark".to_string()),
        added_at: 0,
    }];
    let signals = watchlist_signals(&saved, &pool);
    assert_eq!(signals[0].genres, ["Drama", "Sci-Fi"]);
    assert_eq!(signals[0].tmdb_id.as_deref(), Some("1399"));
    let recs = recommender::recommend(recommender::RecommendationInputs {
        history: &[],
        watchlist: &signals,
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(
        recs.iter()
            .map(|r| r.item.title.as_str())
            .collect::<Vec<_>>(),
        ["Drama Pick"]
    );
    assert_eq!(recs[0].reason, "Because you saved Dark");
    let orphan = vec![WatchlistItem {
        id: "gone".to_string(),
        title: "Gone".to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: None,
        play_target: None,
        added_at: 0,
    }];
    let signals = watchlist_signals(&orphan, &pool);
    assert_eq!(signals[0].genres, [] as [String; 0]);
}

#[test]
fn rating_signals_enrich_genres_from_a_pool_match_by_tmdb() {
    use crate::services::ExternalIds;
    use crate::services::ratings_service::{RatingItem, RatingValue};
    let pool = vec![
        MediaRef {
            id: "local-42".to_string(),
            title: "Fav Drama".to_string(),
            kind: MediaKind::Movie,
            external_ids: ExternalIds {
                tmdb: Some("42".to_string()),
                ..ExternalIds::default()
            },
            genres: vec!["Drama".to_string()],
            ..MediaRef::default()
        },
        media("Drama Pick", &["Drama"]),
    ];
    let ratings = vec![RatingItem {
        id: "rate-1".to_string(),
        title: "Renamed Fav".to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: None,
        play_target: None,
        tmdb_id: Some("42".to_string()),
        genres: Vec::new(),
        episode_label: None,
        value: RatingValue::Like,
    }];
    let signals = rating_signals(&ratings, &pool);
    assert_eq!(signals[0].genres, ["Drama"]);
    let recs = recommender::recommend(recommender::RecommendationInputs {
        history: &[],
        watchlist: &[],
        ratings: &signals,
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    assert_eq!(
        recs.iter()
            .map(|r| r.item.title.as_str())
            .collect::<Vec<_>>(),
        ["Drama Pick"]
    );
    assert_eq!(recs[0].reason, "Because you liked Renamed Fav");
}

#[test]
fn favorites_and_saved_rows_take_their_heading_from_the_first_reason() {
    use crate::services::recommender::{Recommendation, RecommendationCategory};
    let rec = |title: &str, reason: &str, category: RecommendationCategory| Recommendation {
        item: media(title, &[]),
        reason: reason.to_string(),
        category,
        score: 10,
    };
    let rows = recommendation_rows(&[
        rec(
            "A",
            "Because you liked Fav",
            RecommendationCategory::SimilarToYourFavorites,
        ),
        rec(
            "B",
            "Because you saved Saved One",
            RecommendationCategory::RecommendedForYou,
        ),
        rec(
            "C",
            "Because you like Drama",
            RecommendationCategory::RecommendedForYou,
        ),
    ]);
    assert_eq!(rows[0].0, "Because you liked Fav");
    assert_eq!(rows[1].0, "Because you saved Saved One");
    assert_eq!(rows[1].1.len(), 2);
}

#[test]
fn enriched_signals_drive_an_end_to_end_recommendation() {
    let pool = vec![
        media("Anchor Film", &["Drama", "Thriller"]),
        media("Similar Pick", &["Drama", "Thriller"]),
    ];
    let signals = history_signals(&[history_item("Anchor Film")], &pool);
    let recs = recommender::recommend(recommender::RecommendationInputs {
        history: &signals,
        watchlist: &[],
        ratings: &[],
        candidates: &pool,
        popular: &[],
        policy: VisibilityPolicy::new(Visibility::Allow),
    });
    let titles: Vec<&str> = recs.iter().map(|r| r.item.title.as_str()).collect();
    assert_eq!(titles, ["Similar Pick"]);
    assert_eq!(recs[0].reason, "Because you watched Anchor Film");
}
