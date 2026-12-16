//! History + stats-cache state (issue #84 slices 11/13: extracted
//! from `VistoraView`; load_history spawn stays in app.rs).

use std::time::{SystemTime, UNIX_EPOCH};

use super::super::components::states::LoadState;
use super::super::services::history_service::{self, HistoryItem};
use super::super::services::stats_service;

/// History-cluster state (issue #84 slice 11: extracted verbatim
/// from VistoraView; GPUI-spawning history load / stats methods stay
/// on the shell for now).
#[expect(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 11)"
)]
pub(crate) struct HistoryState {
    pub(crate) history: Vec<HistoryItem>,
    /// Bumped at every `history` assignment (the `load_history`
    /// completion); the stats-cache and watched-keys-cache key —
    /// see `stats_cache` / `watched_keys_cache`.
    pub(crate) history_rev: u64,
    /// Memoizes `stats_now` per `(history_rev, month)`: render calls
    /// it several times per frame (issue #82), but the snapshot only
    /// changes when history reloads or the UTC month rolls over.
    pub(crate) stats_cache: std::cell::RefCell<Option<StatsCache>>,
    /// Memoizes the completed watched-key set and episode coords
    /// per `history_rev` (issue #82): Explore/Search/Library render
    /// arms built them by rescanning history every frame, but they
    /// only change when history reloads.
    pub(crate) watched_keys_cache: std::cell::RefCell<Option<WatchedKeysCache>>,
    pub(crate) history_state: LoadState,
}

impl HistoryState {
    /// Empty history at revision 0 with cold caches, in the given
    /// load state (the shell's boot construction).
    pub(crate) const fn new(history_state: LoadState) -> Self {
        Self {
            history: Vec::new(),
            history_rev: 0,
            stats_cache: std::cell::RefCell::new(None),
            watched_keys_cache: std::cell::RefCell::new(None),
            history_state,
        }
    }

    /// Apply a loaded history (issue #84): replace the rows, bump
    /// `history_rev` (the stats-cache key), and mark the load ready.
    /// The shell recomputes the selected title's resume positions
    /// from the new rows after applying, before notifying.
    pub(crate) fn apply_loaded_history(&mut self, items: Vec<HistoryItem>) {
        self.history = items;
        self.history_rev = self.history_rev.wrapping_add(1);
        self.history_state = LoadState::Ready;
    }

    /// Stats snapshot computed on render (issue #66, B7d reuse): the
    /// Statistics page's pattern shared by Explore's popular panel
    /// and the History/Library stat cards. Profile invariant: see
    /// `stats_service::compute` — `self.history` only ever holds the
    /// active profile's rows.
    ///
    /// Cached by `(history_rev, month)` (issue #82): recomputed only
    /// when history reloads or the UTC month rolls over. A cache hit
    /// returns the snapshot as of its compute-time `now_secs` — in
    /// particular `compute`'s future-dated gating (`played_at <=
    /// now_secs`) is frozen at compute time, so a future-dated row
    /// that becomes past within the same month stays excluded until
    /// the next history reload or month rollover. Month (not day) is
    /// the key because every bucket label derives from the month;
    /// the only intra-month `now`-dependence is that gating.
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

    /// Completed watched keys for the catalog filters (issue #82):
    /// cached by `history_rev` so Explore/Search/Library frames do
    /// not rescan history (with a normalize per row) every render.
    /// The computation itself stays the pure
    /// `history_service::completed_watched_keys`.
    pub(crate) fn watched_keys(&self) -> std::collections::HashSet<String> {
        if let Some(hit) = self
            .watched_keys_cache
            .borrow()
            .as_ref()
            .filter(|cache| cache.is_current(self.history_rev))
        {
            return hit.watched_keys.clone();
        }
        let watched_keys = history_service::completed_watched_keys(&self.history);
        let episode_coords = history_service::completed_episode_coords(&self.history);
        *self.watched_keys_cache.borrow_mut() = Some(WatchedKeysCache {
            history_rev: self.history_rev,
            watched_keys: watched_keys.clone(),
            episode_coords,
        });
        watched_keys
    }

    /// Completed episode coords for the Library grouping (issue
    /// #82): shares the `watched_keys` cache entry and its
    /// `history_rev` key, computing both sets on the same miss.
    pub(crate) fn completed_episode_coords(
        &self,
    ) -> std::collections::BTreeMap<String, std::collections::BTreeSet<(u32, u32)>> {
        if let Some(hit) = self
            .watched_keys_cache
            .borrow()
            .as_ref()
            .filter(|cache| cache.is_current(self.history_rev))
        {
            return hit.episode_coords.clone();
        }
        // Miss: populate the shared entry through `watched_keys`
        // (which computes both sets), then read the coords back.
        let _ = self.watched_keys();
        self.watched_keys_cache
            .borrow()
            .as_ref()
            .map_or_else(std::collections::BTreeMap::new, |cache| {
                cache.episode_coords.clone()
            })
    }
}

/// Memoized [`stats_service::StatsSnapshot`] for `stats_now`
/// (issue #82): current only for the `history_rev` and UTC month it
/// was computed in.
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

/// Memoized completed watched keys + episode coords for
/// `watched_keys` / `completed_episode_coords` (issue #82):
/// current only for the `history_rev` they were computed in.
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
    use crate::vistora::services::MediaKind;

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

        // Rows changing underneath without a rev bump must not be
        // picked up: the rev is the cache key (every real history
        // assignment goes through `apply_loaded_history`, which bumps).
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
    }
}
