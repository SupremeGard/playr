//! Explore: filter/sort controls over a browsable grid, driven by
//! `catalog_service` (pure logic).
//!
//! Three sources (issue #37): `Library` is the local-library grid this
//! page historically showed, byte-identical (full in-memory render, no
//! paging — bounded by the user's own library). `Trending` and
//! `Popular` browse real TMDB lists one 1-based page at a time via
//! `metadata_service::trending_page`/`popular_page`, accumulated into a
//! `catalog_service::PagedCatalog` (deduplicated by effective id,
//! stopped at the server's `total_pages`). The shell owns fetching and
//! the accumulated pages; this page is a pure render over them.
//!
//! Filtering honesty: `CatalogFilters::apply` runs client-side over
//! whatever is accumulated — for remote sources that means the loaded
//! pages only. The search-within box *filters loaded results*; it does
//! not pretend to search TMDB or the title-query engines (which have
//! no browse/pagination API and are not involved in browsing). The
//! Movies/TV kind filter additionally maps to the TMDB `media_type`
//! fetched initially and whenever it changes mid-browse.
//!
//! Moderation contract: TMDB rows are adult-filtered at parse time
//! (`metadata_service::parse_title` rejects `adult == true`) and
//! re-checked for visibility by the shell before accumulation; local
//! library rows were already filtered upstream at load. Nothing here
//! renders unfiltered rows.
//!
//! The filter bar is the shared `components::filter_bar` (also used by
//! Search, with different id prefix and no query input); this page adds
//! the search-within text input, the source tabs, and the load-more
//! footer.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::h_flex;
use gpui_kit::base::v_flex;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, Selectable as _};
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div, rems,
};

use crate::vistora::components::filter_bar::{
    DeletePresetHandler, FilterBarExtras, SavePresetHandler, SetFiltersHandler, filter_bar,
};
use crate::vistora::components::page_chrome::{heading_block, portrait_artwork};
use crate::vistora::components::poster_card::{
    OpenHandler, PlayHandler, WatchlistHandler, media_from_title, poster_card,
};
use crate::vistora::components::states::{
    LoadState, empty_state, empty_state_with_icon, error_state, loading_state,
};
use crate::vistora::services::MediaRef;
use crate::vistora::services::catalog_service::{
    CatalogFilters, ExploreSource, FilterPreset, PagedCatalog, available_genres, sanitize_genres,
};
use crate::vistora::services::history_service::hero_match;
use crate::vistora::services::history_service::{HistoryItem, format_position};
use crate::vistora::services::stats_service::MostWatchedTitle;

/// Source-tab callback (shell owns the current [`ExploreSource`] and
/// the accumulated remote pages).
pub(crate) type SetSourceHandler = Rc<dyn Fn(ExploreSource, &mut Window, &mut App)>;

/// "Load more" callback (shell fetches the next TMDB page; on failure
/// the accumulated items stay and this remains as the retry).
pub(crate) type LoadMoreHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Filters-button callback (B7d, B6 A21): toggles the inline filter
/// bar's visibility; the shell owns the bool.
pub(crate) type ToggleFiltersHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Remote-source render inputs: the accumulated pages plus the fetch
/// lifecycle. `has_key` is the shell's
/// `metadata_service::has_api_key(ctx)` snapshot for the boot-resolved
/// profile — when false the page names the missing TMDB key instead of
/// inventing rows.
pub(crate) struct RemoteExplore<'a> {
    /// Accumulated, deduplicated titles loaded so far.
    pub catalog: &'a PagedCatalog,
    /// Initial-page load state (spinner only while nothing is loaded).
    pub state: &'a LoadState,
    /// A "load more" fetch is in flight.
    pub loading_more: bool,
    /// Last fetch failure note; existing items stay on screen with it.
    pub load_error: Option<&'a str>,
    /// Whether a TMDB API key is configured.
    pub has_key: bool,
}

/// Element id for a source-tab button.
const fn source_button_id(source: ExploreSource) -> &'static str {
    match source {
        ExploreSource::Library => "explore-source-library",
        ExploreSource::Trending => "explore-source-trending",
        ExploreSource::Popular => "explore-source-popular",
    }
}

