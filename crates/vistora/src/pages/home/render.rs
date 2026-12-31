use gpui_kit::base::v_flex;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, Window, rems};

use crate::components::collections::{CollectionActionHandler, CollectionSummary, collections_row};
use crate::components::hero::{self, HeroInputs};
use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler};
use crate::components::poster_row::{RailInputs, RailVariant, rail};
use crate::components::sidebar::SelectHandler;
use crate::pages::home_sections::{
    HomeEpisodesInputs, HomeHistoryInputs, HomeLocalInputs, RemoteRowsInputs, history_section,
    local_episodes_section, local_movies_section, popular_tv_section, trending_section,
};
use crate::services::MediaRef;
use crate::services::history_service::HistoryItem;
use crate::state::home_state::HomeDerivations;
use crate::theme::{is_narrow, page_bottom_padding_rems, page_padding_rems};

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent load flags from the history, library, and catalog controllers plus TMDB key presence mirror the shell's separate load states"
)]
pub(crate) struct HomeRenderInputs<'a> {
    pub(crate) history: &'a [HistoryItem],
    pub(crate) history_loading: bool,
    pub(crate) library: &'a [MediaRef],
    pub(crate) trending_movies: &'a [MediaRef],
    pub(crate) trending_tv: &'a [MediaRef],
    pub(crate) popular_tv: &'a [MediaRef],
    pub(crate) trending_loading: bool,
    pub(crate) library_loading: bool,
    pub(crate) has_tmdb_key: bool,
    pub(crate) viewport_width: f32,
    pub(crate) env_reduce_motion: bool,
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) derivations: &'a HomeDerivations,
    pub(crate) collection_summaries: &'a [CollectionSummary],
    pub(crate) on_collection: &'a CollectionActionHandler,
    pub(crate) on_open: OpenHandler,
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    pub(crate) on_play: PlayHandler,
    pub(crate) on_navigate: SelectHandler,
}

fn hero_section(
    inputs: &HomeRenderInputs<'_>,
    window: &mut Window,
    cx: &mut App,
) -> Option<gpui_kit::AnyElement> {
    if inputs.derivations.hero_slides.is_empty() {
        return None;
    }
    Some(hero::render(
        &HeroInputs {
            slides: &inputs.derivations.hero_slides,
            viewport_width: inputs.viewport_width,
            env_reduce_motion: inputs.env_reduce_motion,
            on_play: &inputs.on_play,
            on_open: &inputs.on_open,
        },
        window,
        cx,
    ))
}

fn history_and_local_sections(
    inputs: &HomeRenderInputs<'_>,
    mut body: gpui_kit::Div,
    narrow: bool,
    cx: &mut App,
) -> gpui_kit::Div {
    if let Some(section) = history_section(
        &HomeHistoryInputs {
            history_empty: inputs.history.is_empty(),
            history_loading: inputs.history_loading,
            derivations: inputs.derivations,
            watchlisted: inputs.watchlisted,
            on_open: &inputs.on_open,
            on_toggle_watchlist: &inputs.on_toggle_watchlist,
            on_play: &inputs.on_play,
            on_navigate: &inputs.on_navigate,
            narrow,
        },
        cx,
    ) {
        body = body.child(section);
    }
    if let Some(section) = local_movies_section(
        &HomeLocalInputs {
            library_empty: inputs.library.is_empty(),
            library_loading: inputs.library_loading,
            recently_added_movies: &inputs.derivations.recently_added_movies,
            watchlisted: inputs.watchlisted,
            on_open: &inputs.on_open,
            on_toggle_watchlist: &inputs.on_toggle_watchlist,
            on_collection: inputs.on_collection,
            on_navigate: &inputs.on_navigate,
            narrow,
        },
        cx,
    ) {
        body = body.child(section);
    }
    body
}

fn discovery_sections(
    inputs: &HomeRenderInputs<'_>,
    mut body: gpui_kit::Div,
    narrow: bool,
    cx: &mut App,
) -> gpui_kit::Div {
    let remote = RemoteRowsInputs {
        trending_movies: inputs.trending_movies,
        trending_tv: inputs.trending_tv,
        popular_tv: inputs.popular_tv,
        trending_loading: inputs.trending_loading,
        has_tmdb_key: inputs.has_tmdb_key,
        watchlisted: inputs.watchlisted,
        on_open: &inputs.on_open,
        on_toggle_watchlist: &inputs.on_toggle_watchlist,
        on_navigate: &inputs.on_navigate,
        narrow,
    };
    body = body
        .child(trending_section(&remote, cx))
        .child(popular_tv_section(&remote, cx));
    if let Some(section) = local_episodes_section(
        &HomeEpisodesInputs {
            library_loading: inputs.library_loading,
            episodes: &inputs.derivations.recently_added_episodes,
            watchlisted: inputs.watchlisted,
            on_open: &inputs.on_open,
            on_toggle_watchlist: &inputs.on_toggle_watchlist,
            on_play: &inputs.on_play,
            on_navigate: &inputs.on_navigate,
            narrow,
        },
        cx,
    ) {
        body = body.child(section);
    }
    if !inputs.derivations.recommended_items.is_empty() {
        body = body.child(rail(
            &RailInputs {
                id: "home-rail-recommended",
                title: "Recommended for you",
                items: &inputs.derivations.recommended_items,
                watchlisted: inputs.watchlisted,
                on_open: &inputs.on_open,
                on_toggle_watchlist: &inputs.on_toggle_watchlist,
                on_play: None,
                variant: RailVariant::Standard,
                new_badges: false,
                narrow,
                see_all: None,
            },
            cx,
        ));
    }
    if !inputs.collection_summaries.is_empty() {
        body = body.child(collections_row(
            inputs.collection_summaries,
            inputs.on_collection,
            cx,
        ));
    }
    body
}

pub(crate) fn render(
    inputs: &HomeRenderInputs<'_>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let padding_rems = page_padding_rems(inputs.viewport_width);
    let narrow = is_narrow(inputs.viewport_width);
    let section_gap = rems(2.25);
    let hero = hero_section(inputs, window, cx);
    let has_hero = hero.is_some();
    let mut page = v_flex().w_full().min_w_0().gap(section_gap);
    if let Some(hero) = hero {
        page = page.child(hero);
    }
    let mut body = v_flex()
        .w_full()
        .min_w_0()
        .gap(section_gap)
        .px(rems(padding_rems))
        .pb(rems(page_bottom_padding_rems(inputs.viewport_width)));
    if !has_hero {
        body = body.pt(rems(if narrow { 1.5 } else { 2.0 }));
    }
    body = history_and_local_sections(inputs, body, narrow, cx);
    body = discovery_sections(inputs, body, narrow, cx);
    page.child(body)
}
