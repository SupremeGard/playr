use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::super::model::{
    Avatar, DEFAULT_PROFILE_SLUG, Metadata, PROFILE_METADATA_FILE, PROFILES_DIR,
};
use super::super::pin::{PIN_INCORRECT_MESSAGE, PinCredential, PinStatus, PinVerify};
use super::*;
use crate::services::error::ServiceError;

fn layout() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let canonical = dir.path().join("vistora-settings.json");
    let profiles = dir.path().join(PROFILES_DIR);
    (dir, canonical, profiles)
}

fn backup_names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .expect("read dir")
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(&format!("{PROFILE_METADATA_FILE}.corrupt-")))
        .collect()
}

#[test]
fn list_ignores_non_dirs_and_invalid_slug_entries() {
    let (_dir, canonical, profiles) = layout();
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    fs::write(profiles.join("notes.txt"), "not a profile").expect("write file");
    fs::create_dir_all(profiles.join("Bad Slug")).expect("mkdir invalid");
    fs::create_dir_all(profiles.join("valid-one")).expect("mkdir valid");
    fs::create_dir_all(profiles.join(".hidden")).expect("mkdir hidden");

    let list = list_in(&canonical, &profiles);
    let slugs: Vec<&str> = list
        .profiles
        .iter()
        .map(|profile| profile.slug.as_str())
        .collect();
    assert_eq!(slugs, vec![DEFAULT_PROFILE_SLUG, "valid-one"]);
    assert_eq!(
        list.ignored_entries, 3,
        "file + invalid slug + dot dir are ignored"
    );
}

#[cfg(unix)]
#[test]
fn list_ignores_symlinked_profile_dirs() {
    let (_dir, canonical, profiles) = layout();
    let outside = tempfile::tempdir().expect("outside");
    let canonical_slug_dir = outside.path().join("profiles").join("alice");
    fs::create_dir_all(&canonical_slug_dir).expect("mkdir outside");
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(&canonical_slug_dir, profiles.join("alice")).expect("plant symlink");

    let list = list_in(&canonical, &profiles);
    assert_eq!(list.profiles.len(), 1, "only the default profile");
    assert_eq!(list.ignored_entries, 1, "symlink ignored, never walked");
}

#[test]
fn create_list_rename_delete_roundtrip_without_precreating_history() {
    let (_dir, canonical, profiles) = layout();

    let created = create_in(
        &canonical,
        &profiles,
        "alice",
        "  Alice   Smith ",
        Avatar::Ember,
    )
    .expect("create alice");
    assert_eq!(created.slug, "alice");
    assert_eq!(created.display_name, "Alice Smith");
    assert_eq!(created.avatar, Avatar::Ember);
    assert!(created.created_at.is_some(), "creation time recorded");
    assert!(profiles.join("alice").is_dir());
    assert!(profiles.join("alice").join(PROFILE_METADATA_FILE).is_file());
    assert!(
        !profiles.join("alice").join("history.json").exists(),
        "create must not pre-create history"
    );

    let list = list_in(&canonical, &profiles);
    assert_eq!(list.profiles.len(), 2);
    let listed = list.get("alice").expect("alice listed");
    assert_eq!(listed.display_name, "Alice Smith");
    assert_eq!(listed.avatar, Avatar::Ember);

    let renamed =
        rename_in(&canonical, &profiles, "alice", "Alice B.").expect("rename display name");
    assert_eq!(renamed.display_name, "Alice B.");
    assert_eq!(renamed.slug, "alice", "slug is immutable");
    assert_eq!(
        load_in(&canonical, &profiles, "alice")
            .expect("load alice")
            .display_name,
        "Alice B."
    );

    delete_in(&profiles, "alice").expect("delete alice");
    assert!(!profiles.join("alice").exists());
    assert!(list_in(&canonical, &profiles).get("alice").is_none());
}

#[test]
fn create_rejects_default_duplicate_and_invalid_slugs() {
    let (_dir, canonical, profiles) = layout();
    assert!(create_in(&canonical, &profiles, "", "Default", Avatar::Orbit).is_err());
    assert!(create_in(&canonical, &profiles, "Bad Slug", "", Avatar::Orbit).is_err());
    assert!(create_in(&canonical, &profiles, "../escape", "", Avatar::Orbit).is_err());

    create_in(&canonical, &profiles, "alice", "", Avatar::Orbit).expect("create");
    let error = create_in(&canonical, &profiles, "alice", "", Avatar::Orbit)
        .expect_err("duplicate rejected");
    assert!(error.to_string().contains("already exists"), "{error}");
}

