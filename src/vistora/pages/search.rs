//! Universal search results: title/URL/file targets classified by the
//! service layer, catalog hits labelled by source. A hit without a
//! confirmed `play_target` shows no Play button — metadata is not playback.
//!
//! Ready results are narrowed/sorted client-side through
//! `catalog_service::CatalogFilters` (the compact filter bar below),
//! mirroring the Explore controls over a different item list.

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _};

use super::PlayHandler;
use crate::vistora::components::poster_card::{poster_card, OpenHandler, WatchlistHandler};
use crate::vistora::components::states::{empty_state, error_state, loading_state};
use crate::vistora::pages::explore::SetFiltersHandler;
use crate::vistora::services::catalog_service::{CatalogFilters, KindFilter, SortOrder};
use crate::vistora::services::MediaRef;

/// Search lifecycle as the page sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchState {
    /// No search run yet.
    Idle,
    /// A search for `query` is in flight.
    Loading {
        /// Query being resolved.
        query: String,
    },
    /// Results are ready (possibly empty).
    Ready {
        /// Query that produced them.
        query: String,
        /// Classified kind of the raw input, for the header line.
        kind: String,
    },
    /// The backend reported an error.
    Failed {
        /// Query that failed.
        query: String,
        /// Backend error message.
        message: String,
    },
}

fn kind_button(
    id: &'static str,
    label: &'static str,
    kind: KindFilter,
    current: CatalogFilters,
    on_set_filters: &SetFiltersHandler,
) -> impl IntoElement {
    let mut next = current;
    next.kind = kind;
    let handler = on_set_filters.clone();
    let button = if current.kind == kind {
        Button::new(id).primary().small().label(label)
    } else {
        Button::new(id).small().label(label)
    };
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

/// Compact kind/quality/sort/clear controls reflecting the active filters.
/// Each button dispatches a whole modified [`CatalogFilters`] copy.
fn render_filter_bar(
    filters: CatalogFilters,
    on_set_filters: &SetFiltersHandler,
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
            "search-filter-all",
            "All",
            KindFilter::All,
            filters,
            on_set_filters,
        ))
        .child(kind_button(
            "search-filter-movies",
            "Movies",
            KindFilter::Movies,
            filters,
            on_set_filters,
        ))
        .child(kind_button(
            "search-filter-series",
            "TV Series",
            KindFilter::Series,
            filters,
            on_set_filters,
        ))
        .child(
            Button::new("search-filter-quality")
                .ghost()
                .small()
                .label(quality_label)
                .on_click(move |_, window, cx| quality_handler(next_quality, window, cx)),
        )
        .child(
            Button::new("search-filter-sort")
                .ghost()
                .small()
                .label(sort_label(filters.sort))
                .on_click(move |_, window, cx| sort_handler(next_sort_filters, window, cx)),
        )
        .child(
            Button::new("search-filter-clear")
                .ghost()
                .small()
                .label("Clear filters")
                .on_click(move |_, window, cx| {
                    clear_handler(CatalogFilters::default(), window, cx);
                }),
        )
}

/// Render the Search page body (the input lives in the top bar).
/// One search result cell: poster card with its Play action beneath it.
/// Source/kind/quality metadata already lives in the card's meta line.
fn render_result_cell(
    media: &MediaRef,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_play: &PlayHandler,
) -> impl IntoElement {
    let play_target = media.play_target.clone();
    let play_media = media.clone();
    let play = on_play.clone();
    v_flex()
        .gap_2()
        .child(poster_card(
            media.clone(),
            watchlisted(&media.id),
            on_open.clone(),
            on_toggle_watchlist.clone(),
        ))
        .when(play_target.is_some(), |this| {
            this.child(
                Button::new(format!("search-play-{}", media.id))
                    .primary()
                    .small()
                    .label("Play")
                    .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
            )
        })
        .when(play_target.is_none(), |this| {
            this.child(
                Button::new(format!("search-play-disabled-{}", media.id))
                    .small()
                    .label("Play")
                    .disabled(true),
            )
        })
}

// Page renders take their DTO slices + handlers directly; bundling them
// into a params struct would not add safety at this call-site count (see home.rs).
/// Render the Search page body (the input lives in the top bar).
#[allow(clippy::too_many_arguments)]
pub fn render(
    state: &SearchState,
    results: &[MediaRef],
    filters: CatalogFilters,
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_play: PlayHandler,
    on_set_filters: SetFiltersHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_4().p_6();
    page = page.child(
        div()
            .text_xl()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Search"),
    );
    match state {
        SearchState::Idle => {
            page = page.child(empty_state(
                "Search movies, series, files and URLs",
                "Type a title, paste a link, or give a file path in the search bar and press Enter. Titles check your local library first, then the catalog engines.",
                cx,
            ));
        }
        SearchState::Loading { query } => {
            page = page.child(loading_state(&format!("results for “{query}”"), cx));
        }
        SearchState::Failed { query, message } => {
            page = page.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Search for “{query}”")),
            );
            page = page.child(error_state(message, cx));
        }
        SearchState::Ready { query, kind } => {
            let visible = filters.apply(results);
            let active_filter_count = filters.active_filter_count();
            let header = if active_filter_count > 0 {
                format!(
                    "{kind} · “{query}” · {active_filter_count} filters active · showing {} of {}",
                    visible.len(),
                    results.len()
                )
            } else {
                format!(
                    "{kind} · “{query}” · showing {} of {}",
                    visible.len(),
                    results.len()
                )
            };
            page = page.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(header),
            );
            page = page.child(render_filter_bar(filters, &on_set_filters));
            if results.is_empty() {
                page = page.child(empty_state(
                    "No matches",
                    "No local copy and no catalog entry matched. Try fewer words, check the spelling, or paste a direct URL.",
                    cx,
                ));
            } else if visible.is_empty() {
                page = page.child(empty_state(
                    "No matches for these filters",
                    "Clear or loosen the filters above to see the other results.",
                    cx,
                ));
            } else {
                // Poster grid sized to the window instead of a
                // one-result-per-line list that wastes the content width.
                // items_start: h_flex centers on the cross axis, which
                // staggered the cards whenever title lengths differed.
                for chunk in visible.chunks(columns.max(1)) {
                    page = page.child(h_flex().items_start().gap_3().children(chunk.iter().map(
                        |media| {
                            render_result_cell(
                                media,
                                watchlisted,
                                &on_open,
                                &on_toggle_watchlist,
                                &on_play,
                            )
                            .into_any_element()
                        },
                    )));
                }
            }
        }
    }
    page
}
