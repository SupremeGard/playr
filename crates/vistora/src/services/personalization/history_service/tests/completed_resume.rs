use std::collections::HashMap;

use super::*;
use crate::services::stats_service;

fn item(
    title: &str,
    kind: &str,
    position_secs: Option<u64>,
    duration_secs: Option<u64>,
    completed: Option<bool>,
) -> HistoryItem {
    history_item(title, kind, None, position_secs, duration_secs, completed)
}

#[test]
fn resume_lookup_excludes_completed_entry_with_stale_resume_point() {
    let completed = item(
        "Spider Man No Way Home",
        "movie",
        Some(6),
        Some(6),
        Some(true),
    );
    assert_eq!(
        resume_position_from_items(
            std::slice::from_ref(&completed),
            "Spider Man No Way Home",
            None,
        ),
        None,
        "completed flag hides a stale resume point"
    );
    assert_eq!(
        resume_positions_from_items(&[completed], "Spider Man No Way Home"),
        HashMap::new()
    );
}

#[test]
fn history_items_clean_release_titles_and_preserve_locator_rows() {
    let release = movie("Spider.Man.No.Way.Home.2021.1080p", 100, Some(10));
    assert_eq!(
        HistoryItem::from_entry(&release).title,
        "Spider-Man No Way Home"
    );
    let legacy = movie("Spider Man No Way Home", 200, None);
    assert_eq!(
        HistoryItem::from_entry(&legacy).title,
        "Spider-Man No Way Home"
    );
    let url = "http://127.0.0.1:34983/media/Remote.Film.2024.1080p.mkv";
    let remote = movie(url, 300, None);
    assert_eq!(HistoryItem::from_entry(&remote).title, url);
    let numbered = movie("Blade Runner 2049", 400, None);
    assert_eq!(
        HistoryItem::from_entry(&numbered).title,
        "Blade Runner 2049"
    );
}

#[test]
fn resume_lookup_excludes_position_completion_and_near_end() {
    for (position, duration) in [(600, 600), (601, 600), (596, 600), (595, 600), (4, 6)] {
        let row = item("Film", "movie", Some(position), Some(duration), None);
        assert_eq!(
            resume_position_from_items(&[row], "Film", None),
            None,
            "position {position} / duration {duration} must not resume"
        );
    }
    let boundary = item("Film", "movie", Some(594), Some(600), None);
    assert_eq!(
        resume_position_from_items(&[boundary], "Film", None),
        Some(594)
    );
}

#[test]
fn resumable_position_helper_matches_thresholds() {
    assert_eq!(
        resumable_position_secs(&item("Watching", "movie", Some(54), Some(600), None)),
        Some(54)
    );
    assert_eq!(
        resumable_position_secs(&item("Done", "movie", Some(600), Some(600), Some(true))),
        None
    );
    assert_eq!(
        resumable_position_secs(&item("Flag Only", "movie", Some(54), Some(600), Some(true))),
        None
    );
    assert_eq!(
        resumable_position_secs(&item("Past", "movie", Some(601), Some(600), None)),
        None
    );
    assert_eq!(
        resumable_position_secs(&item(
            "Past Extreme",
            "movie",
            Some(u64::MAX),
            Some(100),
            None
        )),
        None
    );
    assert_eq!(
        resumable_position_secs(&item(
            "Explicitly Open At End",
            "movie",
            Some(596),
            Some(600),
            Some(false)
        )),
        None
    );
    assert_eq!(
        resumable_position_secs(&item("Short Completed", "movie", Some(4), Some(6), None)),
        None
    );
    assert_eq!(
        resumable_position_secs(&item("Legacy", "movie", Some(60), None, None)),
        Some(60)
    );
    assert_eq!(
        resumable_position_secs(&item("Zero", "movie", Some(60), Some(0), None)),
        Some(60)
    );
    assert_eq!(
        resumable_position_secs(&item("Start", "movie", Some(3), Some(100), None)),
        None
    );
}

#[test]
fn resume_lookup_keeps_in_progress_legacy_and_unknown_duration_entries() {
    for (title, position, duration, completed) in [
        ("In Progress", 54, Some(600), None),
        ("Explicitly Open", 54, Some(600), Some(false)),
        ("Legacy", 60, None, None),
        ("Zero Duration", 60, Some(0), None),
        ("Just Started", 4, Some(100), None),
    ] {
        let row = item(title, "movie", Some(position), duration, completed);
        assert_eq!(
            resume_position_from_items(&[row], title, None),
            Some(position),
            "{title} remains resumable"
        );
    }
    let too_early = item("Too Early", "movie", Some(3), Some(100), None);
    assert_eq!(
        resume_position_from_items(&[too_early], "Too Early", None),
        None
    );
}

