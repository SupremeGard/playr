//! Per-profile user lists loaded together and filtered by visibility policy.

use super::super::ProfileContext;
use super::super::collections_service::{self, Collection};
use super::super::command_palette;
use super::super::ratings_service::{self, RatingItem};
use super::super::search_recents;
use super::super::visibility_service::{self, VisibilityPolicy};
use super::super::watchlist_service::{self, WatchlistItem};

/// Profile-scoped lists loaded together for boot, PIN unlock, and import reload.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[must_use]
pub(crate) struct ProfileSnapshot {
    pub(crate) recents: Vec<String>,
    pub(crate) recent_commands: Vec<String>,
    pub(crate) watchlist: Vec<WatchlistItem>,
    pub(crate) collections: Vec<Collection>,
    pub(crate) ratings: Vec<RatingItem>,
}

/// Load all profile lists, applying visibility filtering to watchlist, collections, and ratings.
pub(crate) fn load(ctx: &ProfileContext, visibility: VisibilityPolicy) -> ProfileSnapshot {
    ProfileSnapshot {
        recents: search_recents::list(ctx),
        recent_commands: command_palette::list(ctx),
        watchlist: visibility_service::visible_watchlist_items(
            watchlist_service::list(ctx),
            visibility,
        ),
        collections: visibility_service::visible_collections(
            collections_service::list(ctx),
            visibility,
        ),
        ratings: visibility_service::visible_rating_items(ratings_service::list(ctx), visibility),
    }
}
