use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, ElementId, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, deferred, div, px, rems,
};

use crate::motion;
use crate::pages::player::{PlayerHandler, PlayerPresentation};
use crate::state::player_ui_state::{PlayerCommand, PlayerMenuKind, PlayerMenuModel};
use crate::theme::RADIUS_POPOVER_REMS;

#[cfg(test)]
use crate::state::player_ui_state::INFO_PANEL_TITLE;
#[cfg(all(test, feature = "vistora-tests"))]
use gpui_kit::component::input::InputState;

mod style;

mod audio_effects;
mod bookmarks;
mod chapters;
mod chrome;
mod info;
mod options;
mod rows;
mod subtitle_search;
mod tracks;
mod tracks_audio;
mod tracks_subtitles;
mod video;

use self::audio_effects::audio_effects_panel;
use self::bookmarks::bookmarks_panel;
use self::chapters::chapters_panel;
pub(crate) use self::chrome::{PLAYER_MENU_CHROME, PlayerMenuChrome};
use self::chrome::{menu_header, menu_panel_root};
use self::info::info_panel;
use self::options::options_panel;
use self::rows::{
    LabeledInputSpec, RowIconTone, StepRowSpec, ValueRowSpec, labeled_input_block, menu_step_row,
    menu_value_row,
};
use self::subtitle_search::subtitle_search_panel;
use self::tracks::tracks_panel;
use self::video::video_panel;

#[derive(Clone, Copy)]
struct MenuPlacement {
    chrome_height: Pixels,
    left: Pixels,
    width: Pixels,
    max_height: Pixels,
}

pub(crate) fn menu_chrome(kind: PlayerMenuKind) -> &'static PlayerMenuChrome {
    PLAYER_MENU_CHROME
        .iter()
        .find(|chrome| chrome.kind == kind)
        .expect("player menu chrome table covers every menu kind")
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
    let width = panel_width(presentation);
    let left = menu_panel_left(
        presentation.viewport_size.width,
        width,
        presentation.menu_trigger_bounds.for_kind(model.kind).get(),
    );
    let placement = MenuPlacement {
        chrome_height,
        left,
        width,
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
    let available = (presentation.viewport_size.width - px(style::MENU_EDGE_PX * 2.0)).max(px(0.0));
    preferred.min(available)
}

fn menu_panel_left(
    viewport_width: Pixels,
    panel_width: Pixels,
    trigger_bounds: Option<Bounds<Pixels>>,
) -> Pixels {
    let edge = px(style::MENU_EDGE_PX);
    let max_left = (viewport_width - panel_width - edge).max(edge);
    let preferred = trigger_bounds.map_or(viewport_width - panel_width - edge, |bounds| {
        bounds.center().x - panel_width * 0.5
    });
    preferred.max(edge).min(max_left)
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
        .left(placement.left)
        .bottom(placement.chrome_height + px(style::MENU_GAP_PX))
        .w(placement.width)
        .max_h(placement.max_height)
        .overflow_y_scroll()
        .rounded(rems(RADIUS_POPOVER_REMS))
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
) -> Button {
    let handler = on_command.clone();
    let muted = cx.theme().muted_foreground;
    let hover_bg = cx.theme().foreground.alpha(style::MENU_CLOSE_HOVER_ALPHA);
    let button = Button::new(id)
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
        .p_0();
    gpui_kit::Styled::rounded(button, rems(style::MENU_ROW_RADIUS_REMS))
        .accessibility_label(aria_label)
        .on_click(move |_, window, cx| handler(PlayerCommand::CloseMenu, window, cx))
        .child(menu_icon(IconName::X, muted))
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
    let button = Button::new(id)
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
        .p_0();
    let mut button = gpui_kit::Styled::rounded(button, rems(style::MENU_ROW_RADIUS_REMS))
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
    let row = Button::new(id)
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
        .p(rems(style::MENU_ROW_PADDING_REMS));
    let mut row = gpui_kit::Styled::rounded(row, rems(style::MENU_ROW_RADIUS_REMS))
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuNoteTone {
    Subtle,
    Hint,
    Info,
    Danger,
    Active,
    Inactive,
}

struct MenuNoteSpec<'a> {
    id: &'static str,
    role: Role,
    tone: MenuNoteTone,
    text: &'a str,
    aria_label: Option<&'a str>,
    line_clamp: Option<usize>,
}

