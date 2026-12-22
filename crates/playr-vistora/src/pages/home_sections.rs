use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::components::collections::{CollectionAction, CollectionActionHandler};
use crate::components::episode_card::EpisodeCard;
use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler};
use crate::components::poster_row::{
    RAIL_SECTION_GAP_REMS, RailAction, RailInputs, RailVariant, rail, rail_heading,
    rail_id_from_title, rail_track,
};
use crate::components::sidebar::SelectHandler;
use crate::components::states::{
    empty_state, empty_state_with_icon, episode_card_width_rems, skeleton_dims, skeleton_row,
};
use crate::navigation::Page;
use crate::services::MediaRef;
use crate::state::home_state::HomeDerivations;
use crate::state::ui_copy::{CONTINUE_WATCHING_LABEL, NOTHING_TO_CONTINUE_LABEL, SEE_ALL_LABEL};

mod remote;

pub(crate) use remote::{RemoteRowsInputs, popular_tv_section, trending_section};

pub(crate) fn merge_trending(movies: &[MediaRef], tv: &[MediaRef]) -> Vec<MediaRef> {
    let mut merged = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut movie_iter = movies.iter();
    let mut tv_iter = tv.iter();
    while merged.len() < TRENDING_LIMIT {
        let mut progressed = false;
        if let Some(media) = movie_iter.next() {
            progressed = true;
            if seen.insert(media.id.as_str()) {
                merged.push(media.clone());
            }
        }
        if merged.len() >= TRENDING_LIMIT {
            break;
        }
        if let Some(media) = tv_iter.next() {
            progressed = true;
            if seen.insert(media.id.as_str()) {
                merged.push(media.clone());
            }
        }
        if !progressed {
            break;
        }
    }
    merged
}

const TRENDING_LIMIT: usize = 12;

fn section_slug(title: &str) -> String {
    rail_id_from_title(title)
        .trim_start_matches("rail-")
        .to_string()
}

fn poster_skeleton_row(title: &str, narrow: bool, cx: &mut App) -> impl IntoElement {
    let (count, width_rems) = skeleton_dims(narrow);
    let id = format!("home-skeleton-{}", section_slug(title));
    v_flex()
        .id(id)
        .role(Role::Status)
        .aria_label(format!("Loading {title}"))
        .test_support()
        .child(skeleton_row(title, count, width_rems, cx))
}

pub(crate) struct ContinueWatchingInputs<'a> {
    pub(crate) items: &'a [MediaRef],
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: &'a OpenHandler,
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    pub(crate) on_play: &'a PlayHandler,
    pub(crate) on_navigate: &'a SelectHandler,
    pub(crate) narrow: bool,
}

fn rail_action(
    id: &str,
    label: &'static str,
    tooltip: Option<&'static str>,
    page: Page,
    on_navigate: &SelectHandler,
) -> RailAction {
    let navigate = on_navigate.clone();
    RailAction {
        id: id.to_string(),
        label,
        tooltip,
        on_click: Rc::new(move |window, cx| navigate(page, window, cx)),
    }
}

pub(crate) fn continue_watching_section(
    inputs: &ContinueWatchingInputs<'_>,
    cx: &mut App,
) -> AnyElement {
    let see_all = rail_action(
        "home-continue-see-all",
        SEE_ALL_LABEL,
        Some("See all Continue Watching"),
        Page::ContinueWatching,
        inputs.on_navigate,
    );
    rail(
        &RailInputs {
            id: "home-rail-continue",
            title: CONTINUE_WATCHING_LABEL,
            items: inputs.items,
            watchlisted: inputs.watchlisted,
            on_open: inputs.on_open,
            on_toggle_watchlist: inputs.on_toggle_watchlist,
            on_play: Some(inputs.on_play),
            variant: RailVariant::Standard,
            new_badges: false,
            narrow: inputs.narrow,
            see_all: Some(&see_all),
        },
        cx,
    )
}

pub(crate) struct HomeHistoryInputs<'a> {
    pub(crate) history_empty: bool,
    pub(crate) history_loading: bool,
    pub(crate) derivations: &'a HomeDerivations,
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: &'a OpenHandler,
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    pub(crate) on_play: &'a PlayHandler,
    pub(crate) on_navigate: &'a SelectHandler,
    pub(crate) narrow: bool,
}

