//! Title details for the selected item. Artwork/episode metadata slots are
//! honest placeholders until the metadata services land (Phase 5); local
//! copies and playback/watchlist actions are wired to real services now.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    StyledImage as _,
};

use super::PlayHandler;
use crate::vistora::components::poster_card::WatchlistHandler;
use crate::vistora::components::states::{empty_state, loading_state};
use crate::vistora::services::episode_service::{
    next_unwatched, season_label, EpisodeView, SeriesEpisodes,
};
use crate::vistora::services::MediaRef;

/// "Report adult content" callback (shell records title+source for
/// admin review and surfaces the outcome via its status line).
pub type ReportHandler = Rc<dyn Fn(MediaRef, &mut gpui_kit::Window, &mut gpui_kit::App)>;

/// Meta entries as small muted-looking chips (year · rating · kind · genres …).
fn meta_row(meta: &[String], cx: &mut App) -> impl IntoElement {
    let mut row = h_flex().gap_2().flex_wrap();
    for item in meta {
        row = row.child(
            div()
                .rounded_full()
                .border_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().secondary.opacity(0.85))
                .px_2()
                .py_0p5()
                .text_xs()
                .text_color(cx.theme().foreground)
                .child(item.clone()),
        );
    }
    row
}

/// Play / watchlist actions shared by the backdrop overlay and the
/// no-backdrop panel.
fn action_row(
    media: &MediaRef,
    in_watchlist: bool,
    on_play: &PlayHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_report: &ReportHandler,
) -> impl IntoElement {
    let can_play = media.play_target.is_some();
    let play_media = media.clone();
    let play = on_play.clone();
    let watch_media = media.clone();
    let watch = on_toggle_watchlist.clone();
    let report_media = media.clone();
    let report = on_report.clone();
    h_flex()
        .gap_2()
        .child(
            Button::new("details-play")
                .primary()
                .icon(IconName::Play)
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
        )
        .child(
            Button::new("details-report")
                .icon(IconName::Flag)
                .label("Report adult content")
                .on_click(move |_, window, cx| report(report_media.clone(), window, cx)),
        )
}

/// Title + meta + overview + cast + actions block, used both overlaid on the
/// backdrop and inside the no-backdrop panel.
#[allow(clippy::too_many_arguments)]
fn info_block(
    media: &MediaRef,
    meta: &[String],
    in_watchlist: bool,
    on_play: &PlayHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_report: &ReportHandler,
    big_title: bool,
    cx: &mut App,
) -> impl IntoElement {
    // No text_4xl in this GPUI build (sizes stop at text_3xl), so the hero
    // title uses an explicit rem size instead.
    let title = div()
        .font_bold()
        .text_color(cx.theme().foreground)
        .child(media.title.clone());
    let title = if big_title {
        title.text_size(gpui_kit::rems(2.5))
    } else {
        title.text_3xl()
    };
    let mut block = v_flex().gap_3().child(title).child(meta_row(meta, cx));
    if !media.overview.is_empty() {
        block = block.child(
            div()
                .text_sm()
                .line_clamp(3)
                .text_color(cx.theme().muted_foreground)
                .child(media.overview.clone()),
        );
    }
    if !media.cast.is_empty() {
        block = block.child(
            h_flex()
                .gap_1()
                .flex_wrap()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Cast:"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(media.cast.join(", ")),
                ),
        );
    }
    block.child(action_row(
        media,
        in_watchlist,
        on_play,
        on_toggle_watchlist,
        on_report,
    ))
}

/// Backdrop hero (Netflix-style: artwork fills the frame, text/actions sit in
/// a bottom scrim) with a poster-panel fallback when there is no backdrop.
#[allow(clippy::too_many_arguments)]
fn render_hero(
    media: &MediaRef,
    meta: &[String],
    in_watchlist: bool,
    on_play: &PlayHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_report: &ReportHandler,
    cx: &mut App,
) -> impl IntoElement {
    if let Some(path) = &media.backdrop_path {
        let scrim = cx.theme().background;
        return div()
            .relative()
            .h_96()
            .rounded_lg()
            .border_1()
            .border_color(cx.theme().border)
            .overflow_hidden()
            .child(
                gpui_kit::img(path.clone())
                    .absolute()
                    .inset_0()
                    .w_full()
                    .h_full()
                    .object_fit(gpui_kit::ObjectFit::Cover),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .bg(gpui_kit::linear_gradient(
                        180.,
                        gpui_kit::linear_color_stop(scrim.opacity(0.), 0.),
                        gpui_kit::linear_color_stop(scrim.opacity(0.92), 1.),
                    ))
                    .child(div().p_6().max_w(gpui_kit::rems(44.)).child(info_block(
                        media,
                        meta,
                        in_watchlist,
                        on_play,
                        on_toggle_watchlist,
                        on_report,
                        true,
                        cx,
                    ))),
            )
            .into_any_element();
    }

    // No backdrop: poster thumbnail (when we have one) left of the title
    // block inside the secondary panel.
    let mut panel = h_flex().gap_4().items_start();
    if let Some(poster) = &media.poster_path {
        panel = panel.child(
            div()
                .w_40()
                .h_64()
                .flex_shrink_0()
                .rounded_lg()
                .border_1()
                .border_color(cx.theme().border)
                .overflow_hidden()
                .child(
                    gpui_kit::img(poster.clone())
                        .w_full()
                        .h_full()
                        .object_fit(gpui_kit::ObjectFit::Cover),
                ),
        );
    }
    panel = panel.child(div().flex_1().min_w_0().child(info_block(
        media,
        meta,
        in_watchlist,
        on_play,
        on_toggle_watchlist,
        on_report,
        false,
        cx,
    )));
    div()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .p_6()
        .child(panel)
        .into_any_element()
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
    on_report: ReportHandler,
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

    page = page.child(render_hero(
        media,
        &meta,
        in_watchlist,
        &on_play,
        &on_toggle_watchlist,
        &on_report,
        cx,
    ));

    if media.play_target.is_none() {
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
            .child("Episode lists, watched status and next episode come from your play history and TVMaze."),
    );
    page
}

