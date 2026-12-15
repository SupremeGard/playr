//! Collections/ratings state (issue #84 slices 9/26/31: extracted
//! from `VistoraView`; GPUI collection/rating methods stay in
//! app.rs).

use gpui_kit::component::input::InputState;
use gpui_kit::Entity;

use super::app::media_ref_from_snapshot;
use super::components::collections::CollectionSummary;
use super::services::collections_service::Collection;
use super::services::ratings_service::RatingItem;
use super::services::visibility_service;
use super::services::watchlist_service::WatchlistItem;
use super::services::MediaRef;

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
    /// watchlist_rev, pool_rev, allow_override)` (issue #82): render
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
    pub(crate) allow_override: bool,
    pub(crate) summaries: Vec<CollectionSummary>,
}

impl CollectionSummariesCache {
    pub(crate) const fn is_current(
        &self,
        collections_rev: u64,
        watchlist_rev: u64,
        pool_rev: u64,
        allow_override: bool,
    ) -> bool {
        self.collections_rev == collections_rev
            && self.watchlist_rev == watchlist_rev
            && self.pool_rev == pool_rev
            && self.allow_override == allow_override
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
    allow_override: bool,
) -> Vec<MediaRef> {
    let mut resolved = Vec::new();
    for member in &collection.members {
        if let Some(pool_media) = pool_index.get(member.id.as_str()) {
            if visibility_service::media_ref_is_visible(pool_media, allow_override) {
                resolved.push((*pool_media).clone());
            }
            continue;
        }
        if let Some(item) = watchlist.iter().find(|item| item.id == member.id) {
            if visibility_service::watchlist_item_is_visible(item, allow_override) {
                resolved.push(media_ref_from_snapshot(item, "Watchlist"));
            }
            continue;
        }
        let snapshot = WatchlistItem::from(member);
        if visibility_service::watchlist_item_is_visible(&snapshot, allow_override) {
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
    allow_override: bool,
) -> Vec<CollectionSummary> {
    collections
        .iter()
        .map(|collection| {
            let members =
                resolve_collection_members(collection, pool_index, watchlist, allow_override);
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
