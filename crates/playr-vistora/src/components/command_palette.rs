use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};

use crate::services::command_palette::{PaletteCommand, PaletteState};
use crate::theme::layout_row_panel_max_height_rems;

pub(crate) type PaletteRunHandler = Rc<dyn Fn(String, &mut Window, &mut App)>;

pub(crate) struct PaletteInputs<'a> {
    pub(crate) input: &'a Entity<InputState>,
    pub(crate) commands: &'a [PaletteCommand],
    pub(crate) state: &'a PaletteState,
    pub(crate) scroll: &'a ScrollHandle,
    pub(crate) viewport_height: f32,
}

pub(crate) fn render(
    inputs: &PaletteInputs<'_>,
    on_run: PaletteRunHandler,
    cx: &mut App,
) -> impl IntoElement {
    let PaletteInputs {
        input,
        commands,
        state,
        scroll,
        viewport_height,
    } = *inputs;
    let panel = v_flex()
        .id("command-palette")
        .max_h(rems(layout_row_panel_max_height_rems(viewport_height)))
        .flex_shrink_0()
        .gap_2()
        .px_4()
        .py_3()
        .bg(cx.theme().secondary)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex().items_center().gap_2().child(
                div().flex_1().min_w_0().child(
                    Input::new(input)
                        .id("palette-input")
                        .prefix(Icon::new(IconName::Search).small()),
                ),
            ),
        );

    let mut list = v_flex()
        .id("command-palette-list")
        .flex_1()
        .min_h_0()
        .gap_2()
        .restrict_scroll_to_axis()
        .track_scroll(scroll)
        .overflow_y_scroll();

    let visible_ids = state.visible_ids();
    if visible_ids.is_empty() {
        list = list.child(
            div()
                .id("palette-empty")
                .px_2()
                .py_1()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No matching commands"),
        );
    } else {
        for (index, id) in visible_ids.iter().enumerate() {
            let Some(command) = commands.iter().find(|candidate| &candidate.id == id) else {
                continue;
            };
            let selected = index == state.selected_index();
            let run = Rc::clone(&on_run);
            let run_id = command.id.clone();
            let row = h_flex()
                .id(format!("palette-item-{}", command.id))
                .items_center()
                .gap_3()
                .px_2()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .when(selected, |row| row.bg(cx.theme().background))
                .on_click(move |_, window, cx| run(run_id.clone(), window, cx))
                .child(
                    div()
                        .text_xs()
                        .w_32()
                        .flex_shrink_0()
                        .text_color(cx.theme().muted_foreground)
                        .child(command.category.label().to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(cx.theme().foreground)
                        .child(command.title.clone()),
                )
                .when(selected, |row| {
                    row.child(div().text_xs().text_color(cx.theme().primary).child("↵"))
                });
            list = list.child(row.test_support());
        }
    }
    panel.child(list).test_support()
}