impl<'a> MenuNoteSpec<'a> {
    const fn new(id: &'static str, role: Role, tone: MenuNoteTone, text: &'a str) -> Self {
        Self {
            id,
            role,
            tone,
            text,
            aria_label: None,
            line_clamp: None,
        }
    }

    const fn aria_label(mut self, aria_label: &'a str) -> Self {
        self.aria_label = Some(aria_label);
        self
    }

    const fn line_clamp(mut self, line_clamp: usize) -> Self {
        self.line_clamp = Some(line_clamp);
        self
    }
}

fn menu_note_box(spec: MenuNoteSpec<'_>, cx: &App) -> AnyElement {
    let MenuNoteSpec {
        id,
        role,
        tone,
        text,
        aria_label,
        line_clamp,
    } = spec;
    let text = gpui_kit::SharedString::from(text);
    let aria_label = aria_label.map_or_else(|| text.clone(), gpui_kit::SharedString::from);
    let mut note = div()
        .id(id)
        .role(role)
        .aria_label(aria_label)
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS));
    note = match tone {
        MenuNoteTone::Subtle => note
            .rounded(rems(style::MENU_ROW_RADIUS_REMS))
            .bg(cx.theme().muted.alpha(style::MENU_SELECTED_ALPHA))
            .text_color(cx.theme().muted_foreground),
        MenuNoteTone::Hint => note.text_color(cx.theme().muted_foreground),
        MenuNoteTone::Info => note
            .rounded(rems(style::MENU_ROW_RADIUS_REMS))
            .bg(cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA))
            .text_color(cx.theme().primary),
        MenuNoteTone::Danger => note
            .rounded(rems(style::MENU_ROW_RADIUS_REMS))
            .bg(cx.theme().danger.alpha(style::MENU_DANGER_ALPHA))
            .text_color(cx.theme().danger),
        MenuNoteTone::Active => note
            .rounded(rems(style::MENU_ROW_RADIUS_REMS))
            .bg(cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA))
            .font_semibold()
            .text_color(cx.theme().primary),
        MenuNoteTone::Inactive => note
            .rounded(rems(style::MENU_ROW_RADIUS_REMS))
            .text_color(cx.theme().muted_foreground),
    };
    if let Some(lines) = line_clamp {
        note = note.line_clamp(lines);
    }
    note.child(text).test_support().into_any_element()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrackRowHighlight {
    Unselected,
    Selected,
}

fn two_line_row_content(
    label: impl Into<gpui_kit::SharedString>,
    detail: impl Into<gpui_kit::SharedString>,
    label_color: Hsla,
    cx: &App,
) -> AnyElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
        .child(
            div()
                .line_clamp(1)
                .text_color(label_color)
                .child(label.into())
                .into_any_element(),
        )
        .child(
            div()
                .line_clamp(1)
                .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                .text_color(cx.theme().muted_foreground)
                .child(detail.into())
                .into_any_element(),
        )
        .into_any_element()
}

