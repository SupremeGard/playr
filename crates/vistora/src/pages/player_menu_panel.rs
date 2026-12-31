use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Role, StatefulInteractiveElement as _, Styled as _,
    TestSupportExt as _, deferred, div, px, rems,
};

use crate::motion;
use crate::pages::player::{PlayerHandler, PlayerPresentation};
use crate::state::player_ui_state::{PlayerCommand, PlayerMenuKind, PlayerMenuModel};

mod style;

mod audio_effects;
mod bookmarks;
mod chapters;
mod info;
mod options;
mod subtitle_search;
mod tracks;
mod tracks_audio;
mod tracks_subtitles;
mod video;

use self::audio_effects::audio_effects_panel;
use self::bookmarks::bookmarks_panel;
use self::chapters::chapters_panel;
use self::info::info_panel;
use self::options::options_panel;
use self::subtitle_search::subtitle_search_panel;
use self::tracks::tracks_panel;
use self::video::video_panel;

#[derive(Clone, Copy)]
struct MenuPlacement {
    chrome_height: Pixels,
    width: Pixels,
    max_height: Pixels,
}

struct ActionRowSpec<'a> {
    id: ElementId,
    aria_label: String,
    command: PlayerCommand,
    selected: bool,
    toggle: bool,
    enabled: bool,
    on_command: &'a PlayerHandler,
}

struct IconButtonSpec<'a> {
    id: ElementId,
    icon: IconName,
    aria_label: String,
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

pub(crate) fn menu_elements(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    presentation: &PlayerPresentation,
    cx: &App,
) -> Vec<AnyElement> {
    let chrome_height = presentation
        .chrome_bounds
        .get()
        .map_or(px(0.), |bounds| bounds.size.height);
    let bottom_offset = chrome_height + px(style::MENU_GAP_PX);
    let max_height =
        presentation
            .page_height
            .get()
            .map_or(px(style::MENU_MAX_HEIGHT_PX), |page_height| {
                (page_height - bottom_offset - px(style::MENU_TOP_PX))
                    .max(px(0.0))
                    .min(px(style::MENU_MAX_HEIGHT_PX))
            });
    let placement = MenuPlacement {
        chrome_height,
        width: panel_width(presentation),
        max_height,
    };
    let panel = match model.kind {
        PlayerMenuKind::Tracks if model.subtitle_search_open => subtitle_search_panel(
            model,
            on_command,
            placement,
            presentation.subtitle_search_inputs.as_ref(),
            cx,
        ),
        PlayerMenuKind::Tracks => tracks_panel(model, on_command, placement, cx),
        PlayerMenuKind::Options => options_panel(model, on_command, placement, cx),
        PlayerMenuKind::Chapters => chapters_panel(model, on_command, placement, cx),
        PlayerMenuKind::Video => video_panel(
            model,
            on_command,
            placement,
            presentation.video_filter_input.as_ref(),
            cx,
        ),
        PlayerMenuKind::AudioEffects => {
            let effects = model
                .audio_effects
                .as_ref()
                .expect("audio effects menu model includes effects");
            audio_effects_panel(
                audio_effects::AudioEffectsPanelContext {
                    model,
                    effects,
                    on_command,
                    cx,
                },
                placement,
                presentation.audio_effects_inputs.as_ref(),
            )
        }
        PlayerMenuKind::Info => {
            let info = model
                .info
                .as_ref()
                .expect("info menu model includes media information");
            info_panel(info, on_command, placement, cx)
        }
        PlayerMenuKind::Bookmarks => bookmarks_panel(model, on_command, placement, cx),
    };
    vec![backdrop(on_command, placement.chrome_height), panel]
}

fn panel_width(presentation: &PlayerPresentation) -> Pixels {
    let preferred = px(style::MENU_WIDTH_PX);
    presentation
        .chrome_bounds
        .get()
        .map_or(preferred, |bounds| {
            let available = (bounds.size.width - px(style::MENU_HORIZONTAL_MARGIN_PX)).max(px(0.0));
            preferred.min(available)
        })
}

fn backdrop(on_command: &PlayerHandler, chrome_height: Pixels) -> AnyElement {
    let handler = on_command.clone();
    deferred(
        div()
            .id("player-menu-backdrop")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(chrome_height)
            .on_click(move |_, window, cx| handler(PlayerCommand::CloseMenu, window, cx))
            .test_support(),
    )
    .with_priority(0)
    .into_any_element()
}

