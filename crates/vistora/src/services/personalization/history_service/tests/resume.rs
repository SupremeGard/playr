use super::*;

#[test]
fn resume_matches_movie_by_normalized_title() {
    let entries = vec![
        movie("Sintel", 100, Some(436)),
        movie("Other Film", 999, Some(12)),
    ];
    assert_eq!(resume_from_entries(&entries, "sintel", None), Some(436));
    assert_eq!(resume_from_entries(&entries, "SINTEL!", None), Some(436));
    assert_eq!(resume_from_entries(&entries, "Unknown", None), None);
}

#[test]
fn resume_matches_episode_by_season_episode_label() {
    let entries = vec![
        episode("Dark", 1, 2, 100, Some(1200)),
        episode("Dark", 1, 3, 200, Some(999)),
        movie("Dark", 300, Some(42)),
    ];
    assert_eq!(
        resume_from_entries(&entries, "dark", Some("S01E02")),
        Some(1200)
    );
    assert_eq!(
        resume_from_entries(&entries, "Dark", Some("S01E03")),
        Some(999)
    );
    assert_eq!(resume_from_entries(&entries, "Dark", Some("S02E01")), None);
}

#[test]
fn resume_for_a_movie_ignores_episode_entries() {
    let only_episode = vec![episode("Dark", 1, 2, 100, Some(1200))];
    assert_eq!(resume_from_entries(&only_episode, "Dark", None), None);

    let entries = vec![
        movie("Dark", 100, Some(42)),
        episode("Dark", 1, 2, 200, Some(1200)),
    ];
    assert_eq!(resume_from_entries(&entries, "Dark", None), Some(42));
}

#[test]
fn resume_is_none_without_a_position() {
    let entries = vec![movie("Sintel", 100, None)];
    assert_eq!(resume_from_entries(&entries, "Sintel", None), None);
    let entries = vec![episode("Dark", 1, 2, 100, None)];
    assert_eq!(resume_from_entries(&entries, "Dark", Some("S01E02")), None);
}

#[test]
fn resume_is_none_at_or_below_three_seconds() {
    for position in [0, 1, 3] {
        let entries = vec![movie("Sintel", 100, Some(position))];
        assert_eq!(
            resume_from_entries(&entries, "Sintel", None),
            None,
            "position {position}"
        );
    }
    let entries = vec![movie("Sintel", 100, Some(4))];
    assert_eq!(resume_from_entries(&entries, "Sintel", None), Some(4));
}

#[test]
fn resume_picks_most_recent_positioned_candidate() {
    let entries = vec![
        movie("Sintel", 100, Some(100)),
        movie("Sintel", 300, Some(300)),
        movie("Sintel", 200, Some(200)),
    ];
    assert_eq!(resume_from_entries(&entries, "Sintel", None), Some(300));

    let entries = vec![movie("Sintel", 100, Some(100)), movie("Sintel", 999, None)];
    assert_eq!(resume_from_entries(&entries, "Sintel", None), Some(100));
}

#[test]
fn format_position_zero_pads_minutes_under_an_hour() {
    assert_eq!(format_position(None), "");
    assert_eq!(format_position(Some(0)), "00:00");
    assert_eq!(format_position(Some(4)), "00:04");
    assert_eq!(format_position(Some(65)), "01:05");
    assert_eq!(format_position(Some(546)), "09:06");
    assert_eq!(format_position(Some(3599)), "59:59");
    assert_eq!(format_position(Some(3600)), "1:00:00");
    assert_eq!(format_position(Some(3661)), "1:01:01");
}

#[test]
fn play_coords_derive_episode_from_label() {
    assert_eq!(kind_season_episode(None), (HistoryKind::Movie, None, None));
    assert_eq!(
        kind_season_episode(Some("S01E02")),
        (HistoryKind::Episode, Some(1), Some(2))
    );
    assert_eq!(
        kind_season_episode(Some("S01")),
        (HistoryKind::Episode, Some(1), None)
    );
    assert_eq!(
        kind_season_episode(Some("not an episode")),
        (HistoryKind::Movie, None, None)
    );
    assert_eq!(
        kind_season_episode(Some("E02")),
        (HistoryKind::Movie, None, None)
    );
}

