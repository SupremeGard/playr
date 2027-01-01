use super::super::services::display_title::{clean_stored_display_title, media_from_title};
use super::super::services::history_service::{
    HistoryItem, progress_fraction, resumable_position_secs,
};
use super::super::services::watchlist_service::WatchlistItem;
use super::super::services::{MediaKind, MediaRef};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum WatchlistTab {
    #[default]
    All,
    Movies,
    Recent,
}

impl WatchlistTab {
    pub(crate) const ALL: [Self; 3] = [Self::All, Self::Movies, Self::Recent];

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::All => "All titles",
            Self::Movies => "Movies",
            Self::Recent => "Recently added",
        }
    }

    #[must_use]
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::All => "watchlist-tab-all",
            Self::Movies => "watchlist-tab-movies",
            Self::Recent => "watchlist-tab-recent",
        }
    }
}

#[must_use]
pub(crate) fn visible_items(items: &[WatchlistItem], tab: WatchlistTab) -> Vec<WatchlistItem> {
    match tab {
        WatchlistTab::All => items.to_vec(),
        WatchlistTab::Movies => items
            .iter()
            .filter(|item| item.kind == MediaKind::Movie)
            .cloned()
            .collect(),
        WatchlistTab::Recent => {
            let mut sorted = items.to_vec();
            sorted.sort_by_key(|item| std::cmp::Reverse(item.added_at));
            sorted
        }
    }
}

#[must_use]
pub(crate) fn watchlist_toggle_message(title: &str, present_after: bool) -> String {
    if present_after {
        format!("Saved “{title}” to your watchlist")
    } else {
        format!("Removed “{title}” from your watchlist")
    }
}

pub(crate) struct WatchlistState {
    pub(crate) watchlist: Vec<WatchlistItem>,
    pub(crate) watchlist_rev: u64,
    pub(crate) watchlist_tab: WatchlistTab,
    pub(crate) visible_watchlist_cache: std::cell::RefCell<Option<VisibleWatchlistCache>>,
    pub(crate) enriched_cache: std::cell::RefCell<Option<EnrichedWatchlistCache>>,
}

impl WatchlistState {
    pub(crate) fn contains(&self, id: &str) -> bool {
        self.watchlist.iter().any(|item| item.id == id)
    }

    pub(crate) fn replace_watchlist(&mut self, items: Vec<WatchlistItem>) {
        self.watchlist = items;
        self.watchlist_rev = self.watchlist_rev.wrapping_add(1);
    }

    pub(crate) fn insert_item(&mut self, item: WatchlistItem) -> bool {
        if self.contains(&item.id) {
            return false;
        }
        self.watchlist.push(item);
        self.watchlist_rev = self.watchlist_rev.wrapping_add(1);
        true
    }

    pub(crate) fn remove_item(&mut self, id: &str) -> bool {
        let before = self.watchlist.len();
        self.watchlist.retain(|item| item.id != id);
        if self.watchlist.len() == before {
            return false;
        }
        self.watchlist_rev = self.watchlist_rev.wrapping_add(1);
        true
    }

    pub(crate) fn visible_watchlist(&self) -> Vec<WatchlistItem> {
        if let Some(hit) = self
            .visible_watchlist_cache
            .borrow()
            .as_ref()
            .filter(|c| c.is_current(self.watchlist_rev, self.watchlist_tab))
        {
            return hit.items.clone();
        }
        let items = visible_items(&self.watchlist, self.watchlist_tab);
        *self.visible_watchlist_cache.borrow_mut() = Some(VisibleWatchlistCache {
            watchlist_rev: self.watchlist_rev,
            tab: self.watchlist_tab,
            items: items.clone(),
        });
        items
    }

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

pub(crate) struct VisibleWatchlistCache {
    pub(crate) watchlist_rev: u64,
    pub(crate) tab: WatchlistTab,
    pub(crate) items: Vec<WatchlistItem>,
}

impl VisibleWatchlistCache {
    pub(crate) fn is_current(&self, watchlist_rev: u64, tab: WatchlistTab) -> bool {
        self.watchlist_rev == watchlist_rev && self.tab == tab
    }
}

pub(crate) struct EnrichedWatchlistCache {
    pub(crate) watchlist_rev: u64,
    pub(crate) history_rev: u64,
    pub(crate) pool_rev: u64,
    pub(crate) tab: WatchlistTab,
    pub(crate) items: Vec<MediaRef>,
}

impl EnrichedWatchlistCache {
    pub(crate) fn is_current(
        &self,
        watchlist_rev: u64,
        history_rev: u64,
        pool_rev: u64,
        tab: WatchlistTab,
    ) -> bool {
        self.watchlist_rev == watchlist_rev
            && self.history_rev == history_rev
            && self.pool_rev == pool_rev
            && self.tab == tab
    }
}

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
            .entry(playr::backend::normalize(&media.title))
            .or_insert(media);
    }
    let mut history_by_title: std::collections::HashMap<String, &HistoryItem> =
        std::collections::HashMap::new();
    for row in history {
        if resumable_position_secs(row).is_some() {
            history_by_title
                .entry(playr::backend::normalize(&row.title))
                .or_insert(row);
        }
    }
    watchlist
        .iter()
        .map(|item| {
            let needle = playr::backend::normalize(&item.title);
            let matched = by_id.get(item.id.as_str()).or_else(|| {
                if needle.is_empty() {
                    None
                } else {
                    by_title.get(&needle)
                }
            });
            let mut media =
                matched.map_or_else(|| media_from_title(&item.title, ""), |m| (*m).clone());
            media.id.clone_from(&item.id);
            media.title = clean_stored_display_title(&item.title);
            media.kind = item.kind;
            media.year = item.year;
            media.play_target.clone_from(&item.play_target);
            media.source_label = String::new();
            let needle = playr::backend::normalize(&item.title);
            let resume = history_by_title.get(&needle).copied();
            media.resume_position_secs = resume.and_then(|row| row.position_secs);
            media.progress =
                resume.and_then(|row| progress_fraction(row.position_secs, row.duration_secs));
            media
        })
        .collect()
}

#[cfg(test)]
mod tests;
