//! Explore: filter/sort controls over the local library grid, driven by
//! `catalog_service` (pure logic). Catalog-wide browsing arrives with the
//! metadata services; until then the grid is your library, filtered live.
//!
//! The filter bar is the shared `components::filter_bar` (also used by
//! Search, with different id prefix and no query input); this page adds
//! the search-within text input and the library loading state.

use gpui_kit::base::h_flex;
use gpui_kit::base::v_flex;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{div, App, Entity, IntoElement, ParentElement as _, Styled as _};

use crate::vistora::components::filter_bar::filter_bar;
use crate::vistora::components::poster_card::{poster_card, OpenHandler, WatchlistHandler};
use crate::vistora::components::states::{empty_state, loading_state};
use crate::vistora::pages::history::LoadState;
use crate::vistora::services::catalog_service::CatalogFilters;
use crate::vistora::services::MediaRef;

/// Filter-change callback (shell owns the `CatalogFilters` state).
/// Defined by the shared filter bar; re-exported for existing callers.
pub use crate::vistora::components::filter_bar::SetFiltersHandler;

/// Render Explore over the local library with working filters.
/// `library_state` mirrors the Library page: while the initial scan is
/// still running (and nothing has loaded yet) the page shows a loading
/// state instead of claiming the library is empty. `query_input` is the
/// retained search-within field owned by the shell.
// DTO + handler (+ column count) params passed directly, as on other pages.
#[allow(clippy::too_many_arguments)]
pub fn render(
    library: &[MediaRef],
    library_state: &LoadState,
    filters: CatalogFilters,
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    query_input: &Entity<InputState>,
    on_set_filters: SetFiltersHandler,
    cx: &mut App,
) -> impl IntoElement {
    let visible = filters.apply(library);
    let active = filters.active_filter_count();
    let mut page = v_flex().gap_4().p_6();
    page = page.child(
        div()
            .text_xl()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child(if active > 0 {
                format!(
                    "Explore · {active} filter{}",
                    if active == 1 { "" } else { "s" }
                )
            } else {
                "Explore".to_string()
            }),
    );

    page = page.child(filter_bar(
        &filters,
        &on_set_filters,
        "explore",
        Some(query_input),
    ));
    page = page.child(
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child("Filtering your local library. Local files carry filename metadata only, so year/quality filters match titles the catalog has described, and seed floors exclude local files (0 seeds)."),
    );

    if *library_state == LoadState::Loading && library.is_empty() {
        page = page.child(loading_state("your library", cx));
    } else if library.is_empty() {
        page = page.child(empty_state(
            "Your library is empty",
            "Configure folders in Local Library, or search the catalog from the search bar.",
            cx,
        ));
    } else if visible.is_empty() {
        page = page.child(empty_state(
            "Nothing matches these filters",
            "Local files are recognised as movies with unknown year/quality. Loosen the filters, or search the catalog for described titles.",
            cx,
        ));
    } else {
        for chunk in visible.chunks(columns.max(1)) {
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
    }
    page
}
