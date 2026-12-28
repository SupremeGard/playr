use super::*;

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collections_summaries_cache_and_delete_confirmation(cx: &mut gpui_kit::TestAppContext) {
    let mut state = collections_state_fixture(cx);
    let visibility = VisibilityPolicy::new(visibility_service::Visibility::Enforce);
    assert!(
        state.cached_summaries(5, 7, visibility).is_none(),
        "an empty memo misses"
    );
    let summaries = vec![
        super::super::super::super::components::collections::CollectionSummary {
            id: "stale".to_string(),
            name: "Stale".to_string(),
            poster_path: None,
            member_count: 0,
        },
    ];
    state.remember_summaries(5, 7, visibility, &summaries);
    assert_eq!(
        state.cached_summaries(5, 7, visibility),
        Some(summaries.clone()),
        "remembered summaries hit under the same keys"
    );
    assert!(
        state.cached_summaries(6, 7, visibility).is_none(),
        "a watchlist rev bump misses"
    );
    assert!(
        state.cached_summaries(5, 8, visibility).is_none(),
        "a pool rev bump misses"
    );

    assert!(
        state.delete_confirmation("stale").is_none(),
        "no pending target confirms nothing"
    );
    state.collection_delete_target = Some("stale".to_string());
    let confirmation = state
        .delete_confirmation("stale")
        .expect("the pending target confirms");
    assert_eq!(confirmation.name, "Stale", "confirmation carries the name");
    assert!(
        !confirmation.was_selected,
        "the fixture collection is not selected"
    );
    assert!(
        state.delete_confirmation("other").is_none(),
        "a different id does not confirm"
    );
    state.selected_collection = Some("stale".to_string());
    assert!(
        state
            .delete_confirmation("stale")
            .expect("still the pending target")
            .was_selected,
        "the open collection reports was_selected"
    );
}