#[test]
fn delete_refuses_default_profile_and_leaves_canonical_files_untouched() {
    let (dir, canonical, profiles) = layout();
    fs::write(
        &canonical,
        r#"{"player":"mpv","profile":"","tmdb_api_key":"secret"}"#,
    )
    .expect("write canonical settings");
    fs::write(dir.path().join("history.json"), "canonical history")
        .expect("write canonical history");
    rename_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG, "Owner").expect("name default");
    assert!(dir.path().join(PROFILE_METADATA_FILE).is_file());

    for slug in [DEFAULT_PROFILE_SLUG, "   "] {
        let error = delete_in(&profiles, slug).expect_err("default refused");
        assert!(error.to_string().contains("default profile"), "{error}");
    }

    assert!(canonical.is_file());
    assert!(dir.path().join("history.json").is_file());
    assert!(dir.path().join(PROFILE_METADATA_FILE).is_file());
    assert!(!profiles.exists(), "no profiles dir is created by refusal");
}

#[test]
fn delete_refuses_traversal_slugs_and_never_escapes_profiles_root() {
    let (dir, _canonical, profiles) = layout();
    let outside = dir.path().join("outside");
    fs::create_dir_all(&outside).expect("mkdir outside");
    fs::write(outside.join("marker"), "keep").expect("write marker");

    for slug in ["../outside", "..", "a/b", "Bad"] {
        assert!(
            delete_in(&profiles, slug).is_err(),
            "slug {slug:?} must be rejected"
        );
    }
    assert!(outside.join("marker").is_file());
    assert!(outside.is_dir());
}

#[cfg(unix)]
#[test]
fn delete_refuses_symlinked_profile_dir() {
    let (dir, _canonical, profiles) = layout();
    let outside = dir.path().join("outside");
    fs::create_dir_all(&outside).expect("mkdir outside");
    fs::write(outside.join("marker"), "keep").expect("write marker");
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(&outside, profiles.join("alice")).expect("plant symlink");

    let error = delete_in(&profiles, "alice").expect_err("symlink refused");
    assert!(
        matches!(&error, ServiceError::Containment(text) if text.contains("symlink")),
        "{error}"
    );
    assert!(outside.join("marker").is_file());
}

#[test]
fn corrupt_profile_json_is_quarantined_not_overwritten() {
    let (_dir, canonical, profiles) = layout();
    let alice = profiles.join("alice");
    fs::create_dir_all(&alice).expect("mkdir alice");
    let path = alice.join(PROFILE_METADATA_FILE);
    let garbage: &[u8] = b"\xff\xfe not json {";
    fs::write(&path, garbage).expect("write garbage");

    let loaded = load_in(&canonical, &profiles, "alice").expect("load alice");
    assert_eq!(loaded.display_name, "");
    assert_eq!(loaded.avatar, Avatar::Orbit);
    assert_eq!(loaded.pin_status, PinStatus::Corrupt);
    assert!(loaded.pin_status.requires_unlock());
    assert!(!path.exists(), "corrupt metadata moved aside");
    assert_eq!(backup_names(&alice).len(), 1, "exactly one quarantine copy");

    let reloaded = load_in(&canonical, &profiles, "alice").expect("reload alice");
    assert_eq!(
        reloaded.pin_status,
        PinStatus::Corrupt,
        "quarantining corrupt metadata must keep the profile locked"
    );
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "anything").expect("verify"),
        PinVerify::Corrupt
    );

    assert_eq!(backup_names(&alice).len(), 1);
    let _ = list_in(&canonical, &profiles);
    assert_eq!(backup_names(&alice).len(), 1);
}