/// Source tab row: Library | Trending | Popular, active tab primary.
fn source_tabs(source: ExploreSource, on_set_source: &SetSourceHandler) -> impl IntoElement {
    let mut row = h_flex().gap_2();
    for tab in [
        ExploreSource::Library,
        ExploreSource::Trending,
        ExploreSource::Popular,
    ] {
        let handler = on_set_source.clone();
        let button = Button::new(source_button_id(tab))
            .small()
            .label(tab.label());
        let button = if tab == source {
            button.primary()
        } else {
            button
        };
        row = row.child(button.on_click(move |_, window, cx| handler(tab, window, cx)));
    }
    row
}

/// Featured library panel (B7d, B6 A21): only when a history row with
/// both a resume position and a duration matches a library item
/// ([`hero_match`] against the library pool, most recent first).
/// `None` omits the panel entirely — no fabricated resume.
#[expect(clippy::cast_precision_loss, reason = "percents are display-grade")]
fn featured_panel(
    history: &[HistoryItem],
    library: &[MediaRef],
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> Option<AnyElement> {
    for item in history {
        let (Some(position), Some(duration)) = (item.position_secs, item.duration_secs) else {
            continue;
        };
        if duration == 0 {
            continue;
        }
        let Some(media) = hero_match(item, library) else {
            continue;
        };
        let media = media.clone();
        let play_media = media.clone();
        let play = on_play.clone();
        let open_media = media.clone();
        let open = on_open.clone();
        let mut meta = Vec::new();
        if let Some(year) = media.year {
            meta.push(year.to_string());
        }
        meta.extend(media.genres.iter().cloned());
        let pct = position as f64 / duration as f64 * 100.0;
        let mut text = v_flex().gap_2().flex_1().min_w_0();
        text = text.child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child("FROM YOUR LOCAL LIBRARY"),
        );
        text = text.child(
            div()
                .text_size(rems(1.5))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(media.title.clone()),
        );
        if !meta.is_empty() {
            text = text.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(meta.join(" · ")),
            );
        }
        text = text.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "Last played at {} · {pct:.0}% watched.",
                    format_position(Some(position))
                )),
        );
        text = text.child(
            h_flex()
                .gap_3()
                .pt_2()
                .child(
                    Button::new("explore-featured-play")
                        .primary()
                        .label(
                            format!("Resume at {}", format_position(Some(position))).to_uppercase(),
                        )
                        .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
                )
                .child(
                    Button::new("explore-featured-details")
                        .outline()
                        .label("DETAILS")
                        .on_click(move |_, window, cx| open(open_media.clone(), window, cx)),
                ),
        );
        return Some(
            h_flex()
                .gap_6()
                .p_6()
                .rounded_lg()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().border)
                .child(portrait_artwork(&media, cx))
                .child(text)
                .into_any_element(),
        );
    }
    None
}

/// "Browse by genre" panel (B7d): one chip per genre present in the
/// library; a chip is the sole-genre toggle (clicking the selected
/// genre clears it). Selected = primary-tinted fill (spec choice —
/// the frame draws no selected chip).
fn genre_panel(
    filters: &CatalogFilters,
    library: &[MediaRef],
    on_set_filters: &SetFiltersHandler,
    cx: &mut App,
) -> impl IntoElement {
    let selected = sanitize_genres(&filters.genres);
    let mut chips = h_flex().gap_2().flex_wrap();
    for genre in available_genres(library) {
        let is_selected = selected.len() == 1 && selected[0] == genre;
        let mut next = filters.clone();
        next.genres = if is_selected {
            Vec::new()
        } else {
            vec![genre.clone()]
        };
        let handler = on_set_filters.clone();
        let mut button = Button::new(format!("explore-genre-chip-{genre}"))
            .small()
            .label(genre.clone());
        if is_selected {
            button = button
                .bg(cx.theme().primary.alpha(0.18))
                .text_color(cx.theme().primary)
                .border_color(cx.theme().primary);
        }
        chips =
            chips.child(button.on_click(move |_, window, cx| handler(next.clone(), window, cx)));
    }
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
                        .text_base()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Browse by genre"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("A small, useful starting point"),
                ),
        )
        .child(chips)
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Filter by genre, or keep exploring your full library."),
        )
}