fn track_row_content(
    icon: IconName,
    label: &str,
    detail: &str,
    highlight: TrackRowHighlight,
    cx: &App,
) -> Vec<AnyElement> {
    let (icon_color, label_color) = match highlight {
        TrackRowHighlight::Unselected => (cx.theme().muted_foreground, cx.theme().foreground),
        TrackRowHighlight::Selected => (cx.theme().primary, cx.theme().primary),
    };
    let mut children = vec![
        menu_icon(icon, icon_color),
        two_line_row_content(label, detail, label_color, cx),
    ];
    if matches!(highlight, TrackRowHighlight::Selected) {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    children
}

struct DelayRowSpec<'a> {
    row_id: &'static str,
    aria_label: &'static str,
    label: &'static str,
    value_id: &'static str,
    value: &'a str,
    earlier_id: &'static str,
    earlier_aria_label: &'a str,
    earlier_command: PlayerCommand,
    earlier_enabled: bool,
    later_id: &'static str,
    later_aria_label: &'a str,
    later_command: PlayerCommand,
    later_enabled: bool,
    on_command: &'a PlayerHandler,
}

fn delay_row(spec: DelayRowSpec<'_>, cx: &App) -> AnyElement {
    let DelayRowSpec {
        row_id,
        aria_label,
        label,
        value_id,
        value,
        earlier_id,
        earlier_aria_label,
        earlier_command,
        earlier_enabled,
        later_id,
        later_aria_label,
        later_command,
        later_enabled,
        on_command,
    } = spec;
    let value = div()
        .id(value_id)
        .role(Role::Label)
        .aria_label(value.to_string())
        .flex_shrink_0()
        .min_w(rems(style::MENU_DELAY_VALUE_MIN_WIDTH_REMS))
        .text_center()
        .text_size(rems(style::MENU_VALUE_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(value.to_string())
        .test_support()
        .into_any_element();
    let earlier = icon_button(
        IconButtonSpec {
            id: earlier_id.into(),
            icon: IconName::Minus,
            aria_label: earlier_aria_label.to_string(),
            command: earlier_command,
            enabled: earlier_enabled,
            on_command,
        },
        cx,
    );
    let later = icon_button(
        IconButtonSpec {
            id: later_id.into(),
            icon: IconName::Plus,
            aria_label: later_aria_label.to_string(),
            command: later_command,
            enabled: later_enabled,
            on_command,
        },
        cx,
    );
    let children = vec![row_label_text(label, false, cx), value, earlier, later];
    static_row(row_id, aria_label, children, cx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, size};

    #[test]
    fn player_menu_chrome_covers_every_menu_kind() {
        let expected = [
            PlayerMenuChrome {
                kind: PlayerMenuKind::Tracks,
                title: "Audio & subtitles",
                icon: IconName::Captions,
                toggle_id: "player-toggle-tracks",
                close_id: "player-tracks-close",
                close_label: "Close audio & subtitles",
                panel_id: "player-tracks-panel",
            },
            PlayerMenuChrome {
                kind: PlayerMenuKind::Options,
                title: "Playback options",
                icon: IconName::SlidersHorizontal,
                toggle_id: "player-toggle-options",
                close_id: "player-options-close",
                close_label: "Close playback options",
                panel_id: "player-options-panel",
            },
            PlayerMenuChrome {
                kind: PlayerMenuKind::Chapters,
                title: "Chapters",
                icon: IconName::List,
                toggle_id: "player-toggle-chapters",
                close_id: "player-chapters-close",
                close_label: "Close chapters",
                panel_id: "player-chapter-list",
            },
            PlayerMenuChrome {
                kind: PlayerMenuKind::Video,
                title: "Video adjustments",
                icon: IconName::Clapperboard,
                toggle_id: "player-toggle-video",
                close_id: "player-video-close",
                close_label: "Close video adjustments",
                panel_id: "player-video-panel",
            },
            PlayerMenuChrome {
                kind: PlayerMenuKind::AudioEffects,
                title: "Audio effects",
                icon: IconName::AudioLines,
                toggle_id: "player-toggle-audio-effects",
                close_id: "player-audio-effects-close",
                close_label: "Close audio effects",
                panel_id: "player-audio-effects-panel",
            },
            PlayerMenuChrome {
                kind: PlayerMenuKind::Info,
                title: INFO_PANEL_TITLE,
                icon: IconName::Info,
                toggle_id: "player-toggle-info",
                close_id: "player-info-close",
                close_label: "Close media information",
                panel_id: "player-info-panel",
            },
            PlayerMenuChrome {
                kind: PlayerMenuKind::Bookmarks,
                title: "Bookmarks",
                icon: IconName::Bookmark,
                toggle_id: "player-toggle-bookmarks",
                close_id: "player-bookmarks-close",
                close_label: "Close bookmarks",
                panel_id: "player-bookmarks-panel",
            },
        ];
        assert_eq!(PLAYER_MENU_CHROME, expected);
        for chrome in &expected {
            assert_eq!(menu_chrome(chrome.kind), chrome);
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn menu_note_tones_and_row_helpers_construct_with_theme(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|app| {
            gpui_kit::init(app);
            crate::theme::apply(app);
            for (tone, id, text) in [
                (MenuNoteTone::Subtle, "test-note-subtle", "Subtle"),
                (MenuNoteTone::Hint, "test-note-hint", "Hint"),
                (MenuNoteTone::Info, "test-note-info", "Info"),
                (MenuNoteTone::Danger, "test-note-danger", "Danger"),
                (MenuNoteTone::Active, "test-note-active", "Active"),
                (MenuNoteTone::Inactive, "test-note-inactive", "Inactive"),
            ] {
                let _ = menu_note_box(
                    MenuNoteSpec::new(id, Role::Note, tone, text).line_clamp(3),
                    app,
                );
            }
            let _ = two_line_row_content("Label", "Detail", app.theme().foreground, app);
            let _ = track_row_content(
                IconName::AudioLines,
                "Label",
                "Detail",
                TrackRowHighlight::Selected,
                app,
            );
            let handler: PlayerHandler = std::rc::Rc::new(|_, _, _| {});
            let _ = menu_value_row(
                ValueRowSpec {
                    id: "test-value-selected",
                    label: "Value selected",
                    aria_label: "Value selected",
                    value_id: "test-value-selected-value",
                    value: "On",
                    icon: IconName::Volume2,
                    icon_tone: RowIconTone::FollowSelection,
                    selected: true,
                    toggle: true,
                    enabled: true,
                    command: PlayerCommand::ToggleSubtitles,
                    on_command: &handler,
                },
                app,
            );
            let _ = menu_step_row(
                StepRowSpec {
                    row_id: "test-step".into(),
                    label: "Step",
                    aria_label: "Step row",
                    value_id: "test-step-value".into(),
                    value: "+1",
                    decrement_id: "test-step-decrement".into(),
                    decrement_label: "Decrease step",
                    decrement_command: PlayerCommand::AdjustAudioDelay(-0.05),
                    decrement_enabled: false,
                    increment_id: "test-step-increment".into(),
                    increment_label: "Increase step",
                    increment_command: PlayerCommand::AdjustAudioDelay(0.05),
                    increment_enabled: true,
                    icon: IconName::Type,
                    on_command: &handler,
                },
                app,
            );
            let _ = delay_row(
                DelayRowSpec {
                    row_id: "test-delay",
                    aria_label: "Delay",
                    label: "Delay",
                    value_id: "test-delay-value",
                    value: "+0.0s",
                    earlier_id: "test-delay-earlier",
                    earlier_aria_label: "Earlier",
                    earlier_command: PlayerCommand::AdjustAudioDelay(-0.05),
                    earlier_enabled: true,
                    later_id: "test-delay-later",
                    later_aria_label: "Later",
                    later_command: PlayerCommand::AdjustAudioDelay(0.05),
                    later_enabled: true,
                    on_command: &handler,
                },
                app,
            );
        });
    }

    #[cfg(feature = "vistora-tests")]
    struct RowHarness {
        input: gpui_kit::Entity<InputState>,
        commands: std::rc::Rc<std::cell::RefCell<Vec<PlayerCommand>>>,
    }

    #[cfg(feature = "vistora-tests")]
    impl gpui_kit::Render for RowHarness {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let queries = std::rc::Rc::clone(&self.commands);
            let handler: PlayerHandler = std::rc::Rc::new(move |command, _, _| {
                queries.borrow_mut().push(command);
            });
            v_flex()
                .child(menu_value_row(
                    ValueRowSpec {
                        id: "test-value-selected",
                        label: "Value selected",
                        aria_label: "Value selected",
                        value_id: "test-value-selected-value",
                        value: "On",
                        icon: IconName::Volume2,
                        icon_tone: RowIconTone::FollowSelection,
                        selected: true,
                        toggle: true,
                        enabled: true,
                        command: PlayerCommand::ToggleSubtitles,
                        on_command: &handler,
                    },
                    cx,
                ))
                .child(menu_value_row(
                    ValueRowSpec {
                        id: "test-value-disabled",
                        label: "Value disabled",
                        aria_label: "Value disabled",
                        value_id: "test-value-disabled-value",
                        value: "Off",
                        icon: IconName::Type,
                        icon_tone: RowIconTone::Muted,
                        selected: false,
                        toggle: false,
                        enabled: false,
                        command: PlayerCommand::CycleSubtitleSize,
                        on_command: &handler,
                    },
                    cx,
                ))
                .child(menu_step_row(
                    StepRowSpec {
                        row_id: "test-step".into(),
                        label: "Step",
                        aria_label: "Step row",
                        value_id: "test-step-value".into(),
                        value: "+1",
                        decrement_id: "test-step-decrement".into(),
                        decrement_label: "Decrease step",
                        decrement_command: PlayerCommand::AdjustAudioDelay(-0.05),
                        decrement_enabled: false,
                        increment_id: "test-step-increment".into(),
                        increment_label: "Increase step",
                        increment_command: PlayerCommand::AdjustAudioDelay(0.05),
                        increment_enabled: true,
                        icon: IconName::Type,
                        on_command: &handler,
                    },
                    cx,
                ))
                .child(labeled_input_block(
                    LabeledInputSpec {
                        id: "test-labeled-input",
                        label: "Label",
                        aria_label: "Accessible label",
                        input: &self.input,
                    },
                    cx,
                ))
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn menu_value_step_and_input_helpers_preserve_behavior(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::AppContext as _;
        use gpui_kit::Size;
        use gpui_kit::base::Root;
        use gpui_kit::test::TestWindowExt as _;

        cx.update(|app| {
            gpui_kit::init(app);
            crate::theme::apply(app);
        });
        let commands = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let commands_for_view = std::rc::Rc::clone(&commands);
        let handle = cx.open_window(Size::new(px(600.), px(600.)), |window, cx| {
            let input = cx.new(|cx| InputState::new(window, cx));
            let view = cx.new(|_| RowHarness {
                input,
                commands: commands_for_view,
            });
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("test-value-selected").label(),
                Some("Value selected")
            );
            assert_eq!(window.find("test-value-selected").checked(), Some(true));
            assert_eq!(window.find("test-value-selected-value").label(), Some("On"));
            assert_eq!(window.find("test-value-disabled").disabled(), Some(true));
            assert_eq!(window.find("test-value-disabled").checked(), None);
            assert_eq!(
                window.find("test-value-disabled").label(),
                Some("Value disabled")
            );
            assert_eq!(
                window.find("test-value-disabled-value").label(),
                Some("Off")
            );
            assert_eq!(window.find("test-step").label(), Some("Step row"));
            assert_eq!(window.find("test-step-value").label(), Some("+1"));
            assert_eq!(window.find("test-step-decrement").disabled(), Some(true));
            assert_ne!(window.find("test-step-increment").disabled(), Some(true));
            assert_eq!(
                window.find("test-step-decrement").label(),
                Some("Decrease step")
            );
            assert_eq!(
                window.find("test-step-increment").label(),
                Some("Increase step")
            );
            assert_eq!(
                window.find("test-labeled-input").label(),
                Some("Accessible label")
            );

            window.click("test-value-selected", cx);
            window.click("test-value-disabled", cx);
            window.click("test-step-decrement", cx);
            window.click("test-step-increment", cx);
            window.render_frame(cx);
        })
        .expect("render value, step, and input helper test");
        assert_eq!(
            *commands.borrow(),
            vec![
                PlayerCommand::ToggleSubtitles,
                PlayerCommand::AdjustAudioDelay(0.05),
            ]
        );
    }

    #[test]
    fn player_menu_placement_constants_stay_unchanged() {
        assert_eq!(style::MENU_WIDTH_PX, 300.0);
        assert_eq!(style::MENU_MAX_HEIGHT_PX, 420.0);
        assert_eq!(style::MENU_EDGE_PX, 16.0);
        assert_eq!(style::MENU_TOP_PX, 8.0);
        assert_eq!(style::MENU_GAP_PX, 8.0);
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn menu_row_radius_scales_with_text_zoom(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::Styled as _;

        cx.update(|app| {
            gpui_kit::init(app);
            crate::theme::apply(app);
            let handler: PlayerHandler = std::rc::Rc::new(|_, _, _| {});
            let mut close = close_button("radius-close", "Close", &handler, app);
            let top_left = close
                .style()
                .corner_radii
                .top_left
                .expect("menu row top-left radius");
            assert_eq!(
                top_left.to_pixels(px(crate::theme::text_scale_font_px(100))),
                px(8.0)
            );
            assert_eq!(
                top_left.to_pixels(px(crate::theme::text_scale_font_px(150))),
                px(12.0)
            );
            assert_eq!(
                close
                    .style()
                    .corner_radii
                    .bottom_right
                    .expect("menu row bottom-right radius")
                    .to_pixels(px(crate::theme::text_scale_font_px(100))),
                px(8.0)
            );
        });
    }

    fn trigger(left: f32, width: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(left), px(0.0)),
            size: size(px(width), px(44.0)),
        }
    }

    #[test]
    fn menu_panel_left_centers_on_trigger_and_clamps_to_viewport() {
        let width = px(style::MENU_WIDTH_PX);
        assert_eq!(
            menu_panel_left(px(1280.0), width, Some(trigger(735.0, 44.0))),
            px(607.0)
        );
        assert_eq!(
            menu_panel_left(px(1280.0), width, Some(trigger(0.0, 44.0))),
            px(style::MENU_EDGE_PX),
            "far-left trigger clamps to the leading edge"
        );
        assert_eq!(
            menu_panel_left(px(1280.0), width, Some(trigger(1236.0, 44.0))),
            px(1280.0 - style::MENU_WIDTH_PX - style::MENU_EDGE_PX),
            "far-right trigger clamps to the trailing edge"
        );
        assert_eq!(
            menu_panel_left(px(1280.0), width, None),
            px(1280.0 - style::MENU_WIDTH_PX - style::MENU_EDGE_PX),
            "missing trigger bounds fall back to the trailing edge"
        );
    }

    #[test]
    fn menu_panel_left_handles_compact_viewport_margins() {
        let width = px(style::MENU_WIDTH_PX);
        assert_eq!(
            menu_panel_left(px(390.0), width, Some(trigger(80.0, 44.0))),
            px(style::MENU_EDGE_PX)
        );
        assert_eq!(
            menu_panel_left(px(390.0), width, Some(trigger(300.0, 44.0))),
            px(390.0 - style::MENU_WIDTH_PX - style::MENU_EDGE_PX)
        );
        assert_eq!(
            menu_panel_left(px(320.0), px(288.0), Some(trigger(160.0, 44.0))),
            px(style::MENU_EDGE_PX)
        );
    }
}