#[test]
fn gui_episode_play_marks_watched_resumes_and_spares_the_movie_entry() {
    let (kind, season, episode) = kind_season_episode(Some("S01E02"));
    assert_eq!(kind, HistoryKind::Episode);
    let mut loaded = history::History::default();
    loaded.record(movie("Dark", 100, Some(42)));
    loaded.record(
        history::HistoryEntry::episode("Dark", season, episode, 200).with_position(Some(1200)),
    );

    assert_eq!(watched_from_entries(&loaded.entries, "Dark"), vec![(1, 2)]);
    assert_eq!(
        resume_from_entries(&loaded.entries, "Dark", Some("S01E02")),
        Some(1200)
    );
    assert_eq!(loaded.entries.len(), 2);
    assert_eq!(resume_from_entries(&loaded.entries, "Dark", None), Some(42));
}

#[test]
fn play_entry_carries_tmdb_id_and_genres_from_the_played_media() {
    let entry = play_entry(
        "Dark",
        Some("S01E02"),
        1200,
        Some("1399"),
        &["Drama".to_string(), "Sci-Fi & Fantasy".to_string()],
    );
    assert_eq!(entry.kind, HistoryKind::Episode);
    assert_eq!(entry.season, Some(1));
    assert_eq!(entry.episode, Some(2));
    assert_eq!(entry.position_secs, Some(1200));
    assert_eq!(entry.tmdb_id.as_deref(), Some("1399"));
    assert_eq!(entry.genres, ["Drama", "Sci-Fi & Fantasy"]);

    let plain = play_entry("Sintel", None, 42, None, &[]);
    assert_eq!(plain.kind, HistoryKind::Movie);
    assert_eq!(plain.tmdb_id, None);
    assert_eq!(plain.genres, [] as [String; 0]);
}

#[test]
fn play_entry_with_facts_carries_duration_completed_and_watched() {
    let facts = PlayFacts {
        duration_secs: Some(5400),
        completed: Some(true),
        watched_secs: 1234,
    };
    let entry = play_entry_with_facts(&PlayMetadata {
        title: "Dark",
        episode_label: Some("S01E02"),
        position_secs: 1200,
        tmdb_id: Some("1399"),
        genres: &["Drama".to_string()],
        subtitle_pref: None,
        facts,
    });
    assert_eq!(entry.duration_secs, Some(5400));
    assert_eq!(entry.completed, Some(true));
    assert_eq!(entry.watched_secs, 1234);
    assert_eq!(entry.play_count, 0);

    let plain = play_entry_with_facts(&PlayMetadata {
        title: "Sintel",
        episode_label: None,
        position_secs: 42,
        tmdb_id: None,
        genres: &[],
        subtitle_pref: None,
        facts: PlayFacts::default(),
    });
    assert_eq!(plain.duration_secs, None);
    assert_eq!(plain.completed, None);
    assert_eq!(plain.watched_secs, 0);
    assert_eq!(plain.play_count, 0);

    let mut loaded = history::History::default();
    loaded.record(entry.clone());
    assert_eq!(loaded.entries[0].play_count, 1);
    loaded.record(entry);
    assert_eq!(loaded.entries.len(), 1);
    assert_eq!(loaded.entries[0].play_count, 2);
    assert_eq!(loaded.entries[0].watched_secs, 2468);
}

