use std::fs;

#[cfg(unix)]
use super::super::super::error::ServiceError;
use super::super::super::{StateHomeGuard, corrupt_backups};
use super::*;

#[test]
fn list_from_quarantines_garbage_file_once_and_returns_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-watchlist.json");
    let garbage: &[u8] = b"\xff\xfe\x00 not json {";
    fs::write(&path, garbage).expect("write garbage file");

    assert_eq!(list_from(&path).len(), 0);
    assert!(!path.exists(), "corrupt original must be moved aside");

    let backups = corrupt_backups(dir.path(), "vistora-watchlist.json");
    assert_eq!(backups.len(), 1, "exactly one quarantine backup");
    assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);

    assert_eq!(list_from(&path).len(), 0);
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-watchlist.json").len(),
        1
    );
}

#[test]
fn list_from_quarantines_non_array_json() {
    for text in ["{}", "\"nope\"", "42"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-watchlist.json");
        fs::write(&path, text).expect("write non-array file");

        assert!(list_from(&path).is_empty(), "input: {text}");
        assert!(!path.exists(), "non-array original quarantined: {text}");
        let backups = corrupt_backups(dir.path(), "vistora-watchlist.json");
        assert_eq!(backups.len(), 1, "input: {text}");
        assert_eq!(
            fs::read_to_string(&backups[0]).expect("read backup"),
            text,
            "input: {text}"
        );
    }
}

#[test]
fn list_from_missing_file_does_not_quarantine_anything() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-watchlist.json");
    assert_eq!(list_from(&path).len(), 0);
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-watchlist.json").len(),
        0
    );
    assert_eq!(
        fs::read_dir(dir.path()).expect("read dir").count(),
        0,
        "missing-file load must not create files"
    );
}

#[test]
fn watchlist_path_for_profile_keeps_default_canonical_and_nests_named() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = Some(dir.path());
    let canonical_dir = dir.path().join("playr");
    assert_eq!(
        watchlist_path_for_profile(root, None),
        canonical_dir.join("vistora-watchlist.json")
    );
    assert_eq!(
        watchlist_path_for_profile(root, Some("../x")),
        watchlist_path_for_profile(root, None)
    );
    assert_eq!(
        watchlist_path_for_profile(root, Some("")),
        watchlist_path_for_profile(root, None)
    );
    assert_eq!(
        watchlist_path_for_profile(root, Some("alice")),
        canonical_dir
            .join("profiles")
            .join("alice")
            .join("vistora-watchlist.json")
    );
}

#[test]
fn ctx_add_list_contains_remove_round_trips_named_profile_under_temp_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    assert_eq!(
        ctx.path(FILE_NAME),
        dir.path()
            .join("playr")
            .join("profiles")
            .join("alice")
            .join(FILE_NAME)
    );
    let media = MediaRef {
        id: "sintel".to_string(),
        title: "Sintel".to_string(),
        kind: MediaKind::Movie,
        year: Some(2010),
        ..MediaRef::default()
    };

    add(&ctx, &media).expect("add ctx");
    assert!(contains(&ctx, "sintel"));
    let loaded = list(&ctx);
    assert_eq!(loaded.len(), 1, "one watchlist entry: {loaded:?}");
    assert_eq!(loaded[0].id, "sintel");
    assert_eq!(loaded[0].title, "Sintel");
    assert_eq!(loaded[0].kind, MediaKind::Movie);

    remove(&ctx, "sintel").expect("remove ctx");
    assert!(!contains(&ctx, "sintel"));
    assert_eq!(list(&ctx), [] as [WatchlistItem; 0]);
}

#[test]
fn watchlist_snapshots_and_loads_clean_release_display_titles() {
    let media = MediaRef {
        id: "raw-id".to_string(),
        title: "Spider-Man.No.Way.Home.2021.1080p".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("/media/spider.mp4".to_string()),
        ..MediaRef::default()
    };
    let item = WatchlistItem::from(&media);
    assert_eq!(item.title, "Spider-Man No Way Home");
    assert_eq!(item.id, "raw-id");
    assert_eq!(item.play_target.as_deref(), Some("/media/spider.mp4"));
    let old = from_json(&json!({
        "id": "legacy", "title": "Spider Man No Way Home", "kind_label": "movie",
        "year": 2021, "play_target": null, "added_at": 1
    }))
    .expect("parses");
    assert_eq!(old.title, "Spider-Man No Way Home");
    let numbered = from_json(&json!({
        "id": "blade", "title": "Blade Runner 2049", "kind_label": "movie",
        "year": 2017, "play_target": null, "added_at": 2
    }))
    .expect("parses");
    assert_eq!(numbered.title, "Blade Runner 2049");
}

#[test]
fn apply_changes_preserves_unrelated_rows_and_ends_at_latest_intent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let existing = WatchlistItem {
        id: "hidden".to_string(),
        title: "Hidden Existing".to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: Some(2000),
        play_target: None,
        added_at: 1,
    };
    let alice = MediaRef {
        id: "alice".to_string(),
        title: "Alice".to_string(),
        kind: MediaKind::Movie,
        ..MediaRef::default()
    };
    let bob = MediaRef {
        id: "bob".to_string(),
        title: "Bob".to_string(),
        kind: MediaKind::Movie,
        ..MediaRef::default()
    };
    save_to(&ctx.path(FILE_NAME), std::slice::from_ref(&existing)).expect("seed");
    let bob_item = WatchlistItem::from(&bob);
    apply_changes(
        &ctx,
        &[
            WatchlistChange::Add(WatchlistItem::from(&alice)),
            WatchlistChange::Add(bob_item.clone()),
            WatchlistChange::Remove("alice".to_string()),
        ],
    )
    .expect("apply batch");
    let loaded = list(&ctx);
    assert_eq!(
        loaded,
        vec![existing, bob_item],
        "unrelated hidden row is preserved and add+remove ends at the latest intent"
    );
}

