//! Home dashboard. Every section is fed by a real source — watch history
//! (hero + continue watching) and the local library (recently added).
//! Trending/popular rows arrive only with a real catalog API (Phase 3);
//! until then they are omitted rather than faked.

use gpui_kit::base::v_flex;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _};

use super::PlayHandler;
use crate::vistora::components::poster_card::{media_from_title, OpenHandler, WatchlistHandler};
use crate::vistora::components::poster_row::poster_row;
use crate::vistora::components::states::empty_state;
use crate::vistora::services::history_service::{format_position, HistoryItem};
use crate::vistora::services::MediaRef;

/// Cinematic hero for the most recently played title.
fn render_hero(latest: &HistoryItem, on_play: &PlayHandler, cx: &mut App) -> impl IntoElement {
    let hero_media = media_from_title(&latest.title, "History");
    let play = on_play.clone();
    let mut eyebrow = "Continue watching".to_string();
    if let Some(episode) = &latest.episode_label {
        eyebrow = format!("Continue watching · {episode}");
    }
    div()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .p_6()
        .child(
            v_flex()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().primary)
                        .child(eyebrow),
                )
                .child(
                    div()
                        .text_3xl()
                        .font_bold()
                        .text_color(cx.theme().foreground)
                        .child(latest.title.clone()),
                )
                .when(latest.position_secs.is_some(), |this| {
                    this.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "Resume at {}",
                                format_position(latest.position_secs)
                            )),
                    )
                })
                .child(
                    div().pt_2().child(
                        Button::new("hero-play")
                            .primary()
                            .label("Play")
                            .on_click(move |_, window, cx| play(hero_media.clone(), window, cx)),
                    ),
                ),
        )
}

/// Render Home.
// Page renders take their DTO slices + handlers directly; bundling them
// into a params struct would not add safety at this call-site count.
#[allow(clippy::too_many_arguments)]
pub fn render(
    history: &[HistoryItem],
    library: &[MediaRef],
    trending_movies: &[MediaRef],
    trending_tv: &[MediaRef],
    popular_movies: &[MediaRef],
    popular_tv: &[MediaRef],
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_play: PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_6().p_6();

    if let Some(latest) = history.first() {
        page = page.child(render_hero(latest, &on_play, cx));
    }

    if history.is_empty() {
        page = page.child(empty_state(
            "Nothing played yet",
            "Play a title from search or the terminal (`playr \"…\"`) and it will show up here with its resume position.",
            cx,
        ));
    } else {
        let continue_items: Vec<MediaRef> = history
            .iter()
            .map(|item| {
                let mut media = media_from_title(&item.title, "History");
                media.episode_label.clone_from(&item.episode_label);
                if item.position_secs.is_some() {
                    media.quality = None;
                }
                media
            })
            .collect();
        page = page.child(poster_row(
            "Continue watching",
            &continue_items,
            watchlisted,
            on_open.clone(),
            on_toggle_watchlist.clone(),
            cx,
        ));
    }

    if !trending_movies.is_empty() {
        page = page.child(poster_row(
            "Trending movies",
            trending_movies,
            watchlisted,
            on_open.clone(),
            on_toggle_watchlist.clone(),
            cx,
        ));
    }
    if !trending_tv.is_empty() {
        page = page.child(poster_row(
            "Trending TV series",
            trending_tv,
            watchlisted,
            on_open.clone(),
            on_toggle_watchlist.clone(),
            cx,
        ));
    }
    if !popular_movies.is_empty() {
        page = page.child(poster_row(
            "Popular movies",
            popular_movies,
            watchlisted,
            on_open.clone(),
            on_toggle_watchlist.clone(),
            cx,
        ));
    }
    if !popular_tv.is_empty() {
        page = page.child(poster_row(
            "Popular TV series",
            popular_tv,
            watchlisted,
            on_open.clone(),
            on_toggle_watchlist.clone(),
            cx,
        ));
    }
    if trending_movies.is_empty() && trending_tv.is_empty() {
        page = page.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Tip: add your TMDB API key in Settings to enable trending rows. Metadata by TMDB; this product uses the TMDB API but is not endorsed by TMDB."),
        );
    }

    if library.is_empty() {
        page = page.child(empty_state(
            "No local movies found",
            "Add folders under Local Library (or set PLAYR_LIBRARY) and your films will appear here.",
            cx,
        ));
    } else {
        let recent: Vec<MediaRef> = library.iter().take(16).cloned().collect();
        page = page.child(poster_row(
            "Recently added",
            &recent,
            watchlisted,
            on_open,
            on_toggle_watchlist,
            cx,
        ));
    }

    page
}
