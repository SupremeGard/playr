use super::*;
use crate::services::MediaKind;

fn watchlist_enrichment_item(id: &str, title: &str) -> WatchlistItem {
    WatchlistItem {
        id: id.to_string(),
        title: title.to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: Some(2000),
        play_target: Some(format!("play:{id}")),
        added_at: 7,
    }
}
fn watchlist_enrichment_history(
    title: &str,
    position_secs: Option<u64>,
    duration_secs: Option<u64>,
) -> HistoryItem {
    HistoryItem {
        title: title.to_string(),
        kind: MediaKind::Movie,
        episode_label: None,
        position_secs,
        played_at: 100,
        tmdb_id: None,
        genres: Vec::new(),
        duration_secs,
        completed: None,
        watched_secs: 0,
        play_count: 0,
    }
}
#[test]
fn watchlist_replace_watchlist_swaps_and_bumps_rev() {
    let mut state = super::WatchlistState {
        watchlist: vec![WatchlistItem {
            id: "stale-1".to_string(),
            title: "Stale One".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: Some(2001),
            play_target: Some("Stale One".to_string()),
            added_at: 10,
        }],
        watchlist_rev: 3,
        watchlist_tab: super::WatchlistTab::All,
        visible_watchlist_cache: std::cell::RefCell::new(None),
        enriched_cache: std::cell::RefCell::new(None),
    };
    let replacement = vec![WatchlistItem {
        id: "movie-1".to_string(),
        title: "Movie One".to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: Some(2001),
        play_target: Some("Movie One".to_string()),
        added_at: 10,
    }];

    state.replace_watchlist(replacement.clone());

    assert_eq!(
        state.watchlist, replacement,
        "replace_watchlist swaps in the replacement items"
    );
    assert_eq!(
        state.watchlist_rev, 4,
        "replace_watchlist bumps the rev 3 -> 4"
    );
}
#[test]
fn watchlist_insert_and_remove_update_state_and_revision_in_place() {
    let mut state = super::WatchlistState {
        watchlist: vec![watchlist_enrichment_item("movie-1", "Movie One")],
        watchlist_rev: 3,
        watchlist_tab: super::WatchlistTab::All,
        visible_watchlist_cache: std::cell::RefCell::new(None),
        enriched_cache: std::cell::RefCell::new(None),
    };

    assert!(
        !state.insert_item(watchlist_enrichment_item("movie-1", "Movie One")),
        "duplicate insert is a no-op"
    );
    assert_eq!(state.watchlist_rev, 3, "no-op insert leaves rev untouched");

    assert!(state.insert_item(watchlist_enrichment_item("movie-2", "Movie Two")));
    assert_eq!(state.watchlist.len(), 2, "new item is appended");
    assert_eq!(state.watchlist[1].id, "movie-2");
    assert_eq!(state.watchlist_rev, 4, "insert invalidates the cache");

    assert!(state.remove_item("movie-1"));
    assert_eq!(state.watchlist.len(), 1);
    assert_eq!(state.watchlist[0].id, "movie-2");
    assert_eq!(state.watchlist_rev, 5, "remove invalidates the cache");

    assert!(!state.remove_item("missing"));
    assert_eq!(state.watchlist_rev, 5, "no-op remove leaves rev untouched");
}

#[test]
fn watchlist_contains_and_toggle_message() {
    let state = super::WatchlistState {
        watchlist: vec![watchlist_enrichment_item("movie-1", "Movie One")],
        watchlist_rev: 3,
        watchlist_tab: super::WatchlistTab::All,
        visible_watchlist_cache: std::cell::RefCell::new(None),
        enriched_cache: std::cell::RefCell::new(None),
    };
    assert!(state.contains("movie-1"), "a listed id is contained");
    assert!(
        !state.contains("movie-2"),
        "an unlisted id is not contained"
    );
    assert_eq!(
        super::watchlist_toggle_message("Sintel", true),
        "Saved “Sintel” to your watchlist"
    );
    assert_eq!(
        super::watchlist_toggle_message("Sintel", false),
        "Removed “Sintel” from your watchlist"
    );
}