#[test]
fn history_item_carries_play_facts_from_the_core_entry() {
    let entry = history::HistoryEntry::movie("Sintel", 100)
        .with_position(Some(42))
        .with_duration_secs(Some(5400))
        .with_completed(Some(true))
        .with_watched_secs(1500);
    let mut entry = entry;
    entry.play_count = 4;
    let item = HistoryItem::from_entry(&entry);
    assert_eq!(item.duration_secs, Some(5400));
    assert_eq!(item.completed, Some(true));
    assert_eq!(item.watched_secs, 1500);
    assert_eq!(item.play_count, 4);

    let legacy = HistoryItem::from_entry(&history::HistoryEntry::movie("Old", 10));
    assert_eq!(legacy.duration_secs, None);
    assert_eq!(legacy.completed, None);
    assert_eq!(legacy.watched_secs, 0);
    assert_eq!(legacy.play_count, 0);
}

#[test]
fn from_entry_sets_structured_kind_mirroring_the_label() {
    let movie_item = HistoryItem::from_entry(&movie("Sintel", 100, Some(42)));
    assert_eq!(movie_item.kind, MediaKind::Movie);
    assert_eq!(movie_item.kind_text(), "movie");
    let episode_item = HistoryItem::from_entry(&episode("Dark", 1, 2, 200, Some(1200)));
    assert_eq!(episode_item.kind, MediaKind::Episode);
    assert_eq!(episode_item.kind_text(), "episode");
}

#[test]
fn legacy_history_file_loads_structured_kind_and_display_text() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("history.json");
    std::fs::write(
        &path,
        r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":10},{"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":20}]}"#,
    )
    .expect("write legacy history file");
    let loaded = history::load(&path);
    let items: Vec<HistoryItem> = loaded.entries.iter().map(HistoryItem::from_entry).collect();
    assert_eq!(items.len(), 2, "both legacy rows load: {items:?}");
    assert_eq!(items[0].kind, MediaKind::Movie);
    assert_eq!(items[0].kind_text(), "movie");
    assert_eq!(items[1].kind, MediaKind::Episode);
    assert_eq!(items[1].kind_text(), "episode");
    assert_eq!(items[1].episode_label.as_deref(), Some("S01E02"));
}

#[test]
fn resume_without_a_full_episode_label_falls_back_to_movie_entries() {
    let entries = vec![
        movie("Dark", 100, Some(42)),
        episode("Dark", 1, 2, 200, Some(1200)),
    ];
    for label in [None, Some("S01"), Some("not an episode")] {
        assert_eq!(
            resume_from_entries(&entries, "Dark", label),
            Some(42),
            "label {label:?}"
        );
    }
}

#[test]
fn resume_positions_from_items_keys_movie_empty_and_episodes_by_label() {
    use std::collections::HashMap;
    let entries = vec![
        movie("Dark", 100, Some(42)),
        episode("Dark", 1, 2, 100, Some(600)),
        episode("Dark", 1, 2, 200, Some(1200)),
        episode("Dark", 1, 3, 200, Some(3)),
        episode("Dark", 1, 4, 200, None),
        episode("Other", 1, 2, 200, Some(999)),
    ];
    let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
    let expected: HashMap<String, u64> = [(String::new(), 42), ("S01E02".to_string(), 1200)]
        .into_iter()
        .collect();
    let positions = resume_positions_from_items(&items, "dark");
    assert_eq!(positions, expected);
    assert!(resume_positions_from_items(&items, "Unknown").is_empty());
    assert_eq!(
        positions.get("").copied(),
        resume_from_entries(&entries, "Dark", None)
    );
    assert_eq!(
        positions.get("S01E02").copied(),
        resume_from_entries(&entries, "Dark", Some("S01E02"))
    );
}

#[test]
fn resume_position_from_items_matches_media_movie_and_episode_without_io() {
    let entries = vec![
        movie("Dark", 100, Some(42)),
        episode("Dark", 1, 2, 100, Some(600)),
        episode("Dark", 1, 2, 200, Some(1200)),
        episode("Dark", 1, 3, 200, Some(3)),
        movie("1917", 100, Some(60)),
    ];
    let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
    assert_eq!(resume_position_from_items(&items, "Dark", None), Some(42));
    assert_eq!(
        resume_position_from_items(&items, "Dark", Some("S01E02")),
        Some(1200)
    );
    assert_eq!(
        resume_position_from_items(&items, "Dark", Some("S01E03")),
        None,
        "positions <= 3s are filtered, matching the history core"
    );
    assert_eq!(
        resume_position_from_items(&items, "Dark", Some("S01")),
        Some(42),
        "season-only/unparseable labels fall back to movie entries"
    );
    assert_eq!(resume_position_from_items(&items, "1917", None), Some(60));
    assert_eq!(resume_position_from_items(&items, "Unknown", None), None);
    for (title, label) in [("Dark", None), ("Dark", Some("S01E02")), ("1917", None)] {
        assert_eq!(
            resume_position_from_items(&items, title, label),
            resume_from_entries(&entries, title, label),
            "title={title} label={label:?}"
        );
    }
}

