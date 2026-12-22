use super::*;

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collections_replace_collections_swaps_and_bumps_rev(cx: &mut gpui_kit::TestAppContext) {
    let mut state = collections_state_fixture(cx);
    let replacement = vec![Collection {
        id: "c1".to_string(),
        name: "Favorites".to_string(),
        members: Vec::new(),
        created_at: None,
    }];

    state.replace_collections(replacement.clone());

    assert_eq!(
        state.collections, replacement,
        "replace_collections swaps in the replacement collections"
    );
    assert_eq!(
        state.collections_rev, 4,
        "replace_collections bumps the rev 3 -> 4"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collections_apply_ratings_swaps_and_leaves_rev(cx: &mut gpui_kit::TestAppContext) {
    let mut state = collections_state_fixture(cx);
    let replacement = vec![RatingItem {
        id: "movie-1".to_string(),
        title: "Movie One".to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: Some(2001),
        play_target: Some("Movie One".to_string()),
        tmdb_id: None,
        genres: Vec::new(),
        episode_label: None,
        value: RatingValue::Dislike,
    }];

    state.apply_ratings(replacement.clone());

    assert_eq!(
        state.ratings, replacement,
        "apply_ratings swaps in the replacement ratings"
    );
    assert_eq!(
        state.collections_rev, 3,
        "apply_ratings leaves the collections rev untouched"
    );
    assert_eq!(
        state.ratings_rev, 8,
        "apply_ratings bumps the ratings rev 7 -> 8"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collections_apply_rating_change_updates_visible_rows_and_revision(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = collections_state_fixture(cx);
    let policy = VisibilityPolicy::new(
        super::super::super::super::services::visibility_service::Visibility::Enforce,
    );
    let media = MediaRef {
        id: "movie-1".to_string(),
        title: "Movie One".to_string(),
        kind: MediaKind::Movie,
        year: Some(2001),
        play_target: Some("Movie One".to_string()),
        ..MediaRef::default()
    };
    let before_rev = state.ratings_rev;
    state
        .apply_rating_change(&media, RatingOutcome::Like, policy)
        .expect("valid rating");
    assert!(
        state
            .ratings
            .iter()
            .any(|item| item.id == "movie-1" && item.value == RatingValue::Like),
        "optimistic like updates the visible ratings: {:?}",
        state.ratings
    );
    assert_eq!(state.ratings_rev, before_rev + 1);

    let before_rev = state.ratings_rev;
    state
        .apply_rating_change(&media, RatingOutcome::Dislike, policy)
        .expect("switch rating");
    assert_eq!(
        state
            .ratings
            .iter()
            .filter(|item| item.id == "movie-1")
            .count(),
        1,
        "switch replaces the matching row"
    );
    assert_eq!(
        state
            .ratings
            .iter()
            .find(|item| item.id == "movie-1")
            .map(|item| item.value),
        Some(RatingValue::Dislike)
    );
    assert_eq!(state.ratings_rev, before_rev + 1);

    state
        .apply_rating_change(&media, RatingOutcome::Clear, policy)
        .expect("clear rating");
    assert!(!state.ratings.iter().any(|item| item.id == "movie-1"));
}

#[test]
fn rating_outcome_clears_on_repeat_and_sets_otherwise() {
    use super::RatingOutcome;
    assert_eq!(
        rating_outcome(Some(RatingValue::Like), RatingValue::Like),
        RatingOutcome::Clear,
        "re-pressing like clears"
    );
    assert_eq!(
        rating_outcome(Some(RatingValue::Dislike), RatingValue::Dislike),
        RatingOutcome::Clear,
        "re-pressing dislike clears"
    );
    assert_eq!(
        rating_outcome(Some(RatingValue::Dislike), RatingValue::Like),
        RatingOutcome::Like,
        "the other value replaces"
    );
    assert_eq!(
        rating_outcome(None, RatingValue::Dislike),
        RatingOutcome::Dislike,
        "no current rating sets"
    );
    assert!(RatingOutcome::Clear.clears(), "Clear reports clears()");
    assert!(!RatingOutcome::Like.clears(), "Like does not clear");
    assert_eq!(
        RatingOutcome::Clear.message("Sintel"),
        "Removed your rating for “Sintel”"
    );
    assert_eq!(
        RatingOutcome::Like.message("Sintel"),
        "Liked “Sintel” — similar titles will be recommended"
    );
    assert_eq!(
        RatingOutcome::Dislike.message("Sintel"),
        "Marked “Sintel” as not recommended"
    );
}

#[test]
fn pool_index_first_pool_wins_and_explore_last() {
    let local = super::MediaRef {
        id: "x".to_string(),
        title: "Local".to_string(),
        ..super::MediaRef::default()
    };
    let catalog = super::MediaRef {
        id: "x".to_string(),
        title: "Catalog".to_string(),
        ..super::MediaRef::default()
    };
    let explore_only = super::MediaRef {
        id: "y".to_string(),
        title: "Explore".to_string(),
        ..super::MediaRef::default()
    };
    let local_pool = [local.clone()];
    let catalog_pool = [catalog];
    let explore_pool = [explore_only.clone()];
    let index = pool_index(&[&local_pool, &catalog_pool], &explore_pool);
    assert_eq!(
        index.get("x").map(|media| media.title.as_str()),
        Some("Local"),
        "the first pool wins a duplicate id"
    );
    assert_eq!(
        index.get("y").map(|media| media.title.as_str()),
        Some("Explore"),
        "explore-only ids still index"
    );
}

#[test]
fn member_messages_match_the_shell_strings() {
    use super::super::super::super::services::collections_service::MoveDirection;
    assert_eq!(
        member_toggle_message("Sintel", "Favs", true),
        "Added “Sintel” to “Favs”"
    );
    assert_eq!(
        member_toggle_message("Sintel", "Favs", false),
        "Removed “Sintel” from “Favs”"
    );
    assert_eq!(
        member_removed_message("Sintel", "Favs"),
        "Removed “Sintel” from “Favs”"
    );
    assert_eq!(
        member_moved_message("Sintel", MoveDirection::Up, "Favs"),
        "Moved “Sintel” up in “Favs”"
    );
    assert_eq!(
        member_moved_message("Sintel", MoveDirection::Down, "Favs"),
        "Moved “Sintel” down in “Favs”"
    );
}
