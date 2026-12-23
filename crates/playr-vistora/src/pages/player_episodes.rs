use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClickEvent, Context, DefiniteLength, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    StatefulInteractiveElement as _, Styled as _, Task, TestSupportExt as _, Window, div, relative,
    rems,
};

use super::super::components::poster_card::format_runtime_secs;
use super::super::components::states::{empty_state, error_state, loading_state};
use super::super::services::episode_label::episode_code;
use super::super::services::episode_service::{
    self, EpisodeView, SeriesEpisodes, local_episode_series, playable_episode_media,
};
use super::super::services::history_service;
use super::super::services::library_service::LocalEpisodeMap;
use super::super::services::{MediaRef, ProfileContext};
use super::super::theme::{FONT_DISPLAY, NARROW_BREAKPOINT_PX};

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
pub(crate) fn episode_sheet_width(viewport_width_px: f32) -> DefiniteLength {
    if viewport_width_px >= NARROW_BREAKPOINT_PX {
        rems(26.0).into()
    } else {
        relative(0.82)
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
        let local_episodes = self.local_episodes.clone();
        let current_season = self.current.0;
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let (metadata, watched) = cx
                .background_spawn(async move {
                    let Some(ctx) = profile_ctx else {
                        let watched: Vec<(u32, u32)> = Vec::new();
                        return (
                            Err("Episode metadata is unavailable offline.".to_string()),
                            watched,
                        );
                    };
                    let watched = history_service::watched_episodes(&ctx, &title);
                    let metadata = episode_service::load_episodes_metadata(&title, &watched)
                        .map_err(|error| error.to_string());
                    (metadata, watched)
                })
                .await;
            let _ = this.update(cx, move |sheet, cx| {
                if sheet.load_generation != generation {
                    return;
                }
                let load_state = match metadata {
                    Ok(series) => EpisodesLoad::Ready(series),
                    Err(error) => local_episodes.map_or(EpisodesLoad::Failed(error), |local| {
                        EpisodesLoad::Ready(local_episode_series(&media, &local, &watched))
                    }),
                };
                if let EpisodesLoad::Ready(series) = &load_state {
                    sheet.selected_season = initial_season(series, current_season);
                }
                sheet.load_state = load_state;
                cx.notify();
            });
        }));
    }

    fn retry_load(&mut self, cx: &mut Context<Self>) {
        self.load_state = EpisodesLoad::Loading;
        cx.notify();
        self.spawn_load(cx);
    }

    fn render_seasons(&self, series: &SeriesEpisodes, cx: &mut Context<Self>) -> AnyElement {
        if series.seasons.is_empty() {
            return empty_state(
                "No episodes",
                "Episode information is not available for this title.",
                cx,
            )
            .into_any_element();
        }
        let mut content = v_flex().w_full().min_w_0().gap_3();
        if series.seasons.len() > 1 {
            let season_numbers: Vec<u32> =
                series.seasons.iter().map(|season| season.season).collect();
            let selected_index = series
                .seasons
                .iter()
                .position(|season| season.season == self.selected_season)
                .unwrap_or(0);
            let tabs = series
                .seasons
                .iter()
                .map(|season| Tab::new().label(episode_service::season_label(season.season)));
            content = content.child(
                TabBar::new("player-episodes-seasons")
                    .small()
                    .segmented()
                    .w_full()
                    .selected_index(selected_index)
                    .children(tabs)
                    .on_click(cx.listener(move |this, index: &usize, _window, cx| {
                        if let Some(&season) = season_numbers.get(*index) {
                            this.selected_season = season;
                            cx.notify();
                        }
                    })),
            );
        } else if let Some(season) = series.seasons.first() {
            content = content.child(
                div()
                    .text_sm()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child(episode_service::season_label(season.season)),
            );
        }
        let season = series
            .seasons
            .iter()
            .find(|season| season.season == self.selected_season)
            .or_else(|| series.seasons.first());
        if let Some(season) = season {
            let row_ctx = EpisodeRowContext {
                media: &self.media,
                local_episodes: self.local_episodes.as_ref(),
                play: &self.play,
                close: &self.close,
                current: self.current,
            };
            let mut rows = v_flex().w_full().min_w_0().gap_1();
            for episode in &season.episodes {
                rows = rows.child(episode_row(row_ctx, episode, cx));
            }
            content = content.child(rows);
        }
        content.into_any_element()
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
struct EpisodeRowContext<'a> {
    media: &'a MediaRef,
    local_episodes: Option<&'a LocalEpisodeMap>,
    play: &'a EpisodePlayHandler,
    close: &'a EpisodeCloseHandler,
    current: (u32, u32),
}

fn episode_row(ctx: EpisodeRowContext<'_>, episode: &EpisodeView, cx: &mut App) -> Button {
    let EpisodeRowContext {
        media,
        local_episodes,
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
    let title_color = if watched && !is_current {
        cx.theme().muted_foreground
    } else {
        cx.theme().foreground
    };
    let mut row_content = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(title_color)
                        .line_clamp(1)
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .line_clamp(1)
                        .child(subtitle),
                ),
        );
    if is_current {
        row_content = row_content.child(episode_status(
            IconName::Play,
            "Playing",
            cx.theme().primary,
        ));
    } else if watched {
        row_content = row_content.child(episode_status(
            IconName::Check,
            "Watched",
            cx.theme().muted_foreground,
        ));
    }
    Button::new(format!("player-episode-{season}-{number}"))
        .ghost()
        .small()
        .selected(is_current)
        .w_full()
        .h(rems(3.0))
        .px_3()
        .accessibility_label(aria_label)
        .on_click(on_click)
        .child(row_content)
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
                .text_size(rems(1.5))
                .font_bold()
                .line_height(relative(1.1))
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let mut sheet = v_flex()
            .id("player-episodes-sheet")
            .test_support()
            .size_full()
            .min_w_0()
            .gap_4()
            .child(header(show_name, subtitle, cx));
        match &self.load_state {
            EpisodesLoad::Loading => {
                sheet = sheet.child(loading_state("episodes", cx));
            }
            EpisodesLoad::Failed(message) => {
                let retry = Button::new("player-episodes-retry")
                    .outline()
                    .small()
                    .icon(IconName::RotateCw)
                    .label("Try again")
                    .on_click(cx.listener(|this, _, _, cx| this.retry_load(cx)));
                sheet = sheet
                    .child(error_state(message, cx))
                    .child(h_flex().w_full().justify_center().child(retry));
            }
            EpisodesLoad::Ready(series) => {
                sheet = sheet.child(self.render_seasons(series, cx));
            }
        }
        sheet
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
    fn episode_sheet_width_is_fixed_on_wide_and_relative_on_narrow() {
        assert_eq!(episode_sheet_width(760.0), DefiniteLength::from(rems(26.0)));
        assert_eq!(
            episode_sheet_width(1280.0),
            DefiniteLength::from(rems(26.0))
        );
        assert_eq!(episode_sheet_width(759.0), relative(0.82));
        assert_eq!(episode_sheet_width(390.0), relative(0.82));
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