#[test]
fn apply_changes_keeps_named_profiles_isolated() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let alice_ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let bob_ctx = ProfileContext::from_validated_slug(Some("bob".to_string()));
    let media = MediaRef {
        id: "shared-id".to_string(),
        title: "Shared".to_string(),
        kind: MediaKind::Movie,
        ..MediaRef::default()
    };
    apply_changes(
        &alice_ctx,
        &[WatchlistChange::Add(WatchlistItem::from(&media))],
    )
    .expect("alice add");
    assert!(contains(&alice_ctx, "shared-id"));
    assert!(!contains(&bob_ctx, "shared-id"));
    assert_eq!(list(&bob_ctx), [] as [WatchlistItem; 0]);
}

#[cfg(unix)]
#[test]
fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside tempdir");
    let profiles = dir.path().join("profiles");
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("plant symlink");
    let path = profiles.join("alice").join("vistora-watchlist.json");

    let result = save_to(&path, &[]);
    assert!(result.is_err(), "symlinked profile dir must be rejected");
    assert!(
        matches!(result, Err(ServiceError::Containment(_))),
        "symlinked profile dir must fail with Containment: {result:?}"
    );
    assert!(
        !outside.path().join("vistora-watchlist.json").exists(),
        "no write may escape through the symlink"
    );
}

#[cfg(unix)]
#[test]
fn save_to_does_not_follow_symlink_at_old_fixed_temp_name() {
    let dir = tempfile::tempdir().expect("tempdir");
    let victim = dir.path().join("victim.txt");
    fs::write(&victim, "victim").expect("write victim");
    let path = dir.path().join("vistora-watchlist.json");
    let old_temp = path.with_extension("json.tmp");
    std::os::unix::fs::symlink(&victim, &old_temp).expect("plant temp symlink");

    save_to(&path, &[]).expect("save_to");

    assert_eq!(
        fs::read_to_string(&victim).expect("read victim"),
        "victim",
        "pre-planted temp symlink must not be followed"
    );
    assert_eq!(list_from(&path), [] as [WatchlistItem; 0]);
    assert!(path.exists());
}

#[test]
fn added_at_round_trips_and_defaults_to_zero_for_old_entries() {
    let item = WatchlistItem {
        id: "a".to_string(),
        title: "Sintel".to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: Some(2010),
        play_target: None,
        added_at: 1_700_000_000,
    };
    let saved = to_json(&item);
    assert!(
        saved.get("kind").is_none(),
        "structured kind not persisted: {saved}"
    );
    let loaded = from_json(&saved).expect("round-trip parses");
    assert_eq!(loaded, item);
    let old = from_json(&json!({
        "id": "b", "title": "Old", "kind_label": "movie",
        "year": 2001, "play_target": null,
    }))
    .expect("old entry parses");
    assert_eq!(old.added_at, 0);
}

#[test]
fn list_from_valid_array_with_one_bad_entry_does_not_quarantine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-watchlist.json");
    let text = r#"[
        {"id":"a","title":"Sintel","kind_label":"movie","year":2010,"play_target":null},
        {"title":"Broken"}
    ]"#;
    fs::write(&path, text).expect("write watchlist file");

    let loaded = list_from(&path);
    assert_eq!(
        loaded,
        vec![WatchlistItem {
            id: "a".to_string(),
            title: "Sintel".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: Some(2010),
            play_target: None,
            added_at: 0,
        }]
    );
    assert!(path.exists(), "partially valid file stays in place");
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-watchlist.json").len(),
        0
    );
}

#[test]
fn legacy_json_loads_structured_kind_from_kind_label() {
    let series = from_json(&json!({
        "id": "a", "title": "Dark", "kind_label": "series",
        "year": 2017, "play_target": null, "added_at": 5,
    }))
    .expect("legacy series entry parses");
    assert_eq!(series.kind, MediaKind::Series);
    assert_eq!(series.kind_label, "series");

    let unknown = from_json(&json!({
        "id": "b", "title": "Show", "kind_label": "podcast",
        "year": null, "play_target": null,
    }))
    .expect("unknown-label entry parses");
    assert_eq!(unknown.kind, MediaKind::Generic);
    assert_eq!(unknown.kind_label, "podcast");

    let episode = from_json(&json!({
        "id": "c", "title": "Episode One", "kind_label": "episode",
        "year": null, "play_target": null,
    }))
    .expect("episode-label entry parses");
    assert_eq!(episode.kind, MediaKind::Episode);

    let saved = to_json(&series);
    assert!(
        saved.get("kind").is_none(),
        "to_json still writes only kind_label: {saved}"
    );
    assert_eq!(saved["kind_label"], "series");
    assert_eq!(to_json(&unknown)["kind_label"], "podcast");
    assert_eq!(to_json(&episode)["kind_label"], "episode");
    assert_eq!(
        from_json(&to_json(&unknown))
            .expect("podcast round-trips")
            .kind,
        MediaKind::Generic
    );
    assert_eq!(
        from_json(&to_json(&episode))
            .expect("episode round-trips")
            .kind,
        MediaKind::Episode
    );
}
