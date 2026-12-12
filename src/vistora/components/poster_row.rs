//! Horizontal poster collection: section title + one scrolling row.
//! The row owns its horizontal scroll region (single scroll owner).

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::InteractiveElement as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _};

use super::poster_card::{poster_card, OpenHandler, WatchlistHandler};
use crate::vistora::services::MediaRef;

/// Render a titled, horizontally scrolling row of poster cards.
/// `watchlisted` reports membership by media id.
pub fn poster_row(
    title: impl Into<String>,
    items: &[MediaRef],
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    cx: &mut App,
) -> impl IntoElement {
    v_flex()
        .gap_3()
        .child(
            div()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.into()),
        )
        .child(
            h_flex()
                .id("poster-row")
                .gap_3()
                .overflow_x_scrollbar()
                .children(items.iter().map(|media| {
                    let card = poster_card(
                        media.clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    );
                    card.into_any_element()
                })),
        )
}