#[test]
fn malformed_json_metadata_is_corrupt_and_quarantine_keeps_it_locked() {
    let (_dir, canonical, profiles) = layout();
    create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
    let alice = profiles.join("alice");
    let path = alice.join(PROFILE_METADATA_FILE);
    fs::write(&path, "{not valid json").expect("write malformed metadata");

    let loaded = load_in(&canonical, &profiles, "alice").expect("load");
    assert_eq!(loaded.pin_status, PinStatus::Corrupt);
    assert!(loaded.pin_status.requires_unlock());
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "1234").expect("verify"),
        PinVerify::Corrupt
    );
    assert!(!path.exists(), "malformed metadata moved aside");
    assert_eq!(backup_names(&alice).len(), 1, "original data preserved");

    let reloaded = load_in(&canonical, &profiles, "alice").expect("reload");
    assert_eq!(
        reloaded.pin_status,
        PinStatus::Corrupt,
        "quarantine must not turn the profile into a new unprotected one"
    );
    assert_eq!(backup_names(&alice).len(), 1, "no repeat quarantine");

    let renamed = rename_in(&canonical, &profiles, "alice", "Alice Renamed").expect("rename");
    assert_eq!(renamed.pin_status, PinStatus::Corrupt);
    let after_rename = load_in(&canonical, &profiles, "alice").expect("load after rename");
    assert_eq!(after_rename.pin_status, PinStatus::Corrupt);
    assert_eq!(after_rename.display_name, "Alice Renamed");

    let reset = set_pin_in(&canonical, &profiles, "alice", "2468").expect("reset pin");
    assert_eq!(reset.pin_status, PinStatus::Protected);
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "2468").expect("verify reset"),
        PinVerify::Correct
    );
    assert_eq!(
        load_in(&canonical, &profiles, "alice")
            .expect("reload reset")
            .pin_status,
        PinStatus::Protected
    );
}

#[test]
fn wrong_top_level_json_type_metadata_is_corrupt() {
    for payload in ["[]", "\"alice\"", "42", "null", "true"] {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
        let alice = profiles.join("alice");
        let path = alice.join(PROFILE_METADATA_FILE);
        fs::write(&path, payload).expect("write wrong shape");

        let loaded = load_in(&canonical, &profiles, "alice").expect("load");
        assert_eq!(loaded.pin_status, PinStatus::Corrupt, "payload {payload}");
        assert!(loaded.pin_status.requires_unlock(), "payload {payload}");
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "anything").expect("verify"),
            PinVerify::Corrupt,
            "payload {payload}"
        );
        let reloaded = load_in(&canonical, &profiles, "alice").expect("reload");
        assert_eq!(
            reloaded.pin_status,
            PinStatus::Corrupt,
            "reload after quarantine for payload {payload}"
        );
        assert_eq!(backup_names(&alice).len(), 1, "payload {payload}");
    }
}

#[test]
fn missing_metadata_is_unprotected() {
    let (_dir, canonical, profiles) = layout();
    fs::create_dir_all(profiles.join("alice")).expect("mkdir alice");

    let named = load_in(&canonical, &profiles, "alice").expect("load named");
    assert_eq!(named.pin_status, PinStatus::Unprotected);
    assert!(!named.pin_status.requires_unlock());
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "anything").expect("verify named"),
        PinVerify::Unprotected
    );

    let default = load_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG).expect("load default");
    assert_eq!(default.pin_status, PinStatus::Unprotected);
    assert!(!default.pin_status.requires_unlock());
    assert_eq!(backup_names(&profiles.join("alice")).len(), 0);
}

#[cfg(unix)]
#[test]
fn unreadable_metadata_is_corrupt_and_not_quarantined() {
    use std::os::unix::fs::PermissionsExt as _;

    let (_dir, canonical, profiles) = layout();
    create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
    set_pin_in(&canonical, &profiles, "alice", "1357").expect("set pin");
    let alice = profiles.join("alice");
    let path = alice.join(PROFILE_METADATA_FILE);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).expect("deny read");

    let loaded = load_in(&canonical, &profiles, "alice").expect("load");
    assert_eq!(
        loaded.pin_status,
        PinStatus::Corrupt,
        "unreadable metadata must fail closed"
    );
    assert!(loaded.pin_status.requires_unlock());
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "1357").expect("verify"),
        PinVerify::Corrupt
    );
    assert!(path.exists(), "unreadable metadata is not moved or removed");
    assert_eq!(
        backup_names(&alice).len(),
        0,
        "read error is not quarantined"
    );

    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("restore read");
    assert_eq!(
        load_in(&canonical, &profiles, "alice")
            .expect("reload")
            .pin_status,
        PinStatus::Protected
    );
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "1357").expect("verify restored"),
        PinVerify::Correct
    );
}

#[test]
fn set_avatar_persists_the_choice_and_preserves_display_name() {
    let (_dir, canonical, profiles) = layout();
    create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
    let updated = set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove).expect("set avatar");
    assert_eq!(updated.avatar, Avatar::Grove);
    assert_eq!(updated.display_name, "Alice");
    let loaded = load_in(&canonical, &profiles, "alice").expect("load");
    assert_eq!(loaded.avatar, Avatar::Grove);
    assert_eq!(loaded.display_name, "Alice");

    set_avatar_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG, Avatar::Violet)
        .expect("default avatar");
    assert_eq!(
        load_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG)
            .expect("default")
            .avatar,
        Avatar::Violet
    );
}

