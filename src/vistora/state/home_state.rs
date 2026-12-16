//! Home derived-data cache (issue #125: extracted so the shell
//! file stays under its #84 size budget, mirroring `accessors`).
//!
//! Home's hero enrichment, Continue Watching items,
//! recommendation rows, and recently-added top 16 are pure
//! derivations of history, the library/trending pools, the
//! watchlist, the ratings, and the visibility policy. Recomputing
//! them every render cloned full pools and re-scored every
//! candidate; this cache memoizes the DTO derivations (never
//! GPUI elements) by the revisions of every input, following the
//! issue #82 pattern of the stats/watched-keys/enriched caches.

use std::cell::RefCell;

use super::super::app::VistoraView;
use super::super::pages::home::{self, HomeDerivationInputs};
use super::super::services::MediaRef;
use super::super::services::visibility_service::VisibilityPolicy;

/// Cache key for [`HomeDerivations`]: the revision of every input
/// the derivation reads. `pool_rev` is the library catalog
/// revision — bumped at every library/trending/popular pool
/// mutation (see `LibraryState::pool_rev`) — so a library scan or
/// a trending load both invalidate. `ratings_rev` is bumped by
/// `CollectionsState::apply_ratings` (issue #125).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HomeKey {
    pub(crate) history_rev: u64,
    pub(crate) pool_rev: u64,
    pub(crate) watchlist_rev: u64,
    pub(crate) ratings_rev: u64,
    pub(crate) visibility: VisibilityPolicy,
}

/// Home's derived rows, computed by `pages::home::derive_home`:
/// DTO data only, so a cache hit reuses it verbatim and render
/// builds the GPUI elements from these slices.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct HomeDerivations {
    /// Pool ref enriching the hero's newest unfinished history row
    /// (`hero_match` result cloned; history identity still wins
    /// in `render_hero`).
    pub(crate) hero_enriched: Option<MediaRef>,
    /// Continue Watching cards (history identity already applied).
    pub(crate) continue_items: Vec<MediaRef>,
    /// `(heading, items)` recommendation rows, watchlisted ids
    /// already excluded and the visibility policy already applied.
    pub(crate) recommendation_rows: Vec<(String, Vec<MediaRef>)>,
    /// The 16 most recently added local titles.
    pub(crate) recently_added: Vec<MediaRef>,
    /// Whether the watchlist slice was empty (the "Nothing played
    /// yet" empty-state gate pairs this with `ratings_empty`).
    pub(crate) watchlist_empty: bool,
    /// Whether the ratings slice was empty (see `watchlist_empty`).
    pub(crate) ratings_empty: bool,
}

/// Home-derivation state (issue #125): a one-entry memo keyed by
/// [`HomeKey`], in a `RefCell` because render takes `&self`
/// (the same shape as the #82 caches).
pub(crate) struct HomeState {
    pub(crate) cache: RefCell<Option<HomeCache>>,
}

impl HomeState {
    /// Cold cache (the shell's boot construction).
    pub(crate) const fn new() -> Self {
        Self {
            cache: RefCell::new(None),
        }
    }

    /// Cached derivations for `key`, computing via `compute()` on
    /// a miss only: a hit never runs the (pool-cloning, scoring,
    /// sorting) derivation.
    pub(crate) fn derivations_or_compute(
        &self,
        key: HomeKey,
        compute: impl FnOnce() -> HomeDerivations,
    ) -> HomeDerivations {
        if let Some(hit) = self
            .cache
            .borrow()
            .as_ref()
            .filter(|cache| cache.is_current(key))
        {
            return hit.derivations.clone();
        }
        let derivations = compute();
        *self.cache.borrow_mut() = Some(HomeCache {
            key,
            derivations: derivations.clone(),
        });
        derivations
    }
}