#[test]
fn watchlist_visible_watchlist_filters_by_tab_and_caches_by_rev_and_tab() {
    let mut state = super::WatchlistState {
        watchlist: vec![
            WatchlistItem {
                id: "movie-1".to_string(),
                title: "Movie One".to_string(),
                kind_label: "movie".to_string(),
                kind: MediaKind::Movie,
                year: Some(2001),
                play_target: Some("Movie One".to_string()),
                added_at: 10,
            },
            WatchlistItem {
                id: "series-1".to_string(),
                title: "Series One".to_string(),
                kind_label: "series".to_string(),
                kind: MediaKind::Series,
                year: Some(2002),
                play_target: Some("Series One".to_string()),
                added_at: 20,
            },
        ],
        watchlist_rev: 3,
        watchlist_tab: super::WatchlistTab::Movies,
        visible_watchlist_cache: std::cell::RefCell::new(None),
        enriched_cache: std::cell::RefCell::new(None),
    };

    let first = state.visible_watchlist();
    assert_eq!(first.len(), 1, "the Movies tab keeps only movie rows");
    assert_eq!(first[0].id, "movie-1", "the Movies tab keeps the movie row");
    {
        let cache = state.visible_watchlist_cache.borrow();
        let stored = cache
            .as_ref()
            .expect("the first visible_watchlist call populates the cache");
        assert!(
            stored.is_current(3, super::WatchlistTab::Movies),
            "the cache is keyed by the rev + tab it was computed in"
        );
        assert_eq!(stored.items, first, "the cache stores the returned items");
    }

    let second = state.visible_watchlist();
    assert_eq!(
        second, first,
        "a second call at the same rev + tab returns the cached items"
    );

    state.watchlist_tab = super::WatchlistTab::All;
    let all = state.visible_watchlist();
    assert_eq!(all.len(), 2, "the tab change recomputes for the new tab");
    assert_eq!(all[0].id, "movie-1", "All keeps the stored order (movie)");
    assert_eq!(all[1].id, "series-1", "All keeps the stored order (series)");
    let cache = state.visible_watchlist_cache.borrow();
    let stored = cache
        .as_ref()
        .expect("the tab-changed call repopulates the cache");
    assert!(
        stored.is_current(3, super::WatchlistTab::All),
        "the recomputed cache is keyed by the new tab"
    );
    assert_eq!(
        stored.items, all,
        "the recomputed cache stores the recomputed items"
    );
}
#[test]
fn visible_watchlist_cache_is_current_only_for_the_same_rev_and_tab() {
    let cache = VisibleWatchlistCache {
        watchlist_rev: 3,
        tab: super::WatchlistTab::Movies,
        items: Vec::new(),
    };
    assert!(
        cache.is_current(3, super::WatchlistTab::Movies),
        "same rev + tab hits"
    );
    assert!(
        !cache.is_current(4, super::WatchlistTab::Movies),
        "watchlist reload must miss"
    );
    assert!(
        !cache.is_current(3, super::WatchlistTab::All),
        "tab change must miss"
    );
    assert!(
        !cache.is_current(2, super::WatchlistTab::Recent),
        "any other key must miss"
    );
}
#[test]
fn enriched_watchlist_cache_is_current_only_for_the_same_keys() {
    let cache = EnrichedWatchlistCache {
        watchlist_rev: 3,
        history_rev: 5,
        pool_rev: 7,
        tab: super::WatchlistTab::Movies,
        items: Vec::new(),
    };
    assert!(
        cache.is_current(3, 5, 7, super::WatchlistTab::Movies),
        "same watchlist/history/pool revs + tab hits"
    );
    assert!(
        !cache.is_current(4, 5, 7, super::WatchlistTab::Movies),
        "watchlist reload must miss"
    );
    assert!(
        !cache.is_current(3, 6, 7, super::WatchlistTab::Movies),
        "history reload must miss"
    );
    assert!(
        !cache.is_current(3, 5, 8, super::WatchlistTab::Movies),
        "pool change must miss"
    );
    assert!(
        !cache.is_current(3, 5, 7, super::WatchlistTab::All),
        "tab change must miss"
    );
    assert!(
        !cache.is_current(2, 4, 6, super::WatchlistTab::Recent),
        "any other key must miss"
    );
}
#[test]
fn watchlist_enriched_or_compute_collects_the_pool_only_on_a_miss() {
    use std::cell::Cell;

    let state = super::WatchlistState {
        watchlist: vec![watchlist_enrichment_item("movie-1", "Movie One")],
        watchlist_rev: 3,
        watchlist_tab: super::WatchlistTab::All,
        visible_watchlist_cache: std::cell::RefCell::new(None),
        enriched_cache: std::cell::RefCell::new(None),
    };
    let collects = Cell::new(0);
    let collect_pool = |collects: &Cell<i32>| {
        collects.set(collects.get() + 1);
        Vec::new()
    };

    let first = state.enriched_or_compute(&[], 5, 7, || collect_pool(&collects));
    assert_eq!(first.len(), 1, "the saved item enriches (fallback)");
    assert_eq!(first[0].id, "movie-1", "identity comes from the watchlist");
    assert_eq!(collects.get(), 1, "a miss collects the pool once");

    let second = state.enriched_or_compute(&[], 5, 7, || collect_pool(&collects));
    assert_eq!(second, first, "the same revs hit the memo");
    assert_eq!(collects.get(), 1, "a hit must not collect the pool");

    let _ = state.enriched_or_compute(&[], 5, 8, || collect_pool(&collects));
    assert_eq!(
        collects.get(),
        2,
        "a pool rev bump misses and collects again"
    );
}
#[test]
fn watchlist_enriched_items_prefers_id_then_normalized_title_first_pool_wins() {
    let title_match = MediaRef {
        id: "title-match".to_string(),
        title: "Shared Title".to_string(),
        overview: "title overview".to_string(),
        rating: Some(1.0),
        poster_path: Some(std::path::PathBuf::from("/posters/title.jpg")),
        ..MediaRef::default()
    };
    let id_match = MediaRef {
        id: "id-match".to_string(),
        title: "Other Title".to_string(),
        overview: "id overview".to_string(),
        rating: Some(9.0),
        poster_path: Some(std::path::PathBuf::from("/posters/id.jpg")),
        ..MediaRef::default()
    };
    let pool = [title_match, id_match];
    let pool_refs: Vec<&MediaRef> = pool.iter().collect();
    let enriched = watchlist_enriched_items(
        &[watchlist_enrichment_item("id-match", "Shared Title")],
        &pool_refs,
        &[],
    );
    assert_eq!(enriched[0].overview, "id overview", "id match wins");
    assert_eq!(enriched[0].rating, Some(9.0), "id match wins");
    assert_eq!(
        enriched[0].poster_path,
        Some(std::path::PathBuf::from("/posters/id.jpg")),
        "id match wins"
    );
    assert_eq!(enriched[0].id, "id-match");
    assert_eq!(enriched[0].title, "Shared Title");
    assert_eq!(
        enriched[0].kind,
        MediaKind::Movie,
        "kind synced from watchlist item, not the Generic pool ref"
    );
    assert_eq!(enriched[0].play_target, Some("play:id-match".to_string()));
    assert_eq!(enriched[0].source_label, "");

    let first = MediaRef {
        id: "dup".to_string(),
        title: "Dup Title".to_string(),
        overview: "first overview".to_string(),
        ..MediaRef::default()
    };
    let second = MediaRef {
        id: "dup".to_string(),
        title: "dup title".to_string(),
        overview: "second overview".to_string(),
        ..MediaRef::default()
    };
    let pool = [first, second];
    let pool_refs: Vec<&MediaRef> = pool.iter().collect();
    let enriched = watchlist_enriched_items(
        &[watchlist_enrichment_item("dup", "Unrelated")],
        &pool_refs,
        &[],
    );
    assert_eq!(enriched[0].overview, "first overview", "first id wins");
    let enriched = watchlist_enriched_items(
        &[watchlist_enrichment_item("unmatched", "Dup Title")],
        &pool_refs,
        &[],
    );
    assert_eq!(enriched[0].overview, "first overview", "first title wins");

    let dark = MediaRef {
        id: "dark".to_string(),
        title: "dark (2024)".to_string(),
        overview: "dark overview".to_string(),
        rating: Some(8.5),
        ..MediaRef::default()
    };
    let pool = [dark];
    let pool_refs: Vec<&MediaRef> = pool.iter().collect();
    let enriched = watchlist_enriched_items(
        &[watchlist_enrichment_item("unmatched", "Dark 2024")],
        &pool_refs,
        &[],
    );
    assert_eq!(
        enriched[0].overview, "dark overview",
        "normalized title matches"
    );
    assert_eq!(enriched[0].rating, Some(8.5));
    assert_eq!(enriched[0].title, "Dark 2024", "watchlist title overwrites");
    assert_eq!(enriched[0].id, "unmatched", "watchlist id overwrites");
}
#[test]
fn watchlist_enrichment_cleans_release_title_but_keeps_identity_and_target() {
    let item = watchlist_enrichment_item("raw", "Spider.Man.No.Way.Home.2021.1080p");
    let enriched = watchlist_enriched_items(&[item], &[], &[]);
    assert_eq!(enriched[0].title, "Spider-Man No Way Home");
    assert_eq!(enriched[0].id, "raw");
    assert_eq!(enriched[0].play_target.as_deref(), Some("play:raw"));
}