#[test]
fn set_default_writes_canonical_settings_and_preserves_other_keys() {
    let (_dir, canonical, profiles) = layout();
    fs::write(
        &canonical,
        r#"{"player":"mpv --fs","profile":"","tmdb_api_key":"secret","custom_key":7}"#,
    )
    .expect("write canonical");
    create_in(&canonical, &profiles, "alice", "Alice", Avatar::Tide).expect("create alice");

    set_default_in(&canonical, &profiles, "alice").expect("set alice");
    let value: Value =
        serde_json::from_str(&fs::read_to_string(&canonical).expect("read canonical"))
            .expect("parse canonical");
    assert_eq!(value["profile"], "alice");
    assert_eq!(value["player"], "mpv --fs");
    assert_eq!(value["tmdb_api_key"], "secret");
    assert_eq!(value["custom_key"], 7);

    set_default_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG).expect("back to default");
    let value: Value =
        serde_json::from_str(&fs::read_to_string(&canonical).expect("read canonical"))
            .expect("parse canonical");
    assert_eq!(value["profile"], "");
    assert_eq!(value["tmdb_api_key"], "secret");
}

#[test]
fn set_default_refuses_missing_and_invalid_profiles_without_writing() {
    let (_dir, canonical, profiles) = layout();
    let original = r#"{"player":"mpv","profile":""}"#;
    fs::write(&canonical, original).expect("write canonical");
    fs::create_dir_all(&profiles).expect("mkdir profiles");

    assert!(set_default_in(&canonical, &profiles, "ghost").is_err());
    assert!(set_default_in(&canonical, &profiles, "../escape").is_err());
    assert_eq!(
        fs::read_to_string(&canonical).expect("read canonical"),
        original,
        "failed selection must not rewrite settings"
    );
}

#[test]
fn two_profiles_keep_isolated_metadata_and_deletion_is_scoped() {
    let (dir, canonical, profiles) = layout();
    fs::write(&canonical, r#"{"player":"mpv"}"#).expect("write canonical");
    fs::write(dir.path().join("history.json"), "canonical").expect("write history");
    rename_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG, "Owner").expect("name default");
    create_in(&canonical, &profiles, "alice", "Alice", Avatar::Ember).expect("create alice");
    create_in(&canonical, &profiles, "bob", "Bob", Avatar::Grove).expect("create bob");
    fs::write(profiles.join("alice").join("history.json"), "alice history").expect("alice h");
    fs::write(profiles.join("bob").join("history.json"), "bob history").expect("bob h");

    delete_in(&profiles, "bob").expect("delete bob");
    assert!(!profiles.join("bob").exists());
    assert!(profiles.join("alice").join("history.json").is_file());
    assert_eq!(
        load_in(&canonical, &profiles, "alice")
            .expect("alice")
            .display_name,
        "Alice"
    );
    assert_eq!(
        load_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG)
            .expect("default")
            .display_name,
        "Owner"
    );
    assert!(canonical.is_file());
    assert!(dir.path().join("history.json").is_file());
}

#[test]
fn metadata_roundtrips_through_json() {
    let metadata = Metadata {
        display_name: "Alice".to_string(),
        avatar: Avatar::Slate,
        created_at: Some(1_700_000_000),
        pin: PinCredential::None,
    };
    assert_eq!(metadata_from_json(&metadata_to_json(&metadata)), metadata);
    assert_eq!(
        metadata_from_json(&metadata_to_json(&Metadata::default())),
        Metadata::default()
    );
    assert_eq!(metadata_from_json(&json!([])), Metadata::default());
}

