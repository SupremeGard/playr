use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, ThemeStyled as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _,
    Task, TestSupportExt as _, Window, div, relative, rems,
};

use super::super::components::controls::chip;
use super::super::components::poster_card::{artwork_layer, format_runtime_secs};
use super::super::components::states::{empty_state, error_state, loading_state};
use super::super::services::episode_label::episode_code;
use super::super::services::episode_service::{
    self, EpisodeView, SeriesEpisodes, local_episode_series, playable_episode_media,
};
use super::super::services::library_service::LocalEpisodeMap;
use super::super::services::{MediaRef, ProfileContext, artwork_service, history_service};
use super::super::theme::{
    FONT_DISPLAY, NARROW_BREAKPOINT_PX, RADIUS_CARD_REMS, RADIUS_PILL_REMS, TABLET_BREAKPOINT_PX,
    page_padding_rems,
};

const EPISODE_CARD_PADDING_REMS: f32 = 0.75;
const EPISODE_THUMB_ASPECT: f32 = 9.0 / 16.0;
const EPISODES_MAX_WIDTH_REMS: f32 = 96.0;

enum EpisodesLoad {
    Loading,
    Ready(SeriesEpisodes),
    Failed(String),
}

pub(crate) type EpisodePlayHandler = Rc<dyn Fn(MediaRef, &mut Window, &mut App)>;
pub(crate) type EpisodeCloseHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct PlayerEpisodesInit {
    pub(crate) media: MediaRef,
    pub(crate) current: (u32, u32),
    pub(crate) preloaded: Option<SeriesEpisodes>,
    pub(crate) local_episodes: Option<LocalEpisodeMap>,
    pub(crate) profile_ctx: Option<ProfileContext>,
    pub(crate) play: EpisodePlayHandler,
    pub(crate) close: EpisodeCloseHandler,
}

pub(crate) struct PlayerEpisodesSheet {
    media: MediaRef,
    current: (u32, u32),
    selected_season: u32,
    load_state: EpisodesLoad,
    local_episodes: Option<LocalEpisodeMap>,
    profile_ctx: Option<ProfileContext>,
    thumbnails: HashMap<(u32, u32), PathBuf>,
    play: EpisodePlayHandler,
    close: EpisodeCloseHandler,
    load_task: Option<Task<()>>,
    load_generation: u64,
}

#[must_use]
pub(crate) fn initial_season(series: &SeriesEpisodes, current_season: u32) -> u32 {
    if series
        .seasons
        .iter()
        .any(|season| season.season == current_season)
    {
        return current_season;
    }
    series
        .seasons
        .iter()
        .map(|season| season.season)
        .find(|season| *season >= 1)
        .or_else(|| series.seasons.first().map(|season| season.season))
        .unwrap_or(current_season)
}

#[must_use]
pub(crate) const fn episode_grid_columns(viewport_width_px: f32) -> usize {
    if viewport_width_px >= 900.0 { 2 } else { 1 }
}

#[must_use]
pub(crate) const fn episode_thumb_width_rems(viewport_width_px: f32) -> f32 {
    if viewport_width_px >= TABLET_BREAKPOINT_PX {
        14.0
    } else if viewport_width_px >= 900.0 {
        11.5
    } else if viewport_width_px >= NARROW_BREAKPOINT_PX {
        10.0
    } else {
        7.0
    }
}

impl PlayerEpisodesSheet {
    pub(crate) fn new(init: PlayerEpisodesInit, cx: &mut Context<Self>) -> Self {
        let PlayerEpisodesInit {
            media,
            current,
            preloaded,
            local_episodes,
            profile_ctx,
            play,
            close,
        } = init;
        let thumbnails = preloaded
            .as_ref()
            .map_or_default(episode_service::cached_episode_thumbnails);
        let (load_state, selected_season) =
            preloaded.map_or((EpisodesLoad::Loading, current.0), |series| {
                let selected_season = initial_season(&series, current.0);
                (EpisodesLoad::Ready(series), selected_season)
            });
        let mut sheet = Self {
            media,
            current,
            selected_season,
            load_state,
            local_episodes,
            profile_ctx,
            thumbnails,
            play,
            close,
            load_task: None,
            load_generation: 0,
        };
        if matches!(&sheet.load_state, EpisodesLoad::Loading) {
            sheet.spawn_load(cx);
        }
        sheet
    }

