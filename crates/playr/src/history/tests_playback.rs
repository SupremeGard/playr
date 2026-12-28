use super::tests_support::{episode, movie};
use super::*;

#[test]
fn record_appends_distinct_entries() {
    let mut history = History::default();
    history.record(movie("Sintel", 10));
    history.record(episode("Dark", 1, 1, 20));
    assert_eq!(history.entries.len(), 2);
}

#[test]
fn record_replaces_same_dedup_key_keeping_latest_played_at() {
    let mut history = History::default();
    history.record(episode("Dark", 1, 2, 100));
    history.record(episode("DARK!", 1, 2, 200));
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].played_at, 200);
    assert_eq!(history.entries[0].title, "DARK!");

    history.record(episode("dark", 1, 2, 50));
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].played_at, 200);
    assert_eq!(history.entries[0].title, "DARK!");
}

#[test]
fn dedup_key_distinguishes_kind_and_episode() {
    let mut history = History::default();
    history.record(movie("Dark", 10));
    history.record(episode("Dark", 1, 1, 20));
    history.record(episode("Dark", 1, 2, 30));
    history.record(episode("Dark", 2, 1, 40));
    assert_eq!(history.entries.len(), 4);
}

#[test]
fn last_played_picks_max_stamp_by_normalized_title() {
    let mut history = History::default();
    history.record(movie("Sintel", 10));
    history.record(movie("Other Film", 999));
    history.record(episode("Sintel", 1, 1, 30));
    let found = history.last_played("sintel").expect("sintel was recorded");
    assert_eq!(found.played_at, 30);
    assert_eq!(found.kind, HistoryKind::Episode);
    assert!(history.last_played("not recorded").is_none());
}

#[test]
fn is_watched_matches_exact_episode_by_normalized_title() {
    let mut history = History::default();
    history.record(episode("Dark", 1, 2, 10));
    history.record(movie("Dark", 20));
    assert!(history.is_watched("DARK", 1, 2));
    assert!(!history.is_watched("Dark", 1, 3));
    assert!(!history.is_watched("Dark", 2, 2));
    assert!(!history.is_watched("Other", 1, 2));
}

#[test]
fn lookup_index_tracks_replacement_ties_and_latest() {
    let mut history = History::default();
    assert!(history.latest().is_none());
    assert!(history.last_played("Sintel").is_none());
    history.record(movie("Sintel", 100));
    history.record(movie("Other", 100));
    assert_eq!(
        history.latest().expect("latest").title,
        "Other",
        "played_at ties go to the entry recorded last"
    );

    assert!(history.record(movie("SINTEL!", 100)));
    assert_eq!(history.entries.len(), 2);
    assert_eq!(
        history.last_played("sintel").expect("sintel").title,
        "SINTEL!"
    );
    assert_eq!(
        history.latest().expect("latest").title,
        "Other",
        "equal-stamp replacement of an earlier entry does not steal latest"
    );

    assert!(history.record(movie("Sintel", 200)));
    assert_eq!(
        history.last_played("SINTEL?").expect("sintel").played_at,
        200
    );
    assert_eq!(history.latest().expect("latest").title, "Sintel");

    assert!(!history.record(movie("Sintel", 150)));
    assert_eq!(
        history.last_played("Sintel").expect("sintel").played_at,
        200
    );
    assert_eq!(history.latest().expect("latest").title, "Sintel");
}

#[test]
fn lookup_index_separates_movie_and_episode_keys_and_matches_watched() {
    let mut history = History::default();
    history.record(movie("Dark", 100));
    history.record(episode("Dark", 1, 2, 300));
    assert_eq!(history.last_played("DARK").expect("dark").played_at, 300);
    assert!(history.is_watched("dark", 1, 2));
    assert!(!history.is_watched("dark", 1, 3));

    assert!(history.record(movie("Dark", 400)));
    assert_eq!(history.entries.len(), 2);
    let latest = history.last_played("Dark").expect("dark");
    assert_eq!(latest.kind, HistoryKind::Movie);
    assert_eq!(latest.played_at, 400);
    assert!(history.is_watched("Dark", 1, 2));

    assert!(!history.record(episode("DARK!", 1, 2, 50)));
    assert!(history.record(episode("Dark", 1, 2, 500)));
    assert_eq!(history.entries.len(), 2);
    assert_eq!(history.last_played("Dark").expect("dark").played_at, 500);
}

#[test]
fn lookup_index_handles_duplicate_loaded_entries_like_before() {
    let mut history = History::from_json_str(
        r#"{"version":1,"entries":[
            {"title":"Sintel","kind":"movie","played_at":100},
            {"title":"SINTEL!","kind":"movie","played_at":100},
            {"title":"Other","kind":"movie","played_at":90}
        ]}"#,
    );
    assert_eq!(history.entries.len(), 3);
    assert_eq!(
        history.last_played("sintel").expect("sintel").title,
        "SINTEL!",
        "duplicate normalized titles tie-break to the later entry"
    );
    assert_eq!(history.latest().expect("latest").title, "SINTEL!");

    assert!(!history.record(movie("sintel", 50)));
    assert!(history.record(movie("Sintel", 100)));
    assert_eq!(history.entries.len(), 3);
    assert_eq!(history.entries[0].title, "Sintel");
    assert_eq!(history.entries[0].play_count, 1);
    assert_eq!(
        history.last_played("sintel").expect("sintel").title,
        "SINTEL!"
    );
    assert_eq!(history.latest().expect("latest").title, "SINTEL!");

    assert!(history.record(movie("Sintel", 150)));
    assert_eq!(
        history.last_played("sintel").expect("sintel").played_at,
        150
    );
    assert_eq!(history.latest().expect("latest").title, "Sintel");
}

#[test]
fn lookups_fall_back_safely_when_entries_mutated_directly() {
    let mut history = History::default();
    history.entries.push(movie("B", 20));
    history.entries.push(movie("A", 10));
    assert_eq!(history.latest().expect("latest").title, "B");
    assert_eq!(history.last_played("a").expect("a").played_at, 10);

    assert!(history.record(movie("A!", 30)));
    assert_eq!(history.entries.len(), 2);
    assert_eq!(history.last_played("A").expect("a").played_at, 30);
    assert_eq!(history.latest().expect("latest").title, "A!");
}

#[test]
fn lookups_normalize_mixed_raw_stem_and_clean_titles() {
    let mut history = History::default();
    history.record(movie("Sintel.2010.1080p", 10));
    assert!(history.last_played("SINTEL!!").is_none());
    assert_eq!(
        history
            .last_played("sintel-2010-1080p")
            .expect("raw-stem normalized match")
            .played_at,
        10
    );

    history.record(movie("Sintel", 20));
    assert_eq!(
        history
            .last_played("sintel!")
            .expect("clean match")
            .played_at,
        20
    );
    assert_eq!(
        history
            .last_played("sintel 2010 1080p")
            .expect("raw-stem match")
            .played_at,
        10
    );
    assert!(!history.record(movie("SINTEL 2010 1080p", 5)));
    assert_eq!(
        history
            .last_played("sintel 2010 1080p")
            .expect("raw-stem match")
            .title,
        "Sintel.2010.1080p"
    );
}
