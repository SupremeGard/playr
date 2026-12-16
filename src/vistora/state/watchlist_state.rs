//! Watchlist state (issue #84 slices 8/14/31: extracted from
//! `VistoraView`; GPUI toggle/reload shell writes stay in app.rs).

use super::super::components;
use super::super::pages;
use super::super::services::MediaRef;
use super::super::services::history_service::{HistoryItem, progress_fraction};
use super::super::services::watchlist_service::WatchlistItem;

/// Status line for a watchlist toggle, by post-toggle membership
/// (#84: the exact shell strings, decided window-free).
#[must_use]
pub(crate) fn watchlist_toggle_message(title: &str, present_after: bool) -> String {
    if present_after {
        format!("Saved “{title}” to your watchlist")
    } else {
        format!("Removed “{title}” from your watchlist")
    }
}

/// Watchlist-cluster state (issue #84 slice 8: extracted
/// verbatim from VistoraView; GPUI-spawning watchlist
/// toggle/reload methods stay on the shell for now).
pub(crate) struct WatchlistState {
    pub(crate) watchlist: Vec<WatchlistItem>,
    /// Bumped at every `watchlist` assignment; the visible-items
    /// cache key — see `visible_watchlist_cache`.
    pub(crate) watchlist_rev: u64,
    /// Watchlist tab filter (issue #80 B7d, B6 A20): session-only
    /// view state like the sidebar collapse; the tab enum lives with
    /// the page (`pages::watchlist::WatchlistTab`).
    pub(crate) watchlist_tab: pages::watchlist::WatchlistTab,
    /// Memoizes `visible_watchlist` per `(watchlist_rev, tab)`
    /// (issue #82): render calls it every Watchlist frame, but the
    /// filtered/sorted vec only changes when the watchlist reloads
    /// or the tab changes.
    pub(crate) visible_watchlist_cache: std::cell::RefCell<Option<VisibleWatchlistCache>>,
    /// Memoizes `enriched_watchlist` per `(watchlist_rev, history_rev,
    /// pool_rev, tab)` (issue #82): render calls it every Watchlist
    /// frame, but the enriched refs only change when one of those
    /// inputs changes.
    pub(crate) enriched_cache: std::cell::RefCell<Option<EnrichedWatchlistCache>>,
}

impl WatchlistState {
    /// Whether `id` is currently watchlisted (#84: the membership
    /// probe repeated in the shell's toggle).
    pub(crate) fn contains(&self, id: &str) -> bool {
        self.watchlist.iter().any(|item| item.id == id)
    }

    /// Replace the watchlist and bump `watchlist_rev` (issue #84): the
    /// visible-items cache key, so every reload invalidates it.
    pub(crate) fn replace_watchlist(&mut self, items: Vec<WatchlistItem>) {
        self.watchlist = items;
        self.watchlist_rev = self.watchlist_rev.wrapping_add(1);
    }

    /// Optimistically insert `item` (issue #112): no-op when the id is
    /// already present; otherwise appends (matching the service's
    /// file order) and bumps `watchlist_rev`.
    pub(crate) fn insert_item(&mut self, item: WatchlistItem) -> bool {
        if self.contains(&item.id) {
            return false;
        }
        self.watchlist.push(item);
        self.watchlist_rev = self.watchlist_rev.wrapping_add(1);
        true
    }

    /// Optimistically remove the entry `id` (issue #112); bumps
    /// `watchlist_rev` only when an entry was actually removed.
    pub(crate) fn remove_item(&mut self, id: &str) -> bool {
        let before = self.watchlist.len();
        self.watchlist.retain(|item| item.id != id);
        if self.watchlist.len() == before {
            return false;
        }
        self.watchlist_rev = self.watchlist_rev.wrapping_add(1);
        true
    }

    /// Visible watchlist items for the current tab (issue #82):
    /// cached by `(watchlist_rev, tab)` so the Watchlist frame does
    /// not re-clone/filter/sort on every render. The computation
    /// itself stays the pure `pages::watchlist::visible_items`.
    ///
    /// Moved verbatim onto `WatchlistState` (issue #84 slice 14);
    /// fields are unqualified here.
    pub(crate) fn visible_watchlist(&self) -> Vec<WatchlistItem> {
        if let Some(hit) = self
            .visible_watchlist_cache
            .borrow()
            .as_ref()
            .filter(|c| c.is_current(self.watchlist_rev, self.watchlist_tab))
        {
            return hit.items.clone();
        }
        let items = pages::watchlist::visible_items(&self.watchlist, self.watchlist_tab);
        *self.visible_watchlist_cache.borrow_mut() = Some(VisibleWatchlistCache {
            watchlist_rev: self.watchlist_rev,
            tab: self.watchlist_tab,
            items: items.clone(),
        });
        items
    }

