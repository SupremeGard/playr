use super::*;

fn catalog_hit(title: &str, season: Option<u32>, episode: Option<u32>) -> Hit {
    Hit {
        title: title.to_string(),
        year: None,
        downloads: 0,
        seeds: 0,
        quality: None,
        season,
        episode,
        episode_end: None,
        is_pack: false,
        source_name: None,
        source: crate::search::HitSource::Archive {
            identifier: "test".to_string(),
        },
    }
}

#[test]
fn remembered_play_uses_latest_entry_for_both_position_and_pref() {
    let mut history = History::default();
    history.record(
        HistoryEntry::movie("Sintel", 100)
            .with_position(Some(42))
            .with_subtitle_pref(Some(SubtitlePref::Lang("en".to_string()))),
    );
    history.record(
        HistoryEntry::movie("Other", 999)
            .with_position(Some(90))
            .with_subtitle_pref(Some(SubtitlePref::None)),
    );
    assert_eq!(
        remembered_play(&history, "sintel"),
        (Some(42), Some(SubtitlePref::Lang("en".to_string())))
    );
    assert_eq!(remembered_play(&history, "Unknown"), (None, None));

    let mut zero = History::default();
    zero.record(
        HistoryEntry::movie("Zero", 10)
            .with_position(Some(0))
            .with_subtitle_pref(Some(SubtitlePref::None)),
    );
    assert_eq!(
        remembered_play(&zero, "Zero"),
        (None, Some(SubtitlePref::None))
    );
}

#[test]
fn record_play_reloads_under_lock_and_merges_external_writes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state_root = dir.path();
    let history_dir = state_root.join("playr");
    std::fs::create_dir_all(&history_dir).expect("state dir");
    let path = history_dir.join("history.json");
    let mut original = History::default();
    original.record(HistoryEntry::movie("Sintel", 10));
    crate::history::save(&path, &original).expect("seed history");

    let mut history =
        PlayHistory::load_with_state_root(path.clone(), Some(state_root.to_path_buf()));
    let mut external = crate::history::load(&path);
    external.record(HistoryEntry::movie("External Film", 20));
    crate::history::save(&path, &external).expect("external write after load");

    history.record_play(
        &catalog_hit("New Film", None, None),
        Some(77),
        Some(SubtitlePref::Lang("fr".to_string())),
    );

    let saved = crate::history::load(&path);
    assert_eq!(
        saved.entries.len(),
        3,
        "external write survived and new entry merged: {:?}",
        saved.entries
    );
    assert!(saved.entries.iter().any(|entry| entry.title == "Sintel"));
    assert!(
        saved
            .entries
            .iter()
            .any(|entry| entry.title == "External Film")
    );
    let new_entry = saved
        .entries
        .iter()
        .find(|entry| entry.title == "New Film")
        .expect("new entry saved");
    assert_eq!(new_entry.position_secs, Some(77));
    assert_eq!(
        new_entry.subtitle_pref,
        Some(SubtitlePref::Lang("fr".to_string()))
    );
    assert_eq!(new_entry.play_count, 1);

    let mut names: Vec<_> = std::fs::read_dir(&history_dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name())
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec![
            std::ffi::OsString::from("history.json"),
            std::ffi::OsString::from("playr-state.lock"),
        ]
    );
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(history_dir.join("playr-state.lock"))
        .expect("open lock file");
    lock.try_lock()
        .expect("record_play releases the state lock before returning");
}

#[test]
fn record_play_skips_rewrite_when_entry_is_stale() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state_root = dir.path();
    let history_dir = state_root.join("playr");
    std::fs::create_dir_all(&history_dir).expect("state dir");
    let path = history_dir.join("history.json");
    let mut seeded = History::default();
    seeded.record(HistoryEntry::movie("Sintel", u64::MAX).with_position(Some(5)));
    crate::history::save(&path, &seeded).expect("seed history");
    let before = std::fs::read(&path).expect("read before");
    #[cfg(unix)]
    let inode_before = {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(&path).expect("metadata").ino()
    };

    let mut history =
        PlayHistory::load_with_state_root(path.clone(), Some(state_root.to_path_buf()));
    history.record_play(&catalog_hit("Sintel", None, None), Some(99), None);

    assert_eq!(std::fs::read(&path).expect("read after"), before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(
            std::fs::metadata(&path).expect("metadata").ino(),
            inode_before,
            "stale record must not rewrite the whole history file"
        );
    }
    assert_eq!(history.remembered("Sintel").0, Some(5));
    let lock_file = history_dir.join("playr-state.lock");
    assert!(lock_file.is_file(), "lock file remains after drop");
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(lock_file)
        .expect("open lock file");
    lock.try_lock()
        .expect("record_play releases the state lock before returning");
}

