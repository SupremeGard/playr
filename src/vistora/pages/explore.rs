//! Explore: filter/sort controls over the local library grid, driven by
//! `catalog_service` (pure logic). Catalog-wide browsing arrives with the
//! metadata services; until then the grid is your library, filtered live.

use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _, Window};

use crate::vistora::components::poster_card::{poster_card, OpenHandler, WatchlistHandler};
use crate::vistora::components::states::empty_state;
use crate::vistora::services::catalog_service::{CatalogFilters, KindFilter, SortOrder};
use crate::vistora::services::MediaRef;

/// Filter-change callback (shell owns the `CatalogFilters` state).
pub type SetFiltersHandler = Rc<dyn Fn(CatalogFilters, &mut Window, &mut App)>;

fn kind_button(
    id: &'static str,
    label: &'static str,
    kind: KindFilter,
    current: CatalogFilters,
    on_set: &SetFiltersHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut next = current;
    next.kind = kind;
    let handler = on_set.clone();
    let button = if current.kind == kind {
        Button::new(id).primary().small().label(label)
    } else {
        Button::new(id).small().label(label)
    };
    let _ = cx;
    button.on_click(move |_, window, cx| handler(next, window, cx))
}

const fn sort_label(sort: SortOrder) -> &'static str {
    match sort {
        SortOrder::Relevance => "Sort: Relevance",
        SortOrder::YearNewest => "Sort: Newest",
        SortOrder::QualityHighest => "Sort: Quality",
        SortOrder::SeedsHighest => "Sort: Seeds",
        SortOrder::TitleAsc => "Sort: Title",
    }
}

const fn next_sort(sort: SortOrder) -> SortOrder {
    match sort {
        SortOrder::Relevance => SortOrder::YearNewest,
        SortOrder::YearNewest => SortOrder::QualityHighest,
        SortOrder::QualityHighest => SortOrder::SeedsHighest,
        SortOrder::SeedsHighest => SortOrder::TitleAsc,
        SortOrder::TitleAsc => SortOrder::Relevance,
    }
}

/// Kind/quality/sort/clear controls reflecting the active filters.
fn render_filter_bar(
    filters: CatalogFilters,
    on_set_filters: &SetFiltersHandler,
    cx: &mut App,
) -> impl IntoElement {
    let quality_label = filters.min_quality.map_or_else(
        || "Quality: Any".to_string(),
        |quality| format!("Quality: {quality}p+"),
    );
    let mut next_quality = filters;
    next_quality.min_quality = match filters.min_quality {
        None => Some(720),
        Some(720) => Some(1080),
        _ => None,
    };
    let quality_handler = on_set_filters.clone();
    let mut next_sort_filters = filters;
    next_sort_filters.sort = next_sort(filters.sort);
    let sort_handler = on_set_filters.clone();
    let clear_handler = on_set_filters.clone();

    h_flex()
        .gap_2()
        .child(kind_button(
            "explore-all",
            "All",
            KindFilter::All,
            filters,
            on_set_filters,
            cx,
        ))
        .child(kind_button(
            "explore-movies",
            "Movies",
            KindFilter::Movies,
            filters,
            on_set_filters,
            cx,
        ))
        .child(kind_button(
            "explore-series",
            "TV Series",
            KindFilter::Series,
            filters,
            on_set_filters,
            cx,
        ))
        .child(
            Button::new("explore-quality")
                .ghost()
                .small()
                .label(quality_label)
                .on_click(move |_, window, cx| quality_handler(next_quality, window, cx)),
        )
        .child(
            Button::new("explore-sort")
                .ghost()
                .small()
                .label(sort_label(filters.sort))
                .on_click(move |_, window, cx| sort_handler(next_sort_filters, window, cx)),
        )
        .child(
            Button::new("explore-clear")
                .ghost()
                .small()
                .label("Clear filters")
                .on_click(move |_, window, cx| {
                    clear_handler(CatalogFilters::default(), window, cx);
                }),
        )
}

/// Render Explore over the local library with working filters.
// DTO + handler (+ column count) params passed directly, as on other pages.
#[allow(clippy::too_many_arguments)]
pub fn render(
    library: &[MediaRef],
    filters: CatalogFilters,
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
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

    page = page.child(render_filter_bar(filters, &on_set_filters, cx));
    page = page.child(
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child("Filtering your local library. Local files carry filename metadata only, so year/quality filters match titles the catalog has described."),
    );

    if library.is_empty() {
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