    /// Enriched watchlist display refs for the current tab (issue
    /// #82): cached by `(watchlist_rev, history_rev, pool_rev, tab)`
    /// so the Watchlist frame does not re-join against the pools on
    /// every render. The computation itself stays the pure
    /// `watchlist_enriched_items`.
    ///
    /// Moved onto `WatchlistState` (issue #84 slice 14): the
    /// history rows/rev are passed in by the shell, which still
    /// owns their sources (history load, `pool_rev` bumps). The
    /// enrichment pool is supplied lazily (issue #82): `pool()`
    /// runs only on a cache miss, so a hit does not even walk the
    /// pool vecs to collect their refs.
    pub(crate) fn enriched_or_compute<'a>(
        &self,
        history: &[HistoryItem],
        history_rev: u64,
        pool_rev: u64,
        pool: impl FnOnce() -> Vec<&'a MediaRef>,
    ) -> Vec<MediaRef> {
        if let Some(hit) = self.enriched_cache.borrow().as_ref().filter(|cache| {
            cache.is_current(
                self.watchlist_rev,
                history_rev,
                pool_rev,
                self.watchlist_tab,
            )
        }) {
            return hit.items.clone();
        }
        let pool = pool();
        let visible = self.visible_watchlist();
        let items = watchlist_enriched_items(&visible, &pool, history);
        *self.enriched_cache.borrow_mut() = Some(EnrichedWatchlistCache {
            watchlist_rev: self.watchlist_rev,
            history_rev,
            pool_rev,
            tab: self.watchlist_tab,
            items: items.clone(),
        });
        items
    }
}

/// Memoized visible watchlist items for `visible_watchlist`
/// (issue #82): current only for the `watchlist_rev` and tab it was
/// computed in.
pub(crate) struct VisibleWatchlistCache {
    pub(crate) watchlist_rev: u64,
    pub(crate) tab: pages::watchlist::WatchlistTab,
    pub(crate) items: Vec<WatchlistItem>,
}

impl VisibleWatchlistCache {
    pub(crate) fn is_current(
        &self,
        watchlist_rev: u64,
        tab: pages::watchlist::WatchlistTab,
    ) -> bool {
        self.watchlist_rev == watchlist_rev && self.tab == tab
    }
}

/// Memoized enriched watchlist items for `enriched_watchlist`
/// (issue #82): current only for the `watchlist_rev`, `history_rev`,
/// `pool_rev`, and tab it was computed in.
pub(crate) struct EnrichedWatchlistCache {
    pub(crate) watchlist_rev: u64,
    pub(crate) history_rev: u64,
    pub(crate) pool_rev: u64,
    pub(crate) tab: pages::watchlist::WatchlistTab,
    pub(crate) items: Vec<MediaRef>,
}

impl EnrichedWatchlistCache {
    pub(crate) fn is_current(
        &self,
        watchlist_rev: u64,
        history_rev: u64,
        pool_rev: u64,
        tab: pages::watchlist::WatchlistTab,
    ) -> bool {
        self.watchlist_rev == watchlist_rev
            && self.history_rev == history_rev
            && self.pool_rev == pool_rev
            && self.tab == tab
    }
}