pub(crate) fn history_section(inputs: &HomeHistoryInputs<'_>, cx: &mut App) -> Option<AnyElement> {
    if inputs.history_loading && inputs.history_empty {
        return Some(
            poster_skeleton_row(CONTINUE_WATCHING_LABEL, inputs.narrow, cx).into_any_element(),
        );
    }
    if inputs.history_empty {
        if inputs.derivations.watchlist_empty && inputs.derivations.ratings_empty {
            return Some(
                div()
                    .id("home-empty-nothing-played")
                    .role(Role::Status)
                    .aria_label("Nothing played yet")
                    .test_support()
                    .child(empty_state_with_icon(
                        "Nothing played yet",
                        "Play a title from search or the terminal (`playr \"…\"`) and it will show up here with its resume position.",
                        IconName::Clapperboard,
                        None,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        return None;
    }
    if inputs.derivations.continue_items.is_empty() {
        return Some(
            div()
                .id("home-empty-nothing-to-continue")
                .role(Role::Status)
                .aria_label(NOTHING_TO_CONTINUE_LABEL)
                .test_support()
                .child(empty_state(
                    NOTHING_TO_CONTINUE_LABEL,
                    "Finished titles move out of this row. Start something new from search or your library.",
                    cx,
                ))
                .into_any_element(),
        );
    }
    Some(continue_watching_section(
        &ContinueWatchingInputs {
            items: &inputs.derivations.continue_items,
            watchlisted: inputs.watchlisted,
            on_open: inputs.on_open,
            on_toggle_watchlist: inputs.on_toggle_watchlist,
            on_play: inputs.on_play,
            on_navigate: inputs.on_navigate,
            narrow: inputs.narrow,
        },
        cx,
    ))
}

pub(crate) struct HomeLocalInputs<'a> {
    pub(crate) library_empty: bool,
    pub(crate) library_loading: bool,
    pub(crate) recently_added_movies: &'a [MediaRef],
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: &'a OpenHandler,
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    pub(crate) on_collection: &'a CollectionActionHandler,
    pub(crate) on_navigate: &'a SelectHandler,
    pub(crate) narrow: bool,
}

pub(crate) fn local_movies_section(
    inputs: &HomeLocalInputs<'_>,
    cx: &mut App,
) -> Option<AnyElement> {
    if inputs.library_empty {
        if inputs.library_loading {
            return Some(
                poster_skeleton_row("Recently added movies", inputs.narrow, cx).into_any_element(),
            );
        }
        let back_to_library = inputs.on_collection.clone();
        return Some(
            div()
                .id("home-empty-no-local-movies")
                .role(Role::Status)
                .aria_label("No local movies found")
                .test_support()
                .child(empty_state_with_icon(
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
                ))
                .into_any_element(),
        );
    }
    if inputs.recently_added_movies.is_empty() {
        return None;
    }
    let see_all = rail_action(
        "home-recent-movies-see-all",
        SEE_ALL_LABEL,
        Some("See all recently added movies"),
        Page::Explore,
        inputs.on_navigate,
    );
    Some(rail(
        &RailInputs {
            id: "home-rail-recent-movies",
            title: "Recently added movies",
            items: inputs.recently_added_movies,
            watchlisted: inputs.watchlisted,
            on_open: inputs.on_open,
            on_toggle_watchlist: inputs.on_toggle_watchlist,
            on_play: None,
            variant: RailVariant::Standard,
            new_badges: true,
            narrow: inputs.narrow,
            see_all: Some(&see_all),
        },
        cx,
    ))
}

pub(crate) struct HomeEpisodesInputs<'a> {
    pub(crate) library_loading: bool,
    pub(crate) episodes: &'a [MediaRef],
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: &'a OpenHandler,
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    pub(crate) on_play: &'a PlayHandler,
    pub(crate) on_navigate: &'a SelectHandler,
    pub(crate) narrow: bool,
}

pub(crate) fn local_episodes_section(
    inputs: &HomeEpisodesInputs<'_>,
    cx: &mut App,
) -> Option<AnyElement> {
    if inputs.episodes.is_empty() {
        if !inputs.library_loading {
            return None;
        }
        return Some(
            poster_skeleton_row("Recently added episodes", inputs.narrow, cx).into_any_element(),
        );
    }
    let see_all = rail_action(
        "home-recent-episodes-see-all",
        SEE_ALL_LABEL,
        Some("See all recently added episodes"),
        Page::TvShows,
        inputs.on_navigate,
    );
    let width_rems = episode_card_width_rems(inputs.narrow);
    let cards: Vec<AnyElement> = inputs
        .episodes
        .iter()
        .enumerate()
        .map(|(index, media)| {
            EpisodeCard::new(
                media.clone(),
                (inputs.watchlisted)(&media.id),
                inputs.on_open.clone(),
                inputs.on_toggle_watchlist.clone(),
            )
            .with_focus_key(format!("home-rail-recent-episodes-{index}-{}", media.id))
            .with_play(inputs.on_play.clone())
            .with_width_rems(width_rems)
            .into_any_element()
        })
        .collect();
    Some(
        v_flex()
            .w_full()
            .min_w_0()
            .gap(rems(RAIL_SECTION_GAP_REMS))
            .child(rail_heading("Recently added episodes", Some(&see_all), cx))
            .child(rail_track("home-rail-recent-episodes", cards))
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests;
