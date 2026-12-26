use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::error::Error;

const SECRET: &str = "super-secret-tmdb-key-value";
const OPENSUBTITLES_SECRET: &str = "super-secret-opensubtitles-key-value";
const PROFILE_SECRET: &str = "profile-extra-secret-value";
const FAKE_PHC: &str = "$argon2id$v=19$m=19456,t=2,p=1$FAKESALTFAKE$FAKEHASHFAKE";

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).expect("write state file");
    path
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).expect("read state file")
}

fn read_json(dir: &Path, name: &str) -> Value {
    serde_json::from_str(&read(dir, name)).expect("state file is JSON")
}

fn seed_state(dir: &Path) -> Value {
    write(
        dir,
        HISTORY_FILE,
        r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100},{"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":200}]}"#,
    );
    write(
        dir,
        WATCHLIST_FILE,
        r#"[{"id":"a","title":"Sintel","kind_label":"movie"},{"id":"b","title":"Dark","kind_label":"series"}]"#,
    );
    let settings = json!({
        "theme": "dark",
        "tmdb_api_key": SECRET,
        "opensubtitles_api_key": OPENSUBTITLES_SECRET,
    });
    write(dir, SETTINGS_FILE, &settings.to_string());
    write(dir, SEARCH_RECENTS_FILE, r#"["sintel","dark"]"#);
    write(
        dir,
        COLLECTIONS_FILE,
        r#"[{"id":"c1","name":"Faves","member_ids":["a"]},{"id":"c2","name":"Later","member_ids":[]}]"#,
    );
    write(
        dir,
        RATINGS_FILE,
        r#"[{"id":"a","title":"Sintel","kind_label":"movie","value":"like"}]"#,
    );
    write(dir, COMMAND_RECENTS_FILE, r#"["go-home","open-search"]"#);
    write(
        dir,
        PROFILE_FILE,
        &json!({
            "display_name": "Alice",
            "avatar": "orbit",
            "created_at": 1,
            "pin_phc": FAKE_PHC,
        })
        .to_string(),
    );
    settings
}

#[cfg(unix)]
#[test]
fn export_does_not_follow_symlink_at_the_old_predictable_temp_name() {
    let src = tempfile::tempdir().expect("tempdir");
    let dst = tempfile::tempdir().expect("tempdir");
    seed_state(src.path());
    let victim = write(dst.path(), "victim.txt", "untouched");
    let destination = dst.path().join("backup.json");
    let old_temp = dst
        .path()
        .join(format!("backup.json.{}.tmp", std::process::id()));
    std::os::unix::fs::symlink(&victim, &old_temp).expect("plant symlink");
    export_backup(src.path(), &destination).expect("export succeeds");
    assert_eq!(
        fs::read_to_string(&victim).expect("read victim"),
        "untouched",
        "export must not write through the planted symlink"
    );
    assert!(destination.exists(), "backup landed at the destination");
}

#[test]
fn export_sanitizes_settings_and_import_roundtrips() {
    let src = tempfile::tempdir().expect("tempdir");
    let dst = tempfile::tempdir().expect("tempdir");
    let settings_before = seed_state(src.path());

    let backup_path = src.path().join("nested").join("backup.json");
    let summary = export_backup(src.path(), &backup_path).expect("export");
    assert_eq!(summary.history_entries, Some(2));
    assert_eq!(summary.watchlist_items, Some(2));
    assert_eq!(summary.settings_fields, Some(1));
    assert_eq!(summary.search_recents, Some(2));
    assert_eq!(summary.collections, Some(2));
    assert_eq!(summary.ratings, Some(1));
    assert_eq!(summary.command_recents, Some(2));
    assert_eq!(summary.profile_fields, Some(3));

    let exported = fs::read_to_string(&backup_path).expect("read backup");
    assert!(!exported.contains(SECRET), "secret leaked: {exported}");
    assert!(!exported.contains("tmdb_api_key"), "{exported}");
    assert!(
        !exported.contains(OPENSUBTITLES_SECRET),
        "OpenSubtitles secret leaked: {exported}"
    );
    assert!(!exported.contains("opensubtitles_api_key"), "{exported}");
    assert!(!exported.contains(FAKE_PHC), "PIN hash leaked: {exported}");
    assert!(!exported.contains("pin_phc"), "{exported}");
    let envelope: Value = serde_json::from_str(&exported).expect("envelope parses");
    assert_eq!(envelope["app"], json!("playr"));
    assert_eq!(envelope["version"], json!(2));
    assert!(envelope["created_at"].as_u64().is_some(), "{envelope}");
    assert_eq!(
        envelope["profile"],
        json!({"display_name": "Alice", "avatar": "orbit", "created_at": 1})
    );

    let summary =
        import_backup(dst.path(), &backup_path, ImportMode::RefuseExisting).expect("import");
    assert_eq!(summary.history_entries, Some(2));
    assert_eq!(summary.watchlist_items, Some(2));
    assert_eq!(summary.settings_fields, Some(1));
    assert_eq!(summary.search_recents, Some(2));
    assert_eq!(summary.collections, Some(2));
    assert_eq!(summary.ratings, Some(1));
    assert_eq!(summary.command_recents, Some(2));
    assert_eq!(summary.profile_fields, Some(3));

    assert_eq!(
        read_json(dst.path(), HISTORY_FILE),
        read_json(src.path(), HISTORY_FILE)
    );
    assert_eq!(
        read_json(dst.path(), WATCHLIST_FILE),
        read_json(src.path(), WATCHLIST_FILE)
    );
    assert_eq!(
        read_json(dst.path(), SEARCH_RECENTS_FILE),
        read_json(src.path(), SEARCH_RECENTS_FILE)
    );
    assert_eq!(
        read_json(dst.path(), COLLECTIONS_FILE),
        read_json(src.path(), COLLECTIONS_FILE)
    );
    assert_eq!(
        read_json(dst.path(), RATINGS_FILE),
        read_json(src.path(), RATINGS_FILE)
    );
    assert_eq!(
        read_json(dst.path(), COMMAND_RECENTS_FILE),
        read_json(src.path(), COMMAND_RECENTS_FILE)
    );
    let mut expected_settings = settings_before;
    expected_settings
        .as_object_mut()
        .expect("settings object")
        .remove("tmdb_api_key");
    expected_settings
        .as_object_mut()
        .expect("settings object")
        .remove("opensubtitles_api_key");
    assert_eq!(read_json(dst.path(), SETTINGS_FILE), expected_settings);
    assert_eq!(
        read_json(dst.path(), PROFILE_FILE),
        json!({"display_name": "Alice", "avatar": "orbit", "created_at": 1})
    );
    assert!(!read(dst.path(), PROFILE_FILE).contains("pin_phc"));
}

#[test]
fn playback_facts_ride_along_inside_history_entries() {
    let src = tempfile::tempdir().expect("tempdir");
    let dst = tempfile::tempdir().expect("tempdir");
    write(
        src.path(),
        HISTORY_FILE,
        r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100,"duration_secs":5400,"completed":true,"watched_secs":5300,"play_count":3}]}"#,
    );
    write(
        src.path(),
        SETTINGS_FILE,
        &json!({ "theme": "dark", "tmdb_api_key": SECRET }).to_string(),
    );
    let backup_path = src.path().join("backup.json");
    export_backup(src.path(), &backup_path).expect("export");
    let exported = fs::read_to_string(&backup_path).expect("read backup");
    assert!(!exported.contains(SECRET), "secret leaked: {exported}");
    assert!(exported.contains("\"duration_secs\": 5400"), "{exported}");
    assert!(exported.contains("\"play_count\": 3"), "{exported}");

    import_backup(dst.path(), &backup_path, ImportMode::RefuseExisting).expect("import");
    assert_eq!(
        read_json(dst.path(), HISTORY_FILE),
        read_json(src.path(), HISTORY_FILE)
    );
    let entry = &read_json(dst.path(), HISTORY_FILE)["entries"][0];
    assert_eq!(entry["completed"], json!(true));
    assert_eq!(entry["watched_secs"], json!(5300));
}