#[test]
fn change_and_remove_pin_require_the_current_pin() {
    let (_dir, canonical, profiles) = layout();
    create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
    set_pin_in(&canonical, &profiles, "alice", "1111").expect("set");

    let error = change_pin_in(&canonical, &profiles, "alice", "0000", "2222")
        .expect_err("wrong current refused");
    assert!(
        matches!(&error, ServiceError::IncorrectPin(text) if text == PIN_INCORRECT_MESSAGE),
        "{error}"
    );
    assert_eq!(error.to_string(), PIN_INCORRECT_MESSAGE);
    let error = remove_pin_in(&canonical, &profiles, "alice", "0000").expect_err("remove wrong");
    assert!(
        matches!(&error, ServiceError::IncorrectPin(text) if text == PIN_INCORRECT_MESSAGE),
        "{error}"
    );
    assert_eq!(error.to_string(), PIN_INCORRECT_MESSAGE);

    change_pin_in(&canonical, &profiles, "alice", "1111", "2222").expect("change");
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "1111").expect("old"),
        PinVerify::Incorrect
    );
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "2222").expect("new"),
        PinVerify::Correct
    );

    let removed = remove_pin_in(&canonical, &profiles, "alice", "2222").expect("remove");
    assert_eq!(removed.pin_status, PinStatus::Unprotected);
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "2222").expect("after remove"),
        PinVerify::Unprotected
    );
}

#[test]
fn pin_is_preserved_across_rename_and_avatar_changes() {
    let (_dir, canonical, profiles) = layout();
    create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
    set_pin_in(&canonical, &profiles, "alice", "1357").expect("set pin");

    rename_in(&canonical, &profiles, "alice", "Alice B.").expect("rename");
    set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove).expect("avatar");

    let loaded = load_in(&canonical, &profiles, "alice").expect("load");
    assert_eq!(loaded.display_name, "Alice B.");
    assert_eq!(loaded.avatar, Avatar::Grove);
    assert_eq!(loaded.pin_status, PinStatus::Protected);
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "alice", "1357").expect("verify"),
        PinVerify::Correct
    );
}

fn assert_not_found(error: ServiceError, slug: &str) {
    let expected = format!("profile {slug:?} does not exist");
    assert!(
        matches!(&error, ServiceError::NotFound(message) if message.as_str() == expected.as_str()),
        "expected NotFound({expected:?}), got {error:?}"
    );
    assert_eq!(error.to_string(), expected);
}

fn assert_containment(error: ServiceError, expected: &str) {
    assert!(
        matches!(&error, ServiceError::Containment(message) if message.as_str() == expected),
        "expected Containment({expected:?}), got {error:?}"
    );
    assert_eq!(error.to_string(), expected);
}

fn assert_validation(error: ServiceError, expected: &str) {
    assert!(
        matches!(&error, ServiceError::Validation(message) if message.as_str() == expected),
        "expected Validation({expected:?}), got {error:?}"
    );
    assert_eq!(error.to_string(), expected);
}

#[cfg(unix)]
fn symlinked_dir_containment(profiles_root: &Path, slug: &str) -> String {
    format!(
        "refusing to use symlinked profile path {}",
        profiles_root.join(slug).display()
    )
}

#[cfg(unix)]
fn symlinked_root_containment(profiles_root: &Path) -> String {
    format!(
        "refusing to use symlinked profile path {}",
        profiles_root.display()
    )
}

#[test]
fn missing_named_dir_is_not_found_for_mutators_and_unprotected_for_containment_checks() {
    let (_dir, canonical, profiles) = layout();
    let original = r#"{"player":"mpv","profile":""}"#;
    fs::write(&canonical, original).expect("write canonical");
    fs::create_dir_all(&profiles).expect("mkdir profiles");

    assert_not_found(
        rename_in(&canonical, &profiles, "ghost", "Ghost").expect_err("rename missing"),
        "ghost",
    );
    assert_not_found(
        set_avatar_in(&canonical, &profiles, "ghost", Avatar::Grove).expect_err("avatar missing"),
        "ghost",
    );
    assert_not_found(
        set_default_in(&canonical, &profiles, "ghost").expect_err("default missing"),
        "ghost",
    );
    assert_not_found(
        delete_in(&profiles, "ghost").expect_err("delete missing"),
        "ghost",
    );
    assert_not_found(
        set_pin_in(&canonical, &profiles, "ghost", "2468").expect_err("set pin missing"),
        "ghost",
    );
    assert_not_found(
        change_pin_in(&canonical, &profiles, "ghost", "2468", "1357")
            .expect_err("change pin missing"),
        "ghost",
    );
    assert_not_found(
        remove_pin_in(&canonical, &profiles, "ghost", "2468").expect_err("remove pin missing"),
        "ghost",
    );

    assert_eq!(
        fs::read_to_string(&canonical).expect("read canonical"),
        original,
        "missing-profile failures must not rewrite settings"
    );
    assert!(!profiles.join("ghost").exists(), "no directory is created");

    let loaded = load_in(&canonical, &profiles, "ghost").expect("load missing named");
    assert_eq!(loaded.slug, "ghost");
    assert_eq!(loaded.display_name, "");
    assert_eq!(loaded.pin_status, PinStatus::Unprotected);
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "ghost", "2468").expect("verify missing named"),
        PinVerify::Unprotected,
        "verify stays containment-only and does not treat a missing dir as NotFound"
    );
}

