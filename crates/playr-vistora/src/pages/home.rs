mod render;

pub(crate) use render::{HomeRenderInputs, render};

#[cfg(all(test, feature = "vistora-tests"))]
use crate::components::collections::{CollectionActionHandler, CollectionSummary};
#[cfg(all(test, feature = "vistora-tests"))]
use crate::components::sidebar::SelectHandler;
#[cfg(test)]
use crate::services::history_service::HistoryItem;
#[cfg(test)]
use crate::services::recommender;
#[cfg(test)]
use crate::services::visibility_service::VisibilityPolicy;
#[cfg(test)]
use crate::services::{MediaKind, MediaRef};
#[cfg(test)]
use crate::state::home_state::{
    MAX_HERO_SLIDES, continue_watching_items, flatten_recommendation_rows, hero_item, hero_slide,
    hero_slides, history_signals, rating_signals, recently_added_episodes, recently_added_movies,
    recommendation_rows, watchlist_signals,
};

#[cfg(test)]
mod tests;
