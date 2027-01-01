use std::fs;
use std::path::{Path, PathBuf};

use proptest::prelude::*;

use serde_json::Value;

use super::tests_support::{episode, movie};
use super::*;
#[cfg(unix)]
use crate::error::Error;

#[test]
fn save_then_load_roundtrips_through_a_tempdir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("playr").join("history.json");
    let mut history = History::default();
    history.record(movie("Sintel", 10));
    history.record(episode("Dark", 1, 2, 20));

    save(&path, &history).expect("save succeeds");
    assert_eq!(load(&path), history);

    let leftovers: Vec<_> = fs::read_dir(path.parent().expect("parent"))
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(leftovers, vec![std::ffi::OsString::from("history.json")]);
}

#[test]
fn load_of_missing_or_corrupt_file_is_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("history.json");
    assert_eq!(load(&missing), History::default());

    let corrupt = dir.path().join("corrupt.json");
    fs::write(&corrupt, "{not json").expect("write corrupt file");
    assert_eq!(load(&corrupt), History::default());
}

fn corrupt_backups(dir: &Path, file_name: &str) -> Vec<PathBuf> {
    let prefix = format!("{file_name}.corrupt-");
    let mut backups: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with(&prefix)
                        && std::path::Path::new(name)
                            .extension()
                            .is_some_and(|ext| ext == "bak")
                })
        })
        .collect();
    backups.sort();
    backups
}

#[test]
fn load_quarantines_garbage_file_once_and_returns_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("history.json");
    let garbage: &[u8] = b"\xff\xfe\x00 not json {";
    fs::write(&path, garbage).expect("write garbage file");

    assert_eq!(load(&path), History::default());
    assert!(!path.exists(), "corrupt original must be moved aside");

    let backups = corrupt_backups(dir.path(), "history.json");
    assert_eq!(backups.len(), 1, "exactly one quarantine backup");
    assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);

    assert_eq!(load(&path), History::default());
    assert_eq!(corrupt_backups(dir.path(), "history.json").len(), 1);
}

#[test]
fn quarantine_corrupt_never_clobbers_an_existing_backup() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("history.json");
    let garbage: &[u8] = b"corrupt history bytes";
    fs::write(&path, garbage).expect("write corrupt file");

    let secs = HistoryEntry::now_secs_saturating();
    let preexisting = dir.path().join(format!("history.json.corrupt-{secs}.bak"));
    fs::write(&preexisting, b"earlier backup").expect("write earlier backup");

    assert!(quarantine_corrupt(&path));
    assert!(!path.exists());
    assert_eq!(
        fs::read(&preexisting).expect("read earlier backup"),
        b"earlier backup"
    );
    let mut contents: Vec<Vec<u8>> = corrupt_backups(dir.path(), "history.json")
        .iter()
        .map(|backup| fs::read(backup).expect("read backup"))
        .collect();
    contents.sort();
    assert_eq!(
        contents,
        vec![
            b"corrupt history bytes".to_vec(),
            b"earlier backup".to_vec()
        ]
    );

    assert!(!quarantine_corrupt(&path));
}

#[test]
fn load_quarantines_unsupported_version_and_bad_shapes() {
    let cases = [
        "{\"version\": 99, \"entries\": [{\"title\": \"Sintel\", \"kind\": \"movie\", \"played_at\": 1}]}",
        "[]",
        "{\"version\": 1}",
        "{\"version\": 1, \"entries\": {}}",
    ];
    for text in cases {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.json");
        fs::write(&path, text).expect("write bad-shape file");

        assert_eq!(load(&path), History::default(), "input: {text}");
        assert!(!path.exists(), "bad-shape original quarantined: {text}");
        let backups = corrupt_backups(dir.path(), "history.json");
        assert_eq!(backups.len(), 1, "input: {text}");
        assert_eq!(
            fs::read_to_string(&backups[0]).expect("read backup"),
            text,
            "input: {text}"
        );
    }
}

