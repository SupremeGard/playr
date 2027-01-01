use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, ElementId, IntoElement, ParentElement as _, Styled as _, div, rems,
};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::PlayerCommand;

use super::style;
use super::{
    ActionRowSpec, IconButtonSpec, action_row, icon_button, menu_icon, row_label_text, static_row,
    value_text,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RowIconTone {
    Muted,
    FollowSelection,
}

pub(super) struct ValueRowSpec<'a> {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) aria_label: &'static str,
    pub(super) value_id: &'static str,
    pub(super) value: &'a str,
    pub(super) icon: IconName,
    pub(super) icon_tone: RowIconTone,
    pub(super) selected: bool,
    pub(super) toggle: bool,
    pub(super) enabled: bool,
    pub(super) command: PlayerCommand,
    pub(super) on_command: &'a PlayerHandler,
}

pub(super) struct StepRowSpec<'a> {
    pub(super) row_id: ElementId,
    pub(super) label: &'a str,
    pub(super) aria_label: &'a str,
    pub(super) value_id: ElementId,
    pub(super) value: &'a str,
    pub(super) decrement_id: ElementId,
    pub(super) decrement_label: &'a str,
    pub(super) decrement_command: PlayerCommand,
    pub(super) decrement_enabled: bool,
    pub(super) increment_id: ElementId,
    pub(super) increment_label: &'a str,
    pub(super) increment_command: PlayerCommand,
    pub(super) increment_enabled: bool,
    pub(super) icon: IconName,
    pub(super) on_command: &'a PlayerHandler,
}

pub(super) struct LabeledInputSpec<'a> {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) aria_label: &'static str,
    pub(super) input: &'a gpui_kit::Entity<InputState>,
}

pub(super) fn menu_value_row(spec: ValueRowSpec<'_>, cx: &App) -> AnyElement {
    let ValueRowSpec {
        id,
        label,
        aria_label,
        value_id,
        value,
        icon,
        icon_tone,
        selected,
        toggle,
        enabled,
        command,
        on_command,
    } = spec;
    let icon_color = if matches!(icon_tone, RowIconTone::FollowSelection) && selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let children = vec![
        menu_icon(icon, icon_color),
        row_label_text(label, selected, cx),
        value_text(value_id, value, selected, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected,
            toggle,
            enabled,
            on_command,
        },
        children,
        cx,
    )
}

pub(super) fn menu_step_row(spec: StepRowSpec<'_>, cx: &App) -> AnyElement {
    let StepRowSpec {
        row_id,
        label,
        aria_label,
        value_id,
        value,
        decrement_id,
        decrement_label,
        decrement_command,
        decrement_enabled,
        increment_id,
        increment_label,
        increment_command,
        increment_enabled,
        icon,
        on_command,
    } = spec;
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
        value_text(value_id, value, false, cx),
        icon_button(
            IconButtonSpec {
                id: decrement_id,
                icon: IconName::Minus,
                aria_label: decrement_label.to_string(),
                command: decrement_command,
                enabled: decrement_enabled,
                on_command,
            },
            cx,
        ),
        icon_button(
            IconButtonSpec {
                id: increment_id,
                icon: IconName::Plus,
                aria_label: increment_label.to_string(),
                command: increment_command,
                enabled: increment_enabled,
                on_command,
            },
            cx,
        ),
    ];
    static_row(row_id, aria_label.to_string(), children, cx)
}

pub(super) fn labeled_input_block(spec: LabeledInputSpec<'_>, cx: &App) -> AnyElement {
    let LabeledInputSpec {
        id,
        label,
        aria_label,
        input,
    } = spec;
    v_flex()
        .flex_shrink_0()
        .w_full()
        .min_w_0()
        .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
        .px(rems(style::MENU_SECTION_SIDE_REMS))
        .pt(rems(style::MENU_SECTION_TOP_REMS))
        .child(
            div()
                .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(Input::new(input).id(id).aria_label(aria_label))
        .into_any_element()
}
