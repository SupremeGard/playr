use super::*;

#[test]
fn details_apply_enrichment_merges_only_non_empty_and_present_fields() {
    let mut state = details_state_fixture(Some(MediaRef {
        id: "tmdb-movie-1".to_string(),
        title: "Film".to_string(),
        overview: "old overview".to_string(),
        cast: vec!["Old Cast".to_string()],
        genres: vec!["Old Genre".to_string()],
        rating: Some(1.0),
        poster_path: Some(std::path::PathBuf::from("/old-poster.jpg")),
        backdrop_path: Some(std::path::PathBuf::from("/old-backdrop.jpg")),
        ..MediaRef::default()
    }));
    let enriched = MediaRef {
        id: "tmdb-movie-1".to_string(),
        title: "Film".to_string(),
        overview: String::new(),
        cast: vec!["New Cast".to_string()],
        genres: Vec::new(),
        rating: Some(8.5),
        poster_path: None,
        backdrop_path: Some(std::path::PathBuf::from("/new-backdrop.jpg")),
        ..MediaRef::default()
    };

    assert!(
        state.apply_enrichment("tmdb-movie-1", enriched),
        "matching enrichment applies"
    );

    let selected = state
        .selected
        .as_ref()
        .expect("the selection stays installed");
    assert_eq!(
        selected.overview, "old overview",
        "empty enriched overview keeps the stored overview"
    );
    assert_eq!(
        selected.cast,
        vec!["New Cast".to_string()],
        "non-empty enriched cast replaces the stored cast"
    );
    assert_eq!(
        selected.genres,
        vec!["Old Genre".to_string()],
        "empty enriched genres keep the stored genres"
    );
    assert_eq!(
        selected.rating,
        Some(8.5),
        "present enriched rating replaces the stored rating"
    );
    assert_eq!(
        selected.poster_path,
        Some(std::path::PathBuf::from("/old-poster.jpg")),
        "missing enriched poster keeps the stored poster"
    );
    assert_eq!(
        selected.backdrop_path,
        Some(std::path::PathBuf::from("/new-backdrop.jpg")),
        "present enriched backdrop replaces the stored backdrop"
    );
}
#[test]
fn details_apply_enrichment_mismatched_id_leaves_selection_unchanged() {
    let mut state = details_state_fixture(Some(MediaRef {
        id: "tmdb-movie-1".to_string(),
        title: "Film".to_string(),
        overview: "old overview".to_string(),
        rating: Some(1.0),
        ..MediaRef::default()
    }));
    let before = state.selected.clone();
    let enriched = MediaRef {
        id: "tmdb-movie-2".to_string(),
        title: "Other".to_string(),
        overview: "new overview".to_string(),
        cast: vec!["New Cast".to_string()],
        rating: Some(8.5),
        ..MediaRef::default()
    };

    assert!(
        !state.apply_enrichment("tmdb-movie-2", enriched),
        "enrichment for another id does not apply"
    );
    assert_eq!(
        state.selected, before,
        "mismatched enrichment leaves the selection unchanged"
    );
}
#[test]
fn details_apply_enrichment_without_selection_returns_false() {
    let mut state = details_state_fixture(None);

    assert!(
        !state.apply_enrichment(
            "tmdb-movie-1",
            MediaRef {
                id: "tmdb-movie-1".to_string(),
                overview: "new overview".to_string(),
                ..MediaRef::default()
            }
        ),
        "enrichment without a selection does not apply"
    );
    assert_eq!(
        state.selected, None,
        "enrichment without a selection installs nothing"
    );
}
#[test]
fn details_apply_episodes_result_ok_sets_poster_and_ready() {
    let mut state = details_state_fixture(Some(MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "Dark".to_string(),
        kind: MediaKind::Series,
        ..MediaRef::default()
    }));
    state.episodes_state = super::EpisodesState::Loading;
    let series = crate::services::episode_service::SeriesEpisodes {
        show_name: "Dark".to_string(),
        show_id: 1,
        poster_url: None,
        seasons: Vec::new(),
    };
    let expected = series.clone();

    assert!(
        state.apply_episodes_result(
            "Dark",
            Ok(series),
            Some(std::path::PathBuf::from("/tmp/poster.jpg")),
            std::collections::HashMap::from([(
                (1, 2),
                std::path::PathBuf::from("/tmp/thumb-1-2.jpg")
            )]),
        ),
        "episodes result for the selected title applies"
    );

    let selected = state
        .selected
        .as_ref()
        .expect("the selection stays installed");
    assert_eq!(
        selected.poster_path,
        Some(std::path::PathBuf::from("/tmp/poster.jpg")),
        "a missing poster is filled from the episodes result"
    );
    assert!(
        matches!(&state.episodes_state, super::EpisodesState::Ready(ready) if ready == &expected),
        "episodes result stores the loaded series"
    );
    assert_eq!(
        state.episode_thumbnails.get(&(1, 2)),
        Some(&std::path::PathBuf::from("/tmp/thumb-1-2.jpg")),
        "the pre-resolved thumbnails are stored for render"
    );
}
#[test]
fn details_apply_episodes_result_err_sets_failed() {
    let mut state = details_state_fixture(Some(MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "Dark".to_string(),
        kind: MediaKind::Series,
        ..MediaRef::default()
    }));
    state.episodes_state = super::EpisodesState::Loading;

    assert!(
        state.apply_episodes_result(
            "Dark",
            Err(crate::services::error::ServiceError::External(
                "boom".to_string(),
            )),
            None,
            std::collections::HashMap::new(),
        ),
        "episodes failure for the selected title applies"
    );
    assert!(
        matches!(&state.episodes_state, super::EpisodesState::Failed(message) if message == "boom"),
        "episodes failure stores the error message"
    );
}
#[test]
fn details_apply_episodes_result_title_mismatch_leaves_state_unchanged() {
    let mut state = details_state_fixture(Some(MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "Dark".to_string(),
        kind: MediaKind::Series,
        ..MediaRef::default()
    }));
    state.episodes_state = super::EpisodesState::Loading;
    let series = crate::services::episode_service::SeriesEpisodes {
        show_name: "Other".to_string(),
        show_id: 2,
        poster_url: None,
        seasons: Vec::new(),
    };

    assert!(
        !state.apply_episodes_result(
            "Other",
            Ok(series),
            Some(std::path::PathBuf::from("/tmp/poster.jpg")),
            std::collections::HashMap::new(),
        ),
        "episodes result for another title does not apply"
    );
    assert!(
        matches!(state.episodes_state, super::EpisodesState::Loading),
        "mismatched episodes result leaves the episodes state unchanged"
    );
    let selected = state
        .selected
        .as_ref()
        .expect("the selection stays installed");
    assert_eq!(
        selected.poster_path, None,
        "mismatched episodes result does not set a poster"
    );
}
#[test]
fn details_apply_local_copy_match_sets_and_mismatch_keeps() {
    let mut state = details_state_fixture(Some(MediaRef {
        id: "tmdb-movie-1".to_string(),
        title: "Film".to_string(),
        ..MediaRef::default()
    }));

    assert!(
        !state.apply_local_copy("Other", Some("/other.mkv".to_string())),
        "local copy for another title does not apply"
    );
    assert_eq!(
        state.local_copy,
        Some("stale".to_string()),
        "mismatched local copy leaves the stored copy unchanged"
    );

    assert!(
        state.apply_local_copy("Film", Some("/film.mkv".to_string())),
        "local copy for the selected title applies"
    );
    assert_eq!(
        state.local_copy,
        Some("/film.mkv".to_string()),
        "matching local copy replaces the stored copy"
    );
}

