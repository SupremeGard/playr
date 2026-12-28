use std::collections::HashSet;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, div};

use crate::components::filter_bar::SetFiltersHandler;
use crate::components::page_chrome::heading_with_optional_subtitle;
use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler};
use crate::components::search_panel::{ClearRecentsHandler, RecentHandler};
use crate::components::states::{error_state, loading_state};
use crate::services::MediaRef;
use crate::services::catalog_service::CatalogFilters;
use crate::state::search_state::SearchState;

mod ready;

use ready::{SearchReadyInputs, ready_body};

fn render_recents(
    recents: &[String],
    on_recent: &RecentHandler,
    on_clear_recents: &ClearRecentsHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut panel = v_flex()
        .gap_3()
        .flex_1()
        .min_w_0()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border);
    let mut header = h_flex().items_center().justify_between().gap_2().child(
        div()
            .text_sm()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Recent searches"),
    );
    if !recents.is_empty() {
        let clear = on_clear_recents.clone();
        header = header.child(
            Button::new("search-clear-recents")
                .ghost()
                .small()
                .label("CLEAR RECENT SEARCHES")
                .text_color(cx.theme().primary)
                .on_click(move |_, window, cx| clear(window, cx)),
        );
    }
    panel = panel.child(header);
    if recents.is_empty() {
        panel = panel.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No recent searches yet."),
        );
    } else {
        for (index, query) in recents.iter().enumerate() {
            let handler = on_recent.clone();
            let query = query.clone();
            panel = panel.child(
                Button::new(format!("search-recent-{index}"))
                    .ghost()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().foreground)
                                    .child(query.clone()),
                            )
                            .child(
                                Icon::new(IconName::ArrowUpRight)
                                    .size_3()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                    .on_click(move |_, window, cx| handler(&query, window, cx)),
            );
        }
    }
    panel
}

fn source_row(
    icon: IconName,
    icon_color: gpui_kit::Hsla,
    title: &str,
    sub: &str,
    cx: &mut App,
) -> AnyElement {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .child(Icon::new(icon).size_4().text_color(icon_color))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(cx.theme().foreground)
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(sub.to_string()),
                ),
        )
        .into_any_element()
}

fn render_sources(cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_3()
        .flex_1()
        .min_w_0()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .items_baseline()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Search sources"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Where Vistora looks"),
                ),
        )
        .child(source_row(
            IconName::FolderOpen,
            cx.theme().primary,
            "Local library",
            "Titles and files on this device",
            cx,
        ))
        .child(source_row(
            IconName::Link,
            cx.theme().muted_foreground,
            "Streams & links",
            "Paste a URL or magnet link",
            cx,
        ))
}

fn idle_body(
    recents: &[String],
    on_recent_search: &RecentHandler,
    on_clear_recents: &ClearRecentsHandler,
    search_input: &Entity<InputState>,
    cx: &mut App,
) -> Vec<AnyElement> {
    vec![
        v_flex()
            .gap_3()
            .p_5()
            .rounded_lg()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                Input::new(search_input)
                    .id("search-page-input")
                    .prefix(Icon::new(IconName::Search).small())
                    .cleanable(true),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Type a title, paste a link, or give a file path. Search your local library first, then the catalog engines."),
            )
            .into_any_element(),
        h_flex()
            .items_stretch()
            .gap_4()
            .child(render_recents(
                recents,
                on_recent_search,
                on_clear_recents,
                cx,
            ))
            .child(render_sources(cx))
            .into_any_element(),
    ]
}

fn failed_body(query: &str, message: &str, cx: &mut App) -> Vec<AnyElement> {
    vec![
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(format!("Search for “{query}”"))
            .into_any_element(),
        error_state(message, cx).into_any_element(),
    ]
}

/// Inputs for [`render`], bundled so the page entry point stays
/// within the argument budget: the search lifecycle, results, recents
/// and filter state, grid columns, the watchlisted predicate, the
/// retained page-field input, and the shell-owned handlers.
pub(crate) struct SearchRenderInputs<'a> {
    /// Search lifecycle.
    pub(crate) state: &'a SearchState,
    /// Classified results for the last ready query.
    pub(crate) results: &'a [MediaRef],
    /// Recently submitted queries, most recent first.
    pub(crate) recents: &'a [String],
    /// Session-only search filter set.
    pub(crate) filters: CatalogFilters,
    /// Watched-title keys for the filters.
    pub(crate) watched_keys: &'a HashSet<String>,
    /// Poster-grid column count.
    pub(crate) columns: usize,
    /// Watchlisted predicate for poster cards.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    pub(crate) on_open: OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    /// Play handler.
    pub(crate) on_play: PlayHandler,
    /// Filter-change handler.
    pub(crate) on_set_filters: SetFiltersHandler,
    /// Recent-search activation handler.
    pub(crate) on_recent_search: RecentHandler,
    /// Clear-recents handler.
    pub(crate) on_clear_recents: ClearRecentsHandler,
    /// Retained page-body search input.
    pub(crate) search_input: &'a Entity<InputState>,
}

/// Render the Search page body (the input lives in the top bar).
pub(crate) fn render(inputs: &SearchRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let state = inputs.state;
    let results = inputs.results;
    let recents = inputs.recents;
    let filters = &inputs.filters;
    let watched_keys = inputs.watched_keys;
    let columns = inputs.columns;
    let watchlisted = inputs.watchlisted;
    let on_open = &inputs.on_open;
    let on_toggle_watchlist = &inputs.on_toggle_watchlist;
    let on_play = &inputs.on_play;
    let on_set_filters = &inputs.on_set_filters;
    let on_recent_search = &inputs.on_recent_search;
    let on_clear_recents = &inputs.on_clear_recents;
    let search_input = inputs.search_input;
    let mut page = v_flex().gap_4().p_6();
    let subtitle = matches!(state, SearchState::Idle)
        .then_some("Titles, streams, links, and local files — all in one place.");
    page = page.child(heading_with_optional_subtitle(
        "FIND SOMETHING",
        "Search",
        subtitle,
        cx,
    ));
    match state {
        SearchState::Idle => {
            page = page.children(idle_body(
                recents,
                on_recent_search,
                on_clear_recents,
                search_input,
                cx,
            ));
        }
        SearchState::Loading { query } => {
            page = page.child(loading_state(&format!("results for “{query}”"), cx));
        }
        SearchState::Failed { query, message } => {
            page = page.children(failed_body(query, message, cx));
        }
        SearchState::Ready { query, kind } => {
            let inputs = SearchReadyInputs {
                results,
                filters,
                watched_keys,
                columns,
                watchlisted,
                on_open,
                on_toggle_watchlist,
                on_play,
                on_set_filters,
            };
            page = page.children(ready_body(query, kind, &inputs, cx));
        }
    }
    page
}
