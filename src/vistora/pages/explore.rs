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
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, StyledImage as _,
    Window, div, rems,
};

use crate::vistora::components::filter_bar::{
    DeletePresetHandler, FilterBarExtras, SavePresetHandler, SetFiltersHandler, filter_bar,
};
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

/// Page heading block (B7d frame): amber eyebrow, 30px title, muted
/// subtitle. `eyebrow`/`subtitle` are the frame strings verbatim.
fn heading_block(eyebrow: &str, title: &str, subtitle: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child(eyebrow.to_string()),
        )
        .child(
            div()
                .text_size(rems(1.875))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(subtitle.to_string()),
        )
}

/// Portrait artwork for the featured panel (frame 160×240 at
/// `rems(10)` × `rems(15)`): cached poster (backdrop as fallback)
/// covering the box, else the A22 typographic fallback — gradient
/// with the centred title.
fn portrait_artwork(media: &MediaRef, cx: &mut App) -> AnyElement {
    let layer = media
        .poster_path
        .as_ref()
        .or(media.backdrop_path.as_ref())
        .map_or_else(
            || {
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui_kit::linear_gradient(
                        180.,
                        gpui_kit::linear_color_stop(cx.theme().sidebar, 0.),
                        gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_3()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_center()
                            .line_clamp(3)
                            .overflow_hidden()
                            .text_color(cx.theme().foreground)
                            .child(media.title.clone()),
                    )
                    .into_any_element()
            },
            |path| {
                gpui_kit::img(path.clone())
                    .absolute()
                    .inset_0()
                    .w_full()
                    .h_full()
                    .object_fit(gpui_kit::ObjectFit::Cover)
                    .into_any_element()
            },
        );
    div()
        .relative()
        .w(rems(10.))
        .h(rems(15.))
        .flex_shrink_0()
        .rounded_lg()
        .overflow_hidden()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .child(layer)
        .into_any_element()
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

/// Remote (Trending/Popular) body + footer, as one nested flex column:
/// honest no-key / loading / error / empty states, the accumulated
/// grid filtered client-side, and the Load more (or Retry) footer
/// pinned by `total_pages`.
#[expect(
    clippy::too_many_arguments,
    reason = "remote (Trending/Popular) body takes its source/filters/watched set/column count, watchlisted predicate, open+toggle handlers, the accumulated RemoteExplore state, and the load-more handler directly; the client-side filtered grid and footer are one nested flex column; shrink tracked by the size-budget.toml ratchet (scripts/size-budget.py)"
)]
fn remote_body(
    source: ExploreSource,
    filters: &CatalogFilters,
    watched_keys: &HashSet<String>,
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
    remote: &RemoteExplore<'_>,
    on_load_more: &LoadMoreHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_4();
    let list_name = if source == ExploreSource::Trending {
        "trending titles"
    } else {
        "popular titles"
    };
    if !remote.has_key {
        page = page.child(empty_state_with_icon(
            "TMDB is not configured",
            "Add a TMDB API key in Settings to browse trending and popular titles. Your local library is still available in the Library tab.",
            IconName::Compass,
            None,
            cx,
        ));
        return page;
    }
    if *remote.state == LoadState::Loading && remote.catalog.is_empty() {
        page = page.child(loading_state(list_name, cx));
        return page;
    }
    if remote.catalog.is_empty() {
        if let Some(error) = remote.load_error {
            page = page.child(error_state(error, cx));
        } else {
            page = page.child(empty_state(
                "No titles loaded",
                "TMDB returned no titles for this list. Try Load more, or switch source.",
                cx,
            ));
        }
    } else {
        let visible = filters.apply_with_watched(remote.catalog.items(), watched_keys);
        if visible.is_empty() {
            page = page.child(empty_state(
                "Nothing matches these filters in the loaded results",
                "Filters apply to loaded pages only. Load more pages, or loosen the filters.",
                cx,
            ));
        } else {
            for row in grid_rows(&visible, columns, watchlisted, on_open, on_toggle_watchlist) {
                page = page.child(row);
            }
        }
        if let Some(error) = remote.load_error {
            page = page.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("Couldn’t load the next page: {error}")),
            );
        }
    }
    // Footer: Load more while the server reports another page (or as
    // the retry after a failed fetch, including a failed first page);
    // an explicit end-of-list note once `total_pages` is exhausted.
    if remote.has_key && remote.loading_more {
        page = page.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Loading more…"),
        );
    } else if remote.has_key && (remote.catalog.has_next() || remote.load_error.is_some()) {
        let handler = on_load_more.clone();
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
    } else if remote.has_key && !remote.catalog.is_empty() {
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

/// Render Explore. `library`/`library_state` are used only by the
/// Library source (unchanged behaviour); remote sources render over
/// `remote`'s accumulated pages instead. `library_state` mirrors the
/// Library page: while the initial scan is still running (and nothing
/// has loaded yet) the page shows a loading state instead of claiming
/// the library is empty. `query_input` is the retained search-within
/// field owned by the shell.
// DTO + handler (+ column count) params passed directly, as on other pages.
#[expect(
    clippy::too_many_arguments,
    reason = "Explore render passes its DTO+handler (+column count) set directly as on other pages (see comment above): library/remote sources, filter and preset state/handlers, retained query input, history/popular featured data, and open/play/toggle handlers from the shell dispatch; shrink tracked by the size-budget.toml ratchet (scripts/size-budget.py)"
)]
#[expect(
    clippy::too_many_lines,
    reason = "one render fn (heading, tabs, filter bar, Library panels, grid); splitting would bury the source branch; shrink tracked by the size-budget.toml ratchet (scripts/size-budget.py)"
)]
pub(crate) fn render(
    library: &[MediaRef],
    library_state: &LoadState,
    filters: CatalogFilters,
    watched_keys: &HashSet<String>,
    presets: &[FilterPreset],
    preset_name_input: &Entity<InputState>,
    on_save_preset: &SavePresetHandler,
    on_delete_preset: &DeletePresetHandler,
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    query_input: &Entity<InputState>,
    on_set_filters: SetFiltersHandler,
    source: ExploreSource,
    remote: &RemoteExplore<'_>,
    on_set_source: SetSourceHandler,
    on_load_more: LoadMoreHandler,
    history: &[HistoryItem],
    popular: &[MostWatchedTitle],
    filters_visible: bool,
    on_toggle_filters: &ToggleFiltersHandler,
    on_play: PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_4().p_6();
    page = page.child(heading_block(
        "DISCOVER",
        "Explore your collection",
        "Browse your local library with a little more room to breathe.",
        cx,
    ));

    // Source tabs + the B7d Filters toggle (B6 A21: toggles the
    // inline filter bar below; the button keeps a visible selected
    // state while the bar is shown).
    let toggle = on_toggle_filters.clone();
    page = page.child(
        h_flex()
            .items_center()
            .gap_2()
            .child(source_tabs(source, &on_set_source))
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
            ),
    );
    // Issue #61: the genre cycle offers only genres present in the
    // items this source currently shows (loaded pages when remote).
    let genre_items: &[MediaRef] = if source.is_remote() {
        remote.catalog.items()
    } else {
        library
    };
    let genres = available_genres(genre_items);
    let bar_extras = FilterBarExtras {
        available_genres: &genres,
        presets,
        preset_name_input: Some(preset_name_input),
        on_save_preset: Some(on_save_preset),
        on_delete_preset: Some(on_delete_preset),
    };
    if filters_visible {
        page = page.child(filter_bar(
            &filters,
            &on_set_filters,
            "explore",
            Some(query_input),
            &bar_extras,
        ));
    }

    if source.is_remote() {
        page = page.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Filtering loaded results only: all filters above and the sort apply client-side to the TMDB pages loaded so far. Use Load more for the next page."),
        );
        page = page.child(remote_body(
            source,
            &filters,
            watched_keys,
            columns,
            watchlisted,
            &on_open,
            &on_toggle_watchlist,
            remote,
            &on_load_more,
            cx,
        ));
    } else {
        page = page.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Filtering your local library. Local files carry filename metadata only, so year/quality filters match titles the catalog has described, and seed floors exclude local files (0 seeds)."),
        );
        // B7d Library-only panels: featured resume (omitted when no
        // positioned library match exists) + genre/popular pair.
        page = page.when_some(
            featured_panel(history, library, &on_play, &on_open, cx),
            gpui_kit::ParentElement::child,
        );
        page = page.child(
            h_flex()
                .items_stretch()
                .gap_4()
                .child(genre_panel(&filters, library, &on_set_filters, cx))
                .child(popular_panel(popular, &on_open, cx)),
        );
        let visible = filters.apply_with_watched(library, watched_keys);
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
            for row in grid_rows(
                &visible,
                columns,
                watchlisted,
                &on_open,
                &on_toggle_watchlist,
            ) {
                page = page.child(row);
            }
        }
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