fn panel_root(
    id: &'static str,
    aria_label: &'static str,
    placement: MenuPlacement,
    children: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let panel = v_flex()
        .id(id)
        .role(Role::Dialog)
        .aria_label(aria_label)
        .focusable()
        .occlude()
        .absolute()
        .right(px(style::MENU_EDGE_PX))
        .bottom(placement.chrome_height + px(style::MENU_GAP_PX))
        .w(placement.width)
        .max_h(placement.max_height)
        .overflow_y_scroll()
        .rounded(rems(style::MENU_PANEL_RADIUS_REMS))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_lg()
        .p(rems(style::MENU_PANEL_PADDING_REMS))
        .text_size(rems(style::MENU_TEXT_REMS))
        .text_color(cx.theme().foreground)
        .children(children)
        .test_support();
    deferred(panel.with_animation(
        "player-menu-enter",
        Animation::new(Duration::from_millis(120)).with_easing(motion::ease_out),
        gpui_kit::Styled::opacity,
    ))
    .with_priority(1)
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
        .gap(rems(style::MENU_HEADER_GAP_REMS))
        .pt(rems(style::MENU_HEADER_TOP_REMS))
        .pr(rems(style::MENU_HEADER_SIDE_REMS))
        .pb(rems(style::MENU_HEADER_BOTTOM_REMS))
        .pl(rems(style::MENU_HEADER_LEFT_REMS))
        .child(
            h_flex()
                .flex_shrink_0()
                .justify_center()
                .size(rems(style::MENU_BADGE_SIZE_REMS))
                .rounded(rems(style::MENU_BADGE_RADIUS_REMS))
                .bg(cx.theme().primary.alpha(style::MENU_BADGE_ALPHA))
                .child(menu_icon(icon_name, cx.theme().primary)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(1)
                .text_size(rems(style::MENU_TEXT_REMS))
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
                .text_size(rems(style::MENU_SMALL_TEXT_REMS))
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
    let muted = cx.theme().muted_foreground;
    let hover_bg = cx.theme().foreground.alpha(style::MENU_CLOSE_HOVER_ALPHA);
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(cx.theme().transparent)
                .foreground(muted)
                .hover(hover_bg)
                .hover_foreground(cx.theme().foreground)
                .active(hover_bg),
        )
        .flex_shrink_0()
        .justify_center()
        .size(rems(style::MENU_CLOSE_SIZE_REMS))
        .p_0()
        .rounded(px(style::MENU_ROW_RADIUS_REMS * crate::theme::REM_BASE_PX))
        .accessibility_label(aria_label)
        .on_click(move |_, window, cx| handler(PlayerCommand::CloseMenu, window, cx))
        .child(menu_icon(IconName::X, muted))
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
    let background = foreground.alpha(style::MENU_ICON_BUTTON_BG_ALPHA);
    let hover_bg = foreground.alpha(style::MENU_ICON_BUTTON_HOVER_ALPHA);
    let mut button = Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(background)
                .foreground(foreground)
                .hover(hover_bg)
                .hover_foreground(foreground)
                .active(hover_bg),
        )
        .flex_shrink_0()
        .justify_center()
        .size(rems(style::MENU_ICON_BUTTON_SIZE_REMS))
        .p_0()
        .rounded(px(style::MENU_ROW_RADIUS_REMS * crate::theme::REM_BASE_PX))
        .border_1()
        .border_color(foreground.alpha(style::MENU_ICON_BUTTON_BORDER_ALPHA))
        .accessibility_label(aria_label.clone())
        .child(menu_icon(icon_name, foreground));
    if enabled {
        let handler = on_command.clone();
        button = button.on_click(move |_, window, cx| handler(command.clone(), window, cx));
    } else {
        button = button.disabled(true).opacity(style::MENU_DISABLED_OPACITY);
    }
    button.into_any_element()
}

