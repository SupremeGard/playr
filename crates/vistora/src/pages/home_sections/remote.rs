use gpui_kit::base::StyledExt as _;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, relative, rems,
};

use crate::components::poster_card::{OpenHandler, WatchlistHandler};
use crate::components::poster_row::{RAIL_SECTION_GAP_REMS, RailInputs, RailVariant, rail};
use crate::components::sidebar::SelectHandler;
use crate::navigation::Page;
use crate::services::MediaRef;
use crate::state::ui_copy::SEE_ALL_LABEL;
use crate::theme::FONT_DISPLAY;

use super::{merge_trending, poster_skeleton_row, rail_action, section_slug};

pub(crate) struct RemoteRowsInputs<'a> {
    pub(crate) trending_movies: &'a [MediaRef],
    pub(crate) trending_tv: &'a [MediaRef],
    pub(crate) popular_tv: &'a [MediaRef],
    pub(crate) trending_loading: bool,
    pub(crate) has_tmdb_key: bool,
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: &'a OpenHandler,
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    pub(crate) on_navigate: &'a SelectHandler,
    pub(crate) narrow: bool,
}

fn empty_remote_section(title: &str, message: &str, cx: &mut App) -> AnyElement {
    let slug = section_slug(title);
    v_flex()
        .gap(rems(RAIL_SECTION_GAP_REMS))
        .child(
            div()
                .id(format!("rail-{slug}-heading"))
                .role(Role::Heading)
                .aria_label(title.to_string())
                .test_support()
                .font_family(FONT_DISPLAY)
                .text_size(rems(1.375))
                .font_bold()
                .line_height(relative(1.1))
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .id(format!("home-note-{slug}"))
                .role(Role::Note)
                .aria_label(message.to_string())
                .test_support()
                .max_w(rems(46.))
                .text_size(rems(0.875))
                .line_height(relative(1.5))
                .text_color(cx.theme().muted_foreground)
                .child(message.to_string()),
        )
        .into_any_element()
}

pub(crate) fn trending_section(inputs: &RemoteRowsInputs<'_>, cx: &mut App) -> AnyElement {
    let merged = merge_trending(inputs.trending_movies, inputs.trending_tv);
    if !merged.is_empty() {
        return rail(
            &RailInputs {
                id: "home-rail-trending",
                title: "Trending now",
                items: &merged,
                watchlisted: inputs.watchlisted,
                on_open: inputs.on_open,
                on_toggle_watchlist: inputs.on_toggle_watchlist,
                on_play: None,
                variant: RailVariant::Ranked,
                new_badges: false,
                narrow: inputs.narrow,
                see_all: None,
            },
            cx,
        );
    }
    if inputs.trending_loading {
        return poster_skeleton_row("Trending now", inputs.narrow, cx).into_any_element();
    }
    let message = if inputs.has_tmdb_key {
        "No trending titles are available right now."
    } else {
        "Add your TMDB API key in Settings to enable trending and popular rows. Metadata by TMDB; this product uses the TMDB API but is not endorsed by TMDB."
    };
    empty_remote_section("Trending now", message, cx)
}

pub(crate) fn popular_tv_section(inputs: &RemoteRowsInputs<'_>, cx: &mut App) -> AnyElement {
    if inputs.popular_tv.is_empty() {
        if inputs.trending_loading {
            return poster_skeleton_row("Popular TV shows", inputs.narrow, cx).into_any_element();
        }
        let message = if inputs.has_tmdb_key {
            "No popular TV shows are available right now."
        } else {
            "Add a TMDB API key in Settings to see popular TV shows."
        };
        return empty_remote_section("Popular TV shows", message, cx);
    }
    let see_all = rail_action(
        "home-popular-tv-see-all",
        SEE_ALL_LABEL,
        Some("See all TV shows"),
        Page::TvShows,
        inputs.on_navigate,
    );
    rail(
        &RailInputs {
            id: "home-rail-popular-tv",
            title: "Popular TV shows",
            items: inputs.popular_tv,
            watchlisted: inputs.watchlisted,
            on_open: inputs.on_open,
            on_toggle_watchlist: inputs.on_toggle_watchlist,
            on_play: None,
            variant: RailVariant::Standard,
            new_badges: false,
            narrow: inputs.narrow,
            see_all: Some(&see_all),
        },
        cx,
    )
}
