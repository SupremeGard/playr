use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use super::inputs::{TvCardHandlers, TvShowsRenderInputs};
use super::rails::section_heading;
use crate::components::poster_card::poster_card;
use crate::components::poster_row::{RAIL_SECTION_GAP_REMS, rail_id_from_title};
use crate::components::states::{LoadState, empty_state_with_icon, loading_state};
use crate::navigation::Page;
use crate::services::MediaKind;
use crate::services::MediaRef;
use crate::services::episode_service::season_label;
use crate::services::library_service::{
    LocalLibraryEntry, LocalSeasonGroup, LocalSeriesGroup, group_local_library,
};
use crate::services::text::plural;
use crate::theme::{FONT_DISPLAY, RADIUS_PANEL_REMS, is_narrow};

pub(super) fn group_local_tv(
    library: &[MediaRef],
    watched_episodes: &BTreeMap<String, BTreeSet<(u32, u32)>>,
) -> (Vec<LocalSeriesGroup>, Vec<MediaRef>) {
    let mut series = Vec::new();
    let mut episodes = Vec::new();
    for entry in group_local_library(library, watched_episodes) {
        match entry {
            LocalLibraryEntry::Series(group) => series.push(*group),
            LocalLibraryEntry::Single(media) => {
                if is_tv_kind(media.kind) {
                    episodes.push(*media);
                }
            }
        }
    }
    (series, episodes)
}

pub(super) const fn is_tv_kind(kind: MediaKind) -> bool {
    matches!(
        kind,
        MediaKind::Series | MediaKind::Season | MediaKind::Episode
    )
}

pub(super) fn tv_rows(items: &[MediaRef]) -> Vec<MediaRef> {
    items
        .iter()
        .filter(|media| is_tv_kind(media.kind))
        .cloned()
        .collect()
}

pub(super) fn series_slug(title: &str) -> String {
    let rail_id = rail_id_from_title(title);
    rail_id
        .strip_prefix("rail-")
        .unwrap_or(rail_id.as_str())
        .to_string()
}

fn tv_poster_card(
    media: &MediaRef,
    handlers: &TvCardHandlers<'_>,
    focus_key: String,
    watched: Option<bool>,
    narrow: bool,
) -> AnyElement {
    let mut card = poster_card(
        media.clone(),
        (handlers.watchlisted)(&media.id),
        handlers.on_open.clone(),
        handlers.on_toggle_watchlist.clone(),
    )
    .with_focus_key(focus_key);
    if let Some(watched) = watched {
        card = card.with_watched(watched);
    }
    if narrow {
        card = card.compact();
    }
    if media.play_target.is_some() {
        card = card.with_play(handlers.on_play.clone());
    }
    card.into_any_element()
}

fn poster_grid(
    items: &[MediaRef],
    handlers: &TvCardHandlers<'_>,
    focus_prefix: &str,
    narrow: bool,
) -> Vec<AnyElement> {
    items
        .chunks(handlers.columns.max(1))
        .map(|chunk| {
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap_3()
                .children(chunk.iter().enumerate().map(|(index, media)| {
                    tv_poster_card(
                        media,
                        handlers,
                        format!("{focus_prefix}-{index}-{}", media.id),
                        None,
                        narrow,
                    )
                }))
                .into_any_element()
        })
        .collect()
}

fn season_section(
    slug: &str,
    season: &LocalSeasonGroup,
    handlers: &TvCardHandlers<'_>,
    narrow: bool,
    cx: &mut App,
) -> AnyElement {
    let season_heading = div()
        .text_sm()
        .font_semibold()
        .text_color(cx.theme().foreground)
        .child(season_label(season.season));
    let rows: Vec<AnyElement> = season
        .episodes
        .chunks(handlers.columns.max(1))
        .map(|chunk| {
            h_flex()
                .w_full()
                .min_w_0()
                .items_start()
                .gap_3()
                .children(chunk.iter().map(|episode| {
                    let media = &episode.media;
                    tv_poster_card(
                        media,
                        handlers,
                        format!(
                            "tv-shows-{slug}-s{:02}e{:02}-{}",
                            episode.season, episode.episode, media.id
                        ),
                        Some(episode.watched),
                        narrow,
                    )
                }))
                .into_any_element()
        })
        .collect();
    v_flex()
        .min_w_0()
        .gap_2()
        .child(season_heading)
        .children(rows)
        .into_any_element()
}