/// "Popular in your history" panel (B7d): ranked tracked plays from
/// the shell-computed stats snapshot; clicking a title opens it via
/// the shared title reference.
fn popular_panel(
    popular: &[MostWatchedTitle],
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut panel = v_flex()
        .gap_2()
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
                        .text_base()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Popular in your history"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Tracked plays"),
                ),
        );
    if popular.is_empty() {
        panel = panel.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No tracked plays yet."),
        );
    } else {
        for entry in popular {
            let media = media_from_title(&entry.title, "Catalog");
            let open = on_open.clone();
            let plays = if entry.play_count == 1 {
                "1 play".to_string()
            } else {
                format!("{} plays", entry.play_count)
            };
            panel = panel.child(
                Button::new(format!("explore-popular-{}", entry.title))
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
                                    .child(entry.title.clone()),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(plays),
                            ),
                    )
                    .on_click(move |_, window, cx| open(media.clone(), window, cx)),
            );
        }
    }
    panel
}

/// Poster-grid rows for `items` (shared by the Library and remote
/// branches, which differ only in which slice they feed in).
fn grid_rows(
    items: &[MediaRef],
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
) -> Vec<gpui_kit::AnyElement> {
    items
        .chunks(columns.max(1))
        .map(|chunk| {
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
                }))
                .into_any_element()
        })
        .collect()
}

/// Remote-body inputs, bundled so the section helpers stay within
/// the argument budget: the remote source, client-side filters and
/// watched keys, grid column count, watchlisted predicate, card
/// handlers, the accumulated remote pages/lifecycle, and the
/// load-more handler.
struct RemoteBodyInputs<'a> {
    /// Trending vs Popular (drives the loading list name).
    source: ExploreSource,
    /// Client-side filters over the loaded pages.
    filters: &'a CatalogFilters,
    /// Watched-title keys for the filters.
    watched_keys: &'a HashSet<String>,
    /// Poster-grid column count.
    columns: usize,
    /// Watchlisted predicate for poster cards.
    watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    on_open: &'a OpenHandler,
    /// Watchlist-toggle handler.
    on_toggle_watchlist: &'a WatchlistHandler,
    /// Accumulated remote pages plus fetch lifecycle.
    remote: &'a RemoteExplore<'a>,
    /// Load-more / retry handler (footer).
    on_load_more: &'a LoadMoreHandler,
}

/// Remote early states: no TMDB key, or the initial page still
/// loading with nothing accumulated. `Some` short-circuits the body
/// (no catalog rows, no footer), exactly as the inline branches did.
fn remote_early_state(inputs: &RemoteBodyInputs<'_>, cx: &mut App) -> Option<AnyElement> {
    let remote = inputs.remote;
    if !remote.has_key {
        return Some(
            empty_state_with_icon(
                "TMDB is not configured",
                "Add a TMDB API key in Settings to browse trending and popular titles. Your local library is still available in the Library tab.",
                IconName::Compass,
                None,
                cx,
            )
            .into_any_element(),
        );
    }
    if *remote.state == LoadState::Loading && remote.catalog.is_empty() {
        let list_name = if inputs.source == ExploreSource::Trending {
            "trending titles"
        } else {
            "popular titles"
        };
        return Some(loading_state(list_name, cx).into_any_element());
    }
    None
}

/// Remote catalog section: the empty/error states, or the
/// client-filtered grid plus any next-page error note.
fn remote_catalog(inputs: &RemoteBodyInputs<'_>, cx: &mut App) -> Vec<AnyElement> {
    let remote = inputs.remote;
    if remote.catalog.is_empty() {
        return vec![if let Some(error) = remote.load_error {
            error_state(error, cx).into_any_element()
        } else {
            empty_state(
                "No titles loaded",
                "TMDB returned no titles for this list. Try Load more, or switch source.",
                cx,
            )
            .into_any_element()
        }];
    }
    let visible = inputs
        .filters
        .apply_with_watched(remote.catalog.items(), inputs.watched_keys);
    let mut body: Vec<AnyElement> = if visible.is_empty() {
        vec![
            empty_state(
                "Nothing matches these filters in the loaded results",
                "Filters apply to loaded pages only. Load more pages, or loosen the filters.",
                cx,
            )
            .into_any_element(),
        ]
    } else {
        grid_rows(
            &visible,
            inputs.columns,
            inputs.watchlisted,
            inputs.on_open,
            inputs.on_toggle_watchlist,
        )
    };
    if let Some(error) = remote.load_error {
        body.push(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!("Couldn’t load the next page: {error}"))
                .into_any_element(),
        );
    }
    body
}

