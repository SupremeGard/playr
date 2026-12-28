use super::*;

#[test]
fn list_from_quarantines_garbage_once_and_returns_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-collections.json");
    let garbage: &[u8] = b"\xff\xfe\x00 not json {";
    fs::write(&path, garbage).expect("write garbage file");

    assert_eq!(list_from(&path), [] as [Collection; 0]);
    assert!(!path.exists(), "corrupt original must be moved aside");
    let backups = corrupt_backups(dir.path(), "vistora-collections.json");
    assert_eq!(backups.len(), 1, "exactly one quarantine backup");
    assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);

    assert_eq!(list_from(&path), [] as [Collection; 0]);
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-collections.json").len(),
        1
    );
}

#[test]
fn list_from_quarantines_non_array_json_and_ignores_missing_file() {
    for text in ["{}", "\"nope\"", "42"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-collections.json");
        fs::write(&path, text).expect("write non-array file");
        assert!(list_from(&path).is_empty(), "input: {text}");
        assert!(!path.exists(), "non-array original quarantined: {text}");
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-collections.json").len(),
            1,
            "input: {text}"
        );
    }

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-collections.json");
    assert_eq!(list_from(&path), [] as [Collection; 0]);
    assert_eq!(
        fs::read_dir(dir.path()).expect("read dir").count(),
        0,
        "missing-file load must not create files"
    );
}

#[test]
fn legacy_json_loads_structured_kind_from_kind_label() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-collections.json");
    let text = r#"[
        {"id":"c1","name":"List","created_at":null,"members":[
            {"id":"s1","title":"Series One","kind_label":"series","year":2020,"play_target":null},
            {"id":"p1","title":"Podcast One","kind_label":"podcast","year":null,"play_target":null},
            {"id":"e1","title":"Empty Label","kind_label":"","year":null,"play_target":null}
        ]}
    ]"#;
    fs::write(&path, text).expect("write collections file");

    let loaded = list_from(&path);
    assert_eq!(loaded.len(), 1);
    let members = &loaded[0].members;
    assert_eq!(members.len(), 3);
    assert_eq!(members[0].kind, MediaKind::Series, "series label kind");
    assert_eq!(members[0].kind_label, "series");
    assert_eq!(
        members[1].kind,
        MediaKind::Generic,
        "unknown label kind: {:?}",
        members[1].kind_label
    );
    assert_eq!(members[1].kind_label, "podcast");
    assert_eq!(
        members[2].kind,
        MediaKind::Generic,
        "empty label kind: {:?}",
        members[2].kind_label
    );
    assert_eq!(members[2].kind_label, "");

    for (member, expected_spelling) in members.iter().zip(["series", "podcast", ""]) {
        let json = member_to_json(member);
        let object = json.as_object().expect("member object");
        assert!(
            !object.contains_key("kind"),
            "member {} must not persist kind: {object:?}",
            member.id
        );
        assert_eq!(
            object.get("kind_label"),
            Some(&Value::String(expected_spelling.to_string())),
            "member {} label verbatim",
            member.id
        );
        assert_eq!(
            member_from_json(&json).expect("round-trip parses").kind,
            member.kind,
            "member {} kind round-trips",
            member.id
        );
    }
}

#[test]
fn producer_and_watchlist_conversion_keep_structured_kind_without_regenerating_label() {
    let episode = MediaRef {
        id: "ep1".to_string(),
        title: "Episode One".to_string(),
        kind: MediaKind::Episode,
        ..MediaRef::default()
    };
    let member = CollectionMember::from(&episode);
    assert_eq!(member.kind, MediaKind::Episode);
    assert_eq!(member.kind_label, "series");

    let item = WatchlistItem::from(&member);
    assert_eq!(
        item.kind,
        MediaKind::Episode,
        "watchlist kind must not collapse to Series via the label"
    );
    assert_eq!(item.kind_label, "series");
}

#[test]
fn member_ids_only_from_json_fallback_kind_is_generic() {
    let value = serde_json::json!({
        "id": "c1",
        "name": "List",
        "member_ids": ["a", "b"]
    });
    let loaded = from_json(&value).expect("member_ids-only collection loads");
    assert_eq!(loaded.members.len(), 2);
    for member in &loaded.members {
        assert_eq!(
            member.kind,
            MediaKind::Generic,
            "member {} fallback kind",
            member.id
        );
        assert_eq!(member.kind_label, "", "member {} fallback label", member.id);
    }
}

