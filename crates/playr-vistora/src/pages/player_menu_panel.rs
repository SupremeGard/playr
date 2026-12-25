use gpui_kit::assets::IconName;
use gpui_kit::base::{A11yDisabledExt as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Role, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, rems,
};

use crate::pages::player::{PlayerHandler, PlayerPresentation};
use crate::player_backend::MenuPresentation;
use crate::state::player_ui_state::{
    PlayerCommand, PlayerMenuChapter, PlayerMenuKind, PlayerMenuModel, PlayerUiState,
    SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL, SUBTITLE_OFFSET_STEP_SECS, format_clock,
};

const MENU_WIDTH_PX: f32 = 300.0;
const MENU_MAX_HEIGHT_PX: f32 = 420.0;
const MENU_HORIZONTAL_MARGIN_PX: f32 = 24.0;
const MENU_EDGE_PX: f32 = 16.0;
const MENU_GAP_PX: f32 = 8.0;
const MENU_PANEL_PADDING_REMS: f32 = 0.5;
const MENU_PANEL_RADIUS_REMS: f32 = 0.875;
const MENU_TEXT_REMS: f32 = 0.8125;
const MENU_SMALL_TEXT_REMS: f32 = 0.6875;
const MENU_VALUE_TEXT_REMS: f32 = 0.75;
const MENU_ROW_MIN_HEIGHT_REMS: f32 = 2.125;
const MENU_ROW_PADDING_REMS: f32 = 0.5;
const MENU_ROW_GAP_REMS: f32 = 0.625;
const MENU_HEADER_GAP_REMS: f32 = 0.5;
const MENU_ROW_RADIUS_REMS: f32 = 0.5;
const MENU_BADGE_SIZE_REMS: f32 = 1.5;
const MENU_BADGE_RADIUS_REMS: f32 = 0.5;
const MENU_CLOSE_SIZE_REMS: f32 = 1.75;
const MENU_ICON_BUTTON_SIZE_REMS: f32 = 1.625;
const MENU_LETTER_SIZE_REMS: f32 = 1.5;
const MENU_LETTER_RADIUS_REMS: f32 = 0.4375;
const MENU_PILL_MIN_WIDTH_REMS: f32 = 2.25;
const MENU_PILL_HEIGHT_REMS: f32 = 1.25;
const MENU_SEPARATOR_HEIGHT_REMS: f32 = 0.0625;
const MENU_SECTION_TOP_REMS: f32 = 0.5;
const MENU_SECTION_BOTTOM_REMS: f32 = 0.25;
const MENU_SECTION_SIDE_REMS: f32 = 0.5;
const MENU_HEADER_TOP_REMS: f32 = 0.125;
const MENU_HEADER_SIDE_REMS: f32 = 0.125;
const MENU_HEADER_LEFT_REMS: f32 = 0.25;
const MENU_HEADER_BOTTOM_REMS: f32 = 0.5;
const MENU_SEPARATOR_VERTICAL_REMS: f32 = 0.375;
const MENU_SEPARATOR_SIDE_REMS: f32 = 0.25;
const MENU_DELAY_VALUE_MIN_WIDTH_REMS: f32 = 2.75;
const MENU_FOOTNOTE_GAP_REMS: f32 = 0.125;
const MENU_NOTE_TOP_REMS: f32 = 0.375;
const MENU_NOTE_SIDE_REMS: f32 = 0.25;
const MENU_NOTE_PADDING_X_REMS: f32 = 0.5;
const MENU_NOTE_PADDING_Y_REMS: f32 = 0.375;
const MENU_CHAPTER_TIME_MIN_WIDTH_REMS: f32 = 3.0;
const MENU_BADGE_ALPHA: f32 = 0.14;
const MENU_SELECTED_ALPHA: f32 = 0.12;
const MENU_SELECTED_HOVER_ALPHA: f32 = 0.16;
const MENU_PILL_ALPHA: f32 = 0.08;
const MENU_PILL_SELECTED_ALPHA: f32 = 0.16;
const MENU_HOVER_ALPHA: f32 = 0.07;
const MENU_CLOSE_HOVER_ALPHA: f32 = 0.08;
const MENU_ICON_BUTTON_BORDER_ALPHA: f32 = 0.12;
const MENU_ICON_BUTTON_BG_ALPHA: f32 = 0.04;
const MENU_ICON_BUTTON_HOVER_ALPHA: f32 = 0.10;
const MENU_DANGER_ALPHA: f32 = 0.12;
const MENU_DISABLED_OPACITY: f32 = 0.45;

