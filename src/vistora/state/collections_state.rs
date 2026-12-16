//! Collections/ratings state (issue #84 slices 9/26/31: extracted
//! from `VistoraView`; GPUI collection/rating methods stay in
//! app.rs).

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::super::app::media_ref_from_snapshot;
use super::super::components::collections::CollectionSummary;
use super::super::services::MediaRef;
use super::super::services::collections_service::{Collection, MoveDirection};
use super::super::services::error::Result;
use super::super::services::ratings_service::{self, RatingItem, RatingValue};
use super::super::services::visibility_service::{self, VisibilityPolicy};
use super::super::services::watchlist_service::WatchlistItem;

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
    /// Memoizes the Collection page's resolved members per
    /// `(collections_rev, watchlist_rev, pool_rev, visibility,
    /// selected_collection)` (issue #82): render resolved them
    /// through a freshly built pool index every frame, but they
    /// only change when one of those inputs changes.
    pub(crate) members_cache: std::cell::RefCell<Option<CollectionMembersCache>>,
    /// Like/dislike ratings (issue #65) for the active profile,
    /// loaded like the watchlist (visible titles only) and refreshed
    /// after every mutation; empty while PIN-locked or boot-blocked,
    /// and never loaded while `pin_gate.is_some()`.
    pub(crate) ratings: Vec<RatingItem>,
    /// Bumped at every `ratings` assignment (issue #125): the
    /// Home-derivations cache key — see `home_state`.
    pub(crate) ratings_rev: u64,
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
    /// Boot construction (issue #84): the shell's initial
    /// collections/ratings plus the two retained name inputs;
    /// caches cold, nothing selected or pending.
    pub(crate) const fn new(
        collections: Vec<Collection>,
        ratings: Vec<RatingItem>,
        collection_new_name_input: Entity<InputState>,
        collection_rename_input: Entity<InputState>,
    ) -> Self {
        Self {
            collections,
            collections_rev: 0,
            summaries_cache: std::cell::RefCell::new(None),
            members_cache: std::cell::RefCell::new(None),
            ratings,
            ratings_rev: 0,
            selected_collection: None,
            collection_new_name_input,
            collection_rename_input,
            collection_rename_target: None,
            collection_delete_target: None,
        }
    }

    /// Replace the collections and bump `collections_rev` (issue
    /// #84): the summaries-cache key, so every reload invalidates it.
    pub(crate) fn replace_collections(&mut self, collections: Vec<Collection>) {
        self.collections = collections;
        self.collections_rev = self.collections_rev.wrapping_add(1);
    }

    /// Replace the ratings (issue #84) and bump `ratings_rev`
    /// (issue #125): the Home-derivations cache key, so a ratings
    /// change invalidates the cached recommendation rows.
    pub(crate) fn apply_ratings(&mut self, ratings: Vec<RatingItem>) {
        self.ratings = ratings;
        self.ratings_rev = self.ratings_rev.wrapping_add(1);
    }

    /// Apply one optimistic rating press (issue #112) to the visible
    /// ratings list and bump `ratings_rev`: clears remove matching
    /// rows, sets replace matching rows; a newly set row is display-
    /// filtered fail-closed exactly like a reload.
    ///
    /// # Errors
    /// `ServiceError::Validation` when the rating id is blank/overlong
    /// or the list is at [`ratings_service::MAX_RATINGS`]; nothing is
    /// changed in that case.
    pub(crate) fn apply_rating_change(
        &mut self,
        media: &MediaRef,
        outcome: RatingOutcome,
        visibility: VisibilityPolicy,
    ) -> Result<()> {
        if let Some(value) = outcome.value() {
            let item = ratings_service::apply_set_in_memory(&mut self.ratings, media, value)?;
            if !visibility_service::rating_item_is_visible(&item, visibility) {
                ratings_service::apply_clear_in_memory(&mut self.ratings, media);
            }
        } else {
            ratings_service::apply_clear_in_memory(&mut self.ratings, media);
        }
        self.ratings_rev = self.ratings_rev.wrapping_add(1);
        Ok(())
    }

    /// Cached collection summaries for the current revisions, if
    /// the memo is current (#84: moved from the shell's
    /// `collection_summaries_now` cache read).
    pub(crate) fn cached_summaries(
        &self,
        watchlist_rev: u64,
        pool_rev: u64,
        visibility: VisibilityPolicy,
    ) -> Option<Vec<CollectionSummary>> {
        self.summaries_cache
            .borrow()
            .as_ref()
            .filter(|cache| {
                cache.is_current(self.collections_rev, watchlist_rev, pool_rev, visibility)
            })
            .map(|hit| hit.summaries.clone())
    }

    /// Memoize freshly computed summaries under the current
    /// revisions (#84: the cache write from `collection_summaries_now`).
    pub(crate) fn remember_summaries(
        &self,
        watchlist_rev: u64,
        pool_rev: u64,
        visibility: VisibilityPolicy,
        summaries: &[CollectionSummary],
    ) {
        *self.summaries_cache.borrow_mut() = Some(CollectionSummariesCache {
            collections_rev: self.collections_rev,
            watchlist_rev,
            pool_rev,
            visibility,
            summaries: summaries.to_vec(),
        });
    }

    /// Resolved Collection-page members for `key`: the memo on a
    /// hit, otherwise `compute()` (the shell's pool-index
    /// resolution) memoized under the same key (issue #82).
    pub(crate) fn members_or_compute(
        &self,
        key: &CollectionMembersKey,
        compute: impl FnOnce() -> Vec<MediaRef>,
    ) -> Vec<MediaRef> {
        if let Some(hit) = self
            .members_cache
            .borrow()
            .as_ref()
            .filter(|cache| cache.is_current(self.collections_rev, key))
        {
            return hit.members.clone();
        }
        let members = compute();
        *self.members_cache.borrow_mut() = Some(CollectionMembersCache {
            collections_rev: self.collections_rev,
            key: key.clone(),
            members: members.clone(),
        });
        members
    }

    /// Plan a delete confirmation (#84: the pending-target guard
    /// moved from the shell's `confirm_collection_delete`): `Some`
    /// only when `collection_id` is the BeginDelete target,
    /// carrying the display name and whether it is the open
    /// collection. Read-only; the shell clears targets after a
    /// successful delete.
    pub(crate) fn delete_confirmation(&self, collection_id: &str) -> Option<DeleteConfirmation> {
        if self.collection_delete_target.as_deref() != Some(collection_id) {
            return None;
        }
        Some(DeleteConfirmation {
            name: self
                .collections
                .iter()
                .find(|collection| collection.id == collection_id)
                .map_or_else(String::new, |collection| collection.name.clone()),
            was_selected: self.selected_collection.as_deref() == Some(collection_id),
        })
    }
}

