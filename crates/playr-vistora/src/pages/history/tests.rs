use super::featured::featured_meta;
use super::*;

fn item(position: Option<u64>, completed: Option<bool>, kind: &str) -> HistoryItem {
    HistoryItem {
        title: "Title".to_string(),
        kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
        episode_label: None,
        position_secs: position,
        played_at: 0,
        tmdb_id: None,
        genres: Vec::new(),
        duration_secs: None,
        completed,
        watched_secs: 0,
        play_count: 0,
    }
}

#[test]
fn tracked_entries_sublabel_pluralizes() {
    assert_eq!(tracked_entries_sub(1), "Across 1 tracked entry");
    assert_eq!(tracked_entries_sub(3), "Across 3 tracked entries");
}

#[test]
fn featured_meta_shows_compact_episode_code_before_year_and_genres() {
    let media = MediaRef {
        title: "The O.C.".to_string(),
        episode_label: Some("S01E02".to_string()),
        year: Some(2003),
        genres: vec!["Drama".to_string()],
        ..MediaRef::default()
    };
    assert_eq!(featured_meta(&media), ["S01E02", "2003", "Drama"]);
    let movie = MediaRef {
        title: "Harbor Light".to_string(),
        year: Some(2024),
        ..MediaRef::default()
    };
    assert_eq!(featured_meta(&movie), ["2024"]);
}

#[test]
fn enriched_media_carries_history_resume_facts_and_identity() {
    let mut row = item(Some(54), None, "movie");
    row.duration_secs = Some(600);
    let media = enriched_media(&row, &[]);
    assert_eq!(media.resume_position_secs, Some(54));
    assert_eq!(media.progress, Some(0.09));
    assert_eq!(media.source_label, "History");
    assert_eq!(media.play_target.as_deref(), Some("Title"));
}

#[test]
fn enriched_media_cleans_release_title_and_preserves_raw_play_target() {
    let mut row = item(None, Some(true), "movie");
    row.title = "Spider-Man.No.Way.Home.2021.1080p".to_string();
    let media = enriched_media(&row, &[]);
    assert_eq!(media.title, "Spider-Man No Way Home");
    assert_eq!(media.play_target.as_deref(), Some(row.title.as_str()));
}

#[test]
fn enriched_media_omits_resume_for_completed_and_near_end_rows() {
    let mut completed = item(Some(6), Some(true), "movie");
    completed.duration_secs = Some(6);
    let media = enriched_media(&completed, &[]);
    assert_eq!(media.resume_position_secs, None);
    assert_eq!(media.progress, None);

    let mut near_end = item(Some(596), None, "movie");
    near_end.duration_secs = Some(600);
    let media = enriched_media(&near_end, &[]);
    assert_eq!(media.resume_position_secs, None);
    assert_eq!(media.progress, None);
}

#[test]
fn history_row_media_keeps_episode_kind_label_and_target() {
    let mut row = item(None, Some(true), "episode");
    row.title = "Signal.Lost.S01E02.1080p".to_string();
    row.episode_label = Some("S01E02".to_string());
    let media = history_row_media(&row);
    assert_eq!(media.kind, MediaKind::Episode);
    assert_eq!(media.episode_label.as_deref(), Some("S01E02"));
    assert_eq!(media.play_target.as_deref(), Some(row.title.as_str()));
    assert_eq!(media.source_label, "History");
}

#[test]
fn history_row_meta_omits_resume_for_completed_and_near_end_rows() {
    let completed = item(Some(6), Some(true), "movie");
    assert_eq!(history_row_meta(&completed), ["movie"]);
    let mut near_end = item(Some(596), None, "movie");
    near_end.duration_secs = Some(600);
    assert_eq!(history_row_meta(&near_end), ["movie"]);
    let mut watching = item(Some(54), None, "movie");
    watching.duration_secs = Some(600);
    assert_eq!(history_row_meta(&watching), ["movie", "Resumes at 00:54"]);
}
