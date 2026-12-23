use super::*;
use crate::services::MediaKind;
use crate::services::episode_label::episode_coords;

#[test]
fn episode_media_ref_round_trips_label_and_coordinates_and_keeps_magnet_target() {
    let magnet = "magnet:?xt=urn:btih:abc";
    let media = MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "The O.C.".to_string(),
        kind: MediaKind::Season,
        episode_label: Some("S01".to_string()),
        play_target: Some(magnet.to_string()),
        available: true,
        ..MediaRef::default()
    };
    let episode = episode_media_ref(&media, 1, 2);
    assert_eq!(episode.title, "The O.C.");
    assert_eq!(episode.id, media.id);
    assert_eq!(episode.available, media.available);
    assert_eq!(media.episode_label.as_deref(), Some("S01"));
    assert_eq!(episode.episode_label.as_deref(), Some("S01E02"));
    assert_eq!(
        episode_coords(episode.episode_label.as_deref().expect("label")),
        Some((1, 2))
    );
    assert_eq!(episode.play_target.as_deref(), Some(magnet));
    assert_eq!(media.play_target.as_deref(), Some(magnet));
}

#[test]
fn episode_media_ref_overwrites_single_episode_magnet_target_with_title_query() {
    let magnet = "magnet:?xt=urn:btih:episode";
    let media = MediaRef {
        id: "tmdb-tv-episode-3".to_string(),
        title: "The O.C.".to_string(),
        kind: MediaKind::Episode,
        episode_label: Some("S01E01".to_string()),
        play_target: Some(magnet.to_string()),
        available: true,
        ..MediaRef::default()
    };
    let episode = episode_media_ref(&media, 1, 3);
    assert_eq!(episode.episode_label.as_deref(), Some("S01E03"));
    assert_eq!(episode.play_target.as_deref(), Some("The O.C. s01e03"));
    assert_eq!(media.play_target.as_deref(), Some(magnet));
}

#[test]
fn episode_media_ref_queries_title_and_coordinates_for_non_magnet_parent() {
    let media = MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "The O.C.".to_string(),
        kind: MediaKind::Season,
        episode_label: Some("S01".to_string()),
        play_target: Some("https://example.com/the-oc".to_string()),
        ..MediaRef::default()
    };
    let episode = episode_media_ref(&media, 1, 2);
    assert_eq!(episode.episode_label.as_deref(), Some("S01E02"));
    let target = episode
        .play_target
        .as_deref()
        .expect("non-magnet episode ref carries a title target");
    assert_eq!(target, "The O.C. s01e02");
    let (query, season, episode_number) = playr::backend::release::query_episode(target);
    assert_eq!(query, "The O.C.", "punctuation survives the serve query");
    assert_eq!((season, episode_number), (Some(1), Some(2)));
}