#[test]
fn default_profile_empty_slug_bypasses_named_path_checks_and_delete_still_refuses() {
    let (dir, canonical, profiles) = layout();

    let renamed = rename_in(&canonical, &profiles, "", "Owner").expect("name default");
    assert_eq!(renamed.slug, "");
    assert_eq!(renamed.display_name, "Owner");
    assert!(
        !profiles.exists(),
        "default operations never create profiles root"
    );

    let avatar = set_avatar_in(&canonical, &profiles, "   ", Avatar::Violet)
        .expect("avatar default whitespace slug");
    assert_eq!(avatar.display_name, "Owner");
    assert_eq!(avatar.avatar, Avatar::Violet);
    assert!(!profiles.exists());

    set_default_in(&canonical, &profiles, "  ").expect("select default");
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&canonical).expect("read canonical"))
            .expect("parse canonical");
    assert_eq!(settings["profile"], "");

    for slug in ["", "   "] {
        assert_validation(
            delete_in(&profiles, slug).expect_err("default delete refused"),
            "refusing to delete the default profile: its files are the canonical install",
        );
    }
    assert_validation(
        create_in(&canonical, &profiles, "", "Default", Avatar::Orbit)
            .expect_err("default create refused"),
        "the default profile always exists and cannot be created",
    );
    assert!(!profiles.exists());
    assert!(dir.path().join(PROFILE_METADATA_FILE).is_file());
}

#[test]
fn default_profile_pin_operations_bypass_named_path_checks() {
    let (_dir, canonical, profiles) = layout();
    let profile = set_pin_in(&canonical, &profiles, "", "2468").expect("set default pin");
    assert_eq!(profile.slug, "");
    assert_eq!(profile.pin_status, PinStatus::Protected);
    assert!(!profiles.exists());
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "", "2468").expect("verify default"),
        PinVerify::Correct
    );
    let updated =
        change_pin_in(&canonical, &profiles, "  ", "2468", "1357").expect("change default pin");
    assert_eq!(updated.pin_status, PinStatus::Protected);
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "  ", "1357").expect("verify new default pin"),
        PinVerify::Correct
    );
    let removed = remove_pin_in(&canonical, &profiles, "", "1357").expect("remove default pin");
    assert_eq!(removed.pin_status, PinStatus::Unprotected);
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "", "1357").expect("verify removed"),
        PinVerify::Unprotected
    );
}

#[test]
fn invalid_and_traversal_slugs_are_rejected_with_exact_validation_errors() {
    let (dir, canonical, profiles) = layout();
    let outside = dir.path().join("outside");
    fs::create_dir_all(&outside).expect("mkdir outside");
    fs::write(outside.join("marker"), "keep").expect("write marker");
    let original = r#"{"player":"mpv","profile":""}"#;
    fs::write(&canonical, original).expect("write canonical");
    fs::create_dir_all(&profiles).expect("mkdir profiles");

    for (raw, trimmed) in [
        ("../escape", "../escape"),
        ("..", ".."),
        ("a/b", "a/b"),
        ("Bad", "Bad"),
        (" Bad ", "Bad"),
    ] {
        let expected = format!("invalid profile slug {trimmed:?}");
        assert_validation(
            rename_in(&canonical, &profiles, raw, "Name").expect_err("rename traversal"),
            &expected,
        );
        assert_validation(
            set_avatar_in(&canonical, &profiles, raw, Avatar::Grove).expect_err("avatar traversal"),
            &expected,
        );
        assert_validation(
            set_default_in(&canonical, &profiles, raw).expect_err("default traversal"),
            &expected,
        );
        assert_validation(
            delete_in(&profiles, raw).expect_err("delete traversal"),
            &expected,
        );
        assert_validation(
            set_pin_in(&canonical, &profiles, raw, "2468").expect_err("pin target traversal"),
            &expected,
        );
        assert_validation(
            verify_pin_in(&canonical, &profiles, raw, "2468").expect_err("pin verify traversal"),
            &expected,
        );
        assert_validation(
            load_in(&canonical, &profiles, raw).expect_err("load traversal"),
            &expected,
        );
        assert_validation(
            create_in(&canonical, &profiles, raw, "Name", Avatar::Grove)
                .expect_err("create traversal"),
            &expected,
        );
    }

    assert_eq!(
        fs::read_to_string(&canonical).expect("read canonical"),
        original
    );
    assert!(!outside.join("escape").exists());
    assert_eq!(fs::read_dir(&profiles).expect("read profiles").count(), 0);
    assert_eq!(
        fs::read_to_string(outside.join("marker")).expect("read marker"),
        "keep"
    );
}

