//! Command palette panel (issue #54): the filter input plus the visible
//! command rows. Pure presentation over a [`PaletteCommand`] list and the
//! visible-id order from `services::command_palette`; the shell owns the
//! input entity, selection state, focus, and dispatch.
//!
//! Placement is the shell's video-bounds decision (see `app.rs`): this
//! panel is a row in the root column, never an absolutely-positioned
//! overlay, so it can never paint inside the native WebView rect.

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
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use crate::vistora::services::command_palette::{PaletteCommand, PaletteState};

/// Run-a-command callback (owned by the shell): receives the command id.
pub(crate) type PaletteRunHandler = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Render the palette panel: filter input, then one clickable row per
/// visible command (selected row highlighted), or an honest empty line.
pub(crate) fn render(
    input: &Entity<InputState>,
    commands: &[PaletteCommand],
    state: &PaletteState,
    on_run: PaletteRunHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut panel = v_flex()
        .id("command-palette")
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

    if state.visible_ids().is_empty() {
        panel = panel.child(
            div()
                .id("palette-empty")
                .px_2()
                .py_1()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No matching commands"),
        );
        return panel.test_support();
    }

    for (index, id) in state.visible_ids().iter().enumerate() {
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
        panel = panel.child(row.test_support());
    }
    panel.test_support()
}
