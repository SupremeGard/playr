use std::path::PathBuf;

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::super::services::MediaRef;
use super::super::services::collections_service::{Collection, MoveDirection};
use super::super::services::error::Result;
use super::super::services::ratings_service::{self, RatingItem, RatingValue};
use super::super::services::visibility_service::{self, VisibilityPolicy};
use super::super::services::watchlist_service::{WatchlistItem, media_ref_from_snapshot};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CollectionSummary {
    pub id: String,
    pub name: String,
    pub poster_path: Option<PathBuf>,
    pub member_count: usize,
}

pub(crate) struct CollectionsState {
    pub(crate) collections: Vec<Collection>,
    pub(crate) collections_rev: u64,
    pub(crate) summaries_cache: std::cell::RefCell<Option<CollectionSummariesCache>>,
    pub(crate) members_cache: std::cell::RefCell<Option<CollectionMembersCache>>,
    pub(crate) ratings: Vec<RatingItem>,
    pub(crate) ratings_rev: u64,
    pub(crate) selected_collection: Option<String>,
    pub(crate) collection_new_name_input: Entity<InputState>,
    pub(crate) collection_rename_input: Entity<InputState>,
    pub(crate) collection_rename_target: Option<String>,
    pub(crate) collection_delete_target: Option<String>,
    pub(crate) mutation_in_flight: bool,
}

impl CollectionsState {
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
            mutation_in_flight: false,
        }
    }

    pub(crate) const fn begin_mutation(&mut self) -> bool {
        if self.mutation_in_flight {
            return false;
        }
        self.mutation_in_flight = true;
        true
    }

    pub(crate) const fn finish_mutation(&mut self) {
        self.mutation_in_flight = false;
    }

    pub(crate) fn replace_collections(&mut self, collections: Vec<Collection>) {
        self.collections = collections;
        self.collections_rev = self.collections_rev.wrapping_add(1);
    }

    pub(crate) fn apply_ratings(&mut self, ratings: Vec<RatingItem>) {
        self.ratings = ratings;
        self.ratings_rev = self.ratings_rev.wrapping_add(1);
    }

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

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DeleteConfirmation {
    pub(crate) name: String,
    pub(crate) was_selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RatingOutcome {
    Clear,
    Like,
    Dislike,
}

impl RatingOutcome {
    pub(crate) const fn clears(self) -> bool {
        matches!(self, Self::Clear)
    }

    pub(crate) const fn value(self) -> Option<RatingValue> {
        match self {
            Self::Clear => None,
            Self::Like => Some(RatingValue::Like),
            Self::Dislike => Some(RatingValue::Dislike),
        }
    }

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

#[must_use]
pub(crate) fn member_toggle_message(title: &str, collection_name: &str, added: bool) -> String {
    if added {
        format!("Added “{title}” to “{collection_name}”")
    } else {
        format!("Removed “{title}” from “{collection_name}”")
    }
}

#[must_use]
pub(crate) fn member_removed_message(title: &str, collection_name: &str) -> String {
    format!("Removed “{title}” from “{collection_name}”")
}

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

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CollectionMembersKey {
    pub(crate) watchlist_rev: u64,
    pub(crate) pool_rev: u64,
    pub(crate) visibility: VisibilityPolicy,
    pub(crate) selected_collection: Option<String>,
}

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
mod tests;