#[test]
fn list_from_valid_array_sanitizes_bad_entries_without_quarantine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-collections.json");
    let text = r#"[
        {"id":"c1","name":"  Keep   Me ","created_at":42,"members":[
            {"id":"a","title":"Alpha","kind_label":"movie","year":2001,"play_target":"Alpha"},
            {"id":"a","title":"Duplicate","kind_label":"movie","year":2002,"play_target":null},
            {"id":"  ","title":"Blank","kind_label":"movie","year":null,"play_target":null},
            {"title":"No id"}
        ]},
        {"id":"c2","created_at":null,"members":[]},
        {"id":"c1","name":"Duplicate Id","created_at":null,"members":[]}
    ]"#;
    fs::write(&path, text).expect("write collections file");

    let loaded = list_from(&path);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].name, "Keep Me");
    assert_eq!(loaded[0].created_at, Some(42));
    assert_eq!(ids(&loaded[0]), ["a"]);
    assert_eq!(loaded[0].members[0].title, "Alpha");
    assert!(path.exists(), "partially valid file stays in place");
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-collections.json").len(),
        0
    );
}

#[test]
fn per_profile_files_are_isolated_and_delete_never_touches_the_other_profile() {
    let dir = tempfile::tempdir().expect("tempdir");
    let alice = dir
        .path()
        .join("profiles")
        .join("alice")
        .join("vistora-collections.json");
    let bob = dir
        .path()
        .join("profiles")
        .join("bob")
        .join("vistora-collections.json");

    let alice_collection = create_in(&alice, "Alice List").expect("create alice");
    add_member_in(&alice, &alice_collection.id, &media("a", "Alpha")).expect("alice add");
    let bob_collection = create_in(&bob, "Alice List").expect("create bob");
    add_member_in(&bob, &bob_collection.id, &media("b", "Beta")).expect("bob add");

    delete_in(&alice, &alice_collection.id).expect("delete alice collection");
    assert!(list_from(&alice).is_empty(), "alice collection deleted");
    let bob_loaded = list_from(&bob);
    assert_eq!(bob_loaded.len(), 1, "bob's collections untouched");
    assert_eq!(ids(&bob_loaded[0]), ["b"]);

    assert!(delete_in(&alice, &bob_collection.id).is_err());
    assert_eq!(list_from(&bob).len(), 1);
}

#[test]
fn collections_path_for_profile_keeps_default_canonical_and_nests_named() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = Some(dir.path());
    let canonical_dir = dir.path().join("playr");
    assert_eq!(
        collections_path_for_profile(root, None),
        canonical_dir.join("vistora-collections.json")
    );
    assert_eq!(
        collections_path_for_profile(root, Some("../x")),
        collections_path_for_profile(root, None)
    );
    assert_eq!(
        collections_path_for_profile(root, Some("")),
        collections_path_for_profile(root, None)
    );
    assert_eq!(
        collections_path_for_profile(root, Some("alice")),
        canonical_dir
            .join("profiles")
            .join("alice")
            .join("vistora-collections.json")
    );
}

#[test]
fn ctx_create_list_delete_round_trips_named_profile_under_temp_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    assert_eq!(
        ctx.path(COLLECTIONS_FILE),
        dir.path()
            .join("playr")
            .join("profiles")
            .join("alice")
            .join(COLLECTIONS_FILE)
    );

    let created = create(&ctx, "Trip").expect("create ctx");
    let loaded = list(&ctx);
    assert_eq!(loaded, vec![created.clone()], "one collection: {loaded:?}");
    assert_eq!(loaded[0].name, "Trip");

    delete(&ctx, &created.id).expect("delete ctx");
    assert_eq!(list(&ctx), [] as [Collection; 0]);
}

#[cfg(unix)]
#[test]
fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside tempdir");
    let profiles = dir.path().join("profiles");
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("plant symlink");
    let path = profiles.join("alice").join("vistora-collections.json");

    let result = save_to(&path, &[]);
    assert!(result.is_err(), "symlinked profile dir must be rejected");
    assert!(
        matches!(result, Err(ServiceError::Containment(_))),
        "symlinked profile dir must fail with Containment: {result:?}"
    );
    assert!(
        !outside.path().join("vistora-collections.json").exists(),
        "no write may escape through the symlink"
    );
}