/// Remote (Trending/Popular) body + footer, as one nested flex column:
/// honest no-key / loading / error / empty states, the accumulated
/// grid filtered client-side, and the Load more (or Retry) footer
/// pinned by `total_pages`.
fn remote_body(inputs: &RemoteBodyInputs<'_>, cx: &mut App) -> impl IntoElement {
    let remote = inputs.remote;
    let mut page = v_flex().gap_4();
    if let Some(early) = remote_early_state(inputs, cx) {
        return page.child(early);
    }
    page = page.children(remote_catalog(inputs, cx));
    // Footer: Load more while the server reports another page (or as
    // the retry after a failed fetch, including a failed first page);
    // an explicit end-of-list note once `total_pages` is exhausted.
    // (`has_key` is guaranteed here: the no-key early state returned.)
    if remote.loading_more {
        page = page.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Loading more…"),
        );
    } else if remote.catalog.has_next() || remote.load_error.is_some() {
        let handler = (*inputs.on_load_more).clone();
        let label = if remote.load_error.is_some() {
            "Retry"
        } else {
            "Load more"
        };
        page = page.child(
            Button::new("explore-load-more")
                .small()
                .label(label)
                .on_click(move |_, window, cx| handler(window, cx)),
        );
    } else if !remote.catalog.is_empty() {
        let total = remote
            .catalog
            .total_pages()
            .unwrap_or(remote.catalog.page());
        page = page.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "End of list — page {} of {total}.",
                    remote.catalog.page()
                )),
        );
    }
    page
}

/// Source tabs + Filters toggle row (B7d, B6 A21): the toggle keeps
/// a visible selected state while the inline filter bar is shown.
fn source_tabs_row(
    source: ExploreSource,
    on_set_source: &SetSourceHandler,
    filters_visible: bool,
    on_toggle_filters: &ToggleFiltersHandler,
) -> impl IntoElement {
    let toggle = on_toggle_filters.clone();
    h_flex()
        .items_center()
        .gap_2()
        .child(source_tabs(source, on_set_source))
        .child(div().flex_1())
        .child(
            Button::new("explore-filters-toggle")
                .small()
                .selected(filters_visible)
                .label("FILTERS")
                .tooltip(if filters_visible {
                    "Hide filters"
                } else {
                    "Show filters"
                })
                .accessibility_label(if filters_visible {
                    "Hide filters"
                } else {
                    "Show filters"
                })
                .on_click(move |_, window, cx| toggle(window, cx)),
        )
}

/// Inputs for the inline filter bar, bundled so the helper stays
/// within the argument budget: the source's current items (for the
/// genre cycle), the filter/preset state, the retained
/// search-within input, and the shell-owned handlers.
struct ExploreFilterBarInputs<'a> {
    /// Items the current source shows (genre-cycle source).
    genre_items: &'a [MediaRef],
    /// Persisted filter set.
    filters: &'a CatalogFilters,
    /// Saved presets for the preset row.
    presets: &'a [FilterPreset],
    /// Retained preset-name input.
    preset_name_input: &'a Entity<InputState>,
    /// Save-preset handler.
    on_save_preset: &'a SavePresetHandler,
    /// Delete-preset handler.
    on_delete_preset: &'a DeletePresetHandler,
    /// Retained search-within input.
    query_input: &'a Entity<InputState>,
    /// Filter-change handler.
    on_set_filters: &'a SetFiltersHandler,
}

/// Inline filter bar (issue #61), or `None` while hidden. The genre
/// cycle offers only genres present in the items this source
/// currently shows (loaded pages when remote).
fn explore_filter_bar(
    inputs: &ExploreFilterBarInputs<'_>,
    filters_visible: bool,
) -> Option<AnyElement> {
    if !filters_visible {
        return None;
    }
    let genres = available_genres(inputs.genre_items);
    let bar_extras = FilterBarExtras {
        available_genres: &genres,
        presets: inputs.presets,
        preset_name_input: Some(inputs.preset_name_input),
        on_save_preset: Some(inputs.on_save_preset),
        on_delete_preset: Some(inputs.on_delete_preset),
    };
    Some(
        filter_bar(
            inputs.filters,
            inputs.on_set_filters,
            "explore",
            Some(inputs.query_input),
            &bar_extras,
        )
        .into_any_element(),
    )
}

