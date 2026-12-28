use std::fs;

use super::super::super::{StateHomeGuard, corrupt_backups};
use super::*;
use crate::services::ExternalIds;

fn media(id: &str, title: &str, tmdb: Option<&str>, genres: &[&str]) -> MediaRef {
    MediaRef {
        id: id.to_string(),
        title: title.to_string(),
        kind: MediaKind::Movie,
        external_ids: ExternalIds {
            tmdb: tmdb.map(ToString::to_string),
            ..ExternalIds::default()
        },
        genres: genres.iter().map(ToString::to_string).collect(),
        play_target: Some(format!("{title} target")),
        ..MediaRef::default()
    }
}

#[test]
fn round_trip_set_switch_by_tmdb_and_clear() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(RATINGS_FILE);
    let fav = media(
        "cand-fav",
        "Fav Film",
        Some("42"),
        &["Drama", "drama", " Sci-Fi "],
    );

    let saved = set_in(&path, &fav, RatingValue::Like).expect("set like");
    assert_eq!(saved.value, RatingValue::Like);
    assert_eq!(saved.tmdb_id.as_deref(), Some("42"));
    assert_eq!(saved.genres, ["Drama", "Sci-Fi"]);

    let loaded = list_from(&path);
    assert_eq!(loaded, vec![saved]);
    assert_eq!(rating_for(&loaded, &fav), Some(RatingValue::Like));
    let renamed = media("local-copy", "Fav Film (2020)", Some("42"), &[]);
    assert_eq!(rating_for(&loaded, &renamed), Some(RatingValue::Like));
    assert_eq!(
        rating_for(&loaded, &media("x", "fav film!", None, &[])),
        Some(RatingValue::Like)
    );

    set_in(&path, &renamed, RatingValue::Dislike).expect("set dislike");
    let loaded = list_from(&path);
    assert_eq!(loaded.len(), 1, "one rating per title: {loaded:?}");
    assert_eq!(loaded[0].value, RatingValue::Dislike);
    assert_eq!(loaded[0].id, "local-copy");

    clear_in(&path, &fav).expect("clear");
    assert_eq!(list_from(&path), [] as [RatingItem; 0]);
    assert_eq!(rating_for(&list_from(&path), &fav), None);
}

#[test]
fn apply_changes_coalesces_batch_and_ends_at_latest_rating() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let other = media("other", "Other Film", None, &[]);
    let fav = media("fav", "Fav Film", Some("42"), &["Drama"]);
    set(&ctx, &other, RatingValue::Dislike).expect("seed other");

    apply_changes(
        &ctx,
        &[
            RatingChange::Set {
                media: fav.clone(),
                value: RatingValue::Like,
            },
            RatingChange::Set {
                media: fav.clone(),
                value: RatingValue::Dislike,
            },
            RatingChange::Clear {
                media: other.clone(),
            },
        ],
    )
    .expect("apply batch");

    let loaded = list(&ctx);
    assert_eq!(loaded.len(), 1, "batch ends at latest state: {loaded:?}");
    assert_eq!(loaded[0].id, "fav");
    assert_eq!(loaded[0].value, RatingValue::Dislike);
}

#[test]
fn apply_changes_preserves_unrelated_and_named_profile_isolation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let alice = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let bob = ProfileContext::from_validated_slug(Some("bob".to_string()));
    let keep = media("keep", "Keep Film", None, &[]);
    let shared = media("shared", "Shared Film", None, &[]);
    set(&alice, &keep, RatingValue::Like).expect("seed alice");
    save_to(&bob.path(RATINGS_FILE), &[]).expect("seed bob empty");

    apply_changes(
        &alice,
        &[RatingChange::Set {
            media: shared.clone(),
            value: RatingValue::Dislike,
        }],
    )
    .expect("alice batch");
    let loaded = list(&alice);
    assert_eq!(loaded.len(), 2);
    assert_eq!(rating_for(&loaded, &keep), Some(RatingValue::Like));
    assert!(list(&bob).is_empty(), "bob's file stays isolated");
}

#[test]
fn in_memory_helpers_match_persistence_rules() {
    let fav = media("fav", "Fav Film", Some("42"), &["Drama"]);
    let renamed = media("copy", "Fav Film", Some("42"), &[]);
    let mut items = Vec::new();
    let saved = apply_set_in_memory(&mut items, &fav, RatingValue::Like).expect("set");
    assert_eq!(items, vec![saved.clone()]);
    apply_set_in_memory(&mut items, &renamed, RatingValue::Dislike).expect("replace");
    assert_eq!(items.len(), 1, "same TMDB id replaces the row");
    assert_eq!(items[0].id, "copy");
    apply_clear_in_memory(&mut items, &fav);
    assert!(items.is_empty(), "clear matches by TMDB id");
    let blank = media("   ", "No Id", None, &[]);
    assert!(apply_set_in_memory(&mut items, &blank, RatingValue::Like).is_err());
    assert!(items.is_empty(), "invalid id changes nothing");
}