    fn spawn_load(&mut self, cx: &mut Context<Self>) {
        self.load_generation = self.load_generation.wrapping_add(1);
        let generation = self.load_generation;
        let title = self.media.title.clone();
        let media = self.media.clone();
        let profile_ctx = self.profile_ctx.clone();
        let fetch_ctx = self.profile_ctx.clone();
        let local_episodes = self.local_episodes.clone();
        let current_season = self.current.0;
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let (metadata, watched) = cx
                .background_spawn(async move {
                    let Some(ctx) = profile_ctx else {
                        return (
                            Err("Episode metadata is unavailable offline.".to_string()),
                            Vec::new(),
                        );
                    };
                    let watched = history_service::watched_episodes(&ctx, &title);
                    let metadata = episode_service::load_episodes_metadata(&title, &watched)
                        .map_err(|error| error.to_string());
                    (metadata, watched)
                })
                .await;
            let load_state = match metadata {
                Ok(series) => EpisodesLoad::Ready(series),
                Err(error) => local_episodes.map_or(EpisodesLoad::Failed(error), |local| {
                    EpisodesLoad::Ready(local_episode_series(&media, &local, &watched))
                }),
            };
            let (image_jobs, cached_thumbnails) = match &load_state {
                EpisodesLoad::Ready(series) => {
                    let thumbnails = episode_service::cached_episode_thumbnails(series);
                    let jobs = series
                        .seasons
                        .iter()
                        .flat_map(|season| {
                            season.episodes.iter().filter_map(|episode| {
                                episode
                                    .image
                                    .as_ref()
                                    .map(|url| (season.season, episode.episode, url.clone()))
                            })
                        })
                        .collect::<Vec<_>>();
                    (jobs, thumbnails)
                }
                EpisodesLoad::Loading | EpisodesLoad::Failed(_) => (Vec::new(), HashMap::new()),
            };
            let updated = this.update(cx, move |sheet, cx| {
                if sheet.load_generation != generation {
                    return false;
                }
                if let EpisodesLoad::Ready(series) = &load_state {
                    sheet.selected_season = initial_season(series, current_season);
                }
                sheet.load_state = load_state;
                sheet.thumbnails.extend(cached_thumbnails);
                cx.notify();
                true
            });
            if !matches!(updated, Ok(true)) {
                return;
            }
            let Some(ctx) = fetch_ctx else {
                return;
            };
            if image_jobs.is_empty() {
                return;
            }
            let fetched = cx
                .background_spawn(async move {
                    let mut thumbnails = HashMap::new();
                    for (season, episode, url) in image_jobs {
                        if let Some(path) = artwork_service::fetch(&ctx, &url) {
                            thumbnails.insert((season, episode), path);
                        }
                    }
                    thumbnails
                })
                .await;
            let _ = this.update(cx, move |sheet, cx| {
                if sheet.load_generation != generation || fetched.is_empty() {
                    return;
                }
                sheet.thumbnails.extend(fetched);
                cx.notify();
            });
        }));
    }

    fn retry_load(&mut self, cx: &mut Context<Self>) {
        self.load_state = EpisodesLoad::Loading;
        cx.notify();
        self.spawn_load(cx);
    }

    fn render_ready(
        &self,
        series: &SeriesEpisodes,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if series.seasons.is_empty() {
            return h_flex()
                .w_full()
                .justify_center()
                .py(rems(3.0))
                .child(empty_state(
                    "No episodes",
                    "Episode information is not available for this title.",
                    cx,
                ))
                .into_any_element();
        }
        let selector = self.render_season_selector(series, cx);
        let season = series
            .seasons
            .iter()
            .find(|season| season.season == self.selected_season)
            .or_else(|| series.seasons.first());
        let list = season.map_or_else(
            || div().into_any_element(),
            |season| self.render_episode_grid(season, viewport_width, cx),
        );
        v_flex()
            .w_full()
            .min_w_0()
            .gap_4()
            .child(selector)
            .child(list)
            .into_any_element()
    }

    fn render_season_selector(
        &self,
        series: &SeriesEpisodes,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut row = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_4()
            .flex_wrap();
        if series.seasons.len() > 1 {
            let mut selectors = h_flex()
                .id("player-episodes-seasons")
                .test_support()
                .items_center()
                .gap_2()
                .flex_wrap();
            for season in &series.seasons {
                let season_number = season.season;
                let selected = season_number == self.selected_season;
                let on_click = cx.listener(
                    move |this: &mut Self,
                          _: &ClickEvent,
                          _: &mut Window,
                          cx: &mut Context<Self>| {
                        this.selected_season = season_number;
                        cx.notify();
                    },
                );
                selectors = selectors.child(
                    chip(
                        format!("player-episode-season-{season_number}"),
                        episode_service::season_label(season_number),
                        selected,
                        on_click,
                        cx,
                    )
                    .role(Role::Tab),
                );
            }
            row = row.child(selectors);
        } else if let Some(season) = series.seasons.first() {
            row = row.child(
                h_flex()
                    .id("player-episodes-seasons")
                    .test_support()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .font_family(FONT_DISPLAY)
                            .text_size(rems(1.25))
                            .font_bold()
                            .text_color(cx.theme().foreground)
                            .child(episode_service::season_label(season.season)),
                    ),
            );
        }
        let selected = series
            .seasons
            .iter()
            .find(|season| season.season == self.selected_season)
            .or_else(|| series.seasons.first());
        if let Some(season) = selected {
            let summary = format!("{} episodes", season.episodes.len());
            row = row.child(
                div()
                    .id("player-episodes-season-summary")
                    .role(Role::Label)
                    .aria_label(summary.clone())
                    .test_support()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            );
        }
        row.into_any_element()
    }

    fn render_episode_grid(
        &self,
        season: &episode_service::SeasonEpisodes,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let columns = episode_grid_columns(viewport_width);
        let thumb_width = episode_thumb_width_rems(viewport_width);
        let context = EpisodeCardContext {
            media: &self.media,
            local_episodes: self.local_episodes.as_ref(),
            thumbnails: &self.thumbnails,
            play: &self.play,
            close: &self.close,
            current: self.current,
        };
        let mut grid = v_flex()
            .id("player-episodes-list")
            .test_support()
            .w_full()
            .min_w_0()
            .gap_4();
        for chunk in season.episodes.chunks(columns) {
            let mut row = h_flex().w_full().min_w_0().gap_4();
            for episode in chunk {
                row = row.child(div().flex_1().min_w_0().child(episode_card(
                    context,
                    episode,
                    thumb_width,
                    cx,
                )));
            }
            for _ in chunk.len()..columns {
                row = row.child(div().flex_1().min_w_0());
            }
            grid = grid.child(row);
        }
        grid.into_any_element()
    }
}