#[test]
fn load_of_missing_file_does_not_quarantine_anything() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("history.json");
    assert_eq!(load(&path), History::default());
    assert_eq!(
        corrupt_backups(dir.path(), "history.json"),
        [] as [std::path::PathBuf; 0]
    );
    assert_eq!(
        fs::read_dir(dir.path()).expect("read dir").count(),
        0,
        "missing-file load must not create files"
    );
}

#[test]
fn load_of_valid_file_with_one_bad_entry_does_not_quarantine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("history.json");
    let text = r#"{"version":1,"entries":[
        {"title":"Sintel","kind":"movie","played_at":10},
        {"title":"Broken","kind":"special","played_at":20}
    ]}"#;
    fs::write(&path, text).expect("write history file");

    let loaded = load(&path);
    assert_eq!(loaded.entries, vec![movie("Sintel", 10)]);
    assert!(path.exists(), "partially valid file stays in place");
    assert_eq!(
        corrupt_backups(dir.path(), "history.json"),
        [] as [std::path::PathBuf; 0]
    );
}

#[test]
fn save_replaces_an_existing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("history.json");
    let mut history = History::default();
    history.record(movie("Sintel", 10));
    save(&path, &history).expect("first save");

    history.record(movie("Sintel", 20));
    save(&path, &history).expect("second save");
    assert_eq!(load(&path), history);
}

#[cfg(unix)]
#[test]
fn save_does_not_follow_symlink_at_old_predictable_temp_name() {
    let dir = tempfile::tempdir().expect("tempdir");
    let victim = dir.path().join("victim.txt");
    fs::write(&victim, "victim").expect("write victim");
    let path = dir.path().join("history.json");
    let old_temp = path.with_file_name(format!("history.json.{}.tmp", std::process::id()));
    std::os::unix::fs::symlink(&victim, &old_temp).expect("plant temp symlink");

    let mut history = History::default();
    history.record(movie("Sintel", 10));
    save(&path, &history).expect("save succeeds");

    assert_eq!(
        fs::read_to_string(&victim).expect("read victim"),
        "victim",
        "pre-planted temp symlink must not be followed"
    );
    assert_eq!(load(&path), history);
}

#[cfg(unix)]
#[test]
fn save_refuses_a_symlinked_profile_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("tempdir");
    let profiles = dir.path().join("profiles");
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(outside.path(), profiles.join("alice"))
        .expect("plant profile symlink");
    let path = profiles.join("alice").join("history.json");

    let mut history = History::default();
    history.record(movie("Sintel", 10));
    let error = save(&path, &history).expect_err("symlinked profile dir must be refused");
    assert!(
        matches!(error, Error::Io(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied),
        "unexpected error: {error:?}"
    );
    assert!(
        !outside.path().join("history.json").exists(),
        "nothing may be written through the symlink"
    );
}

#[test]
fn now_stamps_real_time() {
    let before = HistoryEntry::now_secs_saturating();
    let entry = HistoryEntry::now("Sintel", HistoryKind::Movie, None, None);
    let after = HistoryEntry::now_secs_saturating();
    assert_eq!(entry.kind, HistoryKind::Movie);
    assert!((before..=after).contains(&entry.played_at));
}

fn subtitle_pref_strategy() -> impl Strategy<Value = Option<SubtitlePref>> {
    prop_oneof![
        Just(None),
        Just(Some(SubtitlePref::None)),
        prop::sample::select(vec!["en", "fr", "de", "pt-br", "en-us", "eng"])
            .prop_map(|tag| Some(SubtitlePref::Lang(tag.to_string()))),
        "[a-z]{1,8}"
            .prop_filter("tag is not the reserved none sentinel", |tag| tag != "none")
            .prop_map(|tag| Some(SubtitlePref::Lang(tag))),
    ]
}