#[derive(Clone, Copy)]
struct MenuPlacement {
    chrome_height: Pixels,
    width: Pixels,
}

struct ActionRowSpec<'a> {
    id: ElementId,
    aria_label: String,
    command: PlayerCommand,
    selected: bool,
    enabled: bool,
    on_command: &'a PlayerHandler,
}

struct IconButtonSpec<'a> {
    id: &'static str,
    icon: IconName,
    aria_label: &'static str,
    command: PlayerCommand,
    enabled: bool,
    on_command: &'a PlayerHandler,
}

struct HeaderSpec<'a> {
    title: &'static str,
    icon: IconName,
    meta: Option<(&'static str, String)>,
    close_id: &'static str,
    close_label: &'static str,
    on_command: &'a PlayerHandler,
}

enum LoopMarker {
    A,
    B,
}

pub(crate) fn menu_elements(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    presentation: &PlayerPresentation,
    cx: &App,
) -> Option<Vec<AnyElement>> {
    if presentation.menu != MenuPresentation::GpuiPanel {
        return None;
    }
    let model = state.active_menu_model()?;
    let placement = MenuPlacement {
        chrome_height: presentation
            .chrome_bounds
            .get()
            .map_or(px(0.), |bounds| bounds.size.height),
        width: panel_width(presentation),
    };
    let panel = match model.kind {
        PlayerMenuKind::Tracks => tracks_panel(&model, on_command, placement, cx),
        PlayerMenuKind::Options => options_panel(&model, on_command, placement, cx),
        PlayerMenuKind::Chapters => chapters_panel(&model, on_command, placement, cx),
    };
    Some(vec![backdrop(on_command, placement.chrome_height), panel])
}

fn panel_width(presentation: &PlayerPresentation) -> Pixels {
    let preferred = px(MENU_WIDTH_PX);
    presentation
        .chrome_bounds
        .get()
        .map_or(preferred, |bounds| {
            let available = (bounds.size.width - px(MENU_HORIZONTAL_MARGIN_PX)).max(px(0.0));
            preferred.min(available)
        })
}

fn backdrop(on_command: &PlayerHandler, chrome_height: Pixels) -> AnyElement {
    let handler = on_command.clone();
    div()
        .id("player-menu-backdrop")
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(chrome_height)
        .on_click(move |_, window, cx| handler(PlayerCommand::CloseMenu, window, cx))
        .test_support()
        .into_any_element()
}

fn panel_root(
    id: &'static str,
    aria_label: &'static str,
    placement: MenuPlacement,
    children: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .id(id)
        .role(Role::Dialog)
        .aria_label(aria_label)
        .occlude()
        .absolute()
        .right(px(MENU_EDGE_PX))
        .bottom(placement.chrome_height + px(MENU_GAP_PX))
        .w(placement.width)
        .max_h(px(MENU_MAX_HEIGHT_PX))
        .overflow_y_scroll()
        .rounded(rems(MENU_PANEL_RADIUS_REMS))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_lg()
        .p(rems(MENU_PANEL_PADDING_REMS))
        .text_size(rems(MENU_TEXT_REMS))
        .text_color(cx.theme().foreground)
        .children(children)
        .test_support()
        .into_any_element()
}