fn watched_and_total(series: &SeriesEpisodes) -> (usize, usize) {
    let total = series
        .seasons
        .iter()
        .map(|season| season.episodes.len())
        .sum::<usize>();
    let watched = series
        .seasons
        .iter()
        .flat_map(|season| &season.episodes)
        .filter(|episode| episode.watched)
        .count();
    (watched, total)
}

fn episode_title(episode: &EpisodeView) -> String {
    episode
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map_or_else(
            || format!("Episode {}", episode.episode),
            ToString::to_string,
        )
}

fn episode_subtitle(episode: &EpisodeView) -> String {
    let code = episode_code(episode.season, episode.episode);
    match episode.runtime.filter(|minutes| *minutes > 0) {
        Some(minutes) => format!("{code} · {}", format_runtime_secs(u64::from(minutes) * 60)),
        None => code,
    }
}

fn episode_aria_label(code: &str, title: &str, is_current: bool, watched: bool) -> String {
    if is_current {
        format!("{code} {title}, currently playing")
    } else if watched {
        format!("{code} {title}, watched")
    } else {
        format!("{code} {title}")
    }
}

fn episode_status(icon: IconName, label: &'static str, color: Hsla) -> impl IntoElement {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .rounded(rems(RADIUS_PILL_REMS))
        .bg(color.alpha(0.12))
        .px(rems(0.5))
        .py(rems(0.1875))
        .child(Icon::new(icon).size_3().text_color(color))
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(color)
                .child(label),
        )
}

