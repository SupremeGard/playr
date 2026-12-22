use std::time::{SystemTime, UNIX_EPOCH};

use super::super::services::history_service::{self, HistoryItem};
use super::super::services::stats_service;
use super::load_state::LoadState;

#[expect(
    clippy::struct_field_names,
    reason = "the `history_` prefix groups the history rows, revision, and load state; the cache fields hold derived views of that snapshot"
)]
pub(crate) struct HistoryState {
    pub(crate) history: Vec<HistoryItem>,
    pub(crate) history_rev: u64,
    pub(crate) stats_cache: std::cell::RefCell<Option<StatsCache>>,
    pub(crate) watched_keys_cache: std::cell::RefCell<Option<WatchedKeysCache>>,
    pub(crate) history_state: LoadState,
}

impl HistoryState {
    pub(crate) const fn new(history_state: LoadState) -> Self {
        Self {
            history: Vec::new(),
            history_rev: 0,
            stats_cache: std::cell::RefCell::new(None),
            watched_keys_cache: std::cell::RefCell::new(None),
            history_state,
        }
    }

    pub(crate) fn apply_loaded_history(&mut self, items: Vec<HistoryItem>) {
        self.history = items;
        self.history_rev = self.history_rev.wrapping_add(1);
        self.history_state = LoadState::Ready;
    }

    #[must_use]
    pub(crate) fn resume_position(&self, title: &str, episode_label: Option<&str>) -> Option<u64> {
        history_service::resume_position_from_items(&self.history, title, episode_label)
    }

    pub(crate) fn stats_now(&self) -> stats_service::StatsSnapshot {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs());
        let month_key = stats_service::month_key(now_secs);
        if let Some(hit) = self
            .stats_cache
            .borrow()
            .as_ref()
            .filter(|cache| cache.is_current(self.history_rev, month_key))
        {
            return hit.snapshot.clone();
        }
        let snapshot = stats_service::compute(&self.history, now_secs);
        *self.stats_cache.borrow_mut() = Some(StatsCache {
            history_rev: self.history_rev,
            month_key,
            snapshot: snapshot.clone(),
        });
        snapshot
    }

    fn refresh_watched_cache(&self) {
        if self
            .watched_keys_cache
            .borrow()
            .as_ref()
            .is_some_and(|cache| cache.is_current(self.history_rev))
        {
            return;
        }
        let watched_keys = history_service::completed_watched_keys(&self.history);
        let episode_coords = history_service::completed_episode_coords(&self.history);
        *self.watched_keys_cache.borrow_mut() = Some(WatchedKeysCache {
            history_rev: self.history_rev,
            watched_keys,
            episode_coords,
        });
    }

    pub(crate) fn watched_keys(&self) -> std::collections::HashSet<String> {
        self.refresh_watched_cache();
        self.watched_keys_cache
            .borrow()
            .as_ref()
            .map_or_else(std::collections::HashSet::new, |cache| {
                cache.watched_keys.clone()
            })
    }

    pub(crate) fn completed_episode_coords(
        &self,
    ) -> std::collections::BTreeMap<String, std::collections::BTreeSet<(u32, u32)>> {
        self.refresh_watched_cache();
        self.watched_keys_cache
            .borrow()
            .as_ref()
            .map_or_else(std::collections::BTreeMap::new, |cache| {
                cache.episode_coords.clone()
            })
    }
}

pub(crate) struct StatsCache {
    pub(crate) history_rev: u64,
    pub(crate) month_key: (i64, u32),
    pub(crate) snapshot: stats_service::StatsSnapshot,
}

impl StatsCache {
    pub(crate) fn is_current(&self, history_rev: u64, month_key: (i64, u32)) -> bool {
        self.history_rev == history_rev && self.month_key == month_key
    }
}

