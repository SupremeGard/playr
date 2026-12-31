use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::pages::player::PlayerHandler;
use crate::services::text::plural;
use crate::state::player_ui_state::{PlayerCommand, PlayerMenuBookmark, PlayerMenuModel};

use super::style;
use super::{
    ActionRowSpec, HeaderSpec, IconButtonSpec, MenuPlacement, action_row, icon_button, menu_icon,
    panel_header, panel_root, row_label_text, static_row,
};

pub(super) fn bookmarks_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let count = model.bookmarks.len();
    let suffix = plural(count == 1, "bookmark", "bookmarks");
    let meta = format!("{count} {suffix}");
    let mut children = vec![
        panel_header(
            HeaderSpec {
                title: "Bookmarks",
                icon: IconName::Bookmark,
                meta: Some(("player-bookmarks-count", meta)),
                close_id: "player-bookmarks-close",
                close_label: "Close bookmarks",
                on_command,
            },
            cx,
        ),
        bookmark_add_row(model, on_command, cx),
    ];
    if let Some(note) = model.bookmark_note.as_deref() {
        children.push(bookmark_note_row(note, cx));
    }
    if model.bookmarks.is_empty() {
        let empty_text = if model.bookmark_source_available {
            "No bookmarks for this video."
        } else {
            "No source to bookmark."
        };
        let empty_children = vec![
            menu_icon(IconName::Bookmark, cx.theme().muted_foreground),
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(2)
                .text_color(cx.theme().muted_foreground)
                .child(empty_text)
                .into_any_element(),
        ];
        children.push(static_row(
            "player-bookmarks-empty",
            empty_text,
            empty_children,
            cx,
        ));
    } else {
        for bookmark in &model.bookmarks {
            children.push(bookmark_row(bookmark, model, on_command, cx));
        }
    }
    children.push(bookmarks_hint_row(model, cx));
    panel_root(
        "player-bookmarks-panel",
        "Bookmarks",
        placement,
        children,
        cx,
    )
}

fn bookmark_add_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::BookmarkPlus, cx.theme().muted_foreground),
        row_label_text("Add bookmark", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-bookmark-add".into(),
            aria_label: model.bookmark_add_aria_label.clone(),
            command: PlayerCommand::AddBookmark,
            selected: false,
            toggle: false,
            enabled: model.can_embed
                && model.bookmarks_panel_available
                && model.bookmark_source_available,
            on_command,
        },
        children,
        cx,
    )
}

fn bookmark_row(
    bookmark: &PlayerMenuBookmark,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let jump_children = vec![
        div()
            .flex_shrink_0()
            .min_w(rems(style::MENU_CHAPTER_TIME_MIN_WIDTH_REMS))
            .whitespace_nowrap()
            .text_size(rems(style::MENU_VALUE_TEXT_REMS))
            .font_semibold()
            .text_color(cx.theme().muted_foreground)
            .child(bookmark.time_label.clone())
            .into_any_element(),
        div()
            .flex_1()
            .min_w_0()
            .line_clamp(1)
            .text_color(cx.theme().foreground)
            .child(bookmark.label.clone())
            .into_any_element(),
    ];
    let jump = action_row(
        ActionRowSpec {
            id: format!("player-bookmark-{}", bookmark.index).into(),
            aria_label: bookmark.aria_label.clone(),
            command: PlayerCommand::JumpBookmark(bookmark.index),
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        jump_children,
        cx,
    );
    let remove = icon_button(
        IconButtonSpec {
            id: format!("player-bookmark-remove-{}", bookmark.index).into(),
            icon: IconName::Trash,
            aria_label: bookmark.remove_aria_label(),
            command: PlayerCommand::RemoveBookmark(bookmark.index),
            enabled: model.can_embed,
            on_command,
        },
        cx,
    );
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
        .child(div().flex_1().min_w_0().child(jump))
        .child(remove)
        .into_any_element()
}

fn bookmark_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-bookmarks-note")
        .role(Role::Note)
        .aria_label(note.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().primary)
        .child(note.to_string())
        .test_support()
        .into_any_element()
}

fn bookmarks_hint_row(model: &PlayerMenuModel, cx: &App) -> AnyElement {
    let hint = if model.bookmark_source_available {
        "Press Shift+B or choose Add bookmark to save the current position."
    } else {
        "Start playback to add bookmarks."
    };
    div()
        .id("player-bookmarks-hint")
        .role(Role::Note)
        .aria_label(hint.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().muted_foreground)
        .line_clamp(3)
        .child(hint)
        .test_support()
        .into_any_element()
}
