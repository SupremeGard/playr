use super::highlights::library_highlights;
use crate::services::history_service::HistoryItem;
use crate::services::{MediaKind, MediaRef};

fn media(title: &str) -> MediaRef {
    MediaRef {
        id: title.to_string(),
        title: title.to_string(),
        ..MediaRef::default()
    }
}

fn row(title: &str, play_count: u32, played_at: u64, duration: Option<u64>) -> HistoryItem {
    HistoryItem {
        title: title.to_string(),
        kind: MediaKind::Movie,
        episode_label: None,
        position_secs: duration.map(|d| d / 2),
        played_at,
        tmdb_id: None,
        genres: Vec::new(),
        duration_secs: duration,
        completed: None,
        watched_secs: 0,
        play_count,
    }
}

#[test]
fn highlights_order_by_play_count_then_recency_and_cap_at_two() {
    let items = vec![
        media("Alpha"),
        media("Beta"),
        media("Gamma"),
        media("Unplayed"),
    ];
    let history = vec![
        row("Alpha", 1, 300, Some(600)),
        row("beta!", 5, 100, None),
        row("Gamma", 5, 200, Some(600)),
    ];
    let highlights = library_highlights(&items, &history);
    let titles: Vec<&str> = highlights
        .iter()
        .map(|(media, _, _)| media.title.as_str())
        .collect();
    assert_eq!(titles, ["Gamma", "Beta"]);
    assert_eq!(highlights[0].2, Some(0.5));
    assert_eq!(highlights[0].1, 5);
    assert_eq!(highlights[1].2, None);
}

#[test]
fn highlights_hide_progress_for_completed_and_near_end_rows() {
    let completed = HistoryItem {
        position_secs: Some(120),
        duration_secs: Some(600),
        completed: Some(true),
        ..row("Completed", 2, 300, Some(600))
    };
    let near_end = HistoryItem {
        position_secs: Some(596),
        duration_secs: Some(600),
        ..row("Near End", 1, 200, Some(600))
    };
    let highlights = library_highlights(
        &[media("Completed"), media("Near End")],
        &[completed, near_end],
    );
    assert_eq!(highlights.len(), 2);
    assert_eq!(highlights[0].0.title, "Completed");
    assert_eq!(highlights[0].1, 2, "tracked play count is preserved");
    assert_eq!(
        highlights[0].2, None,
        "completed stale position must not render watched percent"
    );
    assert_eq!(highlights[1].0.title, "Near End");
    assert_eq!(highlights[1].1, 1, "tracked play count is preserved");
    assert_eq!(
        highlights[1].2, None,
        "near-end position must not render watched percent"
    );
}

#[test]
fn highlights_newer_completed_row_shadows_older_in_progress_position() {
    let older_open = row("Film", 1, 100, Some(600));
    let newer_done = HistoryItem {
        position_secs: Some(120),
        duration_secs: Some(600),
        completed: Some(true),
        ..row("Film", 1, 200, Some(600))
    };
    let highlights = library_highlights(&[media("Film")], &[older_open, newer_done]);
    assert_eq!(highlights.len(), 1);
    assert_eq!(highlights[0].1, 1);
    assert_eq!(
        highlights[0].2, None,
        "the latest completed play hides an older in-progress fraction"
    );
}

#[test]
fn highlights_keep_genuinely_in_progress_and_unknown_duration_semantics() {
    let in_progress = row("Watching", 3, 300, Some(600));
    let explicit_open = HistoryItem {
        position_secs: Some(120),
        duration_secs: Some(600),
        completed: Some(false),
        ..row("Open", 2, 200, Some(600))
    };
    let unknown_duration = HistoryItem {
        position_secs: Some(120),
        duration_secs: None,
        completed: None,
        ..row("Unknown", 1, 100, None)
    };
    let highlights = library_highlights(
        &[media("Watching"), media("Open")],
        &[in_progress, explicit_open],
    );
    assert_eq!(highlights[0].0.title, "Watching");
    assert_eq!(highlights[0].2, Some(0.5));
    assert_eq!(highlights[1].0.title, "Open");
    assert_eq!(highlights[1].2, Some(0.2));

    let unknown = library_highlights(&[media("Unknown")], &[unknown_duration]);
    assert_eq!(unknown.len(), 1);
    assert_eq!(unknown[0].0.title, "Unknown");
    assert_eq!(
        unknown[0].2, None,
        "unknown duration has no honest fraction"
    );
    assert_eq!(unknown[0].1, 1);
}