#[derive(Clone, Copy)]
struct EpisodeCardContext<'a> {
    media: &'a MediaRef,
    local_episodes: Option<&'a LocalEpisodeMap>,
    thumbnails: &'a HashMap<(u32, u32), PathBuf>,
    play: &'a EpisodePlayHandler,
    close: &'a EpisodeCloseHandler,
    current: (u32, u32),
}

fn episode_thumbnail(
    episode: &EpisodeView,
    thumb_path: Option<&PathBuf>,
    thumb_width_rems: f32,
    is_current: bool,
    cx: &mut App,
) -> AnyElement {
    let code = episode_code(episode.season, episode.episode);
    let watched = episode.watched;
    let thumb_height_rems = thumb_width_rems * EPISODE_THUMB_ASPECT;
    let accent = cx.theme().primary;
    let mut thumbnail = div()
        .relative()
        .flex_shrink_0()
        .w(rems(thumb_width_rems))
        .h(rems(thumb_height_rems))
        .rounded(rems(RADIUS_CARD_REMS))
        .border_1()
        .border_color(cx.theme().border)
        .overflow_hidden()
        .bg(cx.theme().background)
        .child(artwork_layer(thumb_path, cx));
    if thumb_path.is_none() {
        thumbnail = thumbnail.child(
            h_flex()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .font_family(FONT_DISPLAY)
                        .text_size(rems((thumb_width_rems * 0.125).clamp(0.85, 1.5)))
                        .font_bold()
                        .text_color(cx.theme().foreground.alpha(0.32))
                        .child(code),
                ),
        );
    }
    if is_current {
        thumbnail = thumbnail.child(
            h_flex()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(
                    h_flex()
                        .items_center()
                        .justify_center()
                        .size(rems(2.25))
                        .rounded_full_style(cx)
                        .bg(accent)
                        .child(
                            Icon::new(IconName::Play)
                                .size_4()
                                .text_color(cx.theme().primary_foreground),
                        ),
                ),
        );
    } else if watched {
        thumbnail = thumbnail.child(
            h_flex()
                .absolute()
                .top(rems(0.375))
                .right(rems(0.375))
                .items_center()
                .justify_center()
                .size(rems(1.25))
                .rounded_full_style(cx)
                .bg(cx.theme().background.alpha(0.8))
                .child(
                    Icon::new(IconName::Check)
                        .size_3()
                        .text_color(cx.theme().foreground),
                ),
        );
    }
    thumbnail.into_any_element()
}

fn episode_card_info(
    title: String,
    subtitle: String,
    is_current: bool,
    watched: bool,
    cx: &mut App,
) -> AnyElement {
    let accent = cx.theme().primary;
    let muted = cx.theme().muted_foreground;
    let title_color = if watched && !is_current {
        muted
    } else {
        cx.theme().foreground
    };
    let mut meta_row = h_flex().w_full().min_w_0().items_center().gap_2().child(
        div()
            .flex_1()
            .min_w_0()
            .text_xs()
            .text_color(muted)
            .child(subtitle),
    );
    if is_current {
        meta_row = meta_row.child(episode_status(IconName::Play, "Playing", accent));
    } else if watched {
        meta_row = meta_row.child(episode_status(IconName::Check, "Watched", muted));
    }
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_size(rems(0.9375))
                .font_semibold()
                .line_height(relative(1.25))
                .line_clamp(2)
                .whitespace_normal()
                .text_color(title_color)
                .child(title),
        )
        .child(meta_row)
        .into_any_element()
}

