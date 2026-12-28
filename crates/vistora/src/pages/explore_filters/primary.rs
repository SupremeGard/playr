use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::popover::Popover;
use gpui_kit::{Anchor, AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, rems};

use crate::components::controls::{chip, neutral_chip};
use crate::components::filter_bar::SetFiltersHandler;
use crate::services::catalog_service::{
    CatalogFilters, ExploreSource, sanitize_genres, sort_label,
};

use super::super::explore::source_button_id;
use super::{
    AdvancedFiltersInputs, FILTERS_PANEL_MAX_HEIGHT_REMS, FILTERS_PANEL_NARROW_MAX_HEIGHT_REMS,
    PrimaryControlsInputs, advanced_filters, filters_panel_width_rems,
};

fn source_chips(inputs: &PrimaryControlsInputs<'_>, cx: &mut App) -> AnyElement {
    let mut row = h_flex().items_center().gap(rems(0.5)).flex_wrap();
    for tab in [
        ExploreSource::Library,
        ExploreSource::Trending,
        ExploreSource::Popular,
    ] {
        let handler = inputs.on_set_source.clone();
        row = row.child(
            chip(
                source_button_id(tab),
                tab.label(),
                tab == inputs.source,
                move |_, window, cx| handler(tab, window, cx),
                cx,
            )
            .into_any_element(),
        );
    }
    row.into_any_element()
}

fn genre_chips(inputs: &PrimaryControlsInputs<'_>, cx: &mut App) -> AnyElement {
    let selected = sanitize_genres(&inputs.filters.genres);
    let mut row = h_flex().items_center().gap(rems(0.5)).flex_wrap();
    let mut all_next = inputs.filters.clone();
    all_next.genres.clear();
    let all_handler = inputs.on_set_filters.clone();
    row = row.child(
        chip(
            "explore-genre-all",
            "All",
            selected.is_empty(),
            move |_, window, cx| all_handler(all_next.clone(), window, cx),
            cx,
        )
        .into_any_element(),
    );
    for genre in inputs.available_genres {
        let is_selected = selected.len() == 1 && selected[0].eq_ignore_ascii_case(genre);
        let mut next = inputs.filters.clone();
        next.genres = if is_selected {
            Vec::new()
        } else {
            vec![genre.clone()]
        };
        let handler = inputs.on_set_filters.clone();
        row = row.child(
            chip(
                format!("explore-genre-chip-{genre}"),
                genre.clone(),
                is_selected,
                move |_, window, cx| handler(next.clone(), window, cx),
                cx,
            )
            .into_any_element(),
        );
    }
    row.into_any_element()
}

fn sort_chip(
    source: ExploreSource,
    filters: &CatalogFilters,
    on_set: &SetFiltersHandler,
    cx: &mut App,
) -> Button {
    let label = sort_label(Some(source), filters.sort);
    let mut next = filters.clone();
    next.sort = filters.sort.next();
    let handler = on_set.clone();
    neutral_chip("explore-sort", label, cx)
        .tooltip("Change sort order")
        .on_click(move |_, window, cx| handler(next.clone(), window, cx))
}

fn filters_toggle(inputs: &PrimaryControlsInputs<'_>, cx: &mut App) -> Button {
    let label = if inputs.active_filter_count > 0 {
        format!("Filters · {}", inputs.active_filter_count)
    } else {
        "Filters".to_string()
    };
    let accessible = if inputs.filters_visible {
        "Hide filters"
    } else {
        "Show filters"
    };
    let open = inputs.filters_visible;
    let foreground = cx.theme().foreground;
    let cream = cx.theme().button_primary;
    let dark = cx.theme().button_primary_foreground;
    let (fill, ink, hover, hover_ink, border) = if open {
        (cream, dark, cx.theme().button_primary_hover, dark, cream)
    } else {
        (
            cx.theme().popover,
            foreground,
            cx.theme().secondary,
            foreground,
            cx.theme().border,
        )
    };
    Button::new("explore-filters-toggle")
        .custom(
            ButtonCustomVariant::new(cx)
                .color(fill)
                .foreground(ink)
                .hover(hover)
                .hover_foreground(hover_ink)
                .active(hover),
        )
        .bg(fill)
        .text_color(ink)
        .border_1()
        .border_color(border)
        .rounded_full_style(cx)
        .h(rems(2.25))
        .px(rems(0.875))
        .font_semibold()
        .icon(IconName::SlidersHorizontal)
        .label(label)
        .toggled(open)
        .aria_expanded(open)
        .track_focus(inputs.filters_focus)
        .accessibility_label(accessible)
        .tooltip(accessible)
}

