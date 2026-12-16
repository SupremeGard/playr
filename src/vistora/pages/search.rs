//! Universal search results: title/URL/file targets classified by the
//! service layer, catalog hits labelled by source. A hit without a
//! confirmed `play_target` shows no Play button — metadata is not playback.
//!
//! Ready results are narrowed/sorted client-side through
//! `catalog_service::CatalogFilters` (the compact filter bar below),
//! mirroring the Explore controls over a different item list.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div,
};

use crate::vistora::components::filter_bar::{FilterBarExtras, SetFiltersHandler, filter_bar};
use crate::vistora::components::page_chrome::heading_with_optional_subtitle;
use crate::vistora::components::poster_card::{
    OpenHandler, PlayHandler, WatchlistHandler, poster_card,
};
use crate::vistora::components::poster_row::{PosterRowInputs, poster_row_with_play};
use crate::vistora::components::states::{empty_state, error_state, loading_state};
use crate::vistora::services::MediaRef;
use crate::vistora::services::catalog_service::{CatalogFilters, available_genres};
use crate::vistora::services::query_translation::group_search_results;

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

/// Recent-search activation: fills the top-bar field with the chosen
/// query and submits it.
pub(crate) type RecentHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Clear-recents activation (issue #64): drops every recorded search
/// query. Distinct from the palette's own recent commands (#54).
pub(crate) type ClearRecentsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Recently submitted queries, most recent first, shown only before any
/// search has run (issue #80 B7d, B6 A21): a panel whose heading row
/// carries the ghost primary-text clear button, then whole-row ghost
/// buttons (query left, arrow-up-right right). Clicking a row fills
/// the search field and submits it; clear drops the whole list
/// (issue #64). Element ids are unchanged from the chip layout.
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

/// One static source row (B7d, B6 A21 recommendation): icon + title +
/// sublabel describing where the search looks. Static info, not a
/// button — the rows set no state, and their text labels carry the
/// meaning (the folder/link icon colour difference is never the
/// only signal).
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

/// "Search sources" panel (B7d frame/A21): where Vistora looks,
/// stated statically beside the recents.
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

/// Idle body: the page search panel (B7d/B6 A21 spike (a)) over the
/// recents/sources pair.
fn idle_body(
    recents: &[String],
    on_recent_search: &RecentHandler,
    on_clear_recents: &ClearRecentsHandler,
    search_input: &Entity<InputState>,
    cx: &mut App,
) -> Vec<AnyElement> {
    vec![
        // B7d page panel (B6 A21 spike (a)): the SAME shell-owned
        // `InputState` as the header field, rendered a second time
        // with its own element id. Both views share text, focus and
        // the debounced-submit subscription; the placeholder is the
        // entity's (per-view placeholders do not exist in gpui-kit),
        // so this field shows the header wording rather than the
        // frame's page-specific line.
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

/// Failed body: the query line over the shared error state.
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

/// Ready-state render inputs, bundled so the section helpers stay
/// within the argument budget: the classified results and filter
/// set, watched keys/column count, the watchlisted predicate, and
/// the shell-owned card/filter handlers.
struct SearchReadyInputs<'a> {
    /// Classified search results before client-side filtering.
    results: &'a [MediaRef],
    /// Session-only narrowing filters (no preset row on this page).
    filters: &'a CatalogFilters,
    /// Watched-title keys for the filter's watched criterion.
    watched_keys: &'a HashSet<String>,
    /// Poster-grid column count for the single-group grid.
    columns: usize,
    /// Watchlisted predicate for poster cards.
    watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    on_open: &'a OpenHandler,
    /// Watchlist-toggle handler.
    on_toggle_watchlist: &'a WatchlistHandler,
    /// Quick-play handler.
    on_play: &'a PlayHandler,
    /// Filter-change handler for the shared filter bar.
    on_set_filters: &'a SetFiltersHandler,
}

/// Ready header line: kind/query plus optional active-filter count
/// and the showing/total counts. Pure formatting.
fn ready_header(
    kind: &str,
    query: &str,
    active_filter_count: usize,
    visible_count: usize,
    total_count: usize,
) -> String {
    if active_filter_count > 0 {
        format!(
            "{kind} · “{query}” · {active_filter_count} filters active · showing {visible_count} of {total_count}"
        )
    } else {
        format!("{kind} · “{query}” · showing {visible_count} of {total_count}")
    }
}

/// Ready results rows (issue #64): grouped poster rows when the
/// visible hits span more than one source, else the poster grid.
fn ready_results(
    inputs: &SearchReadyInputs<'_>,
    visible: &[MediaRef],
    cx: &mut App,
) -> Vec<AnyElement> {
    let SearchReadyInputs {
        columns,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        on_play,
        ..
    } = inputs;
    let on_open = *on_open;
    let on_toggle_watchlist = *on_toggle_watchlist;
    let on_play = *on_play;
    let columns = *columns;
    let groups = group_search_results(visible);
    if groups.len() > 1 {
        return groups
            .iter()
            .map(|group| {
                poster_row_with_play(
                    &PosterRowInputs {
                        title: group.label,
                        items: &group.items,
                        watchlisted,
                        on_open,
                        on_toggle_watchlist,
                        on_play: Some(on_play),
                    },
                    cx,
                )
                .into_any_element()
            })
            .collect();
    }
    // Poster grid sized to the window instead of a one-result-per-line
    // list that wastes the content width. `items_start`: h_flex
    // centers on the cross axis, which staggered the cards whenever
    // title lengths differed.
    visible
        .chunks(columns.max(1))
        .map(|chunk| {
            h_flex()
                .items_start()
                .gap_3()
                .children(chunk.iter().map(|media| {
                    render_result_cell(media, watchlisted, on_open, on_toggle_watchlist, on_play)
                        .into_any_element()
                }))
                .into_any_element()
        })
        .collect()
}

/// Ready body: header line, shared filter bar, then the grouped /
/// grid result rows under the honest empty states.
fn ready_body(
    query: &str,
    kind: &str,
    inputs: &SearchReadyInputs<'_>,
    cx: &mut App,
) -> Vec<AnyElement> {
    let visible = inputs
        .filters
        .apply_with_watched(inputs.results, inputs.watched_keys);
    let mut body = vec![
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(ready_header(
                kind,
                query,
                inputs.filters.active_filter_count(),
                visible.len(),
                inputs.results.len(),
            ))
            .into_any_element(),
    ];
    // Shared filter bar (no search-within input here: the query
    // already lives in the shell top bar). Issue #61: criteria
    // controls apply here too (genres from the results at hand), but
    // the preset row does not — search narrowing is session-only in
    // the shell, while presets belong to the persisted Explore set.
    let genres = available_genres(inputs.results);
    let bar_extras = FilterBarExtras {
        available_genres: &genres,
        presets: &[],
        preset_name_input: None,
        on_save_preset: None,
        on_delete_preset: None,
    };
    body.push(
        filter_bar(
            inputs.filters,
            inputs.on_set_filters,
            "search-filter",
            None,
            &bar_extras,
        )
        .into_any_element(),
    );
    if inputs.results.is_empty() {
        body.push(
            empty_state(
                "No matches",
                "No local copy and no catalog entry matched. Try fewer words, check the spelling, or paste a direct URL.",
                cx,
            )
            .into_any_element(),
        );
    } else if visible.is_empty() {
        body.push(
            empty_state(
                "No matches for these filters",
                "Clear or loosen the filters above to see the other results.",
                cx,
            )
            .into_any_element(),
        );
    } else {
        body.extend(ready_results(inputs, &visible, cx));
    }
    body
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
    // B7d heading block on every state; the subtitle is Idle-only (the
    // Ready header line carries the result counts instead).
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