fn episode_card(
    ctx: EpisodeCardContext<'_>,
    episode: &EpisodeView,
    thumb_width_rems: f32,
    cx: &mut App,
) -> Button {
    let EpisodeCardContext {
        media,
        local_episodes,
        thumbnails,
        play,
        close,
        current,
    } = ctx;
    let season = episode.season;
    let number = episode.episode;
    let code = episode_code(season, number);
    let title = episode_title(episode);
    let is_current = (season, number) == current;
    let watched = episode.watched;
    let subtitle = episode_subtitle(episode);
    let aria_label = episode_aria_label(&code, &title, is_current, watched);
    let thumb_path = thumbnails.get(&(season, number));
    let play = play.clone();
    let close = close.clone();
    let local_episodes = local_episodes.cloned();
    let media = media.clone();
    let on_click = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
        if !is_current {
            let target = playable_episode_media(local_episodes.as_ref(), &media, season, number);
            play(target, window, cx);
        }
        close(window, cx);
    };
    let accent = cx.theme().primary;
    let border_color = if is_current {
        accent
    } else {
        cx.theme().border
    };
    let thumb_height_rems = thumb_width_rems * EPISODE_THUMB_ASPECT;
    let card_height_rems = thumb_height_rems + 2.0 * EPISODE_CARD_PADDING_REMS;
    let thumbnail = episode_thumbnail(episode, thumb_path, thumb_width_rems, is_current, cx);
    let info = episode_card_info(title, subtitle, is_current, watched, cx);
    let card = Button::new(format!("player-episode-{season}-{number}"))
        .ghost()
        .w_full()
        .h(rems(card_height_rems))
        .p(rems(EPISODE_CARD_PADDING_REMS));
    gpui_kit::Styled::rounded(card, rems(RADIUS_CARD_REMS))
        .border_1()
        .border_color(border_color)
        .bg(if is_current {
            cx.theme().popover
        } else {
            cx.theme().secondary
        })
        .accessibility_label(aria_label)
        .on_click(on_click)
        .child(
            h_flex()
                .w_full()
                .h_full()
                .min_w_0()
                .items_center()
                .gap_3()
                .child(thumbnail)
                .child(info),
        )
}

fn header(show_name: String, subtitle: String, cx: &mut App) -> impl IntoElement {
    v_flex()
        .w_full()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .id("player-episodes-show-title")
                .role(Role::Heading)
                .aria_label(show_name.clone())
                .test_support()
                .font_family(FONT_DISPLAY)
                .text_size(rems(2.0))
                .font_bold()
                .line_height(relative(1.05))
                .line_clamp(2)
                .text_color(cx.theme().foreground)
                .child(show_name),
        )
        .child(
            div()
                .id("player-episodes-subtitle")
                .role(Role::Label)
                .aria_label(subtitle.clone())
                .test_support()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(subtitle),
        )
}