/// A confirmed delete's display facts (#84).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DeleteConfirmation {
    pub(crate) name: String,
    pub(crate) was_selected: bool,
}

/// What rating `media` with `requested` does (#84: the
/// clear-vs-set decision moved from the shell's `rate_media`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RatingOutcome {
    /// The active value was pressed again: clear the rating.
    Clear,
    /// Set a like.
    Like,
    /// Set a dislike.
    Dislike,
}

impl RatingOutcome {
    /// Whether this outcome clears instead of setting.
    pub(crate) const fn clears(self) -> bool {
        matches!(self, Self::Clear)
    }

    /// The like/dislike value to persist, or `None` when clearing
    /// (issue #112: maps the controller outcome to a mutation).
    pub(crate) const fn value(self) -> Option<RatingValue> {
        match self {
            Self::Clear => None,
            Self::Like => Some(RatingValue::Like),
            Self::Dislike => Some(RatingValue::Dislike),
        }
    }

    /// The status line for this outcome (exact shell strings, #84).
    #[must_use]
    pub(crate) fn message(self, title: &str) -> String {
        match self {
            Self::Clear => format!("Removed your rating for “{title}”"),
            Self::Like => {
                format!("Liked “{title}” — similar titles will be recommended")
            }
            Self::Dislike => format!("Marked “{title}” as not recommended"),
        }
    }
}

/// Decide a rating press (#84): pressing the active value again
/// clears it; anything else sets the requested value.
#[must_use]
pub(crate) const fn rating_outcome(
    current: Option<RatingValue>,
    requested: RatingValue,
) -> RatingOutcome {
    match (current, requested) {
        (Some(RatingValue::Like), RatingValue::Like)
        | (Some(RatingValue::Dislike), RatingValue::Dislike) => RatingOutcome::Clear,
        (_, RatingValue::Like) => RatingOutcome::Like,
        (_, RatingValue::Dislike) => RatingOutcome::Dislike,
    }
}

