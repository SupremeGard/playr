//! Collections/ratings state (issue #84 slices 9/26/31: extracted
//! from `VistoraView`; GPUI collection/rating methods stay in
//! app.rs).

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::app::media_ref_from_snapshot;
use super::components::collections::CollectionSummary;
use super::services::MediaRef;
use super::services::collections_service::Collection;
use super::services::ratings_service::RatingItem;
use super::services::visibility_service::{self, VisibilityPolicy};
use super::services::watchlist_service::WatchlistItem;

/// Collections/ratings-cluster state (issue #84 slice 9: extracted
/// verbatim from VistoraView; GPUI-spawning collection/rating
/// methods stay on the shell for now).
pub(crate) struct CollectionsState {
    /// Manual collections (issue #59) for the active profile, loaded
    /// like the watchlist (name-visible only) and refreshed after
    /// every mutation; empty while PIN-locked or boot-blocked.
    pub(crate) collections: Vec<Collection>,
    /// Bumped at every `collections` assignment after boot
    /// (`reload_collections`, PIN unlock); the summaries-cache key —
    /// see `summaries_cache`.
    pub(crate) collections_rev: u64,
    /// Memoizes `collection_summaries_now` per `(collections_rev,
    /// watchlist_rev, pool_rev, visibility)` (issue #82): render
    /// calls it several times per frame, but the cards only change
    /// when collections, the watchlist, or a pool changes.
    pub(crate) summaries_cache: std::cell::RefCell<Option<CollectionSummariesCache>>,
    /// Like/dislike ratings (issue #65) for the active profile,
    /// loaded like the watchlist (visible titles only) and refreshed
    /// after every mutation; empty while PIN-locked or boot-blocked,
    /// and never loaded while `pin_gate.is_some()`.
    pub(crate) ratings: Vec<RatingItem>,
    /// Collection id open on the Collection page, when any.
    pub(crate) selected_collection: Option<String>,
    /// Retained new-collection name field (Library create row +
    /// Details create-and-add share this one entity — the pages are
    /// never mounted together).
    pub(crate) collection_new_name_input: Entity<InputState>,
    /// Retained rename field for the Collection page panel.
    pub(crate) collection_rename_input: Entity<InputState>,
    /// Pending rename target (collection id), mirroring Profiles.
    pub(crate) collection_rename_target: Option<String>,
    /// Pending delete-confirmation target (collection id).
    pub(crate) collection_delete_target: Option<String>,
}

impl CollectionsState {
    /// Replace the collections and bump `collections_rev` (issue
    /// #84): the summaries-cache key, so every reload invalidates it.
    pub(crate) fn replace_collections(&mut self, collections: Vec<Collection>) {
        self.collections = collections;
        self.collections_rev = self.collections_rev.wrapping_add(1);
    }

    /// Replace the ratings (issue #84); no revision is keyed on them.
    pub(crate) fn apply_ratings(&mut self, ratings: Vec<RatingItem>) {
        self.ratings = ratings;
    }
}

/// Memoized collection summaries for `collection_summaries_now`
/// (issue #82): current only for the `collections_rev`,
/// `watchlist_rev`, `pool_rev`, and admin override it was computed in.
pub(crate) struct CollectionSummariesCache {
    pub(crate) collections_rev: u64,
    pub(crate) watchlist_rev: u64,
    pub(crate) pool_rev: u64,
    pub(crate) visibility: VisibilityPolicy,
    pub(crate) summaries: Vec<CollectionSummary>,
}

impl CollectionSummariesCache {
    pub(crate) fn is_current(
        &self,
        collections_rev: u64,
        watchlist_rev: u64,
        pool_rev: u64,
        visibility: VisibilityPolicy,
    ) -> bool {
        self.collections_rev == collections_rev
            && self.watchlist_rev == watchlist_rev
            && self.pool_rev == pool_rev
            && self.visibility == visibility
    }
}

/// Resolve a collection's curated members to display refs (issue
/// #59), in stored order. Resolution runs only through already
/// display-filtered pools (the shell's loaded library/catalog/search
/// vecs, indexed by id — re-checked here against moderation), then
/// the shell's equally filtered watchlist, then the member's own
/// stored snapshot (filtered by the watchlist predicate). A member
/// resolving nowhere visible is omitted from display (never deleted,
/// never shown raw): a pool hit that fails the re-check does NOT fall
/// back to its snapshot, so blocked art/text can never leak through
/// the fallback path.
#[allow(
    clippy::implicit_hasher,
    reason = "pool_index is the standard HashMap built by the shell collection_pool_index (app.rs); no caller chooses a hasher"
)]
pub(crate) fn resolve_collection_members(
    collection: &Collection,
    pool_index: &std::collections::HashMap<&str, &MediaRef>,
    watchlist: &[WatchlistItem],
    visibility: VisibilityPolicy,
) -> Vec<MediaRef> {
    let mut resolved = Vec::new();
    for member in &collection.members {
        if let Some(pool_media) = pool_index.get(member.id.as_str()) {
            if visibility_service::media_ref_is_visible(pool_media, visibility) {
                resolved.push((*pool_media).clone());
            }
            continue;
        }
        if let Some(item) = watchlist.iter().find(|item| item.id == member.id) {
            if visibility_service::watchlist_item_is_visible(item, visibility) {
                resolved.push(media_ref_from_snapshot(item, "Watchlist"));
            }
            continue;
        }
        let snapshot = WatchlistItem::from(member);
        if visibility_service::watchlist_item_is_visible(&snapshot, visibility) {
            resolved.push(media_ref_from_snapshot(&snapshot, "Collection"));
        }
    }
    resolved
}