fn local_series_section(
    series: &LocalSeriesGroup,
    handlers: &TvCardHandlers<'_>,
    narrow: bool,
    cx: &mut App,
) -> AnyElement {
    let slug = series_slug(&series.title);
    let episode_noun = plural(series.episode_count == 1, "episode", "episodes");
    let mut section = v_flex()
        .id(format!("tv-shows-series-{slug}"))
        .test_support()
        .w_full()
        .min_w_0()
        .gap_3()
        .p(rems(1.25))
        .rounded(rems(RADIUS_PANEL_REMS))
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            v_flex()
                .gap(rems(0.25))
                .child(
                    div()
                        .id(format!("tv-shows-series-{slug}-heading"))
                        .role(Role::Heading)
                        .aria_label(series.title.clone())
                        .test_support()
                        .font_family(FONT_DISPLAY)
                        .text_size(rems(1.25))
                        .font_bold()
                        .text_color(cx.theme().foreground)
                        .child(series.title.clone()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "{} {episode_noun} · {} watched",
                            series.episode_count, series.watched_count
                        )),
                ),
        );
    for season in &series.seasons {
        section = section.child(season_section(&slug, season, handlers, narrow, cx));
    }
    section.into_any_element()
}

pub(super) fn local_library_section(
    inputs: &TvShowsRenderInputs<'_>,
    series: &[LocalSeriesGroup],
    episodes: &[MediaRef],
    cx: &mut App,
) -> AnyElement {
    let mut section = v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(RAIL_SECTION_GAP_REMS))
        .child(section_heading(
            "tv-shows-local-heading",
            "In your library",
            cx,
        ));
    if let Some(line) = inputs.scan_report.summary_line() {
        section = section.child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(line),
        );
    }
    if *inputs.library_state == LoadState::Loading && inputs.library.is_empty() {
        return section
            .child(
                div()
                    .id("tv-shows-local-loading")
                    .role(Role::Status)
                    .aria_label("Loading TV shows in your library")
                    .test_support()
                    .child(loading_state("TV shows in your library", cx)),
            )
            .into_any_element();
    }
    if series.is_empty() && episodes.is_empty() {
        let navigate = inputs.on_navigate.clone();
        let body = "Add folders with episode files (for example Show.S01E01.mkv) under Local Library and your series will appear here.";
        let action = Button::new("tv-shows-local-library")
            .outline()
            .label("Local Library")
            .on_click(move |_, window, cx| navigate(Page::Library, window, cx))
            .into_any_element();
        return section
            .child(
                div()
                    .id("tv-shows-local-empty")
                    .role(Role::Status)
                    .aria_label("No TV series in your library")
                    .test_support()
                    .child(empty_state_with_icon(
                        "No TV series in your library",
                        body,
                        IconName::MonitorPlay,
                        Some(action),
                        cx,
                    )),
            )
            .into_any_element();
    }
    let narrow = is_narrow(inputs.viewport_width);
    let handlers = TvCardHandlers {
        columns: inputs.columns,
        watchlisted: inputs.watchlisted,
        on_open: &inputs.on_open,
        on_toggle_watchlist: &inputs.on_toggle_watchlist,
        on_play: &inputs.on_play,
    };
    for group in series {
        section = section.child(local_series_section(group, &handlers, narrow, cx));
    }
    if !episodes.is_empty() {
        section = section
            .child(section_heading(
                "tv-shows-local-episodes-heading",
                "Local episodes",
                cx,
            ))
            .children(poster_grid(
                episodes,
                &handlers,
                "tv-shows-local-episode",
                narrow,
            ));
    }
    section.into_any_element()
}