impl VistoraView {
    /// Home's derived rows for the current revisions (issue
    /// #125): cached by `(history_rev, pool_rev, watchlist_rev,
    /// ratings_rev, visibility)` in `home_ctl`, so repeated Home
    /// renders with unchanged inputs clone no pool, run no
    /// recommendation scoring, sort nothing, and scan no pool.
    pub(crate) fn home_derivations(&self) -> HomeDerivations {
        let key = HomeKey {
            history_rev: self.history_ctl.history_rev,
            pool_rev: self.library_ctl.pool_rev,
            watchlist_rev: self.watchlist_ctl.watchlist_rev,
            ratings_rev: self.collections_ctl.ratings_rev,
            visibility: self.profiles_ctl.visibility,
        };
        self.home_ctl.derivations_or_compute(key, || {
            home::derive_home(&HomeDerivationInputs {
                history: &self.history_ctl.history,
                library: &self.library_ctl.library,
                trending_movies: &self.trending_ctl.trending_movies,
                trending_tv: &self.trending_ctl.trending_tv,
                popular_movies: &self.trending_ctl.popular_movies,
                popular_tv: &self.trending_ctl.popular_tv,
                watchlist: &self.watchlist_ctl.watchlist,
                ratings: &self.collections_ctl.ratings,
                allow: self.profiles_ctl.visibility,
            })
        })
    }
}

/// Memoized [`HomeDerivations`]: current only for the [`HomeKey`]
/// it was computed in.
pub(crate) struct HomeCache {
    pub(crate) key: HomeKey,
    pub(crate) derivations: HomeDerivations,
}

impl HomeCache {
    pub(crate) fn is_current(&self, key: HomeKey) -> bool {
        self.key == key
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::vistora::services::visibility_service::Visibility;

    fn key() -> HomeKey {
        HomeKey {
            history_rev: 3,
            pool_rev: 5,
            watchlist_rev: 7,
            ratings_rev: 11,
            visibility: VisibilityPolicy::new(Visibility::Enforce),
        }
    }

    fn sentinel(label: &str) -> HomeDerivations {
        HomeDerivations {
            continue_items: vec![MediaRef {
                id: label.to_string(),
                title: label.to_string(),
                ..MediaRef::default()
            }],
            ..HomeDerivations::default()
        }
    }

    #[test]
    fn home_cache_is_current_only_for_the_same_key() {
        let cache = HomeCache {
            key: key(),
            derivations: HomeDerivations::default(),
        };
        assert!(cache.is_current(key()), "same key hits");
        for changed in [
            HomeKey {
                history_rev: 4,
                ..key()
            },
            HomeKey {
                pool_rev: 6,
                ..key()
            },
            HomeKey {
                watchlist_rev: 8,
                ..key()
            },
            HomeKey {
                ratings_rev: 12,
                ..key()
            },
            HomeKey {
                visibility: VisibilityPolicy::new(Visibility::Allow),
                ..key()
            },
        ] {
            assert!(
                !cache.is_current(changed),
                "any changed revision or policy must miss: {changed:?}"
            );
        }
    }

    #[test]
    fn home_derivations_reuse_the_memo_until_a_revision_changes() {
        // The compute closure stands in for `derive_home` (pool
        // clones, recommender scoring, the recently-added sort,
        // `hero_match` scans): counting its runs proves a hit
        // performs none of that work (issue #125 acceptance).
        let state = HomeState::new();
        let computes = Cell::new(0);
        let compute = |label: &str| {
            let computes = &computes;
            let label = label.to_owned();
            move || {
                computes.set(computes.get() + 1);
                sentinel(&label)
            }
        };

        let first = state.derivations_or_compute(key(), compute("first"));
        assert_eq!(computes.get(), 1, "a cold cache computes once");
        assert_eq!(first.continue_items[0].title, "first");

        let second = state.derivations_or_compute(key(), compute("second"));
        assert_eq!(
            computes.get(),
            1,
            "unchanged revisions hit the memo: no recompute"
        );
        assert_eq!(second, first, "a hit returns the cached derivations");

        // Each input revision (and the visibility policy)
        // invalidates exactly the next call.
        let mut expected = 1;
        for changed in [
            HomeKey {
                history_rev: 4,
                ..key()
            },
            HomeKey {
                pool_rev: 6,
                ..key()
            },
            HomeKey {
                watchlist_rev: 8,
                ..key()
            },
            HomeKey {
                ratings_rev: 12,
                ..key()
            },
            HomeKey {
                visibility: VisibilityPolicy::new(Visibility::Allow),
                ..key()
            },
        ] {
            let _ = state.derivations_or_compute(changed, compute("changed"));
            expected += 1;
            assert_eq!(
                computes.get(),
                expected,
                "key {changed:?} must recompute exactly once"
            );
            let _ = state.derivations_or_compute(changed, compute("again"));
            assert_eq!(
                computes.get(),
                expected,
                "key {changed:?} is then memoized again"
            );
        }
    }
}