#[test]
fn record_play_skips_save_when_state_lock_is_busy() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state_root = dir.path();
    let history_dir = state_root.join("playr");
    std::fs::create_dir_all(&history_dir).expect("state dir");
    let path = history_dir.join("history.json");
    let mut seeded = History::default();
    seeded.record(HistoryEntry::movie("Sintel", 10));
    crate::history::save(&path, &seeded).expect("seed history");
    let before = std::fs::read(&path).expect("read before");
    let lock_path = history_dir.join("playr-state.lock");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .expect("open lock file");
    held.try_lock().expect("hold raw OS lock");

    let mut history =
        PlayHistory::load_with_state_root(path.clone(), Some(state_root.to_path_buf()));
    history.record_play(&catalog_hit("New Film", None, None), Some(50), None);

    assert_eq!(
        std::fs::read(&path).expect("read after"),
        before,
        "busy state lock skips the save"
    );
    assert_eq!(
        history.remembered("New Film"),
        (None, None),
        "lock failure leaves in-memory history unchanged"
    );

    held.unlock().expect("release raw OS lock");
    drop(held);
    history.record_play(&catalog_hit("New Film", None, None), Some(50), None);
    let saved = crate::history::load(&path);
    assert!(
        saved.entries.iter().any(|entry| entry.title == "New Film"),
        "record succeeds once the lock is released: {:?}",
        saved.entries
    );
    assert_eq!(history.remembered("New Film").0, Some(50));
}

#[test]
fn verified_next_from_list_returns_the_listed_next_episode() {
    use crate::tvmaze::EpisodeInfo;

    fn ep(season: u32, episode: u32) -> EpisodeInfo {
        EpisodeInfo {
            season,
            episode,
            name: None,
            image: None,
            runtime: None,
            airdate: None,
        }
    }

    let episodes = vec![ep(1, 1), ep(1, 3), ep(2, 1)];
    assert_eq!(
        verified_next_from_list("Dark", 1, 1, &episodes).expect("verified next"),
        (1, 3)
    );
    assert_eq!(
        verified_next_from_list("Dark", 1, 3, &episodes).expect("verified rollover"),
        (2, 1)
    );
}

#[test]
fn verified_next_from_list_empty_list_is_no_verified_next_episode() {
    let error = verified_next_from_list("Dark", 1, 2, &[])
        .expect_err("empty list has no verified next episode");
    assert_eq!(
        error.to_string(),
        "no verified next episode for \"Dark\" after S01E02\n  \
         TVMaze did not provide a verified episode list for this series; \
         playr does not guess episode numbers"
    );
    assert_eq!(
        error.exit_code(),
        std::process::ExitCode::from(crate::EXIT_UNSUPPORTED)
    );
    assert!(!error.is_usage());
}

#[test]
fn verified_next_from_list_at_the_last_episode_is_series_finished() {
    use crate::tvmaze::EpisodeInfo;

    let episodes = vec![EpisodeInfo {
        season: 1,
        episode: 1,
        name: None,
        image: None,
        runtime: None,
        airdate: None,
    }];
    let error = verified_next_from_list("Dark", 1, 1, &episodes)
        .expect_err("no listed episode after the last one");
    assert_eq!(
        error.to_string(),
        "no next episode after \"Dark\" S01E01 (the series has ended)"
    );
    assert_eq!(
        error.exit_code(),
        std::process::ExitCode::from(crate::EXIT_UNSUPPORTED)
    );
}

#[test]
fn last_watched_from_history_picks_the_latest_series_episode() {
    use crate::history::{History, HistoryEntry};

    let mut history = History::default();
    history.record(HistoryEntry::movie("Sintel", 100));
    history.record(HistoryEntry::episode(
        "Breaking Bad S01E02 1080p",
        Some(1),
        Some(2),
        200,
    ));
    history.record(HistoryEntry::episode(
        "Breaking Bad S01E03 720p",
        Some(1),
        Some(3),
        300,
    ));
    history.record(HistoryEntry::episode(
        "Older Show S02E09",
        Some(2),
        Some(9),
        50,
    ));

    assert_eq!(
        last_watched_from_history(&history),
        Some(("Breaking Bad".to_string(), 1, 3))
    );

    let mut movies_only = History::default();
    movies_only.record(HistoryEntry::movie("Sintel", 100));
    assert_eq!(last_watched_from_history(&movies_only), None);
    assert_eq!(last_watched_from_history(&History::default()), None);
}

#[test]
fn latest_from_history_picks_the_most_recent_any_kind() {
    use crate::history::{History, HistoryEntry};

    let mut history = History::default();
    assert_eq!(latest_from_history(&history), None);
    history.record(HistoryEntry::episode(
        "Breaking Bad S01E02 1080p",
        Some(1),
        Some(2),
        200,
    ));
    history.record(HistoryEntry::movie("Sintel", 100));
    assert_eq!(
        latest_from_history(&history),
        Some(("Breaking Bad".to_string(), Some(1), Some(2)))
    );
    history.record(HistoryEntry::movie("Sintel (2010)", 300));
    assert_eq!(
        latest_from_history(&history),
        Some(("Sintel".to_string(), None, None))
    );
}
