use super::*;

#[test]
fn details_loaded_neighbour_next_and_prev_from_loaded_list() {
    use crate::services::episode_service::{EpisodeView, SeasonEpisodes, SeriesEpisodes};
    let view = |season: u32, episode: u32| EpisodeView {
        season,
        episode,
        title: None,
        watched: false,
        image: None,
        runtime: None,
    };
    let series = SeriesEpisodes {
        show_name: "Dark".to_string(),
        show_id: 1,
        poster_url: None,
        seasons: vec![SeasonEpisodes {
            season: 1,
            episodes: vec![view(1, 1), view(1, 2)],
        }],
    };
    let mut state = details_state_fixture(Some(autoplay_series_ref(Some("S01E01"))));
    state.episodes_state = super::EpisodesState::Ready(series);

    let first = autoplay_series_ref(Some("S01E01"));
    let LoadedNeighbour::Neighbour(next) = state.loaded_neighbour(&first, true) else {
        panic!("next neighbour is listed");
    };
    assert_eq!(next.title, "Dark", "neighbour keeps the clean series title");
    assert_eq!(
        next.episode_label.as_deref(),
        Some("S01E02"),
        "next neighbour carries the following episode label"
    );
    assert_eq!(
        next.play_target.as_deref(),
        Some("Dark s01e02"),
        "next neighbour carries the sxxexx play target"
    );
    assert_eq!(
        state.loaded_neighbour(&first, false),
        LoadedNeighbour::NoNeighbour,
        "no listed episode before the first"
    );

    let second = autoplay_series_ref(Some("S01E02"));
    let LoadedNeighbour::Neighbour(prev) = state.loaded_neighbour(&second, false) else {
        panic!("prev neighbour is listed");
    };
    assert_eq!(
        prev.episode_label.as_deref(),
        Some("S01E01"),
        "prev neighbour carries the preceding episode label"
    );
    assert_eq!(
        prev.play_target.as_deref(),
        Some("Dark s01e01"),
        "prev neighbour carries the sxxexx play target"
    );
    assert_eq!(
        state.loaded_neighbour(&second, true),
        LoadedNeighbour::NoNeighbour,
        "no listed episode after the last"
    );
}
#[test]
fn details_loaded_neighbour_none_without_loaded_matching_series() {
    use crate::services::episode_service::{EpisodeView, SeasonEpisodes, SeriesEpisodes};
    let media = autoplay_series_ref(Some("S01E01"));
    let state = details_state_fixture(Some(media.clone()));
    assert_eq!(
        state.loaded_neighbour(&media, true),
        LoadedNeighbour::NotLoaded,
        "no loaded series yields no next neighbour"
    );
    assert_eq!(
        state.loaded_neighbour(&media, false),
        LoadedNeighbour::NotLoaded,
        "no loaded series yields no prev neighbour"
    );
    let series = SeriesEpisodes {
        show_name: "Dark".to_string(),
        show_id: 1,
        poster_url: None,
        seasons: vec![SeasonEpisodes {
            season: 1,
            episodes: vec![EpisodeView {
                season: 1,
                episode: 2,
                title: None,
                watched: false,
                image: None,
                runtime: None,
            }],
        }],
    };
    let mut state = details_state_fixture(Some(media.clone()));
    state.episodes_state = super::EpisodesState::Ready(series);
    let mut other = autoplay_series_ref(Some("S01E01"));
    other.title = "Other".to_string();
    assert_eq!(
        state.loaded_neighbour(&other, true),
        LoadedNeighbour::NotLoaded,
        "loaded list for another series yields no neighbour"
    );
    let mut movie = autoplay_series_ref(Some("S01E01"));
    movie.kind = MediaKind::Movie;
    assert_eq!(
        state.loaded_neighbour(&movie, true),
        LoadedNeighbour::NotLoaded,
        "movie media yields no neighbour"
    );
}
#[test]
fn details_episode_nav_flags_movie_and_targetless_yield_none() {
    let state = details_state_fixture(None);
    let mut movie = autoplay_series_ref(Some("S01E01"));
    movie.kind = MediaKind::Movie;
    assert_eq!(
        state.episode_nav_flags(&movie),
        (false, false),
        "a movie has no episode nav flags"
    );
    let mut no_target = autoplay_series_ref(Some("S01E01"));
    no_target.play_target = None;
    assert_eq!(
        state.episode_nav_flags(&no_target),
        (false, false),
        "a target-less series has no episode nav flags"
    );
}
#[test]
fn details_episode_nav_flags_from_loaded_list() {
    use crate::services::episode_service::{EpisodeView, SeasonEpisodes, SeriesEpisodes};
    let view = |season: u32, episode: u32| EpisodeView {
        season,
        episode,
        title: None,
        watched: false,
        image: None,
        runtime: None,
    };
    let series = SeriesEpisodes {
        show_name: "Dark".to_string(),
        show_id: 1,
        poster_url: None,
        seasons: vec![SeasonEpisodes {
            season: 1,
            episodes: vec![view(1, 1), view(1, 2)],
        }],
    };
    let mut state = details_state_fixture(Some(autoplay_series_ref(Some("S01E01"))));
    state.episodes_state = super::EpisodesState::Ready(series);

    assert_eq!(
        state.episode_nav_flags(&autoplay_series_ref(Some("S01E01"))),
        (true, false),
        "the first listed episode has only a next flag"
    );
    assert_eq!(
        state.episode_nav_flags(&autoplay_series_ref(Some("S01E02"))),
        (false, true),
        "the last listed episode has only a previous flag"
    );
}

#[test]
fn details_loaded_series_for_media_requires_current_selection() {
    use crate::services::episode_service::{EpisodeView, SeasonEpisodes, SeriesEpisodes};
    let episode = EpisodeView {
        season: 1,
        episode: 2,
        title: None,
        watched: false,
        image: None,
        runtime: None,
    };
    let series = SeriesEpisodes {
        show_name: "Dark".to_string(),
        show_id: 1,
        poster_url: None,
        seasons: vec![SeasonEpisodes {
            season: 1,
            episodes: vec![episode],
        }],
    };
    let selected = MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "Dark".to_string(),
        kind: MediaKind::Series,
        source_label: "Catalog".to_string(),
        play_target: None,
        ..MediaRef::default()
    };
    let mut state = details_state_fixture(Some(selected.clone()));
    state.episodes_state = super::EpisodesState::Ready(series);
    assert!(
        state.loaded_series_for_media(&selected).is_some(),
        "selection-matched series exposes its loaded list"
    );
    let other_title = MediaRef {
        title: "Other Show".to_string(),
        id: "tmdb-tv-2".to_string(),
        ..selected.clone()
    };
    assert!(
        state.loaded_series_for_media(&other_title).is_none(),
        "a different selection never borrows the loaded list"
    );
    let mut empty = details_state_fixture(None);
    empty.episodes_state = state.episodes_state.clone();
    assert!(
        empty.loaded_series_for_media(&selected).is_none(),
        "no selected title means no selection-matched list"
    );
}
