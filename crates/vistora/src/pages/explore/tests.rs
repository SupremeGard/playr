use super::{
    library_subtitle, movies_card_width_rems, movies_grid_columns, remote_subtitle,
    source_button_id,
};
use crate::services::catalog_service::ExploreSource;

#[test]
fn source_tab_ids_are_stable_and_distinct() {
    assert_eq!(
        source_button_id(ExploreSource::Library),
        "explore-source-library"
    );
    assert_eq!(
        source_button_id(ExploreSource::Trending),
        "explore-source-trending"
    );
    assert_eq!(
        source_button_id(ExploreSource::Popular),
        "explore-source-popular"
    );
}

#[test]
fn responsive_grid_matches_prototype_column_counts() {
    assert_eq!(movies_grid_columns(390.), 2);
    assert_eq!(movies_grid_columns(820.), 4);
    assert_eq!(movies_grid_columns(1440.), 7);
    let phone_card = movies_card_width_rems(390.);
    assert!((phone_card - 10.75).abs() < 0.01, "phone card {phone_card}");
    let desktop_card = movies_card_width_rems(1440.);
    assert!(
        (desktop_card - 11.107).abs() < 0.02,
        "desktop card {desktop_card}"
    );
}

#[test]
fn subtitles_are_honest_for_loading_empty_and_counts() {
    assert_eq!(library_subtitle(0, None, true), "Loading your library…");
    assert_eq!(library_subtitle(0, None, false), "Your library is empty.");
    assert_eq!(
        library_subtitle(1, Some(1), false),
        "1 title in your library."
    );
    assert_eq!(
        library_subtitle(4, Some(4), false),
        "4 titles in your library."
    );
    assert_eq!(
        library_subtitle(13, Some(9), false),
        "9 of 13 titles in your library."
    );
    assert_eq!(
        remote_subtitle(ExploreSource::Trending, 0, false, false, false),
        "TMDB is not configured."
    );
    assert_eq!(
        remote_subtitle(ExploreSource::Trending, 0, true, true, false),
        "Loading trending titles from TMDB…"
    );
    assert_eq!(
        remote_subtitle(ExploreSource::Popular, 0, false, true, true),
        "TMDB could not be reached."
    );
    assert_eq!(
        remote_subtitle(ExploreSource::Popular, 2, false, true, false),
        "2 popular titles loaded from TMDB."
    );
}
