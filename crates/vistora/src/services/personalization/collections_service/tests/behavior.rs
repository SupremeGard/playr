use super::*;

#[test]
fn round_trip_create_add_move_remove_rename_delete_persists_each_step() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = alice_path(dir.path());

    let created = create_in(&path, "  Sci-Fi   Favourites ").expect("create");
    assert_eq!(created.name, "Sci-Fi Favourites");
    assert_ne!(created.id, "");
    assert!(created.created_at.is_some());
    assert_eq!(created.members, [] as [CollectionMember; 0]);
    assert_eq!(list_from(&path), vec![created.clone()]);

    add_member_in(&path, &created.id, &media("a", "Alpha")).expect("add a");
    add_member_in(&path, &created.id, &media("b", "Beta")).expect("add b");
    add_member_in(&path, &created.id, &media("c", "Gamma")).expect("add c");
    let loaded = list_from(&path);
    assert_eq!(loaded.len(), 1);
    assert_eq!(ids(&loaded[0]), ["a", "b", "c"]);
    for member in &loaded[0].members {
        assert_eq!(member.kind, MediaKind::Movie, "member {} kind", member.id);
    }

    let error =
        add_member_in(&path, &created.id, &media("a", "Alpha")).expect_err("duplicate rejected");
    assert!(
        matches!(&error, ServiceError::Validation(text) if text.contains("already")),
        "{error:?}"
    );
    assert_eq!(ids(&list_from(&path)[0]), ["a", "b", "c"]);

    let moved = move_member_in(&path, &created.id, "c", MoveDirection::Up).expect("c up");
    assert_eq!(ids(&moved), ["a", "c", "b"]);
    let moved = move_member_in(&path, &created.id, "c", MoveDirection::Up).expect("c up");
    assert_eq!(ids(&moved), ["c", "a", "b"]);
    let moved = move_member_in(&path, &created.id, "c", MoveDirection::Up).expect("edge");
    assert_eq!(ids(&moved), ["c", "a", "b"], "edge move is a no-op");
    let moved = move_member_in(&path, &created.id, "a", MoveDirection::Down).expect("a down");
    assert_eq!(ids(&moved), ["c", "b", "a"]);
    assert_eq!(ids(&list_from(&path)[0]), ["c", "b", "a"]);

    let after = remove_member_in(&path, &created.id, "b").expect("remove b");
    assert_eq!(ids(&after), ["c", "a"]);
    assert!(remove_member_in(&path, &created.id, "b").is_err());

    let renamed = rename_in(&path, &created.id, "Weekend Watch").expect("rename");
    assert_eq!(renamed.name, "Weekend Watch");
    assert_eq!(renamed.id, created.id, "id is stable across rename");
    assert_eq!(list_from(&path)[0].name, "Weekend Watch");
    assert!(rename_in(&path, &created.id, "   ").is_err());
    assert!(rename_in(&path, &created.id, &"x".repeat(81)).is_err());
    assert!(rename_in(&path, "no-such-id", "Name").is_err());

    let toggled = toggle_member_in(&path, &created.id, &media("d", "Delta")).expect("toggle add");
    assert_eq!(ids(&toggled), ["c", "a", "d"]);
    let toggled =
        toggle_member_in(&path, &created.id, &media("d", "Delta")).expect("toggle remove");
    assert_eq!(ids(&toggled), ["c", "a"]);

    delete_in(&path, &created.id).expect("delete");
    assert_eq!(list_from(&path), [] as [Collection; 0]);
    assert!(delete_in(&path, &created.id).is_err());
}

#[test]
fn create_with_member_in_creates_and_seeds_one_member() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = alice_path(dir.path());
    let created =
        create_with_member_in(&path, "First", &media("a", "Alpha")).expect("create with member");
    assert_eq!(ids(&created), ["a"]);
    assert_eq!(created.members[0].title, "Alpha");
    assert_eq!(ids(&list_from(&path)[0]), ["a"]);
    assert_eq!(
        list_from(&path)[0].members[0].kind,
        MediaKind::Movie,
        "reloaded member kind"
    );
}

#[test]
fn pure_ordering_ops_are_deterministic() {
    let mut collection = Collection {
        id: "c1".to_string(),
        name: "List".to_string(),
        members: Vec::new(),
        created_at: None,
    };
    collection.add_member(&media("a", "Alpha")).expect("add a");
    collection.add_member(&media("b", "Beta")).expect("add b");
    assert!(collection.add_member(&media("a", "Alpha")).is_err());
    assert_eq!(ids(&collection), ["a", "b"]);
    assert!(collection.contains_member("b"));
    assert!(!collection.contains_member("zzz"));
    assert_eq!(collection.member_index("b"), Some(1));

    assert!(
        collection
            .toggle_member(&media("c", "Gamma"))
            .expect("toggle add")
    );
    assert_eq!(ids(&collection), ["a", "b", "c"]);
    assert!(
        !collection
            .toggle_member(&media("b", "Beta"))
            .expect("toggle remove")
    );
    assert_eq!(ids(&collection), ["a", "c"]);

    assert!(!collection.move_member("a", MoveDirection::Up));
    assert!(!collection.move_member("c", MoveDirection::Down));
    assert!(!collection.move_member("zzz", MoveDirection::Up));
    assert!(collection.move_member("c", MoveDirection::Up));
    assert_eq!(ids(&collection), ["c", "a"]);

    assert!(collection.remove_member("c"));
    assert!(!collection.remove_member("c"));
    assert_eq!(ids(&collection), ["a"]);
}

#[test]
fn sanitize_collection_name_trims_folds_controls_and_enforces_limits() {
    assert_eq!(
        sanitize_collection_name("  My\tList\nName ").expect("normalize"),
        "My List Name"
    );
    for blank in ["", "   ", "\t\n"] {
        assert!(sanitize_collection_name(blank).is_err(), "input {blank:?}");
    }
    let exactly_max = "é".repeat(MAX_COLLECTION_NAME_CHARS);
    assert_eq!(
        sanitize_collection_name(&exactly_max).expect("at limit ok"),
        exactly_max
    );
    let over_max = "é".repeat(MAX_COLLECTION_NAME_CHARS + 1);
    assert!(sanitize_collection_name(&over_max).is_err());
}

#[test]
fn create_enforces_collection_and_member_limits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = alice_path(dir.path());

    let seeded: Vec<Collection> = (0..MAX_COLLECTIONS)
        .map(|index| Collection {
            id: format!("seed-{index}"),
            name: format!("Seed {index}"),
            members: Vec::new(),
            created_at: None,
        })
        .collect();
    save_to(&path, &seeded).expect("seed at limit");
    let error = create_in(&path, "One Too Many").expect_err("collection limit");
    assert!(
        matches!(&error, ServiceError::Validation(text) if text.contains("at most")),
        "{error:?}"
    );
    assert_eq!(list_from(&path).len(), MAX_COLLECTIONS);

    let mut collection = Collection {
        id: "big".to_string(),
        name: "Big".to_string(),
        members: Vec::new(),
        created_at: None,
    };
    for index in 0..MAX_MEMBERS_PER_COLLECTION {
        collection
            .add_member(&media(&format!("m{index}"), "Title"))
            .expect("add within limit");
    }
    let error = collection
        .add_member(&media("overflow", "Title"))
        .expect_err("member limit");
    assert!(
        matches!(&error, ServiceError::Validation(text) if text.contains("at most")),
        "{error:?}"
    );
    assert_eq!(collection.members.len(), MAX_MEMBERS_PER_COLLECTION);
}