/// Library-source body inputs, bundled so the section helper stays
/// within the argument budget: the library/remote DTO slices, the
/// filter/watched state, grid columns, predicate, and handlers.
struct ExploreLibraryInputs<'a> {
    /// Local library refs.
    library: &'a [MediaRef],
    /// Library scan lifecycle (initial-loading state).
    library_state: &'a LoadState,
    /// Client-side filter set.
    filters: &'a CatalogFilters,
    /// Watched-title keys for the filters.
    watched_keys: &'a HashSet<String>,
    /// Poster-grid column count.
    columns: usize,
    /// Watchlisted predicate.
    watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    on_open: &'a OpenHandler,
    /// Watchlist-toggle handler.
    on_toggle_watchlist: &'a WatchlistHandler,
    /// History for the featured resume panel.
    history: &'a [HistoryItem],
    /// Most-watched titles for the popular panel.
    popular: &'a [MostWatchedTitle],
    /// Play handler (featured panel).
    on_play: &'a PlayHandler,
    /// Filter-change handler (genre panel chips).
    on_set_filters: &'a SetFiltersHandler,
}

/// Library-source body sections, in page order: filtering note,
/// featured resume panel (when matched), genre/popular pair, then
/// the loading/empty/filtered-grid states.
fn library_body(inputs: &ExploreLibraryInputs<'_>, cx: &mut App) -> Vec<AnyElement> {
    let ExploreLibraryInputs {
        library,
        library_state,
        filters,
        watched_keys,
        columns,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        history,
        popular,
        on_play,
        on_set_filters,
    } = inputs;
    let columns = *columns;
    let library_state = *library_state;
    let mut body = vec![
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child("Filtering your local library. Local files carry filename metadata only, so year/quality filters match titles the catalog has described, and seed floors exclude local files (0 seeds).")
            .into_any_element(),
    ];
    // B7d Library-only panels: featured resume (omitted when no
    // positioned library match exists) + genre/popular pair.
    if let Some(featured) = featured_panel(history, library, on_play, on_open, cx) {
        body.push(featured);
    }
    body.push(
        h_flex()
            .items_stretch()
            .gap_4()
            .child(genre_panel(filters, library, on_set_filters, cx))
            .child(popular_panel(popular, on_open, cx))
            .into_any_element(),
    );
    let visible = filters.apply_with_watched(library, watched_keys);
    if *library_state == LoadState::Loading && library.is_empty() {
        body.push(loading_state("your library", cx).into_any_element());
    } else if library.is_empty() {
        body.push(
            empty_state(
                "Your library is empty",
                "Configure folders in Local Library, or search the catalog from the search bar.",
                cx,
            )
            .into_any_element(),
        );
    } else if visible.is_empty() {
        body.push(
            empty_state(
                "Nothing matches these filters",
                "Local files are recognised as movies with unknown year/quality. Loosen the filters, or search the catalog for described titles.",
                cx,
            )
            .into_any_element(),
        );
    } else {
        body.extend(grid_rows(
            &visible,
            columns,
            watchlisted,
            on_open,
            on_toggle_watchlist,
        ));
    }
    body
}

/// Inputs for [`render`], bundled so the Explore page entry point stays
/// within the argument budget: the library/remote sources, persisted
/// filter and preset state, retained inputs, history/popular featured
/// data, grid columns, watchlisted predicate, and shell handlers.
pub(crate) struct ExploreRenderInputs<'a> {
    /// Local library refs (Library source only).
    pub(crate) library: &'a [MediaRef],
    /// Library scan lifecycle.
    pub(crate) library_state: &'a LoadState,
    /// Persisted Explore/Library filter set.
    pub(crate) filters: CatalogFilters,
    /// Watched-title keys for the filters.
    pub(crate) watched_keys: &'a HashSet<String>,
    /// Saved presets for the filter bar.
    pub(crate) presets: &'a [FilterPreset],
    /// Retained preset-name input.
    pub(crate) preset_name_input: &'a Entity<InputState>,
    /// Save-preset handler.
    pub(crate) on_save_preset: &'a SavePresetHandler,
    /// Delete-preset handler.
    pub(crate) on_delete_preset: &'a DeletePresetHandler,
    /// Poster-grid column count.
    pub(crate) columns: usize,
    /// Watchlisted predicate for poster cards.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    pub(crate) on_open: OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    /// Retained search-within input.
    pub(crate) query_input: &'a Entity<InputState>,
    /// Filter-change handler.
    pub(crate) on_set_filters: SetFiltersHandler,
    /// Selected explore source.
    pub(crate) source: ExploreSource,
    /// Accumulated remote pages plus fetch lifecycle.
    pub(crate) remote: &'a RemoteExplore<'a>,
    /// Source-tab change handler.
    pub(crate) on_set_source: SetSourceHandler,
    /// Load-more / retry handler.
    pub(crate) on_load_more: LoadMoreHandler,
    /// History for the featured resume panel.
    pub(crate) history: &'a [HistoryItem],
    /// Most-watched titles for the popular panel.
    pub(crate) popular: &'a [MostWatchedTitle],
    /// Whether the inline filter bar is visible.
    pub(crate) filters_visible: bool,
    /// Filters-visibility toggle handler.
    pub(crate) on_toggle_filters: &'a ToggleFiltersHandler,
    /// Play handler (featured panel).
    pub(crate) on_play: PlayHandler,
}

