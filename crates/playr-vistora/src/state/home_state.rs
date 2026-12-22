use std::cell::RefCell;

use super::super::services::MediaRef;
use super::super::services::visibility_service::VisibilityPolicy;

mod derive;
mod signals;

pub(crate) use self::derive::{HomeDerivationInputs, derive_home};
#[cfg(test)]
pub(crate) use self::derive::{
    MAX_HERO_SLIDES, continue_watching_items, hero_item, hero_slide, hero_slides,
    recently_added_episodes, recently_added_movies,
};
#[cfg(test)]
pub(crate) use self::signals::{
    flatten_recommendation_rows, history_signals, rating_signals, recommendation_rows,
    watchlist_signals,
};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeroSlide {
    pub(crate) media: MediaRef,
    pub(crate) eyebrow: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HomeKey {
    pub(crate) history_rev: u64,
    pub(crate) pool_rev: u64,
    pub(crate) watchlist_rev: u64,
    pub(crate) ratings_rev: u64,
    pub(crate) visibility: VisibilityPolicy,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct HomeDerivations {
    pub(crate) hero_slides: Vec<HeroSlide>,
    pub(crate) continue_items: Vec<MediaRef>,
    pub(crate) recommended_items: Vec<MediaRef>,
    pub(crate) recently_added_movies: Vec<MediaRef>,
    pub(crate) recently_added_episodes: Vec<MediaRef>,
    pub(crate) watchlist_empty: bool,
    pub(crate) ratings_empty: bool,
}

pub(crate) struct HomeState {
    pub(crate) cache: RefCell<Option<HomeCache>>,
}

impl HomeState {
    pub(crate) const fn new() -> Self {
        Self {
            cache: RefCell::new(None),
        }
    }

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
    use crate::services::visibility_service::Visibility;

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
