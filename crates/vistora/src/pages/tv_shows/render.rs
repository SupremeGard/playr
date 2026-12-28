use gpui_kit::base::StyledExt as _;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use super::inputs::{TvCardHandlers, TvShowsRenderInputs};
use super::local::{group_local_tv, local_library_section};
use super::rails::{RemoteSectionInputs, recent_episodes_rail, remote_section};
use crate::components::states::LoadState;
use crate::theme::{FONT_DISPLAY, is_narrow, page_padding_rems};

fn page_header(series_count: usize, episode_count: usize, cx: &mut App) -> AnyElement {
    let subtitle = if series_count > 0 || episode_count > 0 {
        let episode_noun = if episode_count == 1 {
            "episode"
        } else {
            "episodes"
        };
        format!("{series_count} series, {episode_count} {episode_noun} in your library.")
    } else {
        "Series in your library and trending shows from TMDB.".to_string()
    };
    v_flex()
        .gap(rems(0.375))
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child("BROWSE"),
        )
        .child(
            div()
                .id("tv-shows-heading")
                .role(Role::Heading)
                .aria_label("TV shows")
                .test_support()
                .font_family(FONT_DISPLAY)
                .text_size(rems(2.5))
                .font_bold()
                .line_height(gpui_kit::relative(1.05))
                .text_color(cx.theme().foreground)
                .child("TV shows"),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(subtitle),
        )
        .into_any_element()
}

pub(crate) fn render(inputs: &TvShowsRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let padding_rems = page_padding_rems(inputs.viewport_width);
    let narrow = is_narrow(inputs.viewport_width);
    let (series, episodes) = group_local_tv(inputs.library, inputs.watched_episodes);
    let grouped_episodes: usize = series.iter().map(|group| group.episode_count).sum();
    let episode_count = grouped_episodes + episodes.len();
    let handlers = TvCardHandlers {
        columns: inputs.columns,
        watchlisted: inputs.watchlisted,
        on_open: &inputs.on_open,
        on_toggle_watchlist: &inputs.on_toggle_watchlist,
        on_play: &inputs.on_play,
    };
    let mut page = v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(2.25))
        .px(rems(padding_rems))
        .pt(rems(2.0))
        .pb(rems(if narrow { 2.5 } else { 4.0 }))
        .child(page_header(series.len(), episode_count, cx))
        .child(local_library_section(inputs, &series, &episodes, cx));
    page = page
        .child(remote_section(
            &RemoteSectionInputs {
                slug: "trending-tv",
                rail_id: "tv-shows-rail-trending",
                title: "Trending TV",
                items: inputs.trending_tv,
                loading: inputs.trending_loading,
                has_tmdb_key: inputs.has_tmdb_key,
                empty_note: "No trending TV shows are available right now.",
                key_note: "Add a TMDB API key in Settings to see trending and popular TV shows.",
                narrow,
                watchlisted: inputs.watchlisted,
                on_open: &inputs.on_open,
                on_toggle_watchlist: &inputs.on_toggle_watchlist,
            },
            cx,
        ))
        .child(remote_section(
            &RemoteSectionInputs {
                slug: "popular-tv-shows",
                rail_id: "tv-shows-rail-popular",
                title: "Popular TV shows",
                items: inputs.popular_tv,
                loading: inputs.trending_loading,
                has_tmdb_key: inputs.has_tmdb_key,
                empty_note: "No popular TV shows are available right now.",
                key_note: "Add a TMDB API key in Settings to see trending and popular TV shows.",
                narrow,
                watchlisted: inputs.watchlisted,
                on_open: &inputs.on_open,
                on_toggle_watchlist: &inputs.on_toggle_watchlist,
            },
            cx,
        ));
    if let Some(rail) = recent_episodes_rail(
        inputs.library,
        inputs.library_state == &LoadState::Loading,
        narrow,
        &handlers,
        cx,
    ) {
        page = page.child(rail);
    }
    page
}
