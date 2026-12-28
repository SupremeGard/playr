use super::*;
use crate::services::MediaRef;
use helpers::history_item;

mod completed_resume;
mod resume;

fn movie(title: &str, played_at: u64, position_secs: Option<u64>) -> history::HistoryEntry {
    history::HistoryEntry::movie(title, played_at).with_position(position_secs)
}

fn episode(
    title: &str,
    season: u32,
    episode: u32,
    played_at: u64,
    position_secs: Option<u64>,
) -> history::HistoryEntry {
    history::HistoryEntry::episode(title, Some(season), Some(episode), played_at)
        .with_position(position_secs)
}

#[test]
fn issue61_history_item_is_completed_from_facts() {
    use super::history_item_is_completed;
    assert!(history_item_is_completed(&history_item(
        "A",
        "movie",
        None,
        Some(10),
        None,
        Some(true)
    )));
    assert!(history_item_is_completed(&history_item(
        "A",
        "movie",
        None,
        Some(100),
        Some(100),
        None
    )));
    assert!(history_item_is_completed(&history_item(
        "A",
        "movie",
        None,
        Some(101),
        Some(100),
        Some(false)
    )));
    assert!(!history_item_is_completed(&history_item(
        "A",
        "movie",
        None,
        Some(50),
        Some(100),
        None
    )));
    assert!(!history_item_is_completed(&history_item(
        "A",
        "movie",
        None,
        Some(100),
        Some(0),
        None
    )));
    assert!(!history_item_is_completed(&history_item(
        "A", "movie", None, None, None, None
    )));
    assert!(!history_item_is_completed(&history_item(
        "A",
        "movie",
        None,
        Some(50),
        None,
        Some(false)
    )));
}

#[test]
fn issue61_completed_watched_keys_only_from_completed_items() {
    use super::completed_watched_keys;
    use crate::services::catalog_service::{watched_key_title, watched_key_tmdb};
    let items = vec![
        history_item(
            "Sintel!",
            "movie",
            Some(" 42 "),
            Some(5400),
            Some(5400),
            None,
        ),
        history_item("Dark", "episode", Some("1399"), None, None, Some(true)),
        history_item("Halfway", "movie", None, Some(50), Some(100), None),
        history_item("Unknown Facts", "movie", None, None, None, None),
    ];
    let keys = completed_watched_keys(&items);
    assert!(keys.contains(&watched_key_title("sintel")));
    assert!(keys.contains(&watched_key_tmdb("movie", "42")));
    assert!(keys.contains(&watched_key_title("Dark")));
    assert!(keys.contains(&watched_key_tmdb("series", "1399")));
    assert!(!keys.contains(&watched_key_title("Halfway")));
    assert!(!keys.contains(&watched_key_title("Unknown Facts")));
    assert_eq!(keys.len(), 4);
}

#[test]
fn issue63_completed_episode_coords_only_from_completed_episode_rows() {
    use super::completed_episode_coords;
    let mut watched_ep = history_item("Dark", "episode", None, None, None, Some(true));
    watched_ep.episode_label = Some("S01E02".to_string());
    let mut unfinished_ep = history_item("Dark", "episode", None, Some(10), Some(100), None);
    unfinished_ep.episode_label = Some("S01E03".to_string());
    let movie = history_item("Dark", "movie", None, None, None, Some(true));
    let items = vec![watched_ep, unfinished_ep, movie];
    let coords = completed_episode_coords(&items);
    assert_eq!(
        coords.get(&playr::backend::normalize("Dark")),
        Some(&std::collections::BTreeSet::from([(1_u32, 2_u32)])),
        "only the completed episode row contributes its coordinate"
    );
    assert_eq!(coords.len(), 1);
}

#[test]
fn hero_match_requires_normalized_title_and_kind() {
    let pool = vec![
        MediaRef {
            title: "Wrong Year".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        },
        MediaRef {
            title: "Anchor Film (2021)".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        },
    ];
    assert!(
        hero_match(
            &history_item("anchor film 2021", "movie", None, None, None, None),
            &pool
        )
        .is_some(),
        "punctuation-only differences must still match"
    );
    let mut series_row = history_item("Anchor Film (2021)", "movie", None, None, None, None);
    series_row.kind = MediaKind::Episode;
    assert!(hero_match(&series_row, &pool).is_none());
    assert!(
        hero_match(
            &history_item("Unrelated", "movie", None, None, None, None),
            &pool
        )
        .is_none()
    );
    assert!(hero_match(&history_item("   ", "movie", None, None, None, None), &pool).is_none());
}

#[test]
fn resumable_position_threshold_is_above_three_seconds() {
    use super::is_resumable_position;
    assert!(!is_resumable_position(0));
    assert!(!is_resumable_position(3));
    assert!(is_resumable_position(4));
}