#[test]
fn watchlist_enriched_items_fallback_and_first_positioned_history_wins() {
    let pool = [MediaRef {
        id: "other".to_string(),
        title: "Other".to_string(),
        overview: "other overview".to_string(),
        ..MediaRef::default()
    }];
    let pool_refs: Vec<&MediaRef> = pool.iter().collect();
    let enriched = watchlist_enriched_items(
        &[watchlist_enrichment_item("orphan", "Orphan Title")],
        &pool_refs,
        &[],
    );
    assert_eq!(enriched[0].id, "orphan");
    assert_eq!(enriched[0].title, "Orphan Title");
    assert_eq!(enriched[0].kind, MediaKind::Movie);
    assert_eq!(enriched[0].year, Some(2000));
    assert_eq!(enriched[0].play_target, Some("play:orphan".to_string()));
    assert_eq!(enriched[0].source_label, "");
    assert_eq!(enriched[0].overview, "");
    assert_eq!(enriched[0].rating, None);
    assert_eq!(enriched[0].poster_path, None);
    assert_eq!(enriched[0].resume_position_secs, None);
    assert_eq!(enriched[0].progress, None);

    let history = vec![
        watchlist_enrichment_history("Dark 2024", None, Some(100)),
        watchlist_enrichment_history("dark (2024)", Some(25), Some(100)),
        watchlist_enrichment_history("Dark 2024", Some(99), Some(100)),
    ];
    let enriched = watchlist_enriched_items(
        &[watchlist_enrichment_item("unmatched", "Dark 2024")],
        &[],
        &history,
    );
    assert_eq!(enriched[0].resume_position_secs, Some(25));
    assert_eq!(enriched[0].progress, Some(0.25));

    let history = vec![watchlist_enrichment_history("Dark 2024", None, Some(100))];
    let enriched = watchlist_enriched_items(
        &[watchlist_enrichment_item("unmatched", "Dark 2024")],
        &[],
        &history,
    );
    assert_eq!(enriched[0].resume_position_secs, None);
    assert_eq!(enriched[0].progress, None);
}