#[test]
fn exported_bytes_contain_no_tmdb_key_value() {
    let src = tempfile::tempdir().expect("tempdir");
    write(
        src.path(),
        SETTINGS_FILE,
        &json!({
            "tmdb_api_key": SECRET,
            "opensubtitles_api_key": OPENSUBTITLES_SECRET,
            "volume": 5,
        })
        .to_string(),
    );
    let dest = src.path().join("backup.json");
    export_backup(src.path(), &dest).expect("export");
    let exported = fs::read_to_string(&dest).expect("read backup");
    assert!(!exported.contains(SECRET));
    assert!(!exported.contains("tmdb_api_key"));
    assert!(!exported.contains(OPENSUBTITLES_SECRET));
    assert!(!exported.contains("opensubtitles_api_key"));
    let envelope: Value = serde_json::from_str(&exported).expect("parses");
    assert_eq!(envelope["settings"], json!({ "volume": 5 }));
    for section in [
        "history",
        "watchlist",
        "search_recents",
        "collections",
        "ratings",
        "command_recents",
        "profile",
    ] {
        assert_eq!(envelope[section], Value::Null, "{section}");
    }
}

#[test]
fn corrupt_backup_is_refused_and_state_is_untouched() {
    let dst = tempfile::tempdir().expect("tempdir");
    write(dst.path(), HISTORY_FILE, r#"{"version":1,"entries":[]}"#);
    let backup = write(dst.path(), "backup.json", "{not json");
    let error = import_backup(dst.path(), &backup, ImportMode::Overwrite).expect_err("must refuse");
    assert!(matches!(error, Error::BackupInvalid { .. }), "{error:?}");
    assert!(error.is_usage(), "{error:?}");
    assert_eq!(
        read(dst.path(), HISTORY_FILE),
        r#"{"version":1,"entries":[]}"#
    );
    for name in [
        WATCHLIST_FILE,
        SETTINGS_FILE,
        SEARCH_RECENTS_FILE,
        COLLECTIONS_FILE,
        RATINGS_FILE,
        COMMAND_RECENTS_FILE,
        PROFILE_FILE,
    ] {
        assert!(!dst.path().join(name).exists(), "{name}");
    }
}

#[test]
fn wrong_app_or_version_is_refused_and_nothing_is_written() {
    for (label, envelope) in [
        (
            "wrong app",
            json!({ "app": "other", "version": 2, "history": { "version": 1, "entries": [] } }),
        ),
        (
            "version 3",
            json!({ "app": "playr", "version": 3, "history": { "version": 1, "entries": [] } }),
        ),
        (
            "missing app",
            json!({ "version": 2, "history": { "version": 1, "entries": [] } }),
        ),
    ] {
        let dst = tempfile::tempdir().expect("tempdir");
        let backup = write(dst.path(), "backup.json", &envelope.to_string());
        let error = import_backup(dst.path(), &backup, ImportMode::Overwrite).expect_err(label);
        assert!(
            matches!(error, Error::BackupInvalid { .. }),
            "{label}: {error:?}"
        );
        assert!(!dst.path().join(HISTORY_FILE).exists(), "{label}");
    }
}

#[test]
fn invalid_section_shapes_are_refused_before_any_write() {
    let valid_history = json!({
        "version": 1,
        "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }],
    });
    let bad_sections: [(&str, Value); 9] = [
        (
            "history entries not an array",
            json!({ "app": "playr", "version": 2, "history": { "version": 1, "entries": {} } }),
        ),
        (
            "history wrong version",
            json!({ "app": "playr", "version": 2, "history": { "version": 2, "entries": [] } }),
        ),
        (
            "watchlist not an array",
            json!({
                "app": "playr",
                "version": 2,
                "history": valid_history.clone(),
                "watchlist": {},
            }),
        ),
        (
            "search recents not strings",
            json!({
                "app": "playr",
                "version": 2,
                "history": valid_history.clone(),
                "search_recents": [1, 2],
            }),
        ),
        (
            "settings not an object",
            json!({
                "app": "playr",
                "version": 2,
                "history": valid_history.clone(),
                "settings": [],
            }),
        ),
        (
            "collections not an array",
            json!({
                "app": "playr",
                "version": 2,
                "history": valid_history.clone(),
                "collections": {},
            }),
        ),
        (
            "ratings not an array",
            json!({
                "app": "playr",
                "version": 2,
                "history": valid_history.clone(),
                "ratings": "nope",
            }),
        ),
        (
            "command recents not strings",
            json!({
                "app": "playr",
                "version": 2,
                "history": valid_history.clone(),
                "command_recents": ["go-home", 4],
            }),
        ),
        (
            "profile not an object",
            json!({
                "app": "playr",
                "version": 2,
                "history": valid_history.clone(),
                "profile": [],
            }),
        ),
    ];
    for (label, envelope) in bad_sections {
        let dst = tempfile::tempdir().expect("tempdir");
        let backup = write(dst.path(), "backup.json", &envelope.to_string());
        let error = import_backup(dst.path(), &backup, ImportMode::Overwrite).expect_err(label);
        assert!(
            matches!(error, Error::BackupInvalid { .. }),
            "{label}: {error:?}"
        );
        for name in [
            HISTORY_FILE,
            WATCHLIST_FILE,
            SETTINGS_FILE,
            SEARCH_RECENTS_FILE,
            COLLECTIONS_FILE,
            RATINGS_FILE,
            COMMAND_RECENTS_FILE,
            PROFILE_FILE,
        ] {
            assert!(!dst.path().join(name).exists(), "{label}: {name} written");
        }
    }
}

#[test]
fn version_1_backup_imports_with_new_sections_absent_and_ignores_unknown_keys() {
    let dst = tempfile::tempdir().expect("tempdir");
    let backup = write(
        dst.path(),
        "v1.json",
        &json!({
            "app": "playr",
            "version": 1,
            "created_at": 1_700_000_000,
            "history": {
                "version": 1,
                "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }],
            },
            "watchlist": [{ "id": "a", "title": "Sintel" }],
            "settings": { "theme": "dark", "tmdb_api_key": SECRET, "pin_phc": FAKE_PHC },
            "unknown_top_level": { "ignored": true },
        })
        .to_string(),
    );
    let summary = import_backup(dst.path(), &backup, ImportMode::RefuseExisting)
        .expect("version 1 import succeeds");
    assert_eq!(summary.history_entries, Some(1));
    assert_eq!(summary.watchlist_items, Some(1));
    assert_eq!(summary.settings_fields, Some(1));
    assert_eq!(summary.search_recents, None);
    assert_eq!(summary.collections, None);
    assert_eq!(summary.ratings, None);
    assert_eq!(summary.command_recents, None);
    assert_eq!(summary.profile_fields, None);
    for name in [
        SEARCH_RECENTS_FILE,
        COLLECTIONS_FILE,
        RATINGS_FILE,
        COMMAND_RECENTS_FILE,
        PROFILE_FILE,
    ] {
        assert!(!dst.path().join(name).exists(), "{name}");
    }
    assert_eq!(
        read_json(dst.path(), SETTINGS_FILE),
        json!({ "theme": "dark" })
    );
}

#[test]
fn partial_backup_leaves_absent_sections_untouched() {
    let dst = tempfile::tempdir().expect("tempdir");
    let watchlist_before = r#"[{"id":"keep","title":"Keep Me"}]"#;
    let collections_before = r#"[{"id":"keep","name":"Keep"}]"#;
    let ratings_before = r#"[{"id":"keep","title":"Keep Me","kind_label":"movie","value":"like"}]"#;
    let command_before = r#"["keep-command"]"#;
    let profile_before =
        r#"{"display_name":"Local","avatar":"orbit","created_at":1,"pin_phc":"LOCALPIN"}"#;
    write(dst.path(), WATCHLIST_FILE, watchlist_before);
    write(dst.path(), HISTORY_FILE, r#"{"version":1,"entries":[]}"#);
    write(dst.path(), COLLECTIONS_FILE, collections_before);
    write(dst.path(), RATINGS_FILE, ratings_before);
    write(dst.path(), COMMAND_RECENTS_FILE, command_before);
    write(dst.path(), PROFILE_FILE, profile_before);
    let backup_text = json!({
        "app": "playr",
        "version": 2,
        "created_at": 1_700_000_000,
        "history": { "version": 1, "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }] },
        "watchlist": null,
        "settings": null,
        "search_recents": null,
        "collections": null,
        "ratings": null,
        "command_recents": null,
        "profile": null,
    })
    .to_string();
    let backup = write(dst.path(), "backup.json", &backup_text);
    let summary = import_backup(dst.path(), &backup, ImportMode::Overwrite).expect("import");
    assert_eq!(summary.history_entries, Some(1));
    assert_eq!(summary.watchlist_items, None);
    assert_eq!(summary.settings_fields, None);
    assert_eq!(summary.search_recents, None);
    assert_eq!(summary.collections, None);
    assert_eq!(summary.ratings, None);
    assert_eq!(summary.command_recents, None);
    assert_eq!(summary.profile_fields, None);
    assert_eq!(read(dst.path(), WATCHLIST_FILE), watchlist_before);
    assert_eq!(read(dst.path(), COLLECTIONS_FILE), collections_before);
    assert_eq!(read(dst.path(), RATINGS_FILE), ratings_before);
    assert_eq!(read(dst.path(), COMMAND_RECENTS_FILE), command_before);
    assert_eq!(read(dst.path(), PROFILE_FILE), profile_before);
    assert_eq!(
        read_json(dst.path(), HISTORY_FILE)["entries"][0]["title"],
        json!("Sintel")
    );
    assert!(!dst.path().join(SETTINGS_FILE).exists());
}

#[test]
fn no_force_refuses_when_a_target_file_exists() {
    let dst = tempfile::tempdir().expect("tempdir");
    let before = r#"{"version":1,"entries":[]}"#;
    write(dst.path(), HISTORY_FILE, before);
    let backup_text = json!({
        "app": "playr", "version": 2,
        "history": { "version": 1, "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }] },
    })
    .to_string();
    let backup = write(dst.path(), "backup.json", &backup_text);
    let error =
        import_backup(dst.path(), &backup, ImportMode::RefuseExisting).expect_err("must refuse");
    assert!(matches!(error, Error::BackupInvalid { .. }), "{error:?}");
    assert_eq!(read(dst.path(), HISTORY_FILE), before);
}

#[test]
fn no_force_refuses_when_a_new_target_file_exists() {
    let cases = [
        (
            "collections",
            "collections",
            COLLECTIONS_FILE,
            "[]",
            json!([]),
        ),
        ("ratings", "ratings", RATINGS_FILE, "[]", json!([])),
        (
            "command recents",
            "command_recents",
            COMMAND_RECENTS_FILE,
            "[]",
            json!([]),
        ),
        (
            "profile",
            "profile",
            PROFILE_FILE,
            r#"{"display_name":"Local","pin_phc":"LOCAL"}"#,
            json!({ "display_name": "Imported" }),
        ),
    ];
    for (label, key, file, before, section) in cases {
        let dst = tempfile::tempdir().expect("tempdir");
        write(dst.path(), file, before);
        let mut envelope = json!({ "app": "playr", "version": 2 });
        envelope
            .as_object_mut()
            .expect("envelope object")
            .insert(key.to_string(), section);
        let backup = write(dst.path(), "backup.json", &envelope.to_string());
        let error = import_backup(dst.path(), &backup, ImportMode::RefuseExisting)
            .expect_err("must refuse");
        assert!(
            matches!(error, Error::BackupInvalid { .. }),
            "{label}: {error:?}"
        );
        assert!(
            error.to_string().contains(file),
            "{label}: error names the target: {error}"
        );
        assert_eq!(read(dst.path(), file), before, "{label}");
    }
}

#[cfg(unix)]
#[test]
fn import_refuses_a_symlinked_profile_state_dir() {
    let root = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("tempdir");
    let profiles = root.path().join("profiles");
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(outside.path(), profiles.join("alice"))
        .expect("plant profile symlink");
    let state_dir = profiles.join("alice");
    let backup = write(
        root.path(),
        "backup.json",
        &json!({
            "app": "playr", "version": 2,
            "history": { "version": 1, "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }] },
        })
        .to_string(),
    );
    let error = import_backup(&state_dir, &backup, ImportMode::Overwrite)
        .expect_err("symlinked profile state dir must be refused");
    assert!(matches!(error, Error::Io(_)), "unexpected error: {error:?}");
    assert!(
        !outside.path().join(HISTORY_FILE).exists(),
        "nothing may be written through the symlink"
    );
}

#[cfg(unix)]
#[test]
fn import_overwrite_refuses_symlinked_profile_file_without_touching_victim() {
    let dst = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside tempdir");
    let victim = outside.path().join(PROFILE_FILE);
    let victim_text =
        r#"{"display_name":"Victim","avatar":"orbit","created_at":1,"pin_phc":"VICTIM"}"#;
    fs::write(&victim, victim_text).expect("write victim");
    let profile_link = dst.path().join(PROFILE_FILE);
    std::os::unix::fs::symlink(&victim, &profile_link).expect("symlink profile target");
    let history_before =
        r#"{"version":1,"entries":[{"title":"Keep","kind":"movie","played_at":1}]}"#;
    write(dst.path(), HISTORY_FILE, history_before);
    let backup = write(
        dst.path(),
        "import.json",
        &json!({
            "app": "playr",
            "version": 2,
            "history": {
                "version": 1,
                "entries": [{ "title": "Imported", "kind": "movie", "played_at": 2 }],
            },
            "watchlist": [{ "id": "new", "title": "New" }],
            "profile": { "display_name": "New", "avatar": "ember", "created_at": 2 },
        })
        .to_string(),
    );
    let error = import_backup(dst.path(), &backup, ImportMode::Overwrite)
        .expect_err("symlinked profile target must be refused");
    match error {
        Error::Io(source) => {
            assert_eq!(source.kind(), std::io::ErrorKind::PermissionDenied);
            assert!(source.to_string().contains("symlink"), "{source}");
        }
        other => panic!("expected Io refusal, got {other:?}"),
    }
    assert_eq!(
        fs::read_to_string(&victim).expect("victim intact"),
        victim_text,
        "victim profile must not be read or written through the symlink"
    );
    assert_eq!(
        read(dst.path(), HISTORY_FILE),
        history_before,
        "refused profile import must not write earlier sections"
    );
    assert!(
        !dst.path().join(WATCHLIST_FILE).exists(),
        "refused profile import must not write later sections"
    );
    assert!(
        fs::symlink_metadata(&profile_link)
            .expect("profile link metadata")
            .file_type()
            .is_symlink(),
        "the symlink target is left in place"
    );
}

#[test]
fn import_never_touches_bak_quarantine_files() {
    let dst = tempfile::tempdir().expect("tempdir");
    let bak_name = "history.json.corrupt-123.bak";
    write(dst.path(), bak_name, "quarantined junk");
    write(dst.path(), HISTORY_FILE, r#"{"version":1,"entries":[]}"#);
    let backup = write(
        dst.path(),
        "backup.json",
        &json!({
            "app": "playr", "version": 2,
            "history": { "version": 1, "entries": [{ "title": "Sintel", "kind": "movie", "played_at": 5 }] },
        })
        .to_string(),
    );
    import_backup(dst.path(), &backup, ImportMode::Overwrite).expect("import");
    assert_eq!(read(dst.path(), bak_name), "quarantined junk");
    assert_eq!(
        read_json(dst.path(), HISTORY_FILE)["entries"][0]["title"],
        json!("Sintel")
    );
}

#[test]
fn export_strips_pin_material_from_settings_and_profile_json() {
    let src = tempfile::tempdir().expect("tempdir");
    write(
        src.path(),
        SETTINGS_FILE,
        &json!({
            "theme": "dark",
            "tmdb_api_key": SECRET,
            "opensubtitles_api_key": OPENSUBTITLES_SECRET,
            "pin_phc": FAKE_PHC,
        })
        .to_string(),
    );
    write(
        src.path(),
        PROFILE_FILE,
        &json!({
            "display_name": "Alice",
            "avatar": "orbit",
            "created_at": 1,
            "pin_phc": FAKE_PHC,
            "extra_secret": PROFILE_SECRET,
        })
        .to_string(),
    );
    let dest = src.path().join("backup.json");
    let summary = export_backup(src.path(), &dest).expect("export");
    assert_eq!(summary.profile_fields, Some(3));
    let exported = fs::read_to_string(&dest).expect("read backup");
    assert!(!exported.contains(FAKE_PHC), "PIN hash leaked: {exported}");
    assert!(
        !exported.contains("pin_phc"),
        "pin_phc key leaked: {exported}"
    );
    assert!(!exported.contains(SECRET), "secret leaked: {exported}");
    assert!(
        !exported.contains(OPENSUBTITLES_SECRET),
        "OpenSubtitles secret leaked: {exported}"
    );
    assert!(
        !exported.contains("opensubtitles_api_key"),
        "OpenSubtitles key name leaked: {exported}"
    );
    assert!(
        !exported.contains(PROFILE_SECRET),
        "profile secret leaked: {exported}"
    );
    let envelope: Value = serde_json::from_str(&exported).expect("parses");
    assert_eq!(envelope["settings"], json!({ "theme": "dark" }));
    assert_eq!(
        envelope["profile"],
        json!({ "display_name": "Alice", "avatar": "orbit", "created_at": 1 })
    );

    let import_dir = tempfile::tempdir().expect("tempdir");
    let smuggled = write(
        import_dir.path(),
        "smuggled.json",
        &json!({
            "app": "playr",
            "version": 2,
            "settings": { "theme": "dark", "pin_phc": FAKE_PHC },
            "profile": {
                "display_name": "Bob",
                "avatar": "tide",
                "created_at": 7,
                "pin_phc": FAKE_PHC,
                "extra_secret": PROFILE_SECRET,
            },
        })
        .to_string(),
    );
    let summary =
        import_backup(import_dir.path(), &smuggled, ImportMode::RefuseExisting).expect("import");
    assert_eq!(summary.profile_fields, Some(3));
    let imported =
        fs::read_to_string(import_dir.path().join(SETTINGS_FILE)).expect("read settings");
    assert!(
        !imported.contains(FAKE_PHC),
        "PIN hash smuggled through import: {imported}"
    );
    assert!(!imported.contains("pin_phc"), "{imported}");
    let imported_profile =
        fs::read_to_string(import_dir.path().join(PROFILE_FILE)).expect("read profile");
    assert!(
        !imported_profile.contains(FAKE_PHC),
        "PIN hash smuggled through profile import: {imported_profile}"
    );
    assert!(!imported_profile.contains("pin_phc"), "{imported_profile}");
    assert!(
        !imported_profile.contains(PROFILE_SECRET),
        "{imported_profile}"
    );
    assert_eq!(
        read_json(import_dir.path(), PROFILE_FILE),
        json!({ "display_name": "Bob", "avatar": "tide", "created_at": 7 })
    );
}

#[test]
fn profile_export_treats_empty_invalid_or_secret_only_sources_as_absent() {
    let cases = vec![
        None,
        Some(String::new()),
        Some("{}".to_string()),
        Some("[]".to_string()),
        Some(json!({"pin_phc": FAKE_PHC}).to_string()),
        Some(json!({"unknown": PROFILE_SECRET}).to_string()),
    ];
    for (index, source) in cases.into_iter().enumerate() {
        let src = tempfile::tempdir().expect("tempdir");
        if let Some(text) = source {
            write(src.path(), PROFILE_FILE, &text);
        }
        let dest = src.path().join("backup.json");
        let summary = export_backup(src.path(), &dest).expect("export");
        assert_eq!(summary.profile_fields, None, "case {index}");
        let envelope: Value =
            serde_json::from_str(&fs::read_to_string(&dest).expect("read")).expect("parses");
        assert_eq!(envelope["profile"], Value::Null, "case {index}");
    }
}

#[test]
fn profile_import_preserves_existing_pin_verbatim_while_updating_metadata() {
    let pins = [
        json!("$argon2id$v=19$m=19456,t=2,p=1$LOCAL$LOCALHASH"),
        json!(42),
        json!({"corrupt": true}),
        json!(null),
    ];
    for (index, pin) in pins.into_iter().enumerate() {
        let dst = tempfile::tempdir().expect("tempdir");
        write(
            dst.path(),
            PROFILE_FILE,
            &json!({
                "display_name": "Old",
                "avatar": "orbit",
                "created_at": 1,
                "pin_phc": pin.clone(),
                "legacy": true,
            })
            .to_string(),
        );
        let backup = write(
            dst.path(),
            "profile-import.json",
            &json!({
                "app": "playr",
                "version": 2,
                "profile": {
                    "display_name": "New Name",
                    "avatar": "ember",
                    "created_at": 999,
                    "pin_phc": "SMUGGLED",
                    "extra": "drop",
                },
            })
            .to_string(),
        );
        let summary = import_backup(dst.path(), &backup, ImportMode::Overwrite)
            .expect("profile import succeeds");
        assert_eq!(summary.profile_fields, Some(3), "case {index}");
        let mut expected = json!({
            "display_name": "New Name",
            "avatar": "ember",
            "created_at": 999,
        });
        expected
            .as_object_mut()
            .expect("expected object")
            .insert("pin_phc".to_string(), pin);
        assert_eq!(
            read_json(dst.path(), PROFILE_FILE),
            expected,
            "case {index}"
        );
        let raw = read(dst.path(), PROFILE_FILE);
        assert!(!raw.contains("SMUGGLED"), "case {index}: {raw}");
        assert!(!raw.contains("extra"), "case {index}: {raw}");
    }
}

#[test]
fn malformed_existing_profile_refuses_import_before_any_write() {
    let cases: [(&str, Vec<u8>); 3] = [
        ("malformed json", b"{not json".to_vec()),
        ("non-object json", b"[]".to_vec()),
        ("invalid utf-8", vec![0xFF, 0xFE, 0x00]),
    ];
    for (label, profile_bytes) in cases {
        let dst = tempfile::tempdir().expect("tempdir");
        let history_before =
            r#"{"version":1,"entries":[{"title":"Keep","kind":"movie","played_at":1}]}"#;
        write(dst.path(), HISTORY_FILE, history_before);
        fs::write(dst.path().join(PROFILE_FILE), &profile_bytes).expect("write corrupt profile");
        let backup = write(
            dst.path(),
            "import.json",
            &json!({
                "app": "playr",
                "version": 2,
                "history": {
                    "version": 1,
                    "entries": [{ "title": "Imported", "kind": "movie", "played_at": 2 }],
                },
                "watchlist": [{ "id": "new", "title": "New" }],
                "profile": { "display_name": "New", "avatar": "ember", "created_at": 2 },
            })
            .to_string(),
        );
        let error = import_backup(dst.path(), &backup, ImportMode::Overwrite).expect_err(label);
        assert!(
            matches!(error, Error::BackupInvalid { .. }),
            "{label}: {error:?}"
        );
        assert_eq!(
            fs::read(dst.path().join(PROFILE_FILE)).expect("profile bytes"),
            profile_bytes,
            "{label}"
        );
        assert_eq!(read(dst.path(), HISTORY_FILE), history_before, "{label}");
        assert!(!dst.path().join(WATCHLIST_FILE).exists(), "{label}");
        assert!(!dst.path().join(COLLECTIONS_FILE).exists(), "{label}");
    }
}

#[cfg(unix)]
#[test]
fn export_refuses_symlinked_profile_directory_without_reading_outside() {
    let base = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("tempdir");
    let profiles = base.path().join("playr").join("profiles");
    fs::create_dir_all(&profiles).expect("profiles root");
    let secret = r#"{"version":1,"entries":[{"title":"Secret","kind":"movie","played_at":1}]}"#;
    let victim_history = outside.path().join(HISTORY_FILE);
    fs::write(&victim_history, secret).expect("write outside history");
    let state_dir = profiles.join("alice");
    std::os::unix::fs::symlink(outside.path(), &state_dir).expect("symlink profile dir");
    let destination = base.path().join("backup.json");

    let error = export_backup(&state_dir, &destination).expect_err("symlinked profile refused");
    match error {
        Error::Io(source) => {
            assert_eq!(source.kind(), std::io::ErrorKind::PermissionDenied);
            assert!(source.to_string().contains("symlink"), "{source}");
        }
        other => panic!("expected Io, got {other:?}"),
    }
    assert!(
        !destination.exists(),
        "refused export must not write a backup"
    );
    assert_eq!(
        fs::read_to_string(&victim_history).expect("outside history intact"),
        secret
    );
}

#[cfg(unix)]
#[test]
fn export_refuses_symlinked_section_file() {
    for file in [
        HISTORY_FILE,
        WATCHLIST_FILE,
        SETTINGS_FILE,
        SEARCH_RECENTS_FILE,
        COLLECTIONS_FILE,
        RATINGS_FILE,
        COMMAND_RECENTS_FILE,
        PROFILE_FILE,
    ] {
        let src = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("tempdir");
        let victim = outside.path().join("victim.json");
        let secret = r#"{"theme":"dark","entries":[{"title":"Secret"}]}"#;
        fs::write(&victim, secret).expect("write victim");
        let linked = src.path().join(file);
        std::os::unix::fs::symlink(&victim, &linked).expect("symlink section");
        let destination = src.path().join("backup.json");

        let error = export_backup(src.path(), &destination)
            .expect_err("symlinked section file must be refused");
        match error {
            Error::Io(source) => {
                assert_eq!(
                    source.kind(),
                    std::io::ErrorKind::PermissionDenied,
                    "{file}"
                );
                assert!(source.to_string().contains("symlink"), "{file}: {source}");
            }
            other => panic!("{file}: expected Io, got {other:?}"),
        }
        assert!(
            !destination.exists(),
            "{file}: refused export wrote a backup"
        );
        assert_eq!(
            fs::read_to_string(&victim).expect("victim intact"),
            secret,
            "{file}"
        );
    }
}

#[test]
fn empty_state_exports_all_null_sections() {
    let src = tempfile::tempdir().expect("tempdir");
    let dest = src.path().join("backup.json");
    let summary = export_backup(src.path(), &dest).expect("export");
    assert_eq!(summary.history_entries, None);
    assert_eq!(summary.watchlist_items, None);
    assert_eq!(summary.settings_fields, None);
    assert_eq!(summary.search_recents, None);
    assert_eq!(summary.collections, None);
    assert_eq!(summary.ratings, None);
    assert_eq!(summary.command_recents, None);
    assert_eq!(summary.profile_fields, None);
    let envelope: Value =
        serde_json::from_str(&fs::read_to_string(&dest).expect("read")).expect("parses");
    for section in [
        "history",
        "watchlist",
        "settings",
        "search_recents",
        "collections",
        "ratings",
        "command_recents",
        "profile",
    ] {
        assert_eq!(envelope[section], Value::Null, "{section}");
    }
}