#[test]
fn progress_fraction_is_only_known_when_both_numbers_are() {
    assert_eq!(progress_fraction(None, Some(600)), None);
    assert_eq!(progress_fraction(Some(300), None), None);
    assert_eq!(progress_fraction(Some(300), Some(0)), None);
    assert_eq!(progress_fraction(Some(300), Some(600)), Some(0.5));
    assert_eq!(progress_fraction(Some(900), Some(600)), Some(1.0));
    assert_eq!(progress_fraction(Some(0), Some(600)), Some(0.0));
}

#[test]
fn is_in_progress_excludes_completed_even_with_a_resume_point() {
    assert!(!is_in_progress(&history_item(
        "Title",
        "movie",
        None,
        Some(60),
        None,
        Some(true)
    )));
    assert!(!is_in_progress(&history_item(
        "Title",
        "episode",
        None,
        Some(60),
        None,
        Some(true)
    )));
}

#[test]
fn is_in_progress_keeps_started_rows_and_unknown_completion() {
    assert!(is_in_progress(&history_item(
        "Title",
        "movie",
        None,
        Some(60),
        None,
        None
    )));
    assert!(is_in_progress(&history_item(
        "Title",
        "movie",
        None,
        Some(60),
        None,
        Some(false)
    )));
    assert!(is_in_progress(&history_item(
        "Title", "episode", None, None, None, None
    )));
    assert!(!is_in_progress(&history_item(
        "Title", "movie", None, None, None, None
    )));
}

#[test]
fn apply_plays_batches_ordered_records_like_sequential_record() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = super::super::super::StateHomeGuard::set(dir.path());
    let alice = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let first = history::HistoryEntry::movie("Sintel", 100)
        .with_position(Some(10))
        .with_subtitle_pref(Some(history::SubtitlePref::Lang("en".to_string())))
        .with_duration_secs(Some(1000))
        .with_completed(Some(false))
        .with_watched_secs(100);
    let second = history::HistoryEntry::movie("SINTEL!", 200)
        .with_position(Some(900))
        .with_subtitle_pref(Some(history::SubtitlePref::Lang("fr".to_string())))
        .with_duration_secs(None)
        .with_completed(Some(true))
        .with_watched_secs(50);
    let stale = history::HistoryEntry::movie("Sintel", 150).with_position(Some(1));

    apply_plays(&alice, &[first, second, stale]).expect("apply batch");

    let loaded = history::load(&alice.history_path());
    assert_eq!(loaded.entries.len(), 1);
    let entry = &loaded.entries[0];
    assert_eq!(entry.title, "SINTEL!");
    assert_eq!(entry.played_at, 200);
    assert_eq!(entry.position_secs, Some(900));
    assert_eq!(
        entry.subtitle_pref,
        Some(history::SubtitlePref::Lang("fr".to_string()))
    );
    assert_eq!(entry.play_count, 2, "two accepted plays counted");
    assert_eq!(entry.watched_secs, 150, "accepted watched seconds sum");
    assert_eq!(entry.duration_secs, Some(1000), "known duration kept");
    assert_eq!(entry.completed, Some(true), "latest known completion wins");
    assert_eq!(
        history::History::from_json_value(&loaded.to_json_value()),
        loaded,
        "batch output stays schema-compatible version 1"
    );
}

#[test]
fn apply_plays_skips_rewrite_when_nothing_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = super::super::super::StateHomeGuard::set(dir.path());
    let alice = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let path = alice.history_path();
    let mut seeded = history::History::default();
    seeded.record(history::HistoryEntry::movie("Sintel", u64::MAX));
    history::save(&path, &seeded).expect("seed history");
    let before = std::fs::read(&path).expect("read before");
    #[cfg(unix)]
    let inode_before = {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(&path).expect("metadata").ino()
    };

    apply_plays(&alice, &[history::HistoryEntry::movie("Sintel", 10)])
        .expect("stale batch is a no-op");

    assert_eq!(std::fs::read(&path).expect("read after"), before);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        assert_eq!(
            std::fs::metadata(&path).expect("metadata").ino(),
            inode_before,
            "unchanged history must not be rewritten"
        );
    }
}

#[test]
fn apply_plays_quarantines_corrupt_history_before_write() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = super::super::super::StateHomeGuard::set(dir.path());
    let alice = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let path = alice.history_path();
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    let garbage: &[u8] = b"\xff\xfe not json {";
    std::fs::write(&path, garbage).expect("write corrupt history");

    apply_plays(&alice, &[history::HistoryEntry::movie("Sintel", 10)]).expect("apply");

    let backups =
        super::super::super::corrupt_backups(path.parent().expect("parent"), "history.json");
    assert_eq!(backups.len(), 1, "corrupt original preserved once");
    assert_eq!(std::fs::read(&backups[0]).expect("backup bytes"), garbage);
    let loaded = history::load(&path);
    assert_eq!(loaded.entries.len(), 1);
    assert_eq!(loaded.entries[0].title, "Sintel");
}