fn entry_strategy() -> impl Strategy<Value = HistoryEntry> {
    (
        ".*",
        any::<bool>(),
        prop::option::of(any::<u32>()),
        prop::option::of(any::<u32>()),
        any::<u64>(),
        prop::option::of(any::<u64>()),
        subtitle_pref_strategy(),
        prop::option::of(".*"),
        prop::collection::vec(".*", 0..4),
        (
            prop::option::of(any::<u64>()),
            prop::option::of(any::<bool>()),
            any::<u64>(),
            any::<u32>(),
        ),
    )
        .prop_map(
            |(
                title,
                is_episode,
                season,
                episode,
                played_at,
                position_secs,
                subtitle_pref,
                tmdb_id,
                genres,
                (duration_secs, completed, watched_secs, play_count),
            )| HistoryEntry {
                title,
                kind: if is_episode {
                    HistoryKind::Episode
                } else {
                    HistoryKind::Movie
                },
                season,
                episode,
                played_at,
                position_secs,
                subtitle_pref,
                tmdb_id,
                genres,
                duration_secs,
                completed,
                watched_secs,
                play_count,
            },
        )
}

proptest::proptest! {
    #[test]
    fn arbitrary_text_never_panics_from_json_str(text in ".*") {
        let _ = History::from_json_str(&text);
    }

    #[test]
    fn arbitrary_value_never_panics_from_json_value(
        text in ".*",
    ) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let _ = History::from_json_value(&value);
        }
    }

    #[test]
    fn json_roundtrip_preserves_entries(entries in prop::collection::vec(entry_strategy(), 0..16)) {
        let history = History::from_entries(entries);
        prop_assert_eq!(History::from_json_value(&history.to_json_value()), history.clone());
        prop_assert_eq!(History::from_json_str(&history.to_json_str()), history);
    }

    #[test]
    fn recording_the_same_entry_twice_keeps_one(
        entry in entry_strategy(),
    ) {
        let mut history = History::default();
        history.record(entry.clone());
        history.record(entry.clone());
        let contribution = entry.play_count.max(1);
        let mut expected = entry.clone();
        expected.play_count = contribution.saturating_add(contribution);
        expected.watched_secs = entry.watched_secs.saturating_add(entry.watched_secs);
        prop_assert_eq!(history.entries, vec![expected]);
    }

    #[test]
    fn is_watched_agrees_with_recorded_episodes(
        title in ".{1,20}",
        season in any::<u32>(),
        episode in any::<u32>(),
        played_at in any::<u64>(),
    ) {
        let mut history = History::default();
        history.record(HistoryEntry::episode(title.clone(), Some(season), Some(episode), played_at));
        prop_assert!(history.is_watched(&title, season, episode));
    }
}

#[cfg(unix)]
#[test]
fn load_refuses_symlinked_profile_dir_without_reading_or_quarantining() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside tempdir");
    let profiles = dir.path().join("profiles");
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(outside.path(), profiles.join("alice"))
        .expect("plant profile symlink");
    let outside_history = outside.path().join("history.json");
    fs::write(
        &outside_history,
        r#"{"version":1,"entries":[{"title":"Outside","kind":"movie","played_at":10}]}"#,
    )
    .expect("write outside history");
    let path = profiles.join("alice").join("history.json");

    assert_eq!(load(&path), History::default());
    assert!(outside_history.exists(), "outside history stays untouched");
    assert!(
        !quarantine_corrupt(&path),
        "quarantine must refuse a symlinked profile dir"
    );
    assert_eq!(
        fs::read_dir(outside.path()).expect("outside dir").count(),
        1,
        "no backup created outside the profile"
    );
}

#[cfg(unix)]
#[test]
fn load_refuses_symlinked_history_file_without_reading_or_quarantining() {
    let dir = tempfile::tempdir().expect("tempdir");
    let victim = dir.path().join("victim.json");
    fs::write(
        &victim,
        r#"{"version":1,"entries":[{"title":"Victim","kind":"movie","played_at":10}]}"#,
    )
    .expect("write victim");
    let path = dir.path().join("history.json");
    std::os::unix::fs::symlink(&victim, &path).expect("plant file symlink");

    assert_eq!(load(&path), History::default());
    assert!(victim.exists(), "victim stays untouched");
    assert!(
        path.symlink_metadata()
            .expect("link metadata")
            .file_type()
            .is_symlink(),
        "symlink stays in place"
    );
    assert!(
        !quarantine_corrupt(&path),
        "quarantine must refuse a symlinked history file"
    );
}