#[test]
fn file_at_named_profile_path_is_containment_not_missing() {
    let (_dir, canonical, profiles) = layout();
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    fs::write(profiles.join("alice"), "not a dir").expect("write file");
    let expected = format!(
        "profile path {} is not a directory",
        profiles.join("alice").display()
    );

    assert_containment(
        rename_in(&canonical, &profiles, "alice", "Alice").expect_err("rename file path"),
        &expected,
    );
    assert_containment(
        set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove).expect_err("avatar file path"),
        &expected,
    );
    assert_containment(
        set_default_in(&canonical, &profiles, "alice").expect_err("default file path"),
        &expected,
    );
    assert_containment(
        delete_in(&profiles, "alice").expect_err("delete file path"),
        &expected,
    );
    assert_containment(
        set_pin_in(&canonical, &profiles, "alice", "2468").expect_err("set pin file path"),
        &expected,
    );
    assert_containment(
        verify_pin_in(&canonical, &profiles, "alice", "2468").expect_err("verify file path"),
        &expected,
    );
    assert_containment(
        load_in(&canonical, &profiles, "alice").expect_err("load file path"),
        &expected,
    );
    assert_containment(
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Grove)
            .expect_err("create file path"),
        &expected,
    );
    assert!(profiles.join("alice").is_file());
}

#[cfg(unix)]
#[test]
fn named_operations_reject_symlinked_profile_dir_with_exact_error() {
    let (dir, canonical, profiles) = layout();
    let outside = dir.path().join("outside");
    fs::create_dir_all(&outside).expect("mkdir outside");
    fs::write(outside.join("marker"), "keep").expect("write marker");
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(&outside, profiles.join("alice")).expect("plant symlink");
    let original = r#"{"player":"mpv","profile":""}"#;
    fs::write(&canonical, original).expect("write canonical");
    let expected = symlinked_dir_containment(&profiles, "alice");

    assert_containment(
        rename_in(&canonical, &profiles, "alice", "Alice").expect_err("rename symlink"),
        &expected,
    );
    assert_containment(
        set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove).expect_err("avatar symlink"),
        &expected,
    );
    assert_containment(
        set_default_in(&canonical, &profiles, "alice").expect_err("default symlink"),
        &expected,
    );
    assert_containment(
        delete_in(&profiles, "alice").expect_err("delete symlink"),
        &expected,
    );
    assert_containment(
        set_pin_in(&canonical, &profiles, "alice", "2468").expect_err("set pin symlink"),
        &expected,
    );
    assert_containment(
        change_pin_in(&canonical, &profiles, "alice", "2468", "1357")
            .expect_err("change pin symlink"),
        &expected,
    );
    assert_containment(
        remove_pin_in(&canonical, &profiles, "alice", "2468").expect_err("remove pin symlink"),
        &expected,
    );
    assert_containment(
        verify_pin_in(&canonical, &profiles, "alice", "2468").expect_err("verify symlink"),
        &expected,
    );
    assert_containment(
        load_in(&canonical, &profiles, "alice").expect_err("load symlink"),
        &expected,
    );
    assert_containment(
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Grove)
            .expect_err("create symlink"),
        &expected,
    );

    assert!(outside.join("marker").is_file());
    assert!(!outside.join(PROFILE_METADATA_FILE).exists());
    assert!(
        fs::symlink_metadata(profiles.join("alice"))
            .expect("symlink kept")
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_to_string(&canonical).expect("read canonical"),
        original
    );
}