#[cfg(unix)]
#[test]
fn apply_plays_refuses_symlinked_profile_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside");
    let _state_home = super::super::super::StateHomeGuard::set(dir.path());
    let profiles = dir.path().join("playr").join("profiles");
    std::fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("symlink");
    let alice = ProfileContext::from_validated_slug(Some("alice".to_string()));

    apply_plays(&alice, &[history::HistoryEntry::movie("Sintel", 10)])
        .expect("blocked containment is a no-op");

    assert!(
        !outside.path().join("history.json").exists(),
        "nothing may be written through the symlinked profile dir"
    );
}

#[test]
fn ctx_record_and_list_round_trip_named_profile_under_temp_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = super::super::super::StateHomeGuard::set(dir.path());
    let alice = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let default_ctx = ProfileContext::from_validated_slug(None);

    record_play_with_facts(
        &alice,
        &PlayMetadata {
            title: "Sintel",
            episode_label: None,
            position_secs: 436,
            tmdb_id: None,
            genres: &[],
            subtitle_pref: None,
            facts: PlayFacts::default(),
        },
    );
    assert!(
        dir.path()
            .join("playr")
            .join("profiles")
            .join("alice")
            .join("history.json")
            .exists(),
        "named-profile history file written under the temp state home"
    );

    let alice_items = list_recent(&alice);
    assert_eq!(alice_items.len(), 1, "one history row: {alice_items:?}");
    assert_eq!(alice_items[0].title, "Sintel");
    assert_eq!(
        resume_position_secs(&alice, "Sintel", None),
        Some(436),
        "named ctx resumes its own row"
    );
    assert!(
        list_recent(&default_ctx).is_empty(),
        "default ctx must not see the named profile's row"
    );
    assert_eq!(
        resume_position_secs(&default_ctx, "Sintel", None),
        None,
        "default ctx must not resume the named profile's row"
    );
}

#[test]
fn played_entry_with_pref_carries_pref_and_derived_coords() {
    use crate::services::history_service::{PlayFacts, PlayMetadata, play_entry_with_facts};
    use playr::backend::history::{HistoryKind, SubtitlePref};
    let entry = play_entry_with_facts(&PlayMetadata {
        title: "Dark",
        episode_label: Some("S01E02"),
        position_secs: 1200,
        tmdb_id: Some("1399"),
        genres: &["Drama".to_string()],
        subtitle_pref: Some(SubtitlePref::Lang("en".to_string())),
        facts: PlayFacts::default(),
    });
    assert_eq!(entry.kind, HistoryKind::Episode);
    assert_eq!((entry.season, entry.episode), (Some(1), Some(2)));
    assert_eq!(entry.position_secs, Some(1200));
    assert_eq!(entry.tmdb_id.as_deref(), Some("1399"));
    assert_eq!(entry.genres, ["Drama"]);
    assert_eq!(
        entry.subtitle_pref,
        Some(SubtitlePref::Lang("en".to_string()))
    );
    let off = play_entry_with_facts(&PlayMetadata {
        title: "Sintel",
        episode_label: None,
        position_secs: 42,
        tmdb_id: None,
        genres: &[],
        subtitle_pref: Some(SubtitlePref::None),
        facts: PlayFacts::default(),
    });
    assert_eq!(off.kind, HistoryKind::Movie);
    assert_eq!(off.subtitle_pref, Some(SubtitlePref::None));
    let plain = play_entry_with_facts(&PlayMetadata {
        title: "Sintel",
        episode_label: None,
        position_secs: 42,
        tmdb_id: None,
        genres: &[],
        subtitle_pref: None,
        facts: PlayFacts::default(),
    });
    assert_eq!(plain.subtitle_pref, None);
}

#[cfg(test)]
mod helpers {
    use super::*;

    pub(super) fn history_item(
        title: &str,
        legacy_kind: &str,
        tmdb_id: Option<&str>,
        position_secs: Option<u64>,
        duration_secs: Option<u64>,
        completed: Option<bool>,
    ) -> HistoryItem {
        HistoryItem {
            title: title.to_string(),
            kind: MediaKind::from_legacy_label(legacy_kind).unwrap_or(MediaKind::Generic),
            episode_label: None,
            position_secs,
            played_at: 0,
            tmdb_id: tmdb_id.map(ToString::to_string),
            genres: Vec::new(),
            duration_secs,
            completed,
            watched_secs: 0,
            play_count: 0,
        }
    }
}
