use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, rems};

use crate::pages::player::PlayerHandler;
use crate::services::text::plural;
use crate::state::player_ui_state::{
    PlayerCommand, PlayerMenuChapter, PlayerMenuModel, format_clock,
};

use super::style;
use super::{
    ActionRowSpec, HeaderSpec, MenuPlacement, action_row, menu_icon, panel_header, panel_root,
    static_row,
};

pub(super) fn chapters_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let count = model.chapters.len();
    let suffix = plural(count == 1, "chapter", "chapters");
    let meta = format!("{count} {suffix}");
    let mut children = vec![panel_header(
        HeaderSpec {
            title: "Chapters",
            icon: IconName::List,
            meta: Some(("player-chapters-count", meta)),
            close_id: "player-chapters-close",
            close_label: "Close chapters",
            on_command,
        },
        cx,
    )];
    if model.chapters.is_empty() {
        let empty_children = vec![
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(1)
                .text_color(cx.theme().muted_foreground)
                .child("No chapters available.")
                .into_any_element(),
        ];
        children.push(static_row(
            "player-chapters-empty",
            "No chapters available.",
            empty_children,
            cx,
        ));
    } else {
        for (index, chapter) in model.chapters.iter().enumerate() {
            children.push(chapter_row(index, chapter, model, on_command, cx));
        }
    }
    panel_root("player-chapter-list", "Chapters", placement, children, cx)
}

fn chapter_row(
    index: usize,
    chapter: &PlayerMenuChapter,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let current = model.current_chapter == Some(index);
    let time_label = format_clock(chapter.start_secs);
    let aria_label = format!("{time_label} {}", chapter.title);
    let time_color = if current {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        div()
            .flex_shrink_0()
            .min_w(rems(style::MENU_CHAPTER_TIME_MIN_WIDTH_REMS))
            .whitespace_nowrap()
            .text_size(rems(style::MENU_VALUE_TEXT_REMS))
            .font_semibold()
            .text_color(time_color)
            .child(time_label)
            .into_any_element(),
        div()
            .flex_1()
            .min_w_0()
            .line_clamp(1)
            .when(current, gpui_kit::base::StyledExt::font_semibold)
            .text_color(if current {
                cx.theme().primary
            } else {
                cx.theme().foreground
            })
            .child(chapter.title.clone())
            .into_any_element(),
    ];
    if current {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-chapter-{index}").into(),
            aria_label,
            command: PlayerCommand::SeekTo(chapter.start_secs),
            selected: current,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}