fn action_row(spec: ActionRowSpec<'_>, children: Vec<AnyElement>, cx: &App) -> AnyElement {
    let ActionRowSpec {
        id,
        aria_label,
        command,
        selected,
        toggle,
        enabled,
        on_command,
    } = spec;
    let foreground = cx.theme().foreground;
    let primary = cx.theme().primary;
    let ink = if selected { primary } else { foreground };
    let rest = if selected {
        primary.alpha(style::MENU_SELECTED_ALPHA)
    } else {
        cx.theme().transparent
    };
    let hover_bg = if selected {
        primary.alpha(style::MENU_SELECTED_HOVER_ALPHA)
    } else {
        foreground.alpha(style::MENU_HOVER_ALPHA)
    };
    let mut row = Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rest)
                .foreground(ink)
                .hover(hover_bg)
                .hover_foreground(ink)
                .active(if selected { rest } else { hover_bg }),
        )
        .w_full()
        .min_w_0()
        .h_auto()
        .min_h(rems(style::MENU_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .justify_start()
        .p(rems(style::MENU_ROW_PADDING_REMS))
        .rounded(px(style::MENU_ROW_RADIUS_REMS * crate::theme::REM_BASE_PX))
        .text_size(rems(style::MENU_TEXT_REMS))
        .text_color(ink)
        .when(toggle, |this| this.toggled(selected))
        .accessibility_label(aria_label)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(rems(style::MENU_ROW_GAP_REMS))
                .children(children),
        );
    if enabled {
        let handler = on_command.clone();
        row = row.on_click(move |_, window, cx| handler(command.clone(), window, cx));
    } else {
        row = row.disabled(true).opacity(style::MENU_DISABLED_OPACITY);
    }
    row.into_any_element()
}

fn static_row(
    id: impl Into<ElementId>,
    aria_label: impl Into<gpui_kit::SharedString>,
    children: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    h_flex()
        .id(id.into())
        .role(Role::Note)
        .aria_label(aria_label)
        .w_full()
        .min_w_0()
        .min_h(rems(style::MENU_ROW_MIN_HEIGHT_REMS))
        .flex_shrink_0()
        .gap(rems(style::MENU_ROW_GAP_REMS))
        .p(rems(style::MENU_ROW_PADDING_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .text_size(rems(style::MENU_TEXT_REMS))
        .text_color(cx.theme().foreground)
        .children(children)
        .test_support()
        .into_any_element()
}

fn section_label(label: &'static str, cx: &App) -> AnyElement {
    div()
        .flex_shrink_0()
        .pt(rems(style::MENU_SECTION_TOP_REMS))
        .pb(rems(style::MENU_SECTION_BOTTOM_REMS))
        .px(rems(style::MENU_SECTION_SIDE_REMS))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(label)
        .into_any_element()
}

fn separator(cx: &App) -> AnyElement {
    div()
        .flex_shrink_0()
        .h(rems(style::MENU_SEPARATOR_HEIGHT_REMS))
        .my(rems(style::MENU_SEPARATOR_VERTICAL_REMS))
        .mx(rems(style::MENU_SEPARATOR_SIDE_REMS))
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
    id: impl Into<ElementId>,
    value: impl Into<gpui_kit::SharedString>,
    selected: bool,
    cx: &App,
) -> AnyElement {
    let value = value.into();
    div()
        .id(id.into())
        .role(Role::Label)
        .aria_label(value.clone())
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_size(rems(style::MENU_VALUE_TEXT_REMS))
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
        cx.theme().primary.alpha(style::MENU_PILL_SELECTED_ALPHA)
    } else {
        cx.theme().foreground.alpha(style::MENU_PILL_ALPHA)
    };
    h_flex()
        .id(id)
        .role(Role::Label)
        .aria_label(if on { "On" } else { "Off" })
        .flex_shrink_0()
        .justify_center()
        .min_w(rems(style::MENU_PILL_MIN_WIDTH_REMS))
        .h(rems(style::MENU_PILL_HEIGHT_REMS))
        .px(rems(0.5))
        .rounded_full()
        .bg(background)
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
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
        .size(rems(style::MENU_LETTER_SIZE_REMS))
        .rounded(rems(style::MENU_LETTER_RADIUS_REMS))
        .bg(cx.theme().foreground.alpha(style::MENU_PILL_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .font_bold()
        .text_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .child(letter)
        .into_any_element()
}

fn video_note_box(id: &'static str, text: &str, cx: &App) -> AnyElement {
    div()
        .id(id)
        .role(Role::Note)
        .aria_label(text.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().muted.alpha(style::MENU_SELECTED_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().muted_foreground)
        .child(text.to_string())
        .test_support()
        .into_any_element()
}
