use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::{
    INFO_EMPTY_MESSAGE, INFO_PANEL_TITLE, PlayerMenuInfo, PlayerMenuInfoRow,
};

use super::style;
use super::{HeaderSpec, MenuPlacement, panel_header, panel_root, section_label};

pub(super) fn info_panel(
    info: &PlayerMenuInfo,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let mut children = vec![panel_header(
        HeaderSpec {
            title: INFO_PANEL_TITLE,
            icon: IconName::Info,
            meta: None,
            close_id: "player-info-close",
            close_label: "Close media information",
            on_command,
        },
        cx,
    )];
    if info.is_empty() {
        children.push(info_empty_row(cx));
    } else {
        for group in &info.groups {
            children.push(section_label(group.title, cx));
            for row in &group.rows {
                children.push(info_row(row, cx));
            }
        }
    }
    panel_root(
        "player-info-panel",
        INFO_PANEL_TITLE,
        placement,
        children,
        cx,
    )
}

fn info_row(row: &PlayerMenuInfoRow, cx: &App) -> AnyElement {
    h_flex()
        .id(format!("player-info-row-{}", row.id))
        .role(Role::Label)
        .aria_label(row.aria_label.clone())
        .w_full()
        .min_w_0()
        .min_h(rems(style::MENU_INFO_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .items_start()
        .gap(rems(style::MENU_INFO_ROW_GAP_REMS))
        .px(rems(style::MENU_ROW_PADDING_REMS))
        .py(rems(style::MENU_INFO_ROW_PADDING_Y_REMS))
        .text_size(rems(style::MENU_VALUE_TEXT_REMS))
        .child(
            div()
                .flex_shrink_0()
                .text_color(cx.theme().muted_foreground)
                .child(row.label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(row.value.clone()),
        )
        .test_support()
        .into_any_element()
}

fn info_empty_row(cx: &App) -> AnyElement {
    h_flex()
        .id("player-info-empty")
        .role(Role::Note)
        .aria_label(INFO_EMPTY_MESSAGE)
        .w_full()
        .min_w_0()
        .min_h(rems(style::MENU_INFO_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .items_center()
        .px(rems(style::MENU_ROW_PADDING_REMS))
        .py(rems(style::MENU_INFO_ROW_PADDING_Y_REMS))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().muted_foreground)
        .child(INFO_EMPTY_MESSAGE)
        .test_support()
        .into_any_element()
}