/// Watchlist display refs (issue #80 B7d, B6 A20): each saved item
/// matched against the shell pools by id first, then normalized
/// title; the pool clone lends artwork/rating/genres, then the
/// watchlist identity overwrites (id/title/kind/year/play target,
/// empty source so the caption leads with the year). Resume facts
/// come from the first matching history row carrying a position —
/// history always wins over any pool progress, and no row means no
/// resume segment (never fabricated).
///
/// Indexes by id, by normalized title, and by normalized history
/// title are built once per call (issue #82); first-pool-wins on
/// duplicate id/title and id precedence over title are unchanged.
pub(crate) fn watchlist_enriched_items(
    watchlist: &[WatchlistItem],
    pool: &[&MediaRef],
    history: &[HistoryItem],
) -> Vec<MediaRef> {
    let mut by_id: std::collections::HashMap<&str, &MediaRef> = std::collections::HashMap::new();
    let mut by_title: std::collections::HashMap<String, &MediaRef> =
        std::collections::HashMap::new();
    for media in pool {
        by_id.entry(media.id.as_str()).or_insert(media);
        by_title
            .entry(crate::util::normalize(&media.title))
            .or_insert(media);
    }
    let mut history_by_title: std::collections::HashMap<String, &HistoryItem> =
        std::collections::HashMap::new();
    for row in history {
        if row.position_secs.is_some() {
            history_by_title
                .entry(crate::util::normalize(&row.title))
                .or_insert(row);
        }
    }
    watchlist
        .iter()
        .map(|item| {
            let needle = crate::util::normalize(&item.title);
            let matched = by_id.get(item.id.as_str()).or_else(|| {
                if needle.is_empty() {
                    None
                } else {
                    by_title.get(&needle)
                }
            });
            let mut media = matched.map_or_else(
                || components::poster_card::media_from_title(&item.title, ""),
                |m| (*m).clone(),
            );
            media.id.clone_from(&item.id);
            media.title.clone_from(&item.title);
            media.kind = item.kind;
            media.year = item.year;
            media.play_target.clone_from(&item.play_target);
            media.source_label = String::new();
            let needle = crate::util::normalize(&item.title);
            let resume = history_by_title.get(&needle);
            media.resume_position_secs = resume.and_then(|row| row.position_secs);
            media.progress =
                resume.and_then(|row| progress_fraction(row.position_secs, row.duration_secs));
            media
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vistora::services::MediaKind;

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
            watchlist_tab: super::pages::watchlist::WatchlistTab::All,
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
            watchlist_tab: super::pages::watchlist::WatchlistTab::All,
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
            watchlist_tab: super::pages::watchlist::WatchlistTab::All,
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
            watchlist_tab: super::pages::watchlist::WatchlistTab::Movies,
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
                stored.is_current(3, super::pages::watchlist::WatchlistTab::Movies),
                "the cache is keyed by the rev + tab it was computed in"
            );
            assert_eq!(stored.items, first, "the cache stores the returned items");
        }

        let second = state.visible_watchlist();
        assert_eq!(
            second, first,
            "a second call at the same rev + tab returns the cached items"
        );

        state.watchlist_tab = super::pages::watchlist::WatchlistTab::All;
        let all = state.visible_watchlist();
        assert_eq!(all.len(), 2, "the tab change recomputes for the new tab");
        assert_eq!(all[0].id, "movie-1", "All keeps the stored order (movie)");
        assert_eq!(all[1].id, "series-1", "All keeps the stored order (series)");
        let cache = state.visible_watchlist_cache.borrow();
        let stored = cache
            .as_ref()
            .expect("the tab-changed call repopulates the cache");
        assert!(
            stored.is_current(3, super::pages::watchlist::WatchlistTab::All),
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
            tab: super::pages::watchlist::WatchlistTab::Movies,
            items: Vec::new(),
        };
        assert!(
            cache.is_current(3, super::pages::watchlist::WatchlistTab::Movies),
            "same rev + tab hits"
        );
        assert!(
            !cache.is_current(4, super::pages::watchlist::WatchlistTab::Movies),
            "watchlist reload must miss"
        );
        assert!(
            !cache.is_current(3, super::pages::watchlist::WatchlistTab::All),
            "tab change must miss"
        );
        assert!(
            !cache.is_current(2, super::pages::watchlist::WatchlistTab::Recent),
            "any other key must miss"
        );
    }
    #[test]
    fn enriched_watchlist_cache_is_current_only_for_the_same_keys() {
        let cache = EnrichedWatchlistCache {
            watchlist_rev: 3,
            history_rev: 5,
            pool_rev: 7,
            tab: super::pages::watchlist::WatchlistTab::Movies,
            items: Vec::new(),
        };
        assert!(
            cache.is_current(3, 5, 7, super::pages::watchlist::WatchlistTab::Movies),
            "same watchlist/history/pool revs + tab hits"
        );
        assert!(
            !cache.is_current(4, 5, 7, super::pages::watchlist::WatchlistTab::Movies),
            "watchlist reload must miss"
        );
        assert!(
            !cache.is_current(3, 6, 7, super::pages::watchlist::WatchlistTab::Movies),
            "history reload must miss"
        );
        assert!(
            !cache.is_current(3, 5, 8, super::pages::watchlist::WatchlistTab::Movies),
            "pool change must miss"
        );
        assert!(
            !cache.is_current(3, 5, 7, super::pages::watchlist::WatchlistTab::All),
            "tab change must miss"
        );
        assert!(
            !cache.is_current(2, 4, 6, super::pages::watchlist::WatchlistTab::Recent),
            "any other key must miss"
        );
    }
    #[test]
    fn watchlist_enriched_or_compute_collects_the_pool_only_on_a_miss() {
        use std::cell::Cell;

        let state = super::WatchlistState {
            watchlist: vec![watchlist_enrichment_item("movie-1", "Movie One")],
            watchlist_rev: 3,
            watchlist_tab: super::pages::watchlist::WatchlistTab::All,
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
        // Id match beats title match: the item's id hits the second
        // pool ref, its title hits the first; the id ref's markers win.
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
        // Identity still comes from the watchlist item.
        assert_eq!(enriched[0].id, "id-match");
        assert_eq!(enriched[0].title, "Shared Title");
        assert_eq!(
            enriched[0].kind,
            MediaKind::Movie,
            "kind synced from watchlist item, not the Generic pool ref"
        );
        assert_eq!(enriched[0].play_target, Some("play:id-match".to_string()));
        assert_eq!(enriched[0].source_label, "");

        // First pool ref wins on duplicate id and on duplicate title.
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

        // Title fallback is normalized: "Dark 2024" == "dark (2024)".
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
    fn watchlist_enriched_items_fallback_and_first_positioned_history_wins() {
        // No pool match: title fallback carries the watchlist identity.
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

        // A position-less row does not shadow the first positioned row,
        // and a later positioned row does not replace it.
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

        // No positioned row: no resume segment is fabricated.
        let history = vec![watchlist_enrichment_history("Dark 2024", None, Some(100))];
        let enriched = watchlist_enriched_items(
            &[watchlist_enrichment_item("unmatched", "Dark 2024")],
            &[],
            &history,
        );
        assert_eq!(enriched[0].resume_position_secs, None);
        assert_eq!(enriched[0].progress, None);
    }
}