#[test]
fn blank_id_rating_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(RATINGS_FILE);
    let blank = media("   ", "No Id", None, &[]);
    assert!(set_in(&path, &blank, RatingValue::Like).is_err());
    assert!(!path.exists(), "rejected rating writes nothing");
}

#[test]
fn list_from_quarantines_garbage_once_and_returns_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(RATINGS_FILE);
    let garbage: &[u8] = b"\xff\xfe\x00 not json {";
    fs::write(&path, garbage).expect("write garbage");

    assert_eq!(list_from(&path), [] as [RatingItem; 0]);
    assert!(!path.exists(), "corrupt original moved aside");
    let backups = corrupt_backups(dir.path(), RATINGS_FILE);
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);
    assert_eq!(list_from(&path), [] as [RatingItem; 0]);
    assert_eq!(corrupt_backups(dir.path(), RATINGS_FILE).len(), 1);
}

#[test]
fn list_from_quarantines_non_array_and_ignores_missing() {
    for text in ["{}", "\"nope\"", "42"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(RATINGS_FILE);
        fs::write(&path, text).expect("write");
        assert!(list_from(&path).is_empty(), "input {text}");
        assert_eq!(corrupt_backups(dir.path(), RATINGS_FILE).len(), 1);
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(RATINGS_FILE);
    assert_eq!(list_from(&path), [] as [RatingItem; 0]);
    assert_eq!(
        fs::read_dir(dir.path()).expect("read dir").count(),
        0,
        "missing-file load must not create files"
    );
}

#[test]
fn list_from_sanitizes_bad_entries_without_quarantine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(RATINGS_FILE);
    let overlong = "x".repeat(MAX_RATING_ID_CHARS + 1);
    let text = format!(
        r#"[
                {{"id":"a","title":"Fav","kind_label":"movie","year":2001,"play_target":"Fav","tmdb_id":"42","genres":["Drama","drama",""],"episode_label":null,"value":"like"}},
                {{"id":"a","title":"Duplicate Id","kind_label":"movie","year":null,"play_target":null,"tmdb_id":null,"genres":[],"episode_label":null,"value":"dislike"}},
                {{"id":"b","title":"Bad Value","kind_label":"movie","year":null,"play_target":null,"tmdb_id":null,"genres":[],"episode_label":null,"value":"meh"}},
                {{"id":"  ","title":"Blank Id","kind_label":"movie","year":null,"play_target":null,"tmdb_id":null,"genres":[],"episode_label":null,"value":"like"}},
                {{"id":"{overlong}","title":"Overlong","kind_label":"movie","year":null,"play_target":null,"tmdb_id":null,"genres":[],"episode_label":null,"value":"like"}},
                {{"title":"No Id Key","value":"like"}}
            ]"#
    );
    fs::write(&path, text).expect("write");
    let loaded = list_from(&path);
    assert_eq!(loaded.len(), 1, "{loaded:?}");
    assert_eq!(loaded[0].id, "a");
    assert_eq!(loaded[0].value, RatingValue::Like, "first entry wins");
    assert_eq!(loaded[0].genres, ["Drama"]);
    assert_eq!(loaded[0].kind, MediaKind::Movie);
    assert!(path.exists(), "partially valid file stays");
    assert_eq!(corrupt_backups(dir.path(), RATINGS_FILE).len(), 0);
}

#[test]
fn legacy_json_loads_structured_kind_from_kind_label() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(RATINGS_FILE);
    let text = r#"[
            {"id":"series-1","title":"Series One","kind_label":"series","value":"like"},
            {"id":"episode-1","title":"Episode One","kind_label":"episode","value":"like"},
            {"id":"podcast-1","title":"Podcast One","kind_label":"podcast","value":"dislike"},
            {"id":"missing-1","title":"Missing Label","value":"like"}
        ]"#;
    fs::write(&path, text).expect("write");
    let loaded = list_from(&path);
    assert_eq!(loaded.len(), 4, "{loaded:?}");
    assert_eq!(loaded[0].kind, MediaKind::Series);
    assert_eq!(loaded[0].kind_label, "series");
    assert_eq!(loaded[1].kind, MediaKind::Episode);
    assert_eq!(loaded[1].kind_label, "episode");
    assert_eq!(loaded[2].kind, MediaKind::Generic);
    assert_eq!(loaded[2].kind_label, "podcast");
    assert_eq!(loaded[3].kind, MediaKind::Generic);
    assert_eq!(loaded[3].kind_label, "");
    for (item, expected_spelling) in loaded.iter().zip(["series", "episode", "podcast", ""]) {
        let json = to_json(item);
        assert!(
            json.get("kind").is_none(),
            "to_json must not persist structured kind: {json}"
        );
        assert_eq!(
            json.get("kind_label").and_then(serde_json::Value::as_str),
            Some(expected_spelling),
            "item {} spelling preserved byte-for-byte",
            item.id
        );
        assert_eq!(
            from_json(&json).expect("round-trip parses").kind,
            item.kind,
            "item {} kind round-trips",
            item.id
        );
    }
}