/// Id → pool-ref index over already display-filtered pools (#59,
/// #84: moved from the shell's `collection_pool_index`): first
/// pool wins (callers pass the library first for local-artwork
/// precedence), explore items last.
pub(crate) fn pool_index<'a>(
    pools: &[&'a [MediaRef]],
    explore_items: &'a [MediaRef],
) -> std::collections::HashMap<&'a str, &'a MediaRef> {
    let mut index = std::collections::HashMap::new();
    for pool in pools {
        for media in *pool {
            index.entry(media.id.as_str()).or_insert(media);
        }
    }
    for media in explore_items {
        index.entry(media.id.as_str()).or_insert(media);
    }
    index
}

/// Status line for a member toggle (#84).
#[must_use]
pub(crate) fn member_toggle_message(title: &str, collection_name: &str, added: bool) -> String {
    if added {
        format!("Added “{title}” to “{collection_name}”")
    } else {
        format!("Removed “{title}” from “{collection_name}”")
    }
}

/// Status line for a member removal (#84).
#[must_use]
pub(crate) fn member_removed_message(title: &str, collection_name: &str) -> String {
    format!("Removed “{title}” from “{collection_name}”")
}

/// Status line for a member move (#84).
#[must_use]
pub(crate) fn member_moved_message(
    title: &str,
    direction: MoveDirection,
    collection_name: &str,
) -> String {
    let verb = match direction {
        MoveDirection::Up => "up",
        MoveDirection::Down => "down",
    };
    format!("Moved “{title}” {verb} in “{collection_name}”")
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

/// Cache key for [`CollectionsState::members_or_compute`]
/// (issue #82): the watchlist/pool revisions, display policy, and
/// Collection-page selection the members were resolved for.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CollectionMembersKey {
    pub(crate) watchlist_rev: u64,
    pub(crate) pool_rev: u64,
    pub(crate) visibility: VisibilityPolicy,
    pub(crate) selected_collection: Option<String>,
}

/// Memoized resolved Collection-page members (issue #82):
/// current only for the `collections_rev` and key it was
/// computed in.
pub(crate) struct CollectionMembersCache {
    pub(crate) collections_rev: u64,
    pub(crate) key: CollectionMembersKey,
    pub(crate) members: Vec<MediaRef>,
}

