//! Title details for the selected item. Artwork/episode metadata slots are
//! honest placeholders until the metadata services land (Phase 5); local
//! copies and playback/watchlist actions are wired to real services now.

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _, StyledImage as _};

use super::PlayHandler;
use crate::vistora::components::poster_card::WatchlistHandler;
use crate::vistora::components::states::{empty_state, loading_state};
use crate::vistora::services::episode_service::{next_unwatched, season_label, SeriesEpisodes};
use crate::vistora::services::MediaRef;

/// Backdrop + title block + synopsis for the selected title.
fn render_hero(media: &MediaRef, meta: &[String], cx: &mut App) -> impl IntoElement {
    let mut hero = v_flex().gap_2();
    if let Some(path) = &media.backdrop_path {
        hero = hero.child(
            div()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(
                    gpui_kit::img(path.clone())
                        .w_full()
                        .h_64()
                        .object_fit(gpui_kit::ObjectFit::Cover),
                ),
        );
    }
    hero = hero.child(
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
                            .text_3xl()
                            .font_bold()
                            .text_color(cx.theme().foreground)
                            .child(media.title.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(meta.join(" · ")),
                    ),
            ),
    );
    if !media.overview.is_empty() {
        hero = hero.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(media.overview.clone()),
        );
    }
    if !media.cast.is_empty() {
        hero = hero.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!("Cast: {}", media.cast.join(", "))),
        );
    }
    hero
}

/// Render details for `media` (`None` → empty state).
// DTO + handler params are passed directly (see home.rs rationale).
#[allow(clippy::too_many_arguments)]
pub fn render(
    media: Option<&MediaRef>,
    in_watchlist: bool,
    local_copy: Option<&str>,
    episodes: Option<&SeriesEpisodes>,
    episodes_loading: bool,
    episodes_error: Option<&str>,
    on_play: PlayHandler,
    on_toggle_watchlist: WatchlistHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_4().p_6();
    let Some(media) = media else {
        return page.child(empty_state(
            "No title selected",
            "Open a movie or series from Home, Explore or Search to see its details here.",
            cx,
        ));
    };

    let mut meta = vec![media.source_label.clone()];
    if let Some(year) = media.year {
        meta.push(year.to_string());
    }
    meta.push(media.kind_label.clone());
    if let Some(episode) = &media.episode_label {
        meta.push(episode.clone());
    }
    if let Some(quality) = media.quality {
        meta.push(format!("{quality}p"));
    }
    if media.seeds > 0 {
        meta.push(format!("{} seeds", media.seeds));
    }
    if let Some(rating) = media.rating {
        meta.push(format!("{rating:.1}/10"));
    }
    if !media.genres.is_empty() {
        meta.push(media.genres.join(", "));
    }

    page = page.child(render_hero(media, &meta, cx));

    let can_play = media.play_target.is_some();
    let play_media = media.clone();
    let play = on_play.clone();
    let watch_media = media.clone();
    let watch = on_toggle_watchlist.clone();
    page = page.child(
        h_flex()
            .gap_2()
            .child(
                Button::new("details-play")
                    .primary()
                    .label("Play")
                    .disabled(!can_play)
                    .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
            )
            .child(
                Button::new("details-watchlist")
                    .label(if in_watchlist {
                        "Remove from watchlist"
                    } else {
                        "Add to watchlist"
                    })
                    .on_click(move |_, window, cx| watch(watch_media.clone(), window, cx)),
            ),
    );
    if !can_play {
        page = page.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("No playable source confirmed for this entry yet. Metadata hits become playable only after the backend resolves them."),
        );
    }
    if let Some(path) = local_copy {
        page = page.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!("Local copy: {path}")),
        );
    }
    if media.kind_label == "series" {
        page = page.child(render_episodes(
            media,
            episodes,
            episodes_loading,
            episodes_error,
            &on_play,
            cx,
        ));
    }
    page = page.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("Cast and artwork arrive with the metadata services (Phase 5). Episode lists, watched status and next episode come from your play history and TVMaze."),
    );
    page
}

/// Seasons/episodes section for series details.
fn render_episodes(
    media: &MediaRef,
    episodes: Option<&SeriesEpisodes>,
    loading: bool,
    error: Option<&str>,
    on_play: &PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut section = v_flex().gap_3();
    section = section.child(
        div()
            .text_lg()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Episodes"),
    );
    if loading {
        return section.child(loading_state("episodes", cx));
    }
    if let Some(message) = error {
        let text = if message.starts_with("No TVMaze match") {
            "No episode metadata found for this series on TVMaze.".to_string()
        } else {
            format!("Episode metadata unavailable: {message}")
        };
        return section.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(text),
        );
    }
    let Some(series) = episodes else {
        return section;
    };
    if series.seasons.is_empty() {
        return section.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No episodes listed for this series yet."),
        );
    }
    if let Some(next) = next_unwatched(series) {
        let next_title = next
            .title
            .clone()
            .unwrap_or_else(|| format!("S{:02}E{:02}", next.season, next.episode));
        section = section.child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child(format!(
                    "Next up: S{:02}E{:02} — {next_title}",
                    next.season, next.episode
                )),
        );
        // Playable only when the series itself has a confirmed source;
        // the SxxExx token in the target lets the backend pick the episode.
        let mut next_media = media.clone();
        if media.play_target.is_some() {
            next_media.play_target = Some(format!(
                "{} s{:02}e{:02}",
                media.title, next.season, next.episode
            ));
            next_media.title = format!("{} S{:02}E{:02}", media.title, next.season, next.episode);
            let play = on_play.clone();
            section = section.child(
                Button::new("details-next-episode")
                    .primary()
                    .small()
                    .label("Play next episode")
                    .on_click(move |_, window, cx| play(next_media.clone(), window, cx)),
            );
        }
    }
    for season in &series.seasons {
        section = section.child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(season_label(season.season)),
        );
        for episode in &season.episodes {
            let title = episode
                .title
                .clone()
                .unwrap_or_else(|| format!("S{:02}E{:02}", episode.season, episode.episode));
            let mut line = format!("S{:02}E{:02} {title}", episode.season, episode.episode);
            if episode.watched {
                line.push_str(" · Watched");
            }
            section = section.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(line),
            );
        }
    }
    section
}