#[test]
fn details_local_copy_confirms_a_metadata_movie_but_not_a_series() {
    let mut movie_state = details_state_fixture(Some(MediaRef {
        id: "tmdb-movie-1".to_string(),
        title: "Film".to_string(),
        kind: MediaKind::Movie,
        play_target: None,
        ..MediaRef::default()
    }));
    assert!(movie_state.apply_local_copy("Film", Some("/library/Film.mkv".to_string())));
    let selected = movie_state
        .selected
        .as_ref()
        .expect("selection stays installed");
    assert_eq!(
        selected.play_target.as_deref(),
        Some("/library/Film.mkv"),
        "a confirmed local copy makes a metadata movie playable"
    );
    assert_eq!(
        movie_state.local_copy.as_deref(),
        Some("/library/Film.mkv"),
        "the confirmed local copy is still shown"
    );

    let mut series_state = details_state_fixture(Some(MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "Show".to_string(),
        kind: MediaKind::Series,
        play_target: None,
        ..MediaRef::default()
    }));
    assert!(series_state.apply_local_copy("Show", Some("/library/Show.S01E01.mkv".to_string())));
    let selected = series_state
        .selected
        .as_ref()
        .expect("selection stays installed");
    assert_eq!(
        selected.play_target, None,
        "one local episode file must not make the whole metadata series playable"
    );
    assert_eq!(
        series_state.local_copy.as_deref(),
        Some("/library/Show.S01E01.mkv"),
        "the local copy remains visible for a series"
    );
}

#[test]
fn details_local_copy_does_not_overwrite_an_existing_play_target() {
    let mut state = details_state_fixture(Some(MediaRef {
        id: "tmdb-movie-1".to_string(),
        title: "Film".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("https://example.com/film.mp4".to_string()),
        ..MediaRef::default()
    }));
    assert!(state.apply_local_copy("Film", Some("/library/Film.mkv".to_string())));
    let selected = state.selected.as_ref().expect("selection stays installed");
    assert_eq!(
        selected.play_target.as_deref(),
        Some("https://example.com/film.mp4"),
        "a confirmed direct target wins over the local-copy lookup"
    );
    assert_eq!(
        state.local_copy.as_deref(),
        Some("/library/Film.mkv"),
        "the local copy is still recorded"
    );
}