impl CollectionMembersCache {
    pub(crate) fn is_current(&self, collections_rev: u64, key: &CollectionMembersKey) -> bool {
        self.collections_rev == collections_rev && self.key == *key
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
    use super::super::super::services::MediaKind;
    use super::*;

    #[cfg(feature = "vistora-tests")]
    use super::super::super::services::ratings_service::RatingValue;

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
            members_cache: std::cell::RefCell::new(None),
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
            ratings_rev: 7,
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
        assert_eq!(
            state.ratings_rev, 8,
            "apply_ratings bumps the ratings rev 7 -> 8 (issue #125)"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn collections_apply_rating_change_updates_visible_rows_and_revision(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = collections_state_fixture(cx);
        let policy = VisibilityPolicy::new(
            super::super::super::services::visibility_service::Visibility::Enforce,
        );
        let media = MediaRef {
            id: "movie-1".to_string(),
            title: "Movie One".to_string(),
            kind: MediaKind::Movie,
            year: Some(2001),
            play_target: Some("Movie One".to_string()),
            ..MediaRef::default()
        };
        let before_rev = state.ratings_rev;
        state
            .apply_rating_change(&media, RatingOutcome::Like, policy)
            .expect("valid rating");
        assert!(
            state
                .ratings
                .iter()
                .any(|item| item.id == "movie-1" && item.value == RatingValue::Like),
            "optimistic like updates the visible ratings: {:?}",
            state.ratings
        );
        assert_eq!(state.ratings_rev, before_rev + 1);

        let before_rev = state.ratings_rev;
        state
            .apply_rating_change(&media, RatingOutcome::Dislike, policy)
            .expect("switch rating");
        assert_eq!(
            state
                .ratings
                .iter()
                .filter(|item| item.id == "movie-1")
                .count(),
            1,
            "switch replaces the matching row"
        );
        assert_eq!(
            state
                .ratings
                .iter()
                .find(|item| item.id == "movie-1")
                .map(|item| item.value),
            Some(RatingValue::Dislike)
        );
        assert_eq!(state.ratings_rev, before_rev + 1);

        state
            .apply_rating_change(&media, RatingOutcome::Clear, policy)
            .expect("clear rating");
        assert!(!state.ratings.iter().any(|item| item.id == "movie-1"));
    }

    #[test]
    fn rating_outcome_clears_on_repeat_and_sets_otherwise() {
        use super::RatingOutcome;
        assert_eq!(
            rating_outcome(Some(RatingValue::Like), RatingValue::Like),
            RatingOutcome::Clear,
            "re-pressing like clears"
        );
        assert_eq!(
            rating_outcome(Some(RatingValue::Dislike), RatingValue::Dislike),
            RatingOutcome::Clear,
            "re-pressing dislike clears"
        );
        assert_eq!(
            rating_outcome(Some(RatingValue::Dislike), RatingValue::Like),
            RatingOutcome::Like,
            "the other value replaces"
        );
        assert_eq!(
            rating_outcome(None, RatingValue::Dislike),
            RatingOutcome::Dislike,
            "no current rating sets"
        );
        assert!(RatingOutcome::Clear.clears(), "Clear reports clears()");
        assert!(!RatingOutcome::Like.clears(), "Like does not clear");
        assert_eq!(
            RatingOutcome::Clear.message("Sintel"),
            "Removed your rating for “Sintel”"
        );
        assert_eq!(
            RatingOutcome::Like.message("Sintel"),
            "Liked “Sintel” — similar titles will be recommended"
        );
        assert_eq!(
            RatingOutcome::Dislike.message("Sintel"),
            "Marked “Sintel” as not recommended"
        );
    }

    #[test]
    fn pool_index_first_pool_wins_and_explore_last() {
        let local = super::MediaRef {
            id: "x".to_string(),
            title: "Local".to_string(),
            ..super::MediaRef::default()
        };
        let catalog = super::MediaRef {
            id: "x".to_string(),
            title: "Catalog".to_string(),
            ..super::MediaRef::default()
        };
        let explore_only = super::MediaRef {
            id: "y".to_string(),
            title: "Explore".to_string(),
            ..super::MediaRef::default()
        };
        let local_pool = [local.clone()];
        let catalog_pool = [catalog];
        let explore_pool = [explore_only.clone()];
        let index = pool_index(&[&local_pool, &catalog_pool], &explore_pool);
        assert_eq!(
            index.get("x").map(|media| media.title.as_str()),
            Some("Local"),
            "the first pool wins a duplicate id"
        );
        assert_eq!(
            index.get("y").map(|media| media.title.as_str()),
            Some("Explore"),
            "explore-only ids still index"
        );
    }

    #[test]
    fn member_messages_match_the_shell_strings() {
        use super::super::super::services::collections_service::MoveDirection;
        assert_eq!(
            member_toggle_message("Sintel", "Favs", true),
            "Added “Sintel” to “Favs”"
        );
        assert_eq!(
            member_toggle_message("Sintel", "Favs", false),
            "Removed “Sintel” from “Favs”"
        );
        assert_eq!(
            member_removed_message("Sintel", "Favs"),
            "Removed “Sintel” from “Favs”"
        );
        assert_eq!(
            member_moved_message("Sintel", MoveDirection::Up, "Favs"),
            "Moved “Sintel” up in “Favs”"
        );
        assert_eq!(
            member_moved_message("Sintel", MoveDirection::Down, "Favs"),
            "Moved “Sintel” down in “Favs”"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn collections_summaries_cache_and_delete_confirmation(cx: &mut gpui_kit::TestAppContext) {
        let mut state = collections_state_fixture(cx);
        let visibility = VisibilityPolicy::new(visibility_service::Visibility::Enforce);
        assert!(
            state.cached_summaries(5, 7, visibility).is_none(),
            "an empty memo misses"
        );
        let summaries = vec![
            super::super::super::components::collections::CollectionSummary {
                id: "stale".to_string(),
                name: "Stale".to_string(),
                poster_path: None,
                member_count: 0,
            },
        ];
        state.remember_summaries(5, 7, visibility, &summaries);
        assert_eq!(
            state.cached_summaries(5, 7, visibility),
            Some(summaries.clone()),
            "remembered summaries hit under the same keys"
        );
        assert!(
            state.cached_summaries(6, 7, visibility).is_none(),
            "a watchlist rev bump misses"
        );
        assert!(
            state.cached_summaries(5, 8, visibility).is_none(),
            "a pool rev bump misses"
        );

        // Delete confirmation: only the pending target confirms.
        assert!(
            state.delete_confirmation("stale").is_none(),
            "no pending target confirms nothing"
        );
        state.collection_delete_target = Some("stale".to_string());
        let confirmation = state
            .delete_confirmation("stale")
            .expect("the pending target confirms");
        assert_eq!(confirmation.name, "Stale", "confirmation carries the name");
        assert!(
            !confirmation.was_selected,
            "the fixture collection is not selected"
        );
        assert!(
            state.delete_confirmation("other").is_none(),
            "a different id does not confirm"
        );
        state.selected_collection = Some("stale".to_string());
        assert!(
            state
                .delete_confirmation("stale")
                .expect("still the pending target")
                .was_selected,
            "the open collection reports was_selected"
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

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn collections_members_or_compute_caches_by_key(cx: &mut gpui_kit::TestAppContext) {
        use std::cell::Cell;

        let state = collections_state_fixture(cx);
        let enforce = VisibilityPolicy::new(visibility_service::Visibility::Enforce);
        let key = |selected: Option<&str>| CollectionMembersKey {
            watchlist_rev: 5,
            pool_rev: 7,
            visibility: enforce,
            selected_collection: selected.map(str::to_string),
        };
        let members = vec![MediaRef {
            id: "movie-1".to_string(),
            title: "Movie One".to_string(),
            ..MediaRef::default()
        }];

        // Empty memo: compute runs once and is memoized.
        let computes = Cell::new(0);
        let first = state.members_or_compute(&key(Some("stale")), || {
            computes.set(computes.get() + 1);
            members.clone()
        });
        assert_eq!(first, members, "a miss returns the computed members");
        assert_eq!(computes.get(), 1, "an empty memo computes once");

        // Same key: hit, compute does not run again.
        let second = state.members_or_compute(&key(Some("stale")), || {
            computes.set(computes.get() + 1);
            Vec::new()
        });
        assert_eq!(second, members, "the same key hits the memo");
        assert_eq!(computes.get(), 1, "a hit does not recompute");

        // Every key component changing misses and recomputes.
        for changed in [
            CollectionMembersKey {
                watchlist_rev: 6,
                ..key(Some("stale"))
            },
            CollectionMembersKey {
                pool_rev: 8,
                ..key(Some("stale"))
            },
            CollectionMembersKey {
                visibility: VisibilityPolicy::new(visibility_service::Visibility::Allow),
                ..key(Some("stale"))
            },
            key(Some("other")),
            key(None),
        ] {
            let before = computes.get();
            let _ = state.members_or_compute(&changed, || {
                computes.set(computes.get() + 1);
                Vec::new()
            });
            assert_eq!(
                computes.get(),
                before + 1,
                "changed key {changed:?} must recompute"
            );
        }
    }

    #[test]
    fn collection_members_cache_is_current_only_for_the_same_key() {
        let enforce = VisibilityPolicy::new(visibility_service::Visibility::Enforce);
        let base = CollectionMembersKey {
            watchlist_rev: 5,
            pool_rev: 7,
            visibility: enforce,
            selected_collection: Some("c1".to_string()),
        };
        let cache = CollectionMembersCache {
            collections_rev: 3,
            key: base.clone(),
            members: Vec::new(),
        };
        assert!(
            cache.is_current(3, &base),
            "same collections rev + key hits"
        );
        assert!(!cache.is_current(4, &base), "collections reload must miss");
        assert!(
            !cache.is_current(
                3,
                &CollectionMembersKey {
                    watchlist_rev: 6,
                    ..base.clone()
                }
            ),
            "watchlist reload must miss"
        );
        assert!(
            !cache.is_current(
                3,
                &CollectionMembersKey {
                    pool_rev: 8,
                    ..base.clone()
                }
            ),
            "pool change must miss"
        );
        assert!(
            !cache.is_current(
                3,
                &CollectionMembersKey {
                    visibility: VisibilityPolicy::new(visibility_service::Visibility::Allow),
                    ..base.clone()
                }
            ),
            "admin override change must miss"
        );
        assert!(
            !cache.is_current(
                3,
                &CollectionMembersKey {
                    selected_collection: Some("c2".to_string()),
                    ..base
                }
            ),
            "selection change must miss"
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
