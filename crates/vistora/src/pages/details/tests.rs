use std::collections::HashMap;
use std::path::PathBuf;

use super::collections::collection_toggle_label;
use super::ratings::{dislike_button_label, like_button_label};
use super::resume_position;
use crate::pages::details_episodes::{episode_thumbnail_path, next_up_label, season_header_text};
use crate::services::episode_service::{EpisodeView, SeasonProgress, episode_media_ref};
use crate::services::ratings_service::RatingValue;
use crate::services::{ExternalIds, MediaKind, MediaRef};

fn series_ref() -> MediaRef {
    MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "Dark".to_string(),
        year: Some(2017),
        source_label: "Catalog".to_string(),
        quality: None,
        seeds: 0,
        episode_label: Some("S03E09".to_string()),
        play_target: Some("Dark".to_string()),
        poster_path: None,
        backdrop_path: None,
        overview: String::new(),
        rating: None,
        genres: Vec::new(),
        cast: Vec::new(),
        director: Vec::new(),
        runtime_secs: None,
        subtitle_sidecars: Vec::new(),
        added_at: None,
        progress: None,
        resume_position_secs: None,
        torrent_file_index: None,
        available: true,
        kind: MediaKind::Series,
        external_ids: ExternalIds {
            tmdb: Some("1".to_string()),
            ..Default::default()
        },
    }
}

fn episode_view(image: Option<&str>) -> EpisodeView {
    EpisodeView {
        season: 1,
        episode: 2,
        title: Some("The Fire".to_string()),
        watched: false,
        image: image.map(str::to_string),
        runtime: None,
    }
}

#[test]
fn episode_thumbnail_path_is_none_without_a_precomputed_entry() {
    let thumbnails: HashMap<(u32, u32), PathBuf> = HashMap::new();
    assert_eq!(
        episode_thumbnail_path(&episode_view(None), &thumbnails),
        None
    );
    assert_eq!(
        episode_thumbnail_path(
            &episode_view(Some(
                "https://img.example.com/issue24-details-test/never-fetched.jpg"
            )),
            &thumbnails,
        ),
        None
    );
}

#[test]
fn episode_thumbnail_path_resolves_the_precomputed_entry_by_coords() {
    let path = PathBuf::from("/artwork/cached-thumb.jpg");
    let thumbnails = HashMap::from([((1, 2), path.clone())]);
    assert_eq!(
        episode_thumbnail_path(
            &episode_view(Some("https://img.example.com/x.jpg")),
            &thumbnails
        ),
        Some(path.clone()),
        "the episode's own coords resolve its precomputed still"
    );
    let mut other = episode_view(Some("https://img.example.com/x.jpg"));
    other.episode = 3;
    assert_eq!(
        episode_thumbnail_path(&other, &thumbnails),
        None,
        "different coords do not borrow another episode's still"
    );
}

#[test]
fn episode_row_media_keeps_clean_title_and_own_label() {
    let media = series_ref();
    let ep = episode_media_ref(&media, 1, 2);

    assert_eq!(ep.title, "Dark");
    assert_eq!(ep.episode_label.as_deref(), Some("S01E02"));
    assert_eq!(ep.play_target.as_deref(), Some("Dark s01e02"));
}

#[test]
fn resume_lookup_keys_movie_on_empty_label_and_episodes_on_sxxexx() {
    use std::collections::HashMap;
    let map: HashMap<String, u64> = [
        (String::new(), 42),
        ("S01E02".to_string(), 1200),
        ("S01E03".to_string(), 2),
    ]
    .into_iter()
    .collect();
    assert_eq!(resume_position(&map, None), Some(42));
    assert_eq!(resume_position(&map, Some("S01E02")), Some(1200));
    assert_eq!(resume_position(&map, Some("S01E03")), None);
    assert_eq!(resume_position(&map, Some("S02E01")), None);
}

#[test]
fn rating_button_labels_name_the_active_state() {
    assert_eq!(like_button_label(None), "Like");
    assert_eq!(like_button_label(Some(RatingValue::Like)), "Liked");
    assert_eq!(like_button_label(Some(RatingValue::Dislike)), "Like");
    assert_eq!(dislike_button_label(None), "Don't recommend");
    assert_eq!(
        dislike_button_label(Some(RatingValue::Dislike)),
        "Not recommended"
    );
    assert_eq!(
        dislike_button_label(Some(RatingValue::Like)),
        "Don't recommend"
    );
}

#[test]
fn collection_toggle_label_names_the_action_it_will_take() {
    assert_eq!(collection_toggle_label(true), "Remove from collection");
    assert_eq!(collection_toggle_label(false), "Add to collection");
}

#[test]
fn season_header_text_shows_label_and_watched_fraction() {
    assert_eq!(
        season_header_text(&SeasonProgress {
            season: 0,
            watched: 1,
            total: 2,
        }),
        "Specials — 1/2 watched"
    );
    assert_eq!(
        season_header_text(&SeasonProgress {
            season: 2,
            watched: 3,
            total: 3,
        }),
        "Season 2 — 3/3 watched"
    );
    assert_eq!(
        season_header_text(&SeasonProgress {
            season: 1,
            watched: 0,
            total: 0,
        }),
        "Season 1 — 0/0 watched"
    );
}

#[test]
fn next_up_label_includes_title_when_present() {
    assert_eq!(
        next_up_label(1, 3, Some("The Night Shift")),
        "Next up: S01E03 — The Night Shift"
    );
}

#[test]
fn next_up_label_omits_title_when_absent_or_empty() {
    assert_eq!(next_up_label(1, 3, None), "Next up: S01E03");
    assert_eq!(next_up_label(1, 3, Some("")), "Next up: S01E03");
    assert_eq!(next_up_label(2, 11, None), "Next up: S02E11");
}
