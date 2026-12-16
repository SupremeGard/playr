//! Horizontal poster collection: section title + one scrolling row.
//! The row owns its horizontal scroll region (single scroll owner).

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use super::poster_card::{poster_card, OpenHandler, PlayHandler, WatchlistHandler};
use crate::vistora::services::MediaRef;

/// Render a titled, horizontally scrolling row of poster cards.
/// `watchlisted` reports membership by media id.
pub(crate) fn poster_row(
    title: impl Into<String>,
    items: &[MediaRef],
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    cx: &mut App,
) -> impl IntoElement {
    poster_row_with_play(
        title,
        items,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        None,
        cx,
    )
}

/// Like [`poster_row`], plus a quick-play (resume) button on every card
/// when `on_play` is supplied (#56). Cards keep opening Details on a
/// plain click; Play is the separate affordance.
pub(crate) fn poster_row_with_play(
    title: impl Into<String>,
    items: &[MediaRef],
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_play: Option<PlayHandler>,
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
                // Axis-lock wheel routing: a plain vertical wheel over a
                // row must keep scrolling the PAGE, not hijack into
                // sideways row movement (GPUI would otherwise borrow
                // delta.y). Shift+wheel still scrolls the row sideways.
                .restrict_scroll_to_axis()
                .gap_3()
                .overflow_x_scrollbar()
                .children(items.iter().map(|media| {
                    let mut card = poster_card(
                        media.clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    );
                    if let Some(play) = &on_play {
                        card = card.with_play(play.clone());
                    }
                    card.into_any_element()
                })),
        )
}
