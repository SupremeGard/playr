//! History + stats-cache state (issue #84 slices 11/13: extracted
//! from `VistoraView`; load_history spawn stays in app.rs).

use std::time::{SystemTime, UNIX_EPOCH};

use super::components::states::LoadState;
use super::services::history_service::HistoryItem;
use super::services::stats_service;

/// History-cluster state (issue #84 slice 11: extracted verbatim
/// from VistoraView; GPUI-spawning history load / stats methods stay
/// on the shell for now).
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 11)"
)]
pub(crate) struct HistoryState {
    pub(crate) history: Vec<HistoryItem>,
    /// Bumped at every `history` assignment (the `load_history`
    /// completion); the stats-cache key — see `stats_cache`.
    pub(crate) history_rev: u64,
    /// Memoizes `stats_now` per `(history_rev, month)`: render calls
    /// it several times per frame (issue #82), but the snapshot only
    /// changes when history reloads or the UTC month rolls over.
    pub(crate) stats_cache: std::cell::RefCell<Option<StatsCache>>,
    pub(crate) history_state: LoadState,
}

impl HistoryState {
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
