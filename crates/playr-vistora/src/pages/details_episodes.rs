use std::collections::HashMap;
use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, TestSupportExt as _, div, rems,
};

use crate::components::controls::{panel, primary_button};
use crate::components::poster_card::{PlayHandler, episode_resume_label};
use crate::components::states::loading_state;
use crate::services::MediaRef;
use crate::services::episode_label::episode_code;
use crate::services::episode_service::{
    EpisodeView, SeasonProgress, SeriesEpisodes, episode_media_ref, next_unwatched, season_label,
    season_progress,
};
use crate::services::{library_service, metadata_resolution};
use crate::state::details_state::EpisodeRenderData;
use crate::theme::FONT_DISPLAY;

pub(crate) fn season_header_text(progress: &SeasonProgress) -> String {
    format!(
        "{} — {}/{} watched",
        season_label(progress.season),
        progress.watched,
        progress.total
    )
}

fn episode_play_media(
    local_episodes: Option<&library_service::LocalEpisodeMap>,
    media: &MediaRef,
    season: u32,
    episode: u32,
) -> MediaRef {
    if let Some(local) = local_episodes.and_then(|episodes| episodes.get(&(season, episode))) {
        return local.clone();
    }
    metadata_resolution::resolve_metadata_episode(media, season, episode)
        .unwrap_or_else(|| episode_media_ref(media, season, episode))
}

fn series_play_enabled(media: &MediaRef) -> bool {
    media.play_target.is_some() || metadata_resolution::metadata_title_resolvable(media)
}

fn episode_play_button(
    local_episodes: Option<&library_service::LocalEpisodeMap>,
    media: &MediaRef,
    episode: &EpisodeView,
    on_play: &PlayHandler,
) -> Option<Button> {
    if !series_play_enabled(media) {
        return None;
    }
    let ep_media = episode_play_media(local_episodes, media, episode.season, episode.episode);
    let play = on_play.clone();
    Some(
        Button::new(format!(
            "episode-play-{}-{}",
            episode.season, episode.episode
        ))
        .ghost()
        .small()
        .icon(IconName::Play)
        .label("Play")
        .on_click(move |_, window, cx| play(ep_media.clone(), window, cx)),
    )
}

pub(crate) fn episode_thumbnail_path(
    episode: &EpisodeView,
    thumbnails: &HashMap<(u32, u32), PathBuf>,
) -> Option<PathBuf> {
    thumbnails.get(&(episode.season, episode.episode)).cloned()
}

const fn tile_dims_rems(compact: bool) -> (f32, f32) {
    if compact { (4.0, 2.25) } else { (5.0, 2.8125) }
}

fn episode_tile(
    media: &MediaRef,
    episode: &EpisodeView,
    thumbnails: &HashMap<(u32, u32), PathBuf>,
    compact: bool,
    cx: &mut App,
) -> AnyElement {
    let (width_rems, height_rems) = tile_dims_rems(compact);
    episode_thumbnail_path(episode, thumbnails).map_or_else(
        || {
            let initial = media
                .title
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('•')
                .to_uppercase()
                .to_string();
            div()
                .w(rems(width_rems))
                .h(rems(height_rems))
                .flex_shrink_0()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .bg(gpui_kit::linear_gradient(
                    180.,
                    gpui_kit::linear_color_stop(cx.theme().sidebar, 0.),
                    gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                ))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .text_size(rems(if compact { 1.0 } else { 1.25 }))
                        .font_bold()
                        .text_color(cx.theme().foreground.alpha(0.35))
                        .child(initial),
                )
                .into_any_element()
        },
        |thumb_path| {
            div()
                .w(rems(width_rems))
                .h(rems(height_rems))
                .flex_shrink_0()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(
                    gpui_kit::img(thumb_path)
                        .w_full()
                        .h_full()
                        .object_fit(gpui_kit::ObjectFit::Cover),
                )
                .into_any_element()
        },
    )
}

struct EpisodeRowContext<'a> {
    media: &'a MediaRef,
    episode_data: &'a EpisodeRenderData<'a>,
    local_episodes: Option<&'a library_service::LocalEpisodeMap>,
    on_play: &'a PlayHandler,
    narrow: bool,
}

