use std::path::Path;

use gpui_kit::TestAppContext;

use super::catalog::{
    continue_watching_back_flow, movies_back_flow, tv_shows_back_flow, watchlist_back_flow,
};
use super::history::{history_origin_back_flow, search_results_back_flow};
use super::home::{home_back_and_keyboard_flow, responsive_back_flow};
use super::nested::{collection_back_flow, nested_details_back_flow};

pub fn back_navigation_flow(
    cx: &mut TestAppContext,
    state_root: &Path,
    library_seeded: &Path,
    library_movies: &Path,
) {
    home_back_and_keyboard_flow(cx, state_root);
    responsive_back_flow(cx, state_root);
    movies_back_flow(cx, state_root, library_movies);
    tv_shows_back_flow(cx, state_root);
    watchlist_back_flow(cx, state_root, library_movies);
    continue_watching_back_flow(cx, state_root);
    history_origin_back_flow(cx, state_root, library_seeded);
    search_results_back_flow(cx, state_root);
    nested_details_back_flow(cx, state_root, library_seeded);
    collection_back_flow(cx, state_root);
}
