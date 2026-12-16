//! Home page sections split out of `home` (issue #126): the
//! Continue Watching row, the opening history state, the
//! recommendation/remote rows, and the closing local-library
//! section. Presentational only — every DTO and handler arrives
//! from the shell via `home::render`, exactly as before the split.

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};

use crate::vistora::components::collections::{CollectionAction, CollectionActionHandler};
use crate::vistora::components::poster_card::{
    OpenHandler, PlayHandler, WatchlistHandler, poster_card,
};
use crate::vistora::components::poster_row::{PosterRowInputs, poster_row};
use crate::vistora::components::sidebar::SelectHandler;
use crate::vistora::components::states::{empty_state, empty_state_with_icon, skeleton_row};
use crate::vistora::navigation::Page;
use crate::vistora::services::MediaRef;
use crate::vistora::state::home_state::HomeDerivations;

/// Inputs for Home's Continue Watching section, bundled so the
/// helper stays within the argument budget: the continue items,
/// the watchlisted predicate, and the shell-owned card/navigation
/// handlers.
pub(crate) struct ContinueWatchingInputs<'a> {
    /// In-progress items in display order.
    pub(crate) items: &'a [MediaRef],
    /// Watchlisted predicate for poster cards.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    pub(crate) on_open: &'a OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    /// Quick-play handler.
    pub(crate) on_play: &'a PlayHandler,
    /// Navigation handler (SEE ALL → Continue Watching page).
    pub(crate) on_navigate: &'a SelectHandler,
}

pub(crate) fn continue_watching_section(
    inputs: &ContinueWatchingInputs<'_>,
    cx: &mut App,
) -> impl IntoElement {
    let ContinueWatchingInputs {
        items,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        on_play,
        on_navigate,
    } = inputs;
    let items = *items;
    let on_open = *on_open;
    let on_toggle_watchlist = *on_toggle_watchlist;
    let on_play = *on_play;
    let on_navigate = *on_navigate;
    let navigate = on_navigate.clone();
    v_flex()
        .gap_3()
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_lg()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Continue watching"),
                )
                .child(
                    Button::new("home-continue-see-all")
                        .ghost()
                        .small()
                        .text_color(cx.theme().muted_foreground)
                        .label("SEE ALL")
                        .tooltip("See all Continue Watching")
                        .child(Icon::new(IconName::ArrowRight).size_3())
                        .on_click(move |_, window, cx| {
                            navigate(Page::ContinueWatching, window, cx);
                        }),
                ),
        )
        .child(
            h_flex()
                .id("poster-row")
                // Axis-lock wheel routing, as in poster_row_with_play:
                // a plain vertical wheel keeps scrolling the PAGE;
                // Shift+wheel scrolls the row sideways.
                .restrict_scroll_to_axis()
                .gap_3()
                .overflow_x_scrollbar()
                .children(items.iter().map(|media| {
                    poster_card(
                        media.clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    )
                    .with_play(on_play.clone())
                    .into_any_element()
                })),
        )
}

/// Inputs for the history/continue-watching opening section,
/// bundled so the helper stays within the argument budget.
pub(crate) struct HomeHistoryInputs<'a> {
    /// Whether the user has any history entries at all.
    pub(crate) history_empty: bool,
    /// Shell-cached derivations (continue items, taste-evidence flags).
    pub(crate) derivations: &'a HomeDerivations,
    /// Watchlisted predicate for poster cards.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    pub(crate) on_open: &'a OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    /// Quick-play handler.
    pub(crate) on_play: &'a PlayHandler,
    /// Navigation handler (SEE ALL → Continue Watching page).
    pub(crate) on_navigate: &'a SelectHandler,
}

/// Opening history section: the nothing-played empty state (only
/// with no taste evidence, issue #65), the nothing-to-continue
/// empty state, or the Continue Watching row. `None` renders
/// nothing (history empty but watchlist/ratings evidence exists —
/// the recommendation rows below carry the page).
pub(crate) fn history_section(inputs: &HomeHistoryInputs<'_>, cx: &mut App) -> Option<AnyElement> {
    let HomeHistoryInputs {
        history_empty,
        derivations,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        on_play,
        on_navigate,
    } = inputs;
    if *history_empty {
        // Issue #65: a watchlist-only (or likes-only) user still gets
        // recommendation rows below, so the nothing-played empty
        // state shows only when there is truly no taste evidence.
        if derivations.watchlist_empty && derivations.ratings_empty {
            return Some(
                empty_state_with_icon(
                    "Nothing played yet",
                    "Play a title from search or the terminal (`playr \"…\"`) and it will show up here with its resume position.",
                    IconName::Clapperboard,
                    None,
                    cx,
                )
                .into_any_element(),
            );
        }
        return None;
    }
    if derivations.continue_items.is_empty() {
        return Some(
            empty_state(
                "Nothing to continue",
                "Finished titles move out of this row. Start something new from search or your library.",
                cx,
            )
            .into_any_element(),
        );
    }
    Some(
        continue_watching_section(
            &ContinueWatchingInputs {
                items: &derivations.continue_items,
                watchlisted,
                on_open,
                on_toggle_watchlist,
                on_play,
                on_navigate,
            },
            cx,
        )
        .into_any_element(),
    )
}