impl Render for PlayerEpisodesSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport_width = window.viewport_size().width.as_f32();
        let padding = page_padding_rems(viewport_width);
        let show_name = match &self.load_state {
            EpisodesLoad::Ready(series) if !series.show_name.trim().is_empty() => {
                series.show_name.clone()
            }
            _ => self.media.title.clone(),
        };
        let subtitle = match &self.load_state {
            EpisodesLoad::Ready(series) => {
                let (watched, total) = watched_and_total(series);
                format!(
                    "{} · {watched} of {total} watched",
                    episode_code(self.current.0, self.current.1)
                )
            }
            _ => episode_code(self.current.0, self.current.1),
        };
        let mut body = v_flex()
            .w_full()
            .min_w_0()
            .gap_5()
            .child(header(show_name, subtitle, cx));
        match &self.load_state {
            EpisodesLoad::Loading => {
                body = body.child(
                    h_flex()
                        .w_full()
                        .justify_center()
                        .py(rems(3.0))
                        .child(loading_state("episodes", cx)),
                );
            }
            EpisodesLoad::Failed(message) => {
                let retry = Button::new("player-episodes-retry")
                    .outline()
                    .small()
                    .icon(IconName::RotateCw)
                    .label("Try again")
                    .on_click(cx.listener(|this, _, _, cx| this.retry_load(cx)));
                body = body.child(
                    v_flex()
                        .w_full()
                        .items_center()
                        .gap_3()
                        .py(rems(3.0))
                        .child(
                            div()
                                .w_full()
                                .max_w(rems(32.0))
                                .child(error_state(message, cx)),
                        )
                        .child(retry),
                );
            }
            EpisodesLoad::Ready(series) => {
                body = body.child(self.render_ready(series, viewport_width, cx));
            }
        }
        div()
            .id("player-episodes-sheet")
            .test_support()
            .w_full()
            .min_w_0()
            .px(rems(padding))
            .py(rems(2.0))
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .max_w(rems(EPISODES_MAX_WIDTH_REMS))
                    .mx_auto()
                    .child(body),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "vistora-tests")]
    use crate::services::MediaKind;
    use crate::services::episode_service::{SeasonEpisodes, SeriesEpisodes};

    fn season(season: u32) -> SeasonEpisodes {
        SeasonEpisodes {
            season,
            episodes: Vec::new(),
        }
    }

    fn series(seasons: Vec<SeasonEpisodes>) -> SeriesEpisodes {
        SeriesEpisodes {
            show_name: "Show".to_string(),
            show_id: 1,
            poster_url: None,
            seasons,
        }
    }

    #[test]
    fn initial_season_prefers_current_then_regular_then_first() {
        let show = series(vec![season(0), season(1), season(2)]);
        assert_eq!(initial_season(&show, 2), 2);
        assert_eq!(initial_season(&show, 9), 1);

        let specials_only = series(vec![season(0)]);
        assert_eq!(initial_season(&specials_only, 2), 0);

        let specials_first = series(vec![season(0), season(3)]);
        assert_eq!(initial_season(&specials_first, 2), 3);

        let empty = series(Vec::new());
        assert_eq!(initial_season(&empty, 4), 4);
    }

    #[test]
    fn episode_grid_columns_and_thumb_width_follow_the_viewport() {
        assert_eq!(episode_grid_columns(1280.0), 2);
        assert_eq!(episode_grid_columns(900.0), 2);
        assert_eq!(episode_grid_columns(899.0), 1);
        assert_eq!(episode_grid_columns(390.0), 1);
        assert_eq!(episode_thumb_width_rems(1280.0), 14.0);
        assert_eq!(episode_thumb_width_rems(1024.0), 11.5);
        assert_eq!(episode_thumb_width_rems(820.0), 10.0);
        assert_eq!(episode_thumb_width_rems(390.0), 7.0);
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn episode_card_uses_rem_radius_that_scales_with_text_zoom(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::Styled as _;
        use gpui_kit::px;

        cx.update(|app| {
            gpui_kit::init(app);
            crate::theme::apply(app);
            let media = MediaRef {
                title: "Signal Lost".to_string(),
                kind: MediaKind::Episode,
                episode_label: Some("S01E01".to_string()),
                ..MediaRef::default()
            };
            let thumbnails = HashMap::new();
            let play: EpisodePlayHandler = Rc::new(|_, _, _| {});
            let close: EpisodeCloseHandler = Rc::new(|_, _| {});
            let ctx = EpisodeCardContext {
                media: &media,
                local_episodes: None,
                thumbnails: &thumbnails,
                play: &play,
                close: &close,
                current: (1, 1),
            };
            let episode = EpisodeView {
                season: 1,
                episode: 1,
                title: Some("Pilot".to_string()),
                watched: false,
                image: None,
                runtime: Some(30),
            };
            let mut card = episode_card(ctx, &episode, 14.0, app);
            let top_left = card
                .style()
                .corner_radii
                .top_left
                .expect("episode card top-left radius");
            assert_eq!(
                top_left.to_pixels(px(crate::theme::text_scale_font_px(100))),
                px(12.0)
            );
            assert_eq!(
                top_left.to_pixels(px(crate::theme::text_scale_font_px(150))),
                px(18.0)
            );
            assert_eq!(
                card.style()
                    .corner_radii
                    .bottom_left
                    .expect("episode card bottom-left radius")
                    .to_pixels(px(crate::theme::text_scale_font_px(150))),
                px(18.0)
            );
        });
    }

    #[test]
    fn episode_copy_helpers_fall_back_and_include_status() {
        let missing_title = EpisodeView {
            season: 1,
            episode: 4,
            title: None,
            watched: false,
            image: None,
            runtime: None,
        };
        assert_eq!(episode_title(&missing_title), "Episode 4");
        assert_eq!(episode_subtitle(&missing_title), "S01E04");
        let with_runtime = EpisodeView {
            title: Some("  The Fire  ".to_string()),
            runtime: Some(44),
            ..missing_title.clone()
        };
        assert_eq!(episode_title(&with_runtime), "The Fire");
        assert_eq!(episode_subtitle(&with_runtime), "S01E04 · 44 min");
        assert_eq!(
            episode_aria_label("S01E02", "Second", true, false),
            "S01E02 Second, currently playing"
        );
        assert_eq!(
            episode_aria_label("S01E01", "Pilot", false, true),
            "S01E01 Pilot, watched"
        );
        assert_eq!(
            episode_aria_label("S01E03", "Third", false, false),
            "S01E03 Third"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn sheet_load_falls_back_to_local_episodes_and_retries_failed_loads(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let media = MediaRef {
            title: "Signal Lost".to_string(),
            kind: MediaKind::Episode,
            episode_label: Some("S01E02".to_string()),
            ..MediaRef::default()
        };
        let local_map = std::collections::BTreeMap::from([(
            (1, 1),
            MediaRef {
                title: "Pilot".to_string(),
                kind: MediaKind::Episode,
                source_label: "Local Library".to_string(),
                episode_label: Some("S01E01".to_string()),
                play_target: Some("/lib/Signal.Lost.S01E01.mp4".to_string()),
                ..MediaRef::default()
            },
        )]);
        let play: EpisodePlayHandler = Rc::new(|_, _, _| {});
        let local_sheet = cx.update(|cx| {
            cx.new(|cx| {
                PlayerEpisodesSheet::new(
                    PlayerEpisodesInit {
                        media: media.clone(),
                        current: (1, 2),
                        preloaded: None,
                        local_episodes: Some(local_map),
                        profile_ctx: None,
                        play,
                        close: Rc::new(|_, _| {}),
                    },
                    cx,
                )
            })
        });
        assert!(
            local_sheet.read_with(cx, |sheet, _| matches!(
                sheet.load_state,
                EpisodesLoad::Loading
            )),
            "a sheet without preloaded metadata starts loading"
        );
        cx.run_until_parked();
        local_sheet.read_with(cx, |sheet, _| {
            let EpisodesLoad::Ready(series) = &sheet.load_state else {
                panic!("offline metadata load must fall back to local episodes");
            };
            assert_eq!(series.show_name, "Signal Lost");
            assert_eq!(
                series.seasons[0].episodes[0].title.as_deref(),
                Some("Pilot")
            );
        });

        let play: EpisodePlayHandler = Rc::new(|_, _, _| {});
        let failed_sheet = cx.update(|cx| {
            cx.new(|cx| {
                PlayerEpisodesSheet::new(
                    PlayerEpisodesInit {
                        media,
                        current: (1, 2),
                        preloaded: None,
                        local_episodes: None,
                        profile_ctx: None,
                        play,
                        close: Rc::new(|_, _| {}),
                    },
                    cx,
                )
            })
        });
        cx.run_until_parked();
        let first_generation = failed_sheet.read_with(cx, |sheet, _| {
            assert!(
                matches!(&sheet.load_state, EpisodesLoad::Failed(message) if message.contains("offline")),
                "offline metadata load without local episodes reports a failure"
            );
            sheet.load_generation
        });
        failed_sheet.update(cx, super::PlayerEpisodesSheet::retry_load);
        assert!(
            failed_sheet.read_with(cx, |sheet, _| matches!(
                sheet.load_state,
                EpisodesLoad::Loading
            )),
            "retry returns to the loading state before rerunning the load"
        );
        cx.run_until_parked();
        failed_sheet.read_with(cx, |sheet, _| {
            assert_eq!(sheet.load_generation, first_generation + 1);
            assert!(matches!(&sheet.load_state, EpisodesLoad::Failed(_)));
        });
    }
}