#[test]
fn collection_summaries_cache_is_current_only_for_the_same_keys() {
    let cache = CollectionSummariesCache {
        collections_rev: 3,
        watchlist_rev: 5,
        pool_rev: 7,
        visibility: VisibilityPolicy::new(visibility_service::Visibility::Enforce),
        summaries: Vec::new(),
    };
    assert!(
        cache.is_current(
            3,
            5,
            7,
            VisibilityPolicy::new(visibility_service::Visibility::Enforce)
        ),
        "same collections/watchlist/pool revs + override hits"
    );
    assert!(
        !cache.is_current(
            4,
            5,
            7,
            VisibilityPolicy::new(visibility_service::Visibility::Enforce)
        ),
        "collections reload must miss"
    );
    assert!(
        !cache.is_current(
            3,
            6,
            7,
            VisibilityPolicy::new(visibility_service::Visibility::Enforce)
        ),
        "watchlist reload must miss"
    );
    assert!(
        !cache.is_current(
            3,
            5,
            8,
            VisibilityPolicy::new(visibility_service::Visibility::Enforce)
        ),
        "pool change must miss"
    );
    assert!(
        !cache.is_current(
            3,
            5,
            7,
            VisibilityPolicy::new(visibility_service::Visibility::Allow)
        ),
        "admin override change must miss"
    );
    assert!(
        !cache.is_current(
            2,
            4,
            6,
            VisibilityPolicy::new(visibility_service::Visibility::Allow)
        ),
        "any other key must miss"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn collections_members_or_compute_caches_by_key(cx: &mut gpui_kit::TestAppContext) {
    use std::cell::Cell;

    let state = collections_state_fixture(cx);
    let enforce = VisibilityPolicy::new(visibility_service::Visibility::Enforce);
    let key = |selected: Option<&str>| CollectionMembersKey {
        watchlist_rev: 5,
        pool_rev: 7,
        visibility: enforce,
        selected_collection: selected.map(str::to_string),
    };
    let members = vec![MediaRef {
        id: "movie-1".to_string(),
        title: "Movie One".to_string(),
        ..MediaRef::default()
    }];

    let computes = Cell::new(0);
    let first = state.members_or_compute(&key(Some("stale")), || {
        computes.set(computes.get() + 1);
        members.clone()
    });
    assert_eq!(first, members, "a miss returns the computed members");
    assert_eq!(computes.get(), 1, "an empty memo computes once");

    let second = state.members_or_compute(&key(Some("stale")), || {
        computes.set(computes.get() + 1);
        Vec::new()
    });
    assert_eq!(second, members, "the same key hits the memo");
    assert_eq!(computes.get(), 1, "a hit does not recompute");

    for changed in [
        CollectionMembersKey {
            watchlist_rev: 6,
            ..key(Some("stale"))
        },
        CollectionMembersKey {
            pool_rev: 8,
            ..key(Some("stale"))
        },
        CollectionMembersKey {
            visibility: VisibilityPolicy::new(visibility_service::Visibility::Allow),
            ..key(Some("stale"))
        },
        key(Some("other")),
        key(None),
    ] {
        let before = computes.get();
        let _ = state.members_or_compute(&changed, || {
            computes.set(computes.get() + 1);
            Vec::new()
        });
        assert_eq!(
            computes.get(),
            before + 1,
            "changed key {changed:?} must recompute"
        );
    }
}

#[test]
fn collection_members_cache_is_current_only_for_the_same_key() {
    let enforce = VisibilityPolicy::new(visibility_service::Visibility::Enforce);
    let base = CollectionMembersKey {
        watchlist_rev: 5,
        pool_rev: 7,
        visibility: enforce,
        selected_collection: Some("c1".to_string()),
    };
    let cache = CollectionMembersCache {
        collections_rev: 3,
        key: base.clone(),
        members: Vec::new(),
    };
    assert!(
        cache.is_current(3, &base),
        "same collections rev + key hits"
    );
    assert!(!cache.is_current(4, &base), "collections reload must miss");
    assert!(
        !cache.is_current(
            3,
            &CollectionMembersKey {
                watchlist_rev: 6,
                ..base.clone()
            }
        ),
        "watchlist reload must miss"
    );
    assert!(
        !cache.is_current(
            3,
            &CollectionMembersKey {
                pool_rev: 8,
                ..base.clone()
            }
        ),
        "pool change must miss"
    );
    assert!(
        !cache.is_current(
            3,
            &CollectionMembersKey {
                visibility: VisibilityPolicy::new(visibility_service::Visibility::Allow),
                ..base.clone()
            }
        ),
        "admin override change must miss"
    );
    assert!(
        !cache.is_current(
            3,
            &CollectionMembersKey {
                selected_collection: Some("c2".to_string()),
                ..base
            }
        ),
        "selection change must miss"
    );
}

#[test]
fn resolve_collection_members_prefers_pools_then_watchlist_then_snapshot() {
    use std::collections::HashMap;

    use crate::services::collections_service::{Collection, CollectionMember};
    let member = |id: &str, title: &str| CollectionMember {
        id: id.to_string(),
        title: title.to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: None,
        play_target: Some(title.to_string()),
    };
    let collection = Collection {
        id: "c1".to_string(),
        name: "List".to_string(),
        members: vec![
            member("pool", "Stale Snapshot Name"),
            member("pool-bad", "Clean Snapshot Name"),
            member("wl", "Old Snapshot Name"),
            member("snap", "Snapshot Title"),
            member("bad", "Hot.Porn.Stars.XXX.2023"),
        ],
        created_at: None,
    };
    let pool_media = MediaRef {
        id: "pool".to_string(),
        title: "Pool Title".to_string(),
        play_target: Some("Pool Title".to_string()),
        poster_path: Some(std::path::PathBuf::from("/posters/pool.jpg")),
        ..MediaRef::default()
    };
    let pool_bad = MediaRef {
        id: "pool-bad".to_string(),
        title: "Hot.Porn.Stars.XXX.2023".to_string(),
        play_target: Some("Hot.Porn.Stars.XXX.2023".to_string()),
        ..MediaRef::default()
    };
    let mut pool_index: HashMap<&str, &MediaRef> = HashMap::new();
    pool_index.insert("pool", &pool_media);
    pool_index.insert("pool-bad", &pool_bad);
    let watchlist = vec![WatchlistItem {
        id: "wl".to_string(),
        title: "Watchlist Title".to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: Some(2011),
        play_target: Some("Watchlist Title".to_string()),
        added_at: 0,
    }];

    let resolved = resolve_collection_members(
        &collection,
        &pool_index,
        &watchlist,
        VisibilityPolicy::new(visibility_service::Visibility::Enforce),
    );
    let titles: Vec<&str> = resolved.iter().map(|m| m.title.as_str()).collect();
    assert_eq!(titles, ["Pool Title", "Watchlist Title", "Snapshot Title"]);
    assert_eq!(
        resolved[0].poster_path,
        Some(std::path::PathBuf::from("/posters/pool.jpg"))
    );
    assert_eq!(resolved[1].source_label, "Watchlist");
    assert_eq!(resolved[1].poster_path, None);
    assert_eq!(resolved[2].source_label, "Collection");
    assert_eq!(resolved[2].poster_path, None);

    let resolved = resolve_collection_members(
        &collection,
        &pool_index,
        &watchlist,
        VisibilityPolicy::new(visibility_service::Visibility::Allow),
    );
    let titles: Vec<&str> = resolved.iter().map(|m| m.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Pool Title",
            "Hot.Porn.Stars.XXX.2023",
            "Watchlist Title",
            "Snapshot Title",
            "Hot.Porn.Stars.XXX.2023"
        ]
    );
}

#[test]
fn collection_summaries_use_first_visible_member_artwork_and_count() {
    use std::collections::HashMap;

    use crate::services::collections_service::{Collection, CollectionMember};
    let member = |id: &str, title: &str| CollectionMember {
        id: id.to_string(),
        title: title.to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: None,
        play_target: Some(title.to_string()),
    };
    let pool_media = MediaRef {
        id: "pool".to_string(),
        title: "Pool Title".to_string(),
        play_target: Some("Pool Title".to_string()),
        poster_path: Some(std::path::PathBuf::from("/posters/pool.jpg")),
        ..MediaRef::default()
    };
    let mut pool_index: HashMap<&str, &MediaRef> = HashMap::new();
    pool_index.insert("pool", &pool_media);

    let snapshot_first = Collection {
        id: "c1".to_string(),
        name: "Snapshot First".to_string(),
        members: vec![
            member("snap", "Snapshot Title"),
            member("pool", "Pool Title"),
        ],
        created_at: None,
    };
    let blocked_first = Collection {
        id: "c2".to_string(),
        name: "Blocked First".to_string(),
        members: vec![
            member("bad", "Hot.Porn.Stars.XXX.2023"),
            member("pool", "Pool Title"),
        ],
        created_at: None,
    };
    let empty = Collection {
        id: "c3".to_string(),
        name: "Empty".to_string(),
        members: Vec::new(),
        created_at: None,
    };

    let summaries = collection_summaries(
        &[snapshot_first, blocked_first, empty],
        &pool_index,
        &[],
        VisibilityPolicy::new(visibility_service::Visibility::Enforce),
    );
    assert_eq!(summaries.len(), 3);
    assert_eq!(summaries[0].poster_path, None);
    assert_eq!(summaries[0].member_count, 2);
    assert_eq!(
        summaries[1].poster_path,
        Some(std::path::PathBuf::from("/posters/pool.jpg"))
    );
    assert_eq!(summaries[1].member_count, 1, "blocked member not counted");
    assert_eq!(summaries[2].poster_path, None);
    assert_eq!(summaries[2].member_count, 0);
}