pub(crate) struct WatchedKeysCache {
    pub(crate) history_rev: u64,
    pub(crate) watched_keys: std::collections::HashSet<String>,
    pub(crate) episode_coords:
        std::collections::BTreeMap<String, std::collections::BTreeSet<(u32, u32)>>,
}

impl WatchedKeysCache {
    pub(crate) const fn is_current(&self, history_rev: u64) -> bool {
        self.history_rev == history_rev
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::MediaKind;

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
    fn stats_cache_is_current_only_for_the_same_rev_and_month() {
        let cache = StatsCache {
            history_rev: 3,
            month_key: (2026, 1),
            snapshot: super::stats_service::StatsSnapshot::default(),
        };
        assert!(cache.is_current(3, (2026, 1)), "same rev + month hits");
        assert!(!cache.is_current(4, (2026, 1)), "history reload must miss");
        assert!(!cache.is_current(3, (2026, 2)), "month rollover must miss");
        assert!(!cache.is_current(2, (2025, 12)), "any other key must miss");
    }

    #[test]
    fn history_apply_loaded_history_replaces_rows_bumps_rev_and_marks_ready() {
        let mut state = super::HistoryState {
            history: vec![watchlist_enrichment_history("Old Title", None, None)],
            history_rev: 7,
            stats_cache: std::cell::RefCell::new(None),
            watched_keys_cache: std::cell::RefCell::new(None),
            history_state: super::LoadState::Loading,
        };

        state.apply_loaded_history(vec![watchlist_enrichment_history(
            "New Title",
            Some(10),
            Some(100),
        )]);

        assert_eq!(state.history.len(), 1, "apply replaces the previous rows");
        assert_eq!(
            state.history[0].title, "New Title",
            "apply installs the loaded rows"
        );
        assert_eq!(state.history_rev, 8, "apply bumps history_rev 7 -> 8");
        assert_eq!(
            state.history_state,
            super::LoadState::Ready,
            "apply marks the history load ready"
        );
    }

    #[test]
    fn history_stats_now_caches_by_rev_and_recomputes_after_rev_bump() {
        let mut state = super::HistoryState {
            history: Vec::new(),
            history_rev: 7,
            stats_cache: std::cell::RefCell::new(None),
            watched_keys_cache: std::cell::RefCell::new(None),
            history_state: super::LoadState::Ready,
        };

        let first = state.stats_now();
        {
            let cache = state.stats_cache.borrow();
            let stored = cache
                .as_ref()
                .expect("the first stats_now call populates the cache");
            assert_eq!(
                stored.history_rev, 7,
                "the cache is keyed by the rev it was computed in"
            );
            assert_eq!(
                stored.snapshot, first,
                "the cache stores the returned snapshot"
            );
        }

        let second = state.stats_now();
        assert_eq!(
            second, first,
            "a second call at the same rev returns the cached snapshot"
        );

        state.history_rev = 8;
        let third = state.stats_now();
        assert_eq!(
            third, first,
            "empty history recomputes to the same snapshot after a rev bump"
        );
        let cache = state.stats_cache.borrow();
        let stored = cache
            .as_ref()
            .expect("the rev-bumped call repopulates the cache");
        assert_eq!(
            stored.history_rev, 8,
            "the rev bump misses the old cache and stores the new rev"
        );
        assert_eq!(
            stored.snapshot, third,
            "the cache stores the recomputed snapshot"
        );
    }

    #[test]
    fn history_resume_position_reads_the_loaded_snapshot_only() {
        let mut state = HistoryState::new(LoadState::Ready);
        state.apply_loaded_history(vec![
            watchlist_enrichment_history("Sintel", Some(540), Some(3600)),
            HistoryItem {
                title: "Dark".to_string(),
                kind: MediaKind::Episode,
                episode_label: Some("S01E02".to_string()),
                position_secs: Some(1200),
                ..watchlist_enrichment_history("Dark", Some(1200), Some(3000))
            },
        ]);
        assert_eq!(state.resume_position("Sintel", None), Some(540));
        assert_eq!(state.resume_position("Dark", Some("S01E02")), Some(1200));
        assert_eq!(state.resume_position("Sintel", Some("S01E02")), None);
        state.apply_loaded_history(Vec::new());
        assert_eq!(
            state.resume_position("Sintel", None),
            None,
            "snapshot replacement clears resume positions"
        );
    }

    #[test]
    fn history_resume_position_excludes_completed_and_near_end_rows() {
        let mut state = HistoryState::new(LoadState::Ready);
        let done = HistoryItem {
            completed: Some(true),
            ..watchlist_enrichment_history("Done", Some(6), Some(6))
        };
        state.apply_loaded_history(vec![
            done,
            watchlist_enrichment_history("Near", Some(596), Some(600)),
            watchlist_enrichment_history("Watching", Some(54), Some(600)),
        ]);
        assert_eq!(state.resume_position("Done", None), None);
        assert_eq!(state.resume_position("Near", None), None);
        assert_eq!(state.resume_position("Watching", None), Some(54));
    }

    #[test]
    fn history_watched_keys_cache_by_rev_recomputes_after_rev_bump() {
        fn completed(title: &str, kind: MediaKind, episode_label: Option<&str>) -> HistoryItem {
            HistoryItem {
                title: title.to_string(),
                kind,
                episode_label: episode_label.map(str::to_string),
                position_secs: Some(600),
                played_at: 100,
                tmdb_id: None,
                genres: Vec::new(),
                duration_secs: Some(600),
                completed: Some(true),
                watched_secs: 600,
                play_count: 1,
            }
        }
        let mut state = super::HistoryState {
            history: vec![completed("Film", MediaKind::Movie, None)],
            history_rev: 7,
            stats_cache: std::cell::RefCell::new(None),
            watched_keys_cache: std::cell::RefCell::new(None),
            history_state: super::LoadState::Ready,
        };

        let first = state.watched_keys();
        assert_eq!(
            first,
            super::history_service::completed_watched_keys(&state.history),
            "the first call computes the pure watched-key set"
        );
        assert_eq!(
            state.completed_episode_coords(),
            super::history_service::completed_episode_coords(&state.history),
            "the coords read shares the same cache entry"
        );

        state
            .history
            .push(completed("Dark", MediaKind::Episode, Some("S01E02")));
        assert_eq!(
            state.watched_keys(),
            first,
            "a second call at the same rev returns the cached set"
        );

        let new_rows = vec![
            completed("Film", MediaKind::Movie, None),
            completed("Dark", MediaKind::Episode, Some("S01E02")),
        ];
        state.apply_loaded_history(new_rows.clone());
        assert_eq!(
            state.watched_keys(),
            super::history_service::completed_watched_keys(&new_rows),
            "the rev bump recomputes the watched keys"
        );
        assert_eq!(
            state.completed_episode_coords(),
            super::history_service::completed_episode_coords(&new_rows),
            "the rev bump recomputes the episode coords"
        );

        let coords_first = super::HistoryState {
            history: vec![completed("Dark", MediaKind::Episode, Some("S01E02"))],
            history_rev: 3,
            stats_cache: std::cell::RefCell::new(None),
            watched_keys_cache: std::cell::RefCell::new(None),
            history_state: super::LoadState::Ready,
        };
        assert_eq!(
            coords_first.completed_episode_coords(),
            super::history_service::completed_episode_coords(&coords_first.history),
            "the coords accessor populates the shared cache from empty"
        );
        {
            let cache = coords_first.watched_keys_cache.borrow();
            assert!(
                cache.as_ref().is_some_and(|stored| stored.is_current(3)),
                "completed_episode_coords stores a cache entry for the current rev"
            );
        }
        assert_eq!(
            coords_first.watched_keys(),
            super::history_service::completed_watched_keys(&coords_first.history),
            "watched_keys reuses the cache populated by completed_episode_coords"
        );
    }
}
