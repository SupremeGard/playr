use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::InputState;
use gpui_kit::{AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, div};

use crate::components::filter_bar::{
    DeletePresetHandler, FilterBarExtras, SavePresetHandler, SetFiltersHandler, filter_bar,
};
use crate::components::poster_card::{OpenHandler, WatchlistHandler, poster_card};
use crate::services::MediaRef;
use crate::services::catalog_service::{CatalogFilters, FilterPreset, available_genres};
use crate::services::episode_service::season_label;
use crate::services::library_service::{LocalLibraryEntry, LocalSeriesGroup, group_local_library};
use crate::services::text::plural;

fn single_rows(
    singles: &[&MediaRef],
    columns: usize,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
) -> Vec<AnyElement> {
    singles
        .chunks(columns.max(1))
        .map(|chunk| {
            h_flex()
                .items_start()
                .gap_3()
                .children(chunk.iter().map(|media| {
                    poster_card(
                        (**media).clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    )
                    .into_any_element()
                }))
                .into_any_element()
        })
        .collect()
}

struct LocalSeriesInputs<'a> {
    series: &'a LocalSeriesGroup,
    columns: usize,
    watchlisted: &'a dyn Fn(&str) -> bool,
    on_open: &'a OpenHandler,
    on_toggle_watchlist: &'a WatchlistHandler,
}

fn local_series_section(inputs: &LocalSeriesInputs<'_>, cx: &mut App) -> impl IntoElement {
    let LocalSeriesInputs {
        series,
        columns,
        watchlisted,
        on_open,
        on_toggle_watchlist,
    } = inputs;
    let columns = *columns;
    let on_open = *on_open;
    let on_toggle_watchlist = *on_toggle_watchlist;
    let episode_noun = plural(series.episode_count == 1, "episode", "episodes");
    let mut section = v_flex()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(series.title.clone()),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "{} {episode_noun} \u{b7} {} watched",
                    series.episode_count, series.watched_count
                )),
        );
    for season in &series.seasons {
        section = section.child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(season_label(season.season)),
        );
        for chunk in season.episodes.chunks(columns.max(1)) {
            section = section.child(h_flex().items_start().gap_3().children(chunk.iter().map(
                |episode| {
                    poster_card(
                        episode.media.clone(),
                        watchlisted(&episode.media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    )
                    .with_watched(episode.watched)
                    .into_any_element()
                },
            )));
        }
    }
    section
}

pub(super) struct LibraryFilterBarInputs<'a> {
    pub(super) items: &'a [MediaRef],
    pub(super) filters: &'a CatalogFilters,
    pub(super) presets: &'a [FilterPreset],
    pub(super) preset_name_input: &'a Entity<InputState>,
    pub(super) on_set_filters: &'a SetFiltersHandler,
    pub(super) on_save_preset: &'a SavePresetHandler,
    pub(super) on_delete_preset: &'a DeletePresetHandler,
}

pub(super) fn library_filter_bar(inputs: &LibraryFilterBarInputs<'_>) -> AnyElement {
    let genres = available_genres(inputs.items);
    let bar_extras = FilterBarExtras {
        available_genres: &genres,
        presets: inputs.presets,
        preset_name_input: Some(inputs.preset_name_input),
        on_save_preset: Some(inputs.on_save_preset),
        on_delete_preset: Some(inputs.on_delete_preset),
    };
    filter_bar(
        inputs.filters,
        inputs.on_set_filters,
        "library",
        None,
        &bar_extras,
    )
    .into_any_element()
}

pub(super) struct GroupedLibraryInputs<'a> {
    pub(super) visible: &'a [MediaRef],
    pub(super) watched_episodes: &'a BTreeMap<String, BTreeSet<(u32, u32)>>,
    pub(super) columns: usize,
    pub(super) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(super) on_open: &'a OpenHandler,
    pub(super) on_toggle_watchlist: &'a WatchlistHandler,
}

pub(super) fn grouped_library_body(
    inputs: &GroupedLibraryInputs<'_>,
    cx: &mut App,
) -> Vec<AnyElement> {
    let GroupedLibraryInputs {
        visible,
        watched_episodes,
        columns,
        watchlisted,
        on_open,
        on_toggle_watchlist,
    } = inputs;
    let columns = *columns;
    let on_open = *on_open;
    let on_toggle_watchlist = *on_toggle_watchlist;
    let entries = group_local_library(visible, watched_episodes);
    let mut body: Vec<AnyElement> = Vec::new();
    let mut singles: Vec<&MediaRef> = Vec::new();
    for entry in &entries {
        match entry {
            LocalLibraryEntry::Single(media) => singles.push(media),
            LocalLibraryEntry::Series(series) => {
                body.extend(single_rows(
                    &singles,
                    columns,
                    watchlisted,
                    on_open,
                    on_toggle_watchlist,
                ));
                singles.clear();
                body.push(
                    local_series_section(
                        &LocalSeriesInputs {
                            series,
                            columns,
                            watchlisted,
                            on_open,
                            on_toggle_watchlist,
                        },
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }
    }
    body.extend(single_rows(
        &singles,
        columns,
        watchlisted,
        on_open,
        on_toggle_watchlist,
    ));
    body
}
