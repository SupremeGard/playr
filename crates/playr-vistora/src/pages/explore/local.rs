use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role, Styled as _,
    TestSupportExt as _, rems,
};

use super::header::keyed_state;
use super::types::ExploreRenderInputs;
use super::{
    MOVIES_GRID_GAP_REMS, MOVIES_GRID_ROW_GAP_REMS, RECENT_NEW_LIMIT, movies_card_width_rems,
    movies_grid_columns,
};
use crate::components::poster_card::poster_card;
use crate::components::states::{LoadState, empty_state, empty_state_with_icon, loading_state};
use crate::services::MediaRef;
use crate::services::catalog_service::SortOrder;
use crate::services::library_service;

fn recent_new_ids(library: &[MediaRef]) -> HashSet<String> {
    library_service::recently_added_top(library, RECENT_NEW_LIMIT)
        .into_iter()
        .map(|media| media.id.clone())
        .collect()
}

pub(super) fn visible_library_items(inputs: &ExploreRenderInputs<'_>) -> Vec<MediaRef> {
    let visible = inputs
        .filters
        .apply_with_watched(inputs.library, inputs.watched_keys);
    if inputs.filters.sort != SortOrder::Relevance {
        return visible;
    }
    library_service::recently_added_top(&visible, visible.len())
        .into_iter()
        .cloned()
        .collect()
}

pub(super) fn grid_for(
    inputs: &ExploreRenderInputs<'_>,
    items: &[MediaRef],
    new_ids: Option<&HashSet<String>>,
    viewport_width: f32,
) -> AnyElement {
    let columns = movies_grid_columns(viewport_width);
    let card_width = movies_card_width_rems(viewport_width);
    let rows: Vec<AnyElement> = items
        .chunks(columns)
        .map(|chunk| {
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap(rems(MOVIES_GRID_GAP_REMS))
                .children(chunk.iter().map(|media| {
                    let mut card = poster_card(
                        media.clone(),
                        (inputs.watchlisted)(&media.id),
                        inputs.on_open.clone(),
                        inputs.on_toggle_watchlist.clone(),
                    )
                    .with_focus_key(format!("explore-card-{}", media.id))
                    .with_width_rems(card_width);
                    if new_ids.is_some_and(|ids| ids.contains(&media.id)) {
                        card = card.with_new(true);
                    }
                    if media.play_target.is_some() {
                        card = card.with_play(inputs.on_play.clone());
                    }
                    card.into_any_element()
                }))
                .into_any_element()
        })
        .collect();
    v_flex()
        .id("explore-grid")
        .test_support()
        .w_full()
        .min_w_0()
        .gap(rems(MOVIES_GRID_ROW_GAP_REMS))
        .children(rows)
        .into_any_element()
}

pub(super) fn library_body(
    inputs: &ExploreRenderInputs<'_>,
    visible: &[MediaRef],
    viewport_width: f32,
    cx: &mut App,
) -> AnyElement {
    if *inputs.library_state == LoadState::Loading && inputs.library.is_empty() {
        return keyed_state(
            "explore-library-loading",
            "Loading your library",
            Role::Status,
            loading_state("your library", cx),
        );
    }
    if inputs.library.is_empty() {
        return keyed_state(
            "explore-library-empty",
            "Your library is empty",
            Role::Status,
            empty_state_with_icon(
                "Your library is empty",
                "Add folders in Local Library, or switch to Trending or Popular when TMDB is configured. You can also search from the header.",
                IconName::Clapperboard,
                None,
                cx,
            ),
        );
    }
    if visible.is_empty() {
        return keyed_state(
            "explore-filtered-empty",
            "Nothing matches these filters",
            Role::Status,
            empty_state(
                "Nothing matches these filters",
                "Local files carry filename/NFO metadata; loosen the filters or clear the search-within field.",
                cx,
            ),
        );
    }
    let new_ids = recent_new_ids(inputs.library);
    grid_for(inputs, visible, Some(&new_ids), viewport_width)
}