#[cfg(unix)]
#[test]
fn named_operations_reject_broken_symlinked_profile_dir_with_exact_error() {
    let (dir, canonical, profiles) = layout();
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    let missing_target = dir.path().join("missing-outside");
    std::os::unix::fs::symlink(&missing_target, profiles.join("alice"))
        .expect("plant broken symlink");
    let expected = symlinked_dir_containment(&profiles, "alice");

    assert_containment(
        rename_in(&canonical, &profiles, "alice", "Alice").expect_err("rename broken symlink"),
        &expected,
    );
    assert_containment(
        set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove)
            .expect_err("avatar broken symlink"),
        &expected,
    );
    assert_containment(
        set_default_in(&canonical, &profiles, "alice").expect_err("default broken symlink"),
        &expected,
    );
    assert_containment(
        delete_in(&profiles, "alice").expect_err("delete broken symlink"),
        &expected,
    );
    assert_containment(
        set_pin_in(&canonical, &profiles, "alice", "2468").expect_err("set pin broken symlink"),
        &expected,
    );
    assert_containment(
        change_pin_in(&canonical, &profiles, "alice", "2468", "1357")
            .expect_err("change pin broken symlink"),
        &expected,
    );
    assert_containment(
        remove_pin_in(&canonical, &profiles, "alice", "2468")
            .expect_err("remove pin broken symlink"),
        &expected,
    );
    assert_containment(
        verify_pin_in(&canonical, &profiles, "alice", "2468").expect_err("verify broken symlink"),
        &expected,
    );
    assert_containment(
        load_in(&canonical, &profiles, "alice").expect_err("load broken symlink"),
        &expected,
    );
    assert_containment(
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Grove)
            .expect_err("create broken symlink"),
        &expected,
    );

    assert!(!missing_target.exists());
    assert!(
        profiles
            .join("alice")
            .symlink_metadata()
            .expect("broken symlink kept")
            .file_type()
            .is_symlink()
    );
    assert!(!profiles.join(PROFILE_METADATA_FILE).exists());
    assert!(!dir.path().join(PROFILE_METADATA_FILE).exists());
    assert!(!canonical.exists());
}

#[cfg(unix)]
#[test]
fn symlinked_profiles_root_rejects_named_ops_but_default_profile_still_works() {
    let (dir, canonical, profiles) = layout();
    let outside = dir.path().join("outside-profiles");
    fs::create_dir_all(&outside).expect("mkdir outside");
    std::os::unix::fs::symlink(&outside, &profiles).expect("symlink profiles root");
    let original = r#"{"player":"mpv","profile":"alice"}"#;
    fs::write(&canonical, original).expect("write canonical");
    let expected = symlinked_root_containment(&profiles);

    assert_containment(
        rename_in(&canonical, &profiles, "alice", "Alice").expect_err("rename symlink root"),
        &expected,
    );
    assert_containment(
        set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove)
            .expect_err("avatar symlink root"),
        &expected,
    );
    assert_containment(
        set_default_in(&canonical, &profiles, "alice").expect_err("default symlink root"),
        &expected,
    );
    assert_containment(
        delete_in(&profiles, "alice").expect_err("delete symlink root"),
        &expected,
    );
    assert_containment(
        set_pin_in(&canonical, &profiles, "alice", "2468").expect_err("set pin symlink root"),
        &expected,
    );
    assert_containment(
        verify_pin_in(&canonical, &profiles, "alice", "2468").expect_err("verify symlink root"),
        &expected,
    );
    assert_containment(
        load_in(&canonical, &profiles, "alice").expect_err("load symlink root"),
        &expected,
    );
    assert_containment(
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Grove)
            .expect_err("create symlink root"),
        &expected,
    );
    assert_eq!(
        fs::read_dir(&outside).expect("read outside").count(),
        0,
        "named operations must not touch the symlink target"
    );
    assert_eq!(
        fs::read_to_string(&canonical).expect("read canonical"),
        original
    );

    rename_in(&canonical, &profiles, "", "Owner").expect("rename default");
    set_avatar_in(&canonical, &profiles, "", Avatar::Ember).expect("avatar default");
    set_pin_in(&canonical, &profiles, "", "2468").expect("pin default");
    assert_eq!(
        verify_pin_in(&canonical, &profiles, "", "2468").expect("verify default"),
        PinVerify::Correct
    );
    set_default_in(&canonical, &profiles, "").expect("select default");
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(&canonical).expect("read canonical"))
            .expect("parse canonical");
    assert_eq!(settings["profile"], "");
    assert_eq!(settings["player"], "mpv");
    assert_eq!(
        fs::read_dir(&outside).expect("read outside").count(),
        0,
        "default profile files stay beside the canonical settings"
    );
    assert!(dir.path().join(PROFILE_METADATA_FILE).is_file());
}