/// Home/Library collection cards (issue #59): the collection name,
/// its first *visible* member's cached artwork (poster, else
/// backdrop — `None` when the first member has none, never borrowed
/// from a later member), and the visible member count.
#[allow(
    clippy::implicit_hasher,
    reason = "forwards the same shell-built standard HashMap pool_index from collection_pool_index into resolve_collection_members; no caller chooses a hasher"
)]
pub(crate) fn collection_summaries(
    collections: &[Collection],
    pool_index: &std::collections::HashMap<&str, &MediaRef>,
    watchlist: &[WatchlistItem],
    visibility: VisibilityPolicy,
) -> Vec<CollectionSummary> {
    collections
        .iter()
        .map(|collection| {
            let members = resolve_collection_members(collection, pool_index, watchlist, visibility);
            CollectionSummary {
                id: collection.id.clone(),
                name: collection.name.clone(),
                poster_path: members.first().and_then(|member| {
                    member
                        .poster_path
                        .clone()
                        .or_else(|| member.backdrop_path.clone())
                }),
                member_count: members.len(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::services::MediaKind;
    use super::*;

    #[cfg(feature = "vistora-tests")]
    use super::super::services::ratings_service::RatingValue;

    /// Build a `CollectionsState` with dummy input entities in a
    /// headless GPUI window (the two `Entity<InputState>` fields
    /// cannot be constructed without a context; same harness shape as
    /// `search_state_fixture`). Presets one stale collection and one
    /// stale rating at rev 3 so replacement is observable. Gated on
    /// `vistora-tests`, which enables gpui-kit's `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn collections_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::CollectionsState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some((
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                ));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (collection_new_name_input, collection_rename_input) =
            created.expect("window builder ran");
        super::CollectionsState {
            collections: vec![Collection {
                id: "stale".to_string(),
                name: "Stale".to_string(),
                members: Vec::new(),
                created_at: None,
            }],
            collections_rev: 3,
            summaries_cache: std::cell::RefCell::new(None),
            ratings: vec![RatingItem {
                id: "stale-1".to_string(),
                title: "Stale One".to_string(),
                kind_label: "movie".to_string(),
                kind: MediaKind::Movie,
                year: Some(2001),
                play_target: Some("Stale One".to_string()),
                tmdb_id: None,
                genres: Vec::new(),
                episode_label: None,
                value: RatingValue::Like,
            }],
            selected_collection: None,
            collection_new_name_input,
            collection_rename_input,
            collection_rename_target: None,
            collection_delete_target: None,
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn collections_replace_collections_swaps_and_bumps_rev(cx: &mut gpui_kit::TestAppContext) {
        let mut state = collections_state_fixture(cx);
        let replacement = vec![Collection {
            id: "c1".to_string(),
            name: "Favorites".to_string(),
            members: Vec::new(),
            created_at: None,
        }];

        state.replace_collections(replacement.clone());

        assert_eq!(
            state.collections, replacement,
            "replace_collections swaps in the replacement collections"
        );
        assert_eq!(
            state.collections_rev, 4,
            "replace_collections bumps the rev 3 -> 4"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn collections_apply_ratings_swaps_and_leaves_rev(cx: &mut gpui_kit::TestAppContext) {
        let mut state = collections_state_fixture(cx);
        let replacement = vec![RatingItem {
            id: "movie-1".to_string(),
            title: "Movie One".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: Some(2001),
            play_target: Some("Movie One".to_string()),
            tmdb_id: None,
            genres: Vec::new(),
            episode_label: None,
            value: RatingValue::Dislike,
        }];

        state.apply_ratings(replacement.clone());

        assert_eq!(
            state.ratings, replacement,
            "apply_ratings swaps in the replacement ratings"
        );
        assert_eq!(
            state.collections_rev, 3,
            "apply_ratings leaves the collections rev untouched"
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

    #[test]
    fn resolve_collection_members_prefers_pools_then_watchlist_then_snapshot() {
        use std::collections::HashMap;

        use crate::vistora::services::collections_service::{Collection, CollectionMember};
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
        // The pool row for this id is itself blocked: the clean-looking
        // snapshot must NOT leak through as a fallback.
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
        // Pool artwork wins; snapshot/watchlist fallbacks carry none.
        assert_eq!(
            resolved[0].poster_path,
            Some(std::path::PathBuf::from("/posters/pool.jpg"))
        );
        assert_eq!(resolved[1].source_label, "Watchlist");
        assert_eq!(resolved[1].poster_path, None);
        assert_eq!(resolved[2].source_label, "Collection");
        assert_eq!(resolved[2].poster_path, None);

        // The admin override shows the blocked snapshot member too
        // (and still never the blocked pool row's clean snapshot).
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

        use crate::vistora::services::collections_service::{Collection, CollectionMember};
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

        // First member has no artwork: the card shows none (later
        // members' art is never borrowed as "first member artwork").
        let snapshot_first = Collection {
            id: "c1".to_string(),
            name: "Snapshot First".to_string(),
            members: vec![
                member("snap", "Snapshot Title"),
                member("pool", "Pool Title"),
            ],
            created_at: None,
        };
        // A blocked first member is skipped: the pool member becomes
        // the first visible one and supplies the artwork.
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
}