#[test]
fn new_sets_structured_kind_mirroring_media_kind() {
    let episode_media = MediaRef {
        id: "episode-1".to_string(),
        title: "Episode One".to_string(),
        kind: MediaKind::Episode,
        episode_label: Some("S01E02".to_string()),
        ..MediaRef::default()
    };
    let episode = RatingItem::new(&episode_media, RatingValue::Like);
    assert_eq!(episode.kind, MediaKind::Episode);
    assert_eq!(episode.kind_label, "series");
    assert_eq!(episode.episode_label.as_deref(), Some("S01E02"));

    let movie_media = MediaRef {
        id: "movie-1".to_string(),
        title: "Movie One".to_string(),
        kind: MediaKind::Movie,
        ..MediaRef::default()
    };
    let movie = RatingItem::new(&movie_media, RatingValue::Dislike);
    assert_eq!(movie.kind, MediaKind::Movie);
    assert_eq!(movie.kind_label, "movie");
}

#[test]
fn set_in_enforces_max_ratings_but_allows_replacement_at_limit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(RATINGS_FILE);
    let seeded: Vec<RatingItem> = (0..MAX_RATINGS)
        .map(|index| RatingItem {
            id: format!("seed-{index}"),
            title: format!("Seed {index}"),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: None,
            play_target: None,
            tmdb_id: None,
            genres: Vec::new(),
            episode_label: None,
            value: RatingValue::Like,
        })
        .collect();
    save_to(&path, &seeded).expect("seed at limit");

    let error = set_in(
        &path,
        &media("overflow", "Overflow", None, &[]),
        RatingValue::Like,
    )
    .expect_err("over limit");
    assert!(
        matches!(&error, ServiceError::Validation(text) if text.contains("at most")),
        "{error:?}"
    );
    assert_eq!(list_from(&path).len(), MAX_RATINGS);

    set_in(
        &path,
        &media("seed-0", "Seed 0", None, &[]),
        RatingValue::Dislike,
    )
    .expect("replace at limit");
    let loaded = list_from(&path);
    assert_eq!(loaded.len(), MAX_RATINGS);
    assert_eq!(
        loaded
            .iter()
            .filter(|i| i.value == RatingValue::Dislike)
            .count(),
        1
    );
}

#[test]
fn per_profile_paths_are_isolated() {
    let dir = tempfile::tempdir().expect("tempdir");
    let alice = dir.path().join("profiles/alice").join(RATINGS_FILE);
    let bob = dir.path().join("profiles/bob").join(RATINGS_FILE);
    set_in(&alice, &media("a", "Alpha", None, &[]), RatingValue::Like).expect("alice");
    set_in(&bob, &media("a", "Alpha", None, &[]), RatingValue::Dislike).expect("bob");

    clear_in(&alice, &media("a", "Alpha", None, &[])).expect("clear alice");
    assert_eq!(list_from(&alice), [] as [RatingItem; 0]);
    assert_eq!(list_from(&bob)[0].value, RatingValue::Dislike);
}

#[test]
fn ratings_path_for_profile_keeps_default_canonical_and_nests_named() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = Some(dir.path());
    let canonical_dir = dir.path().join("playr");
    assert_eq!(
        ratings_path_for_profile(root, None),
        canonical_dir.join(RATINGS_FILE)
    );
    assert_eq!(
        ratings_path_for_profile(root, Some("../x")),
        ratings_path_for_profile(root, None)
    );
    assert_eq!(
        ratings_path_for_profile(root, Some("alice")),
        canonical_dir
            .join("profiles")
            .join("alice")
            .join(RATINGS_FILE)
    );
}

#[test]
fn ctx_set_list_clear_round_trips_named_profile_under_temp_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    assert_eq!(
        ctx.path(RATINGS_FILE),
        dir.path()
            .join("playr")
            .join("profiles")
            .join("alice")
            .join(RATINGS_FILE)
    );
    let fav = media("cand-fav", "Fav Film", Some("42"), &["Drama"]);

    let saved = set(&ctx, &fav, RatingValue::Like).expect("set ctx");
    assert_eq!(list(&ctx), vec![saved]);
    assert_eq!(rating_for(&list(&ctx), &fav), Some(RatingValue::Like));

    clear(&ctx, &fav).expect("clear ctx");
    assert_eq!(list(&ctx), [] as [RatingItem; 0]);
    assert_eq!(rating_for(&list(&ctx), &fav), None);
}

#[cfg(unix)]
#[test]
fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside");
    let profiles = dir.path().join("profiles");
    fs::create_dir_all(&profiles).expect("mkdir");
    std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("symlink");
    let path = profiles.join("alice").join(RATINGS_FILE);
    let result = save_to(&path, &[]);
    assert!(result.is_err(), "symlinked profile dir must be rejected");
    assert!(
        matches!(result, Err(ServiceError::Containment(_))),
        "symlinked profile dir must fail with Containment: {result:?}"
    );
    assert!(!outside.path().join(RATINGS_FILE).exists());
}
