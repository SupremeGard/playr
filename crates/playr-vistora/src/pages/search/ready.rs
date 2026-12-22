use std::collections::HashSet;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div};

use crate::components::filter_bar::{FilterBarExtras, SetFiltersHandler, filter_bar};
use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler, poster_card};
use crate::components::poster_row::{PosterRowInputs, poster_row_with_play};
use crate::components::states::empty_state;
use crate::services::MediaRef;
use crate::services::catalog_service::{CatalogFilters, available_genres};
use crate::services::query_translation::group_search_results;

fn render_result_cell(
    media: &MediaRef,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
    on_play: &PlayHandler,
) -> impl IntoElement {
    let play_target = media.play_target.clone();
    let play_media = media.clone();
    let play = on_play.clone();
    v_flex()
        .gap_2()
        .child(
            poster_card(
                media.clone(),
                watchlisted(&media.id),
                on_open.clone(),
                on_toggle_watchlist.clone(),
            )
            .compact(),
        )
        .when(play_target.is_some(), |this| {
            this.child(
                Button::new(format!("search-play-{}", media.id))
                    .primary()
                    .small()
                    .label("Play")
                    .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
            )
        })
        .when(play_target.is_none(), |this| {
            this.child(
                Button::new(format!("search-play-disabled-{}", media.id))
                    .small()
                    .label("Play")
                    .disabled(true),
            )
        })
}

pub(super) struct SearchReadyInputs<'a> {
    pub(super) results: &'a [MediaRef],
    pub(super) filters: &'a CatalogFilters,
    pub(super) watched_keys: &'a HashSet<String>,
    pub(super) columns: usize,
    pub(super) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(super) on_open: &'a OpenHandler,
    pub(super) on_toggle_watchlist: &'a WatchlistHandler,
    pub(super) on_play: &'a PlayHandler,
    pub(super) on_set_filters: &'a SetFiltersHandler,
}

pub(super) fn ready_header(
    kind: &str,
    query: &str,
    active_filter_count: usize,
    visible_count: usize,
    total_count: usize,
) -> String {
    if active_filter_count > 0 {
        format!(
            "{kind} · “{query}” · {active_filter_count} filters active · showing {visible_count} of {total_count}"
        )
    } else {
        format!("{kind} · “{query}” · showing {visible_count} of {total_count}")
    }
}

pub(super) fn ready_results(
    inputs: &SearchReadyInputs<'_>,
    visible: &[MediaRef],
    cx: &mut App,
) -> Vec<AnyElement> {
    let SearchReadyInputs {
        columns,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        on_play,
        ..
    } = inputs;
    let on_open = *on_open;
    let on_toggle_watchlist = *on_toggle_watchlist;
    let on_play = *on_play;
    let columns = *columns;
    let groups = group_search_results(visible);
    if groups.len() > 1 {
        return groups
            .iter()
            .map(|group| {
                poster_row_with_play(
                    &PosterRowInputs {
                        title: group.label,
                        items: &group.items,
                        watchlisted,
                        on_open,
                        on_toggle_watchlist,
                        on_play: Some(on_play),
                    },
                    cx,
                )
                .into_any_element()
            })
            .collect();
    }
    visible
        .chunks(columns.max(1))
        .map(|chunk| {
            h_flex()
                .items_start()
                .gap_3()
                .children(chunk.iter().map(|media| {
                    render_result_cell(media, watchlisted, on_open, on_toggle_watchlist, on_play)
                        .into_any_element()
                }))
                .into_any_element()
        })
        .collect()
}

pub(super) fn ready_body(
    query: &str,
    kind: &str,
    inputs: &SearchReadyInputs<'_>,
    cx: &mut App,
) -> Vec<AnyElement> {
    let visible = inputs
        .filters
        .apply_with_watched(inputs.results, inputs.watched_keys);
    let mut body = vec![
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(ready_header(
                kind,
                query,
                inputs.filters.active_filter_count(),
                visible.len(),
                inputs.results.len(),
            ))
            .into_any_element(),
    ];
    let genres = available_genres(inputs.results);
    let bar_extras = FilterBarExtras {
        available_genres: &genres,
        presets: &[],
        preset_name_input: None,
        on_save_preset: None,
        on_delete_preset: None,
    };
    body.push(
        filter_bar(
            inputs.filters,
            inputs.on_set_filters,
            "search-filter",
            None,
            &bar_extras,
        )
        .into_any_element(),
    );
    if inputs.results.is_empty() {
        body.push(
            empty_state(
                "No matches",
                "No local copy and no catalog entry matched. Try fewer words, check the spelling, or paste a direct URL.",
                cx,
            )
            .into_any_element(),
        );
    } else if visible.is_empty() {
        body.push(
            empty_state(
                "No matches for these filters",
                "Clear or loosen the filters above to see the other results.",
                cx,
            )
            .into_any_element(),
        );
    } else {
        body.extend(ready_results(inputs, &visible, cx));
    }
    body
}