fn render_episode_row(
    context: &EpisodeRowContext<'_>,
    episode: &EpisodeView,
    cx: &mut App,
) -> impl IntoElement {
    let media = context.media;
    let code = episode_code(episode.season, episode.episode);
    let title = episode.title.clone().unwrap_or_else(|| code.clone());
    let watched = episode.watched;
    let mut row = h_flex()
        .id(format!(
            "details-episode-{}-{}",
            episode.season, episode.episode
        ))
        .role(Role::Label)
        .aria_label(format!("{code} {title}"))
        .test_support()
        .w_full()
        .min_w_0()
        .gap_3()
        .items_center()
        .rounded_lg()
        .px_3()
        .py_2()
        .hover(|this| this.bg(cx.theme().secondary));
    row = row.child(episode_tile(
        media,
        episode,
        context.episode_data.thumbnails,
        context.narrow,
        cx,
    ));
    row = row
        .child(
            div()
                .w_8()
                .flex_shrink_0()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(episode.episode.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(if watched {
                    cx.theme().muted_foreground
                } else {
                    cx.theme().foreground
                })
                .child(title.clone()),
        );
    let resume_label = episode_resume_label(super::details::resume_position(
        context.episode_data.resume_positions,
        Some(&code),
    ));
    if !resume_label.is_empty() {
        row = row.child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(resume_label),
        );
    }
    if watched {
        row = row.child(
            div()
                .flex_shrink_0()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child("Watched"),
        );
    }
    if let Some(button) =
        episode_play_button(context.local_episodes, media, episode, context.on_play)
    {
        row = row.child(button);
    }
    row
}

pub(crate) fn next_up_label(season: u32, episode: u32, title: Option<&str>) -> String {
    let code = episode_code(season, episode);
    title.filter(|title| !title.trim().is_empty()).map_or_else(
        || format!("Next up: {code}"),
        |title| format!("Next up: {code} — {title}"),
    )
}

pub(crate) struct EpisodesInputs<'a> {
    pub(crate) media: &'a MediaRef,
    pub(crate) episodes: Option<&'a SeriesEpisodes>,
    pub(crate) loading: bool,
    pub(crate) error: Option<&'a str>,
    pub(crate) episode_data: &'a EpisodeRenderData<'a>,
    pub(crate) local_library: &'a [MediaRef],
    pub(crate) on_play: &'a PlayHandler,
    pub(crate) narrow: bool,
}

fn section_heading(label: &str, cx: &mut App) -> impl IntoElement {
    div()
        .font_family(FONT_DISPLAY)
        .text_size(rems(1.25))
        .font_bold()
        .text_color(cx.theme().foreground)
        .child(label.to_string())
}

fn episodes_notice(text: &str, cx: &mut App) -> impl IntoElement {
    div()
        .id("details-episodes-empty")
        .role(Role::Status)
        .aria_label(text.to_string())
        .test_support()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_string())
}

fn next_up_row(
    local_episodes: Option<&library_service::LocalEpisodeMap>,
    media: &MediaRef,
    series: &SeriesEpisodes,
    on_play: &PlayHandler,
    cx: &mut App,
) -> Option<AnyElement> {
    let next = next_unwatched(series)?;
    let mut next_row = h_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .flex_wrap()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child(next_up_label(
                    next.season,
                    next.episode,
                    next.title.as_deref(),
                )),
        );
    if series_play_enabled(media) {
        let next_media = episode_play_media(local_episodes, media, next.season, next.episode);
        let play = on_play.clone();
        next_row = next_row.child(
            primary_button("details-next-episode", cx)
                .small()
                .icon(IconName::Play)
                .label("Play next episode")
                .on_click(move |_, window, cx| play(next_media.clone(), window, cx)),
        );
    }
    Some(next_row.into_any_element())
}

fn seasons_list(
    series: &SeriesEpisodes,
    context: &EpisodeRowContext<'_>,
    cx: &mut App,
) -> AnyElement {
    let mut list = v_flex().w_full().min_w_0().gap_1();
    for season in &series.seasons {
        list = list.child(
            div()
                .pt_2()
                .font_family(FONT_DISPLAY)
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(season_header_text(&season_progress(season))),
        );
        for episode in &season.episodes {
            list = list.child(render_episode_row(context, episode, cx));
        }
    }
    list.into_any_element()
}