/// The playable ref for one episode of `media`'s series.
///
/// The title stays the clean series title and `episode_label` becomes
/// the episode's own `SxxExx`: that pair is what history recording,
/// watched marking and per-episode resume all key on (the CLI records
/// episodes under the clean series title with numeric season/episode),
/// so a GUI episode watch must produce exactly it. Suffixing the title
/// with `SxxExx` or inheriting a stale series label would miss every
/// such lookup. Only `play_target` carries the `sxxexx` token, which is how
/// the backend picks the right file for the episode.
fn episode_media_ref(media: &MediaRef, season: u32, episode: u32) -> MediaRef {
    let mut ep_media = media.clone();
    ep_media.episode_label = Some(format!("S{season:02}E{episode:02}"));
    ep_media.play_target = Some(format!("{} s{season:02}e{episode:02}", media.title));
    ep_media
}

/// One episode row: number, title, watched marker, and per-episode Play
/// (same SxxExx target token as "Play next episode") when the series has
/// a confirmed playable source.
fn render_episode_row(
    media: &MediaRef,
    episode: &EpisodeView,
    on_play: &PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let title = episode
        .title
        .clone()
        .unwrap_or_else(|| format!("S{:02}E{:02}", episode.season, episode.episode));
    let watched = episode.watched;
    let mut row = h_flex()
        .gap_3()
        .rounded_lg()
        .px_3()
        .py_2()
        .hover(|this| this.bg(cx.theme().secondary))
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
    if watched {
        row = row.child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Watched"),
        );
    }
    if media.play_target.is_some() {
        let ep_media = episode_media_ref(media, episode.season, episode.episode);
        let play = on_play.clone();
        row = row.child(
            Button::new(format!(
                "episode-play-{}-{}",
                episode.season, episode.episode
            ))
            .ghost()
            .small()
            .icon(IconName::Play)
            .label("Play")
            .on_click(move |_, window, cx| play(ep_media.clone(), window, cx)),
        );
    }
    row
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
        let mut next_row = h_flex().gap_3().child(
            div()
                .flex_1()
                .min_w_0()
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
        if media.play_target.is_some() {
            let next_media = episode_media_ref(media, next.season, next.episode);
            let play = on_play.clone();
            next_row = next_row.child(
                Button::new("details-next-episode")
                    .primary()
                    .small()
                    .icon(IconName::Play)
                    .label("Play next episode")
                    .on_click(move |_, window, cx| play(next_media.clone(), window, cx)),
            );
        }
        section = section.child(next_row);
    }
    for season in &series.seasons {
        section = section.child(
            div()
                .pt_2()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(season_label(season.season)),
        );
        for episode in &season.episodes {
            section = section.child(render_episode_row(media, episode, on_play, cx));
        }
    }
    section
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vistora::services::{ExternalIds, MediaKind};

    fn series_ref() -> MediaRef {
        MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            year: Some(2017),
            kind_label: "series".to_string(),
            source_label: "Catalog".to_string(),
            quality: None,
            seeds: 0,
            // Deliberately stale: a per-episode ref must not inherit it.
            episode_label: Some("S03E09".to_string()),
            play_target: Some("Dark".to_string()),
            poster_path: None,
            backdrop_path: None,
            overview: String::new(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            kind: MediaKind::Series,
            external_ids: ExternalIds {
                tmdb: Some("1".to_string()),
                ..Default::default()
            },
        }
    }

    #[test]
    fn episode_row_media_keeps_clean_title_and_own_label() {
        let media = series_ref();
        let ep = episode_media_ref(&media, 1, 2);

        // Clean series title (no "Dark S01E02" suffix), so history
        // recording and resume lookup match the CLI's clean-title
        // episode entries.
        assert_eq!(ep.title, "Dark");
        // The episode's OWN label, replacing any stale series label.
        assert_eq!(ep.episode_label.as_deref(), Some("S01E02"));
        // The backend target token is unchanged.
        assert_eq!(ep.play_target.as_deref(), Some("Dark s01e02"));
    }
}
