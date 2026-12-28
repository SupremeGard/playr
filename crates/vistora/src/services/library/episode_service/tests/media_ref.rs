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
fn playable_episode_media_prefers_local_episodes_then_metadata_then_episode_ref() {
    let local = |episode: u32| MediaRef {
        id: format!("/lib/Signal.Lost.S01E{episode:02}.mp4"),
        title: "Signal Lost".to_string(),
        kind: MediaKind::Episode,
        source_label: "Local Library".to_string(),
        episode_label: Some(format!("S01E{episode:02}")),
        play_target: Some(format!("/lib/Signal.Lost.S01E{episode:02}.mp4")),
        ..MediaRef::default()
    };
    let current = local(1);
    let library = vec![current.clone(), local(2)];
    let local_map = crate::services::library_service::local_series_episode_map(&library, &current);
    let picked = playable_episode_media(local_map.as_ref(), &current, 1, 2);
    assert_eq!(
        picked.play_target.as_deref(),
        Some("/lib/Signal.Lost.S01E02.mp4"),
        "a local episode file wins over metadata resolution"
    );
    assert_eq!(picked.episode_label.as_deref(), Some("S01E02"));

    let catalog = MediaRef {
        title: "The O.C.".to_string(),
        kind: MediaKind::Series,
        episode_label: Some("S01E01".to_string()),
        play_target: None,
        ..MediaRef::default()
    };
    let metadata = playable_episode_media(None, &catalog, 1, 3);
    assert_eq!(metadata.play_target.as_deref(), Some("The O.C."));
    assert_eq!(metadata.episode_label.as_deref(), Some("S01E03"));

    let mut magnet = catalog;
    magnet.play_target = Some("magnet:?xt=urn:btih:abc".to_string());
    let fallback = playable_episode_media(None, &magnet, 2, 4);
    assert_eq!(fallback.episode_label.as_deref(), Some("S02E04"));
    assert_eq!(
        fallback.play_target.as_deref(),
        Some("magnet:?xt=urn:btih:abc"),
        "a pack magnet stays the target when metadata cannot be resolved"
    );
}

#[test]
fn local_episode_series_synthesizes_sorted_seasons_with_watched_flags() {
    let local = |title: &str, path: &str| MediaRef {
        id: path.to_string(),
        title: title.to_string(),
        kind: MediaKind::Episode,
        source_label: "Local Library".to_string(),
        play_target: Some(path.to_string()),
        ..MediaRef::default()
    };
    let map = std::collections::BTreeMap::from([
        ((2, 1), local("Back", "/lib/Show.S02E01.mp4")),
        ((1, 2), local("Second", "/lib/Show.S01E02.mp4")),
        ((1, 1), local("Pilot", "/lib/Show.S01E01.mp4")),
    ]);
    let media = MediaRef {
        title: "Signal Lost".to_string(),
        kind: MediaKind::Episode,
        episode_label: Some("S01E02".to_string()),
        ..MediaRef::default()
    };
    let series = local_episode_series(&media, &map, &[(1, 1)]);
    assert_eq!(series.show_name, "Signal Lost");
    assert_eq!(series.show_id, 0);
    let season_numbers: Vec<u32> = series.seasons.iter().map(|season| season.season).collect();
    assert_eq!(season_numbers, vec![1, 2]);
    let first_season: Vec<(u32, Option<&str>, bool)> = series.seasons[0]
        .episodes
        .iter()
        .map(|episode| (episode.episode, episode.title.as_deref(), episode.watched))
        .collect();
    assert_eq!(
        first_season,
        vec![(1, Some("Pilot"), true), (2, Some("Second"), false),]
    );
    assert_eq!(series.seasons[1].episodes.len(), 1);
    assert_eq!(series.seasons[1].episodes[0].title.as_deref(), Some("Back"));

    let repeated_show_titles = std::collections::BTreeMap::from([
        ((1, 1), local("Signal Lost", "/lib/Signal.Lost.S01E01.mp4")),
        ((1, 2), local("Second", "/lib/Signal.Lost.S01E02.mp4")),
    ]);
    let local_media = MediaRef {
        id: "/lib/Signal.Lost.S01E02.mp4".to_string(),
        title: "Signal Lost".to_string(),
        kind: MediaKind::Episode,
        source_label: "Local Library".to_string(),
        episode_label: Some("S01E02".to_string()),
        play_target: Some("/lib/Signal.Lost.S01E02.mp4".to_string()),
        ..MediaRef::default()
    };
    let fallback = local_episode_series(&local_media, &repeated_show_titles, &[]);
    assert_eq!(fallback.show_name, "Signal Lost");
    let titles: Vec<Option<&str>> = fallback.seasons[0]
        .episodes
        .iter()
        .map(|episode| episode.title.as_deref())
        .collect();
    assert_eq!(
        titles,
        vec![None, Some("Second")],
        "a filename show title is omitted so rows fall back to Episode N"
    );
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
