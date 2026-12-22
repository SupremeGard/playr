use super::*;
use crate::services::MediaKind;
use crate::services::episode_label::episode_coords;

#[test]
fn episode_media_ref_round_trips_label_and_coordinates() {
    let media = MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "The O.C.".to_string(),
        kind: MediaKind::Season,
        episode_label: Some("S01".to_string()),
        play_target: Some("magnet:?xt=urn:btih:abc".to_string()),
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
    let target = episode
        .play_target
        .as_deref()
        .expect("episode ref carries a title target");
    assert_eq!(target, "The O.C. s01e02");
    let (query, season, episode_number) = playr::backend::release::query_episode(target);
    assert_eq!(query, "The O.C.", "punctuation survives the serve query");
    assert_eq!((season, episode_number), (Some(1), Some(2)));
}