#[test]
fn completed_newest_positioned_row_shadows_older_in_progress_row() {
    let entries = [
        movie("Sintel", 100, Some(120)).with_duration_secs(Some(600)),
        movie("Sintel", 200, Some(600))
            .with_duration_secs(Some(600))
            .with_completed(Some(true)),
    ];
    let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
    assert_eq!(
        resume_position_from_items(&items, "Sintel", None),
        None,
        "a newer completed play must not expose the older in-progress point"
    );
    assert!(resume_positions_from_items(&items, "Sintel").is_empty());
}

#[test]
fn completed_episode_is_excluded_from_resume_map() {
    let entries = [
        episode("Dark", 1, 2, 100, Some(1200))
            .with_duration_secs(Some(1200))
            .with_completed(Some(true)),
        episode("Dark", 1, 3, 200, Some(1196)).with_duration_secs(Some(1200)),
    ];
    let items: Vec<HistoryItem> = entries.iter().map(HistoryItem::from_entry).collect();
    let positions = resume_positions_from_items(&items, "Dark");
    assert!(!positions.contains_key("S01E02"));
    assert!(!positions.contains_key("S01E03"));
    assert!(positions.is_empty());
}

#[test]
fn is_in_progress_excludes_position_based_and_near_end_completion() {
    assert!(!is_in_progress(&item(
        "Done",
        "movie",
        Some(600),
        Some(600),
        None
    )));
    assert!(!is_in_progress(&item(
        "Near End",
        "movie",
        Some(596),
        Some(600),
        None
    )));
    assert!(!is_in_progress(&item(
        "Episode",
        "episode",
        Some(596),
        Some(600),
        None
    )));
    assert!(is_in_progress(&item(
        "Watching",
        "movie",
        Some(54),
        Some(600),
        None
    )));
    assert!(is_in_progress(&item(
        "Legacy",
        "movie",
        Some(60),
        None,
        None
    )));
    assert!(is_in_progress(&item(
        "Started Episode",
        "episode",
        None,
        None,
        None
    )));
}

#[test]
fn history_item_is_completed_includes_near_end_positive_duration_only() {
    assert!(history_item_is_completed(&item(
        "Near",
        "movie",
        Some(596),
        Some(600),
        None
    )));
    assert!(!history_item_is_completed(&item(
        "Edge",
        "movie",
        Some(594),
        Some(600),
        None
    )));
    assert!(history_item_is_completed(&item(
        "Short",
        "movie",
        Some(4),
        Some(6),
        None
    )));
    assert!(!history_item_is_completed(&item(
        "Unknown",
        "movie",
        Some(60),
        None,
        None
    )));
    assert!(!history_item_is_completed(&item(
        "Zero",
        "movie",
        Some(60),
        Some(0),
        None
    )));
}

#[test]
fn stats_keep_watch_time_and_play_counts_while_using_shared_completion() {
    let mut near_end_episode = item("Dark", "episode", Some(1196), Some(1200), None);
    near_end_episode.play_count = 2;
    near_end_episode.watched_secs = 42;
    let mut completed_movie = item("Film", "movie", Some(600), Some(600), None);
    completed_movie.play_count = 1;
    completed_movie.watched_secs = 600;
    let stats = stats_service::compute(&[near_end_episode, completed_movie], 1_700_000_000);
    assert_eq!(stats.total_watched_secs, 642);
    assert_eq!(stats.total_plays_tracked, 3);
    assert_eq!(stats.tracked_entries, 2);
    assert_eq!(stats.movies_completed, 1);
    assert_eq!(stats.episodes_completed, 1);
    assert_eq!(stats.series_in_progress, Vec::<String>::new());
}

#[test]
fn malformed_negative_or_fractional_resume_fields_never_resume() {
    for raw in [
        r#"{"title":"Film","kind":"movie","played_at":10,"position_secs":-1,"duration_secs":100}"#,
        r#"{"title":"Film","kind":"movie","played_at":10,"position_secs":1.5,"duration_secs":100}"#,
        r#"{"title":"Film","kind":"movie","played_at":10,"position_secs":54,"duration_secs":-1}"#,
        r#"{"title":"Film","kind":"movie","played_at":10,"position_secs":54,"duration_secs":1.5}"#,
    ] {
        let loaded = history::History::from_json_str(raw);
        assert!(loaded.entries.is_empty(), "malformed row skipped: {raw}");
    }
}
