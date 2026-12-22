use super::*;

#[test]
fn details_open_series_installs_selection_resume_and_loading() {
    let mut state = details_state_fixture(None);
    let media = MediaRef {
        id: "tmdb-tv-1".to_string(),
        title: "Dark".to_string(),
        kind: MediaKind::Series,
        ..MediaRef::default()
    };

    state.open(
        &media,
        std::collections::HashMap::from([(String::new(), 42)]),
    );

    assert_eq!(
        state.selected.as_ref(),
        Some(&media),
        "open installs the opened media as the selection"
    );
    assert_eq!(
        state.selected_resume_positions.get(""),
        Some(&42),
        "open stores the precomputed resume positions"
    );
    assert_eq!(state.local_copy, None, "open clears any stale local copy");
    assert!(
        matches!(state.episodes_state, super::EpisodesState::Loading),
        "open starts the episodes load for a series"
    );
}
#[test]
fn details_open_movie_installs_selection_and_idle() {
    let mut state = details_state_fixture(None);
    let media = MediaRef {
        id: "tmdb-movie-1".to_string(),
        title: "Film".to_string(),
        kind: MediaKind::Movie,
        ..MediaRef::default()
    };

    state.open(
        &media,
        std::collections::HashMap::from([(String::new(), 42)]),
    );

    assert_eq!(
        state.selected.as_ref(),
        Some(&media),
        "open installs the opened movie as the selection"
    );
    assert_eq!(
        state.selected_resume_positions.get(""),
        Some(&42),
        "open stores the precomputed resume positions"
    );
    assert_eq!(state.local_copy, None, "open clears any stale local copy");
    assert!(
        matches!(state.episodes_state, super::EpisodesState::Idle),
        "open leaves episodes idle for a movie"
    );
}
#[test]
fn details_open_serves_resume_positions_without_loading_the_history_file() {
    use crate::services::history_service::{HistoryItem, resume_positions_from_items};
    use crate::services::{ProfileContext, corrupt_backups};

    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = ProfileContext::with_state_root(None, Some(dir.path().to_path_buf()));
    let history_path = ctx.history_path();
    let history_dir = history_path.parent().expect("history parent");
    std::fs::create_dir_all(history_dir).expect("history dir");
    let garbage = b"corrupt history {{{";
    std::fs::write(&history_path, garbage).expect("seed corrupt history");

    let items = vec![HistoryItem {
        title: "Film".to_string(),
        kind: MediaKind::Movie,
        episode_label: None,
        position_secs: Some(42),
        played_at: 100,
        tmdb_id: None,
        genres: Vec::new(),
        duration_secs: Some(600),
        completed: None,
        watched_secs: 0,
        play_count: 1,
    }];
    let resume_positions = resume_positions_from_items(&items, "Film");
    let mut state = details_state_fixture(None);
    let media = MediaRef {
        id: "tmdb-movie-1".to_string(),
        title: "Film".to_string(),
        kind: MediaKind::Movie,
        ..MediaRef::default()
    };

    state.open(&media, resume_positions);

    assert_eq!(
        state.selected_resume_positions.get(""),
        Some(&42),
        "the opened details state serves the precomputed resume map"
    );
    assert_eq!(
        std::fs::read(&history_path).expect("read seeded history"),
        garbage,
        "preparing details must not load (and thus quarantine) the history file"
    );
    assert!(
        corrupt_backups(history_dir, "history.json").is_empty(),
        "no quarantine backup may appear from the details data path"
    );
}
