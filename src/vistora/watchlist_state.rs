//! Watchlist state (issue #84 slices 8/14/31: extracted from
//! `VistoraView`; GPUI toggle/reload shell writes stay in app.rs).

use super::components;
use super::pages;
use super::services::history_service::{progress_fraction, HistoryItem};
use super::services::watchlist_service::WatchlistItem;
use super::services::MediaRef;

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
    /// Replace the watchlist and bump `watchlist_rev` (issue #84): the
    /// visible-items cache key, so every reload invalidates it.
    pub(crate) fn replace_watchlist(&mut self, items: Vec<WatchlistItem>) {
        self.watchlist = items;
        self.watchlist_rev = self.watchlist_rev.wrapping_add(1);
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
    /// history rows/rev and the enrichment pool are passed in by
    /// the shell, which still owns their sources (history load,
    /// `pool_rev` bumps, and `enrichment_refs` pool assembly).
    pub(crate) fn enriched_watchlist(
        &self,
        history: &[HistoryItem],
        history_rev: u64,
        pool_rev: u64,
        pool: &[&MediaRef],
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
        let visible = self.visible_watchlist();
        let items = watchlist_enriched_items(&visible, pool, history);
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
            media.kind_label.clone_from(&item.kind_label);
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