/// Render Explore. `library`/`library_state` are used only by the
/// Library source (unchanged behaviour); remote sources render over
/// `remote`'s accumulated pages instead. `library_state` mirrors the
/// Library page: while the initial scan is still running (and nothing
/// has loaded yet) the page shows a loading state instead of claiming
/// the library is empty. `query_input` is the retained search-within
/// field owned by the shell.
pub(crate) fn render(inputs: &ExploreRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let mut page = v_flex().gap_4().p_6();
    page = page.child(heading_block(
        "DISCOVER",
        "Explore your collection",
        "Browse your local library with a little more room to breathe.",
        cx,
    ));
    // Source tabs + the B7d Filters toggle (B6 A21).
    page = page.child(source_tabs_row(
        inputs.source,
        &inputs.on_set_source,
        inputs.filters_visible,
        inputs.on_toggle_filters,
    ));
    // Issue #61 genre cycle: genres present in the items this source
    // currently shows (loaded pages when remote, library otherwise).
    let genre_items: &[MediaRef] = if inputs.source.is_remote() {
        inputs.remote.catalog.items()
    } else {
        inputs.library
    };
    if let Some(bar) = explore_filter_bar(
        &ExploreFilterBarInputs {
            genre_items,
            filters: &inputs.filters,
            presets: inputs.presets,
            preset_name_input: inputs.preset_name_input,
            on_save_preset: inputs.on_save_preset,
            on_delete_preset: inputs.on_delete_preset,
            query_input: inputs.query_input,
            on_set_filters: &inputs.on_set_filters,
        },
        inputs.filters_visible,
    ) {
        page = page.child(bar);
    }
    if inputs.source.is_remote() {
        page = page.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Filtering loaded results only: all filters above and the sort apply client-side to the TMDB pages loaded so far. Use Load more for the next page."),
        );
        page = page.child(remote_body(
            &RemoteBodyInputs {
                source: inputs.source,
                filters: &inputs.filters,
                watched_keys: inputs.watched_keys,
                columns: inputs.columns,
                watchlisted: inputs.watchlisted,
                on_open: &inputs.on_open,
                on_toggle_watchlist: &inputs.on_toggle_watchlist,
                remote: inputs.remote,
                on_load_more: &inputs.on_load_more,
            },
            cx,
        ));
    } else {
        page = page.children(library_body(
            &ExploreLibraryInputs {
                library: inputs.library,
                library_state: inputs.library_state,
                filters: &inputs.filters,
                watched_keys: inputs.watched_keys,
                columns: inputs.columns,
                watchlisted: inputs.watchlisted,
                on_open: &inputs.on_open,
                on_toggle_watchlist: &inputs.on_toggle_watchlist,
                history: inputs.history,
                popular: inputs.popular,
                on_play: &inputs.on_play,
                on_set_filters: &inputs.on_set_filters,
            },
            cx,
        ));
    }
    page
}

#[cfg(test)]
mod tests {
    use super::source_button_id;
    use crate::vistora::services::catalog_service::ExploreSource;

    /// Regression guard: tab ids are stable for UI tests, one per source.
    #[test]
    fn source_tab_ids_are_stable_and_distinct() {
        assert_eq!(
            source_button_id(ExploreSource::Library),
            "explore-source-library"
        );
        assert_eq!(
            source_button_id(ExploreSource::Trending),
            "explore-source-trending"
        );
        assert_eq!(
            source_button_id(ExploreSource::Popular),
            "explore-source-popular"
        );
    }
}
