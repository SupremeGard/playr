//! Horizontal poster collection: section title + one scrolling row.
//! The row owns its horizontal scroll region (single scroll owner).

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, div};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use super::poster_card::{OpenHandler, PlayHandler, WatchlistHandler, poster_card};
use crate::vistora::services::MediaRef;

/// Inputs for [`poster_row`] and [`poster_row_with_play`], bundled so
/// the row helpers stay within the argument budget: the row title, its
/// items, the watchlisted predicate, the shared card handlers, and the
/// optional quick-play handler.
pub(crate) struct PosterRowInputs<'a> {
    /// Row heading text.
    pub(crate) title: &'a str,
    /// Cards to lay out in display order.
    pub(crate) items: &'a [MediaRef],
    /// Watchlisted predicate by media id.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    pub(crate) on_open: &'a OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    /// Optional quick-play handler.
    pub(crate) on_play: Option<&'a PlayHandler>,
}

/// Render a titled, horizontally scrolling row of poster cards.
/// `watchlisted` reports membership by media id.
pub(crate) fn poster_row(inputs: &PosterRowInputs<'_>, cx: &mut App) -> impl IntoElement {
    poster_row_with_play(inputs, cx)
}

/// Like [`poster_row`], plus a quick-play (resume) button on every card
/// when `on_play` is supplied (#56). Cards keep opening Details on a
/// plain click; Play is the separate affordance.
pub(crate) fn poster_row_with_play(inputs: &PosterRowInputs<'_>, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_3()
        .child(
            div()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(inputs.title.to_string()),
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
                .children(inputs.items.iter().map(|media| {
                    let mut card = poster_card(
                        media.clone(),
                        (inputs.watchlisted)(&media.id),
                        (*inputs.on_open).clone(),
                        (*inputs.on_toggle_watchlist).clone(),
                    );
                    if let Some(play) = inputs.on_play {
                        card = card.with_play(play.clone());
                    }
                    card.into_any_element()
                })),
        )
}
