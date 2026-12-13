//! Home dashboard. Every section is fed by a real source — watch history
//! (hero + continue watching) and the local library (recently added).
//! Trending/popular rows arrive only with a real catalog API (Phase 3);
//! until then they are omitted rather than faked.

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{div, rems, App, IntoElement, ParentElement as _, Styled as _};

use super::PlayHandler;
use crate::vistora::components::poster_card::{media_from_title, OpenHandler, WatchlistHandler};
use crate::vistora::components::poster_row::poster_row;
use crate::vistora::components::states::empty_state;
use crate::vistora::services::history_service::{format_position, HistoryItem};
use crate::vistora::services::library_service;
use crate::vistora::services::MediaRef;

/// Monogram poster tile anchoring the hero (history media carries no
/// artwork; same fallback as the poster card, sized up).
fn render_hero_tile(latest: &HistoryItem, cx: &mut App) -> impl IntoElement {
    let initial = latest
        .title
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('•')
        .to_uppercase()
        .to_string();
    div()
        .w_40()
        .h_56()
        .flex_shrink_0()
        .rounded_lg()
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(
            div()
                .text_size(rems(3.))
                .font_bold()
                .text_color(cx.theme().primary)
                .child(initial),
        )
}

/// Cinematic hero for the most recently played title: a tall panel with a
/// monogram poster tile (history media carries no artwork) beside the
/// title block, resume chip, and Play / Details actions.
fn render_hero(
    latest: &HistoryItem,
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut hero_media = media_from_title(&latest.title, "History");
    hero_media.episode_label.clone_from(&latest.episode_label);
    if latest.kind_label == "episode" {
        hero_media.kind_label = "series".to_string();
    }
    let play_media = hero_media.clone();
    let play = on_play.clone();
    let open_media = hero_media.clone();
    let open = on_open.clone();
    let mut eyebrow = "Continue watching".to_string();
    if let Some(episode) = &latest.episode_label {
        eyebrow = format!("Continue watching · {episode}");
    }
    div()
        .min_h_72()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .overflow_hidden()
        .p_8()
        .child(
            h_flex()
                .gap_8()
                .items_center()
                .child(render_hero_tile(latest, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .justify_center()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().primary)
                                .child(eyebrow),
                        )
                        .child(
                            div()
                                // Display size: this GPUI build stops at
                                // text_3xl, so 4xl (2.25rem) via text_size.
                                .text_size(rems(2.25))
                                .font_bold()
                                .line_clamp(2)
                                .overflow_hidden()
                                .text_color(cx.theme().foreground)
                                .child(latest.title.clone()),
                        )
                        .when(latest.position_secs.is_some(), |this| {
                            this.child(
                                h_flex().child(
                                    div()
                                        .rounded_full()
                                        .bg(cx.theme().background)
                                        .border_1()
                                        .border_color(cx.theme().border)
                                        .px_3()
                                        .py_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!(
                                                    "Resume at {}",
                                                    format_position(latest.position_secs)
                                                )),
                                        ),
                                ),
                            )
                        })
                        .child(
                            div().pt_2().child(
                                h_flex()
                                    .gap_3()
                                    .child(
                                        Button::new("hero-play").primary().label("Play").on_click(
                                            move |_, window, cx| {
                                                play(play_media.clone(), window, cx);
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new("hero-details")
                                            .outline()
                                            .label("Details")
                                            .on_click(move |_, window, cx| {
                                                open(open_media.clone(), window, cx);
                                            }),
                                    ),
                            ),
                        ),
                ),
        )
}

/// The 16 most recently added local titles for Home's row, by file
/// mtime captured during the background library scan. The shared
/// `library` slice keeps its path-sorted order for Explore/Library.
fn recently_added_take(library: &[MediaRef]) -> Vec<MediaRef> {
    library_service::recently_added(library)
        .into_iter()
        .take(16)
        .cloned()
        .collect()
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
        page = page.child(render_hero(latest, &on_play, &on_open, cx));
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
                if item.kind_label == "episode" {
                    media.kind_label = "series".to_string();
                }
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
        let recent = recently_added_take(library);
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