fn filters_popover(inputs: &PrimaryControlsInputs<'_>, narrow: bool, cx: &mut App) -> Popover {
    let currently_visible = inputs.filters_visible;
    let toggle = inputs.on_toggle_filters.clone();
    let trigger = filters_toggle(inputs, cx);
    let filters = inputs.filters.clone();
    let presets = inputs.presets.to_vec();
    let available_genres = inputs.available_genres.to_vec();
    let preset_name_input = inputs.preset_name_input.clone();
    let on_set_filters = inputs.on_set_filters.clone();
    let on_save_preset = inputs.on_save_preset.clone();
    let on_delete_preset = inputs.on_delete_preset.clone();
    let close_toggle = inputs.on_toggle_filters.clone();
    let width_rems = filters_panel_width_rems(inputs.viewport_width, narrow);
    let max_height_rems = if narrow {
        FILTERS_PANEL_NARROW_MAX_HEIGHT_REMS
    } else {
        FILTERS_PANEL_MAX_HEIGHT_REMS
    };
    Popover::new("explore-filters-popover")
        .anchor(Anchor::TopRight)
        .offset(rems(0.5).to_pixels(cx.theme().font_size))
        .appearance(false)
        .open(currently_visible)
        .on_open_change(move |open, window, cx| {
            if *open != currently_visible {
                toggle(window, cx);
            }
        })
        .trigger(trigger)
        .content(move |_, _, cx| {
            advanced_filters(
                &AdvancedFiltersInputs {
                    filters: &filters,
                    presets: &presets,
                    preset_name_input: &preset_name_input,
                    available_genres: &available_genres,
                    on_set_filters: &on_set_filters,
                    on_save_preset: &on_save_preset,
                    on_delete_preset: &on_delete_preset,
                    on_toggle_filters: &close_toggle,
                    width_rems,
                    max_height_rems,
                },
                cx,
            )
        })
}

pub(crate) fn primary_controls(
    inputs: &PrimaryControlsInputs<'_>,
    narrow: bool,
    cx: &mut App,
) -> impl IntoElement {
    let sources = source_chips(inputs, cx);
    let genres = genre_chips(inputs, cx);
    let sort = sort_chip(inputs.source, inputs.filters, inputs.on_set_filters, cx);
    let filters = filters_popover(inputs, narrow, cx);
    let search = Input::new(inputs.query_input)
        .id("explore-query")
        .aria_label("Search within movies")
        .h(rems(2.25))
        .cleanable(true);
    if narrow {
        v_flex()
            .w_full()
            .min_w_0()
            .gap(rems(0.75))
            .child(sources)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(rems(0.5))
                    .child(div().flex_1().min_w_0().child(search))
                    .child(filters),
            )
            .child(genres)
            .child(h_flex().w_full().justify_end().child(sort))
    } else {
        v_flex()
            .w_full()
            .min_w_0()
            .gap(rems(0.75))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap(rems(0.5))
                    .flex_wrap()
                    .child(sources)
                    .child(div().flex_1())
                    .child(div().w(rems(14.0)).min_w_0().child(search))
                    .child(filters),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(rems(0.5))
                    .flex_wrap()
                    .child(div().flex_1().min_w_0().child(genres))
                    .child(sort),
            )
    }
}