/// Recommendation rows from the shell derivations, in order.
pub(crate) fn recommendation_rows_section(
    derivations: &HomeDerivations,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    derivations
        .recommendation_rows
        .iter()
        .map(|(heading, items)| {
            poster_row(
                &PosterRowInputs {
                    title: heading.as_str(),
                    items,
                    watchlisted,
                    on_open,
                    on_toggle_watchlist,
                    on_play: None,
                },
                cx,
            )
            .into_any_element()
        })
        .collect()
}

/// Inputs for the remote (trending/popular) rows section, bundled
/// so the helper stays within the argument budget.
pub(crate) struct RemoteRowsInputs<'a> {
    /// Trending movie refs.
    pub(crate) trending_movies: &'a [MediaRef],
    /// Trending TV refs.
    pub(crate) trending_tv: &'a [MediaRef],
    /// Popular movie refs.
    pub(crate) popular_movies: &'a [MediaRef],
    /// Popular TV refs.
    pub(crate) popular_tv: &'a [MediaRef],
    /// Whether the remote catalog fetch is still running.
    pub(crate) trending_loading: bool,
    /// Watchlisted predicate for poster rows.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    pub(crate) on_open: &'a OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
}

/// Remote rows section: non-empty trending/popular rows, else the
/// genuine loading skeletons while fetching, else the TMDB-key tip.
pub(crate) fn remote_rows_section(inputs: &RemoteRowsInputs<'_>, cx: &mut App) -> Vec<AnyElement> {
    let RemoteRowsInputs {
        trending_movies,
        trending_tv,
        popular_movies,
        popular_tv,
        trending_loading,
        watchlisted,
        on_open,
        on_toggle_watchlist,
    } = inputs;
    let mut body = Vec::new();
    for (title, items) in [
        ("Trending movies", trending_movies),
        ("Trending TV series", trending_tv),
        ("Popular movies", popular_movies),
        ("Popular TV series", popular_tv),
    ] {
        if !items.is_empty() {
            body.push(
                poster_row(
                    &PosterRowInputs {
                        title,
                        items,
                        watchlisted: *watchlisted,
                        on_open,
                        on_toggle_watchlist,
                        on_play: None,
                    },
                    cx,
                )
                .into_any_element(),
            );
        }
    }
    let remote_rows_empty = trending_movies.is_empty()
        && trending_tv.is_empty()
        && popular_movies.is_empty()
        && popular_tv.is_empty();
    if remote_rows_empty && *trending_loading {
        // Genuine loading state (#56): neutral placeholders, replaced by
        // the real rows when the catalog fetch lands.
        body.push(skeleton_row("Trending movies", 4, cx).into_any_element());
        body.push(skeleton_row("Popular movies", 4, cx).into_any_element());
    } else if trending_movies.is_empty() && trending_tv.is_empty() {
        body.push(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Tip: add your TMDB API key in Settings to enable trending rows. Metadata by TMDB; this product uses the TMDB API but is not endorsed by TMDB.")
                .into_any_element(),
        );
    }
    body
}

/// Inputs for the closing local-library section, bundled so the
/// helper stays within the argument budget.
pub(crate) struct HomeLocalInputs<'a> {
    /// Whether the local library has no refs at all.
    pub(crate) library_empty: bool,
    /// Recently-added refs from the shell derivations.
    pub(crate) recently_added: &'a [MediaRef],
    /// Watchlisted predicate for poster rows.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    pub(crate) on_open: &'a OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    /// Collection-action handler (its BackToLibrary navigates here).
    pub(crate) on_collection: &'a CollectionActionHandler,
}

/// Closing local section: the no-local-movies empty state (its
/// button reuses the collection handler's BackToLibrary dispatch,
/// T9b) or the Recently added row.
pub(crate) fn home_local_section(inputs: &HomeLocalInputs<'_>, cx: &mut App) -> AnyElement {
    let HomeLocalInputs {
        library_empty,
        recently_added,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        on_collection,
    } = inputs;
    if *library_empty {
        // The Local Library button reuses the collection handler Home
        // already receives: its BackToLibrary action is the shell's
        // navigate-to-Library-page dispatch, so no new plumbing is
        // needed through app.rs (T9b).
        let back_to_library = (*on_collection).clone();
        return empty_state_with_icon(
            "No local movies found",
            "Add folders under Local Library (or set PLAYR_LIBRARY) and your films will appear here.",
            IconName::FolderOpen,
            Some(
                Button::new("home-local-library")
                    .outline()
                    .label("Local Library")
                    .on_click(move |_, window, cx| {
                        back_to_library(CollectionAction::BackToLibrary, window, cx);
                    })
                    .into_any_element(),
            ),
            cx,
        )
        .into_any_element();
    }
    poster_row(
        &PosterRowInputs {
            title: "Recently added",
            items: recently_added,
            watchlisted: *watchlisted,
            on_open,
            on_toggle_watchlist,
            on_play: None,
        },
        cx,
    )
    .into_any_element()
}