fn panel_header(spec: HeaderSpec<'_>, cx: &App) -> AnyElement {
    let HeaderSpec {
        title,
        icon: icon_name,
        meta,
        close_id,
        close_label,
        on_command,
    } = spec;
    let mut header = h_flex()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .gap(rems(MENU_HEADER_GAP_REMS))
        .pt(rems(MENU_HEADER_TOP_REMS))
        .pr(rems(MENU_HEADER_SIDE_REMS))
        .pb(rems(MENU_HEADER_BOTTOM_REMS))
        .pl(rems(MENU_HEADER_LEFT_REMS))
        .child(
            h_flex()
                .flex_shrink_0()
                .justify_center()
                .size(rems(MENU_BADGE_SIZE_REMS))
                .rounded(rems(MENU_BADGE_RADIUS_REMS))
                .bg(cx.theme().primary.alpha(MENU_BADGE_ALPHA))
                .child(menu_icon(icon_name, cx.theme().primary)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(1)
                .text_size(rems(MENU_TEXT_REMS))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title),
        );
    if let Some((meta_id, meta)) = meta {
        header = header.child(
            div()
                .id(meta_id)
                .role(Role::Label)
                .aria_label(meta.clone())
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(rems(MENU_SMALL_TEXT_REMS))
                .text_color(cx.theme().muted_foreground)
                .child(meta)
                .test_support(),
        );
    }
    header
        .child(close_button(close_id, close_label, on_command, cx))
        .into_any_element()
}

fn close_button(
    id: &'static str,
    aria_label: &'static str,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let handler = on_command.clone();
    let hover_bg = cx.theme().foreground.alpha(MENU_CLOSE_HOVER_ALPHA);
    h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .flex_shrink_0()
        .justify_center()
        .size(rems(MENU_CLOSE_SIZE_REMS))
        .rounded(rems(MENU_ROW_RADIUS_REMS))
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .on_click(move |_, window, cx| handler(PlayerCommand::CloseMenu, window, cx))
        .child(menu_icon(IconName::X, cx.theme().muted_foreground))
        .test_support()
        .into_any_element()
}

fn icon_button(spec: IconButtonSpec<'_>, cx: &App) -> AnyElement {
    let IconButtonSpec {
        id,
        icon: icon_name,
        aria_label,
        command,
        enabled,
        on_command,
    } = spec;
    let foreground = cx.theme().foreground;
    let mut button = h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .flex_shrink_0()
        .justify_center()
        .size(rems(MENU_ICON_BUTTON_SIZE_REMS))
        .rounded(rems(MENU_ROW_RADIUS_REMS))
        .border_1()
        .border_color(foreground.alpha(MENU_ICON_BUTTON_BORDER_ALPHA))
        .bg(foreground.alpha(MENU_ICON_BUTTON_BG_ALPHA))
        .child(menu_icon(icon_name, foreground));
    if enabled {
        let handler = on_command.clone();
        let hover_bg = foreground.alpha(MENU_ICON_BUTTON_HOVER_ALPHA);
        button = button
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_click(move |_, window, cx| handler(command.clone(), window, cx));
    } else {
        button = button.opacity(MENU_DISABLED_OPACITY);
    }
    button
        .test_support()
        .a11y_disabled(!enabled)
        .into_any_element()
}