pub(crate) fn render_episodes(inputs: &EpisodesInputs<'_>, cx: &mut App) -> impl IntoElement {
    let EpisodesInputs {
        media,
        episodes,
        loading,
        error,
        episode_data,
        local_library,
        on_play,
        narrow,
    } = inputs;
    let media = *media;
    let episodes = *episodes;
    let loading = *loading;
    let error = *error;
    let local_episodes = library_service::local_series_episode_map(local_library, media);
    let local_episodes = local_episodes.as_ref();
    let on_play = *on_play;
    let narrow = *narrow;
    let mut section = panel(cx)
        .w_full()
        .min_w_0()
        .gap_3()
        .child(section_heading("Episodes", cx));
    if loading {
        return section.child(loading_state("episodes", cx));
    }
    if let Some(message) = error {
        let text = if message.starts_with("No TVMaze match") {
            "No additional episode metadata available.".to_string()
        } else {
            format!("Episode metadata unavailable: {message}")
        };
        return section.child(episodes_notice(&text, cx));
    }
    let Some(series) = episodes else {
        return section.child(episodes_notice(
            "No additional episode metadata available.",
            cx,
        ));
    };
    if series.seasons.is_empty() {
        return section.child(episodes_notice(
            "No additional episode metadata available.",
            cx,
        ));
    }
    if let Some(row) = next_up_row(local_episodes, media, series, on_play, cx) {
        section = section.child(row);
    }
    let context = EpisodeRowContext {
        media,
        episode_data,
        local_episodes,
        on_play,
        narrow,
    };
    section.child(seasons_list(series, &context, cx))
}

#[cfg(test)]
mod tests {
    use crate::services::episode_service::episode_media_ref;
    use crate::services::{MediaKind, MediaRef, library_service};

    #[test]
    fn episode_play_media_prefers_local_library_episode_files_and_falls_back() {
        let local = |episode: u32| MediaRef {
            id: format!("/lib/Signal.Lost.S01E{episode:02}.mp4"),
            title: "Signal Lost".to_string(),
            kind: MediaKind::Episode,
            source_label: "Local Library".to_string(),
            episode_label: Some(format!("S01E{episode:02}")),
            play_target: Some(format!("/lib/Signal.Lost.S01E{episode:02}.mp4")),
            ..MediaRef::default()
        };
        let library = vec![local(1), local(2)];
        let current = &library[0];
        let local_episodes = library_service::local_series_episode_map(&library, current);
        let local_episodes = local_episodes.as_ref();
        let next = super::episode_play_media(local_episodes, current, 1, 2);
        assert_eq!(
            next.play_target.as_deref(),
            Some("/lib/Signal.Lost.S01E02.mp4"),
            "a listed local episode keeps its local file path"
        );
        assert_eq!(next.episode_label.as_deref(), Some("S01E02"));
        let missing = super::episode_play_media(local_episodes, current, 1, 3);
        assert_eq!(missing.episode_label.as_deref(), Some("S01E03"));
        assert_eq!(
            missing.play_target.as_deref(),
            Some("Signal Lost s01e03"),
            "episodes missing from the local library fall back to a metadata query"
        );
    }

    #[test]
    fn episode_media_ref_preserves_magnet_target_and_updates_label() {
        let magnet = "magnet:?xt=urn:btih:abc";
        let media = MediaRef {
            title: "The O.C.".to_string(),
            kind: MediaKind::Season,
            episode_label: Some("S01".to_string()),
            play_target: Some(magnet.to_string()),
            available: true,
            ..MediaRef::default()
        };
        let episode = episode_media_ref(&media, 1, 2);
        assert_eq!(episode.title, "The O.C.");
        assert_eq!(episode.episode_label.as_deref(), Some("S01E02"));
        assert_eq!(episode.play_target.as_deref(), Some(magnet));
    }

    #[test]
    fn episode_media_ref_target_queries_clean_title_and_coordinates_for_non_magnet_parent() {
        let media = MediaRef {
            title: "The O.C.".to_string(),
            kind: MediaKind::Season,
            episode_label: Some("S01".to_string()),
            play_target: None,
            available: true,
            ..MediaRef::default()
        };
        let episode = episode_media_ref(&media, 1, 2);
        assert_eq!(episode.title, "The O.C.");
        assert_eq!(episode.episode_label.as_deref(), Some("S01E02"));
        let target = episode
            .play_target
            .as_deref()
            .expect("non-magnet episode ref carries a title target");
        assert_eq!(target, "The O.C. s01e02");
        let (query, season, episode_number) = playr::backend::release::query_episode(target);
        assert_eq!(query, "The O.C.", "punctuation survives the serve query");
        assert_eq!((season, episode_number), (Some(1), Some(2)));
    }
}