#[test]
fn watchlist_enriched_items_skips_completed_and_near_end_history_rows() {
    let completed = HistoryItem {
        completed: Some(true),
        ..watchlist_enrichment_history("Completed Film", Some(600), Some(1200))
    };
    let near_end = watchlist_enrichment_history("Near Film", Some(596), Some(600));
    let watching = watchlist_enrichment_history("Watching Film", Some(54), Some(600));
    let history = vec![completed, near_end, watching];
    let watchlist = [
        watchlist_enrichment_item("completed", "Completed Film"),
        watchlist_enrichment_item("near", "Near Film"),
        watchlist_enrichment_item("watching", "Watching Film"),
    ];

    let enriched = watchlist_enriched_items(&watchlist, &[], &history);

    assert_eq!(enriched[0].resume_position_secs, None);
    assert_eq!(enriched[0].progress, None);
    assert_eq!(enriched[1].resume_position_secs, None);
    assert_eq!(enriched[1].progress, None);
    assert_eq!(enriched[2].resume_position_secs, Some(54));
    assert_eq!(enriched[2].progress, Some(0.09));
}

#[test]
fn watchlist_tabs_cover_every_variant_with_stable_labels_and_ids() {
    assert_eq!(
        WatchlistTab::ALL,
        [
            WatchlistTab::All,
            WatchlistTab::Movies,
            WatchlistTab::Recent
        ],
        "the tab row lists All, Movies and Recently added in order"
    );
    let rows: Vec<(&str, &str)> = WatchlistTab::ALL
        .into_iter()
        .map(|tab| (tab.id(), tab.label()))
        .collect();
    assert_eq!(
        rows,
        [
            ("watchlist-tab-all", "All titles"),
            ("watchlist-tab-movies", "Movies"),
            ("watchlist-tab-recent", "Recently added"),
        ],
        "labels and element IDs stay stable for every tab"
    );
    assert_eq!(WatchlistTab::default(), WatchlistTab::All);
}

#[test]
fn tabs_filter_and_sort_by_the_a20_rules() {
    fn item(id: &str, kind_label: &str, added_at: u64) -> WatchlistItem {
        WatchlistItem {
            id: id.to_string(),
            title: id.to_string(),
            kind_label: kind_label.to_string(),
            kind: MediaKind::from_legacy_label(kind_label).unwrap_or(MediaKind::Generic),
            year: None,
            play_target: None,
            added_at,
        }
    }

    let items = vec![
        item("old-movie", "movie", 0),
        item("new-series", "series", 300),
        item("mid-movie", "movie", 200),
    ];
    let ids: Vec<String> = visible_items(&items, WatchlistTab::All)
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(ids, ["old-movie", "new-series", "mid-movie"]);
    let ids: Vec<String> = visible_items(&items, WatchlistTab::Movies)
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(ids, ["old-movie", "mid-movie"]);
    let ids: Vec<String> = visible_items(&items, WatchlistTab::Recent)
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(ids, ["new-series", "mid-movie", "old-movie"]);
}
