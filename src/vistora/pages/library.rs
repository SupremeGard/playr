//! Local Library page: configured folders and the films found in them.

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _};

use crate::vistora::components::poster_card::{poster_card, OpenHandler, WatchlistHandler};
use crate::vistora::components::states::{empty_state, loading_state};
use crate::vistora::pages::history::LoadState;
use crate::vistora::services::MediaRef;

/// Render the library page.
#[allow(clippy::too_many_arguments)]
pub fn render(
    directories: &[String],
    items: &[MediaRef],
    state: &LoadState,
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_4().p_6();
    page = page.child(
        div()
            .text_xl()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Local Library"),
    );
    page = page.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(if directories.is_empty() {
                "No library folders resolved. Set PLAYR_LIBRARY or place films in ~/Videos, ~/Movies or ~/Downloads.".to_string()
            } else {
                format!("Folders: {}", directories.join(", "))
            }),
    );
    if *state == LoadState::Loading && items.is_empty() {
        return page.child(loading_state("library", cx));
    }
    if items.is_empty() {
        return page.child(empty_state(
            "No local movies found",
            "The folders above are scanned for video files by filename. Folder configuration arrives in Settings (Phase 8).",
            cx,
        ));
    }
    for chunk in items.chunks(columns.max(1)) {
        page = page.child(
            h_flex()
                .items_start()
                .gap_3()
                .children(chunk.iter().map(|media| {
                    poster_card(
                        media.clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    )
                    .into_any_element()
                })),
        );
    }
    page
}