fn action_row(spec: ActionRowSpec<'_>, children: Vec<AnyElement>, cx: &App) -> AnyElement {
    let ActionRowSpec {
        id,
        aria_label,
        command,
        selected,
        enabled,
        on_command,
    } = spec;
    let foreground = cx.theme().foreground;
    let primary = cx.theme().primary;
    let mut row = h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .aria_selected(selected)
        .w_full()
        .min_w_0()
        .min_h(rems(MENU_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .gap(rems(MENU_ROW_GAP_REMS))
        .p(rems(MENU_ROW_PADDING_REMS))
        .rounded(rems(MENU_ROW_RADIUS_REMS))
        .text_size(rems(MENU_TEXT_REMS))
        .text_color(if selected { primary } else { foreground })
        .when(selected, |this| this.bg(primary.alpha(MENU_SELECTED_ALPHA)))
        .children(children);
    if enabled {
        let handler = on_command.clone();
        let hover_bg = if selected {
            primary.alpha(MENU_SELECTED_HOVER_ALPHA)
        } else {
            foreground.alpha(MENU_HOVER_ALPHA)
        };
        row = row
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_click(move |_, window, cx| handler(command.clone(), window, cx));
    } else {
        row = row.opacity(MENU_DISABLED_OPACITY);
    }
    row.test_support()
        .a11y_disabled(!enabled)
        .into_any_element()
}

fn static_row(
    id: &'static str,
    aria_label: impl Into<gpui_kit::SharedString>,
    children: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    h_flex()
        .id(id)
        .role(Role::Note)
        .aria_label(aria_label)
        .w_full()
        .min_w_0()
        .min_h(rems(MENU_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .gap(rems(MENU_ROW_GAP_REMS))
        .p(rems(MENU_ROW_PADDING_REMS))
        .rounded(rems(MENU_ROW_RADIUS_REMS))
        .text_size(rems(MENU_TEXT_REMS))
        .text_color(cx.theme().foreground)
        .children(children)
        .test_support()
        .into_any_element()
}

fn section_label(label: &'static str, cx: &App) -> AnyElement {
    div()
        .flex_shrink_0()
        .pt(rems(MENU_SECTION_TOP_REMS))
        .pb(rems(MENU_SECTION_BOTTOM_REMS))
        .px(rems(MENU_SECTION_SIDE_REMS))
        .text_size(rems(MENU_SMALL_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(label)
        .into_any_element()
}

fn separator(cx: &App) -> AnyElement {
    div()
        .flex_shrink_0()
        .h(rems(MENU_SEPARATOR_HEIGHT_REMS))
        .my(rems(MENU_SEPARATOR_VERTICAL_REMS))
        .mx(rems(MENU_SEPARATOR_SIDE_REMS))
        .bg(cx.theme().border)
        .into_any_element()
}

fn menu_icon(icon: IconName, color: Hsla) -> AnyElement {
    Icon::new(icon)
        .size_4()
        .text_color(color)
        .into_any_element()
}

fn row_label_text(
    label: impl Into<gpui_kit::SharedString>,
    selected: bool,
    cx: &App,
) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .line_clamp(1)
        .text_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().foreground
        })
        .child(label.into())
        .into_any_element()
}

fn value_text(
    id: &'static str,
    value: impl Into<gpui_kit::SharedString>,
    selected: bool,
    cx: &App,
) -> AnyElement {
    let value = value.into();
    div()
        .id(id)
        .role(Role::Label)
        .aria_label(value.clone())
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_size(rems(MENU_VALUE_TEXT_REMS))
        .font_semibold()
        .text_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .child(value)
        .test_support()
        .into_any_element()
}

fn pill(id: &'static str, on: bool, cx: &App) -> AnyElement {
    let color = if on {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let background = if on {
        cx.theme().primary.alpha(MENU_PILL_SELECTED_ALPHA)
    } else {
        cx.theme().foreground.alpha(MENU_PILL_ALPHA)
    };
    h_flex()
        .id(id)
        .role(Role::Label)
        .aria_label(if on { "On" } else { "Off" })
        .flex_shrink_0()
        .justify_center()
        .min_w(rems(MENU_PILL_MIN_WIDTH_REMS))
        .h(rems(MENU_PILL_HEIGHT_REMS))
        .px(rems(0.5))
        .rounded_full()
        .bg(background)
        .text_size(rems(MENU_SMALL_TEXT_REMS))
        .font_semibold()
        .text_color(color)
        .child(if on { "On" } else { "Off" })
        .test_support()
        .into_any_element()
}

fn letter_badge(letter: &'static str, selected: bool, cx: &App) -> AnyElement {
    h_flex()
        .flex_shrink_0()
        .justify_center()
        .size(rems(MENU_LETTER_SIZE_REMS))
        .rounded(rems(MENU_LETTER_RADIUS_REMS))
        .bg(cx.theme().foreground.alpha(MENU_PILL_ALPHA))
        .text_size(rems(MENU_SMALL_TEXT_REMS))
        .font_bold()
        .text_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .child(letter)
        .into_any_element()
}

fn tracks_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let mut children = vec![
        panel_header(
            HeaderSpec {
                title: "Audio & subtitles",
                icon: IconName::Captions,
                meta: None,
                close_id: "player-tracks-close",
                close_label: "Close audio & subtitles",
                on_command,
            },
            cx,
        ),
        section_label("Audio", cx),
        tracks_audio_row(model, on_command, cx),
        separator(cx),
        section_label("Subtitles", cx),
    ];
    children.extend(tracks_subtitle_rows(model, on_command, cx));
    children.push(separator(cx));
    children.push(tracks_load_row(model, on_command, cx));
    panel_root(
        "player-tracks-panel",
        "Audio & subtitles",
        placement,
        children,
        cx,
    )
}

fn tracks_audio_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let Some(label) = model.audio_label.as_deref() else {
        let children = vec![
            menu_icon(IconName::AudioLines, cx.theme().muted_foreground),
            row_label_text("Default audio track", false, cx),
            menu_icon(IconName::Check, cx.theme().primary),
        ];
        return static_row("player-audio-default", "Default audio track", children, cx);
    };
    let children = vec![
        menu_icon(IconName::AudioLines, cx.theme().muted_foreground),
        row_label_text("Audio track", false, cx),
        value_text("player-audio-track-value", label.to_string(), false, cx),
        menu_icon(IconName::ChevronRight, cx.theme().muted_foreground),
    ];
    action_row(
        ActionRowSpec {
            id: "player-cycle-audio-track".into(),
            aria_label: "Audio track".to_string(),
            command: PlayerCommand::CycleAudioTrack,
            selected: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn tracks_subtitle_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    if !model.subtitle_available {
        let children = vec![
            menu_icon(IconName::CaptionsOff, cx.theme().muted_foreground),
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(1)
                .text_color(cx.theme().muted_foreground)
                .child("No subtitles for this video.")
                .into_any_element(),
        ];
        return vec![static_row(
            "player-subtitles-unavailable",
            "No subtitles for this video.",
            children,
            cx,
        )];
    }
    let mut rows = vec![
        subtitles_toggle_row(model, on_command, cx),
        subtitle_delay_row(model, on_command, cx),
        subtitle_size_row(model, on_command, cx),
    ];
    if let Some(note) = model.subtitle_note.as_deref() {
        rows.push(subtitle_note_row(note, cx));
    }
    rows
}

fn subtitles_toggle_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let enabled = model.subtitles_enabled;
    let aria_label = if enabled {
        "Subtitles on"
    } else {
        "Subtitles off"
    };
    let icon_color = if enabled {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let children = vec![
        menu_icon(IconName::Captions, icon_color),
        row_label_text("Subtitles", enabled, cx),
        pill("player-subtitles-state", enabled, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-toggle-subtitles".into(),
            aria_label: aria_label.to_string(),
            command: PlayerCommand::ToggleSubtitles,
            selected: enabled,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_delay_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let offset_value = div()
        .id("player-sub-offset-value")
        .role(Role::Label)
        .aria_label(model.subtitle_offset_label.clone())
        .flex_shrink_0()
        .min_w(rems(MENU_DELAY_VALUE_MIN_WIDTH_REMS))
        .text_center()
        .text_size(rems(MENU_VALUE_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(model.subtitle_offset_label.clone())
        .test_support()
        .into_any_element();
    let earlier = icon_button(
        IconButtonSpec {
            id: "player-sub-offset-earlier",
            icon: IconName::Minus,
            aria_label: SUBTITLE_EARLIER_LABEL,
            command: PlayerCommand::AdjustSubtitleOffset(-SUBTITLE_OFFSET_STEP_SECS),
            enabled: !model.subtitle_offset_earlier_disabled,
            on_command,
        },
        cx,
    );
    let later = icon_button(
        IconButtonSpec {
            id: "player-sub-offset-later",
            icon: IconName::Plus,
            aria_label: SUBTITLE_LATER_LABEL,
            command: PlayerCommand::AdjustSubtitleOffset(SUBTITLE_OFFSET_STEP_SECS),
            enabled: !model.subtitle_offset_later_disabled,
            on_command,
        },
        cx,
    );
    let children = vec![
        row_label_text("Subtitle delay", false, cx),
        offset_value,
        earlier,
        later,
    ];
    static_row("player-subtitle-delay", "Subtitle delay", children, cx)
}

fn subtitle_size_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Type, cx.theme().muted_foreground),
        row_label_text("Text size", false, cx),
        value_text(
            "player-sub-size-value",
            model.subtitle_size_label.clone(),
            false,
            cx,
        ),
    ];
    action_row(
        ActionRowSpec {
            id: "player-sub-size".into(),
            aria_label: "Subtitle size".to_string(),
            command: PlayerCommand::CycleSubtitleSize,
            selected: false,
            enabled: model.can_embed && model.subtitles_enabled,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-subtitle-note")
        .role(Role::Note)
        .aria_label(note.to_string())
        .flex_shrink_0()
        .mt(rems(MENU_NOTE_TOP_REMS))
        .mx(rems(MENU_NOTE_SIDE_REMS))
        .px(rems(MENU_NOTE_PADDING_X_REMS))
        .py(rems(MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().danger.alpha(MENU_DANGER_ALPHA))
        .text_size(rems(MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().danger)
        .child(note.to_string())
        .test_support()
        .into_any_element()
}

fn tracks_load_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::FolderOpen, cx.theme().muted_foreground),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(cx.theme().foreground)
                    .child("Load subtitle file…"),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child("SRT, VTT, ASS, SSA, or SUB"),
            )
            .into_any_element(),
    ];
    action_row(
        ActionRowSpec {
            id: "player-load-subtitle".into(),
            aria_label: "Load subtitle file".to_string(),
            command: PlayerCommand::PickSubtitleFile,
            selected: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn options_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let children = vec![
        panel_header(
            HeaderSpec {
                title: "Playback options",
                icon: IconName::SlidersHorizontal,
                meta: None,
                close_id: "player-options-close",
                close_label: "Close playback options",
                on_command,
            },
            cx,
        ),
        section_label("A–B loop", cx),
        loop_marker_row(model, on_command, LoopMarker::A, cx),
        loop_marker_row(model, on_command, LoopMarker::B, cx),
        loop_clear_row(model, on_command, cx),
        loop_status_box(model, cx),
    ];
    panel_root(
        "player-options-panel",
        "Playback options",
        placement,
        children,
        cx,
    )
}

fn loop_marker_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    marker: LoopMarker,
    cx: &App,
) -> AnyElement {
    let (id, letter, label, aria_label, value_id, value, selected, command) = match marker {
        LoopMarker::A => (
            "player-loop-set-a",
            "A",
            "Set A",
            "Set loop A",
            "player-loop-a-value",
            model.loop_a_label.clone(),
            model.loop_a.is_some(),
            PlayerCommand::SetLoopA,
        ),
        LoopMarker::B => (
            "player-loop-set-b",
            "B",
            "Set B",
            "Set loop B",
            "player-loop-b-value",
            model.loop_b_label.clone(),
            model.loop_b.is_some(),
            PlayerCommand::SetLoopB,
        ),
    };
    let mut children = vec![
        letter_badge(letter, selected, cx),
        row_label_text(label, selected, cx),
    ];
    if let Some(value) = value {
        children.push(value_text(value_id, value, selected, cx));
    }
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn loop_clear_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::X, cx.theme().muted_foreground),
        row_label_text("Clear loop", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-loop-clear".into(),
            aria_label: "Clear loop".to_string(),
            command: PlayerCommand::ClearLoop,
            selected: false,
            enabled: model.can_embed && (model.loop_a.is_some() || model.loop_b.is_some()),
            on_command,
        },
        children,
        cx,
    )
}

fn loop_status_box(model: &PlayerMenuModel, cx: &App) -> AnyElement {
    let active = model.loop_status.is_some();
    let text = model
        .loop_status
        .clone()
        .unwrap_or_else(|| "Set A, then B, to repeat a section.".to_string());
    let text_color = if active {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    div()
        .id("player-loop-status")
        .role(Role::Status)
        .aria_label(text.clone())
        .flex_shrink_0()
        .mt(rems(MENU_NOTE_TOP_REMS))
        .mx(rems(MENU_NOTE_SIDE_REMS))
        .px(rems(MENU_NOTE_PADDING_X_REMS))
        .py(rems(MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(MENU_ROW_RADIUS_REMS))
        .when(active, |this| {
            this.bg(cx.theme().primary.alpha(MENU_SELECTED_ALPHA))
        })
        .when(active, gpui_kit::base::StyledExt::font_semibold)
        .text_size(rems(MENU_SMALL_TEXT_REMS))
        .text_color(text_color)
        .child(text)
        .test_support()
        .into_any_element()
}

fn chapters_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let count = model.chapters.len();
    let suffix = if count == 1 { "chapter" } else { "chapters" };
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
            .min_w(rems(MENU_CHAPTER_TIME_MIN_WIDTH_REMS))
            .whitespace_nowrap()
            .text_size(rems(MENU_VALUE_TEXT_REMS))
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
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}
