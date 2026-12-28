use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::components::controls::{chip, neutral_chip, popover_panel};
use crate::components::filter_bar::{DeletePresetHandler, SetFiltersHandler};
use crate::services::catalog_service::{
    CLEAR_FILTERS_LABEL, CatalogFilters, FilterPreset, SAVE_PRESET_LABEL, delete_preset_label,
};

use super::groups::{availability_group, group_label, kind_group, quality_group, status_group};
use super::{
    AdvancedFiltersInputs, FILTERS_CHIP_HEIGHT_REMS, FILTERS_CHIP_PADDING_REMS,
    ToggleFiltersHandler,
};

fn preset_apply_chip(
    index: usize,
    preset: &FilterPreset,
    active: bool,
    on_set: &SetFiltersHandler,
    cx: &mut App,
) -> AnyElement {
    let handler = on_set.clone();
    let next = preset.filters.clone();
    chip(
        format!("explore-preset-{index}"),
        preset.name.clone(),
        active,
        move |_, window, cx| handler(next.clone(), window, cx),
        cx,
    )
    .h(rems(FILTERS_CHIP_HEIGHT_REMS))
    .px(rems(FILTERS_CHIP_PADDING_REMS))
    .into_any_element()
}

fn preset_delete_button(index: usize, name: &str, on_delete: &DeletePresetHandler) -> AnyElement {
    let handler = on_delete.clone();
    let name_owned = name.to_string();
    let label = delete_preset_label(name);
    Button::new(format!("explore-preset-delete-{index}"))
        .ghost()
        .small()
        .icon(IconName::X)
        .accessibility_label(label.clone())
        .tooltip(label)
        .on_click(move |_, window, cx| handler(&name_owned, window, cx))
        .into_any_element()
}

fn presets_section(inputs: &AdvancedFiltersInputs<'_>, cx: &mut App) -> AnyElement {
    let mut section = v_flex()
        .gap(rems(0.5))
        .w_full()
        .min_w_0()
        .child(group_label("Presets", cx));
    if !inputs.presets.is_empty() {
        let mut row = h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .gap(rems(0.5))
            .flex_wrap();
        for (index, preset) in inputs.presets.iter().enumerate() {
            let active = preset.filters == *inputs.filters;
            row = row.child(
                h_flex()
                    .items_center()
                    .gap(rems(0.125))
                    .child(preset_apply_chip(
                        index,
                        preset,
                        active,
                        inputs.on_set_filters,
                        cx,
                    ))
                    .child(preset_delete_button(
                        index,
                        &preset.name,
                        inputs.on_delete_preset,
                    )),
            );
        }
        section = section.child(row);
    }
    let input = inputs.preset_name_input.clone();
    let current = inputs.filters.clone();
    let on_save = inputs.on_save_preset.clone();
    let save_row = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(rems(0.5))
        .child(
            div().flex_1().min_w(rems(9.0)).child(
                Input::new(&input)
                    .id("explore-preset-name")
                    .aria_label("Preset name")
                    .h(rems(2.25)),
            ),
        )
        .child(
            neutral_chip("explore-preset-save", SAVE_PRESET_LABEL, cx)
                .h(rems(2.25))
                .px(rems(FILTERS_CHIP_PADDING_REMS))
                .on_click(move |_, window, cx| {
                    let name = input.read(cx).value().to_string();
                    on_save(name, current.clone(), window, cx);
                }),
        );
    section.child(save_row).into_any_element()
}

fn clear_button(on_set: &SetFiltersHandler) -> Button {
    let handler = on_set.clone();
    Button::new("explore-clear")
        .ghost()
        .small()
        .label(CLEAR_FILTERS_LABEL)
        .accessibility_label(CLEAR_FILTERS_LABEL)
        .tooltip("Reset all filters and search")
        .on_click(move |_, window, cx| {
            handler(CatalogFilters::default(), window, cx);
        })
}

fn close_button(on_toggle: &ToggleFiltersHandler) -> Button {
    let handler = on_toggle.clone();
    Button::new("explore-filters-close")
        .ghost()
        .small()
        .icon(IconName::X)
        .accessibility_label("Close filters")
        .tooltip("Close filters")
        .on_click(move |_, window, cx| handler(window, cx))
}

fn filters_header(inputs: &AdvancedFiltersInputs<'_>, cx: &App) -> AnyElement {
    let active = inputs.filters.active_filter_count();
    let mut header = h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(rems(0.5))
        .pb(rems(0.75))
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .id("explore-filters-heading")
                .role(Role::Heading)
                .aria_label("Filters")
                .test_support()
                .text_size(rems(1.0))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Filters"),
        );
    if active > 0 {
        let count_text = format!("{active} active");
        header = header.child(
            div()
                .id("explore-filters-active-count")
                .role(Role::Note)
                .aria_label(count_text.clone())
                .test_support()
                .text_size(rems(0.75))
                .font_medium()
                .text_color(cx.theme().muted_foreground)
                .child(count_text),
        );
    }
    header
        .child(div().flex_1())
        .child(clear_button(inputs.on_set_filters))
        .child(close_button(inputs.on_toggle_filters))
        .into_any_element()
}

pub(crate) fn advanced_filters(inputs: &AdvancedFiltersInputs<'_>, cx: &mut App) -> AnyElement {
    let header = filters_header(inputs, cx);
    let groups = v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(0.75))
        .child(kind_group(inputs, cx))
        .child(quality_group(inputs, cx))
        .child(status_group(inputs, cx))
        .child(availability_group(inputs, cx))
        .child(presets_section(inputs, cx));
    popover_panel(cx)
        .id("explore-filters-panel")
        .aria_label("Movie filters")
        .test_support()
        .w(rems(inputs.width_rems))
        .max_w(rems(inputs.width_rems))
        .max_h(rems(inputs.max_height_rems))
        .min_w_0()
        .gap(rems(0.75))
        .p_4()
        .overflow_y_scroll()
        .child(header)
        .child(groups)
        .into_any_element()
}