#[test]
fn resume_positions_from_items_newer_positionless_entry_does_not_shadow() {
    let entries = [movie("Sintel", 100, Some(100)), movie("Sintel", 999, None)];
    let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
    let positions = resume_positions_from_items(&items, "Sintel");
    assert_eq!(positions.get(""), Some(&100));
}

#[test]
fn resume_positions_from_items_newest_at_or_below_three_shadows_older() {
    let entries = [
        episode("Dark", 1, 2, 100, Some(600)),
        episode("Dark", 1, 2, 200, Some(3)),
    ];
    let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
    let positions = resume_positions_from_items(&items, "Dark");
    assert!(!positions.contains_key("S01E02"));
    assert!(positions.is_empty());
}

#[test]
fn resume_positions_from_items_breaks_played_at_ties_toward_later_snapshot_entry() {
    let entries = [
        episode("Dark", 1, 2, 200, Some(600)),
        episode("Dark", 1, 2, 200, Some(900)),
    ];
    let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
    let positions = resume_positions_from_items(&items, "Dark");
    assert_eq!(positions.get("S01E02"), Some(&900));
}

#[test]
fn resume_positions_from_items_season_only_and_episodeless_episodes_contribute_no_label() {
    let entries = [
        history::HistoryEntry::episode("Dark", Some(1), None, 100).with_position(Some(600)),
        history::HistoryEntry::episode("Dark", None, None, 100).with_position(Some(600)),
    ];
    let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
    let positions = resume_positions_from_items(&items, "Dark");
    assert!(!positions.contains_key("S01"));
    assert!(!positions.contains_key(""));
    assert!(positions.is_empty());
}

#[test]
fn resume_matches_raw_stem_history_onto_clean_title() {
    let entries = vec![
        movie("Sintel.2010.1080p.BluRay.x264", 100, Some(436)),
        movie("Dark.S01E02.720p.WEB-DL", 100, Some(50)),
    ];
    assert_eq!(resume_from_entries(&entries, "Sintel", None), Some(436));
    assert_eq!(
        resume_from_entries(&entries, "Sintel 2010", None),
        Some(436)
    );
    let eps = vec![episode("Dark.S01E02.720p", 1, 2, 100, Some(600))];
    assert_eq!(resume_from_entries(&eps, "Dark", Some("S01E02")), Some(600));
}

#[test]
fn resume_positions_from_items_matches_raw_stem_episode_onto_clean_title() {
    let eps = [episode("Dark.S01E02.720p", 1, 2, 100, Some(600))];
    let items: Vec<HistoryItem> = eps.iter().map(HistoryItem::from_entry).collect();
    let positions = resume_positions_from_items(&items, "Dark");
    assert_eq!(positions.get("S01E02"), Some(&600));
}

#[test]
fn resume_never_crosses_remake_years() {
    let entries = vec![movie("Remake (2020).1080p", 100, Some(436))];
    assert_eq!(resume_from_entries(&entries, "Remake 2021", None), None);
    assert_eq!(
        resume_from_entries(&entries, "Remake (2020)", None),
        Some(436)
    );
    let year_title = vec![movie("1917", 100, Some(60))];
    assert_eq!(resume_from_entries(&year_title, "1917", None), Some(60));
    assert_eq!(resume_from_entries(&year_title, "1918", None), None);
}
