use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, FocusTrapElement as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, FocusHandle, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, rems,
};

use crate::state::player_shortcuts::{ShortcutOverlayEntry, ShortcutOverlayGroup};
use crate::theme::{HIT_TARGET_MIN_PX, RADIUS_CARD_REMS};

pub(crate) type ShortcutOverlayCloseHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct ShortcutOverlayInputs<'a> {
    pub(crate) groups: &'a [ShortcutOverlayGroup],
    pub(crate) scroll: &'a ScrollHandle,
    pub(crate) focus: &'a FocusHandle,
    pub(crate) viewport_height: f32,
    pub(crate) on_close: ShortcutOverlayCloseHandler,
}

fn key_chip(label: &str, cx: &App) -> AnyElement {
    div()
        .px(rems(0.5))
        .py(rems(0.125))
        .rounded(rems(0.375))
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().foreground)
        .whitespace_nowrap()
        .child(label.to_string())
        .into_any_element()
}

fn entry_row(entry: &ShortcutOverlayEntry, cx: &App) -> AnyElement {
    let keys_label = entry.keys.join(" · ");
    h_flex()
        .id(format!("shortcuts-overlay-row-{}", entry.action.id()))
        .test_support()
        .role(Role::Label)
        .aria_label(format!("{}: {}", entry.label, keys_label))
        .w_full()
        .items_center()
        .gap_3()
        .py(rems(0.25))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(entry.label.clone()),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .flex_wrap()
                .justify_end()
                .gap_1()
                .children(entry.keys.iter().map(|key| key_chip(key, cx))),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_lines,
    reason = "overlay composes backdrop, focus-trapped panel, header, close control, and grouped shortcut rows in one builder"
)]
pub(crate) fn render(inputs: &ShortcutOverlayInputs<'_>, cx: &mut App) -> AnyElement {
    let ShortcutOverlayInputs {
        groups,
        scroll,
        focus,
        viewport_height,
        on_close,
    } = inputs;
    let backdrop_close = Rc::clone(on_close);
    let close_button_handler = Rc::clone(on_close);
    let max_height_px = (viewport_height * 0.82).max(200.0);

    let mut body = v_flex()
        .id("shortcuts-overlay-scroll")
        .test_support()
        .flex_1()
        .min_h_0()
        .gap_3()
        .overflow_y_scroll()
        .track_scroll(scroll);
    if groups.is_empty() {
        body = body.child(
            div()
                .id("shortcuts-overlay-empty")
                .test_support()
                .role(Role::Note)
                .aria_label("No shortcuts are bound")
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("No shortcuts are bound. Reset the preset in Settings."),
        );
    } else {
        for group in *groups {
            let mut section = v_flex()
                .id(format!("shortcuts-group-{}", group.group.slug()))
                .gap_1()
                .child(
                    div()
                        .id(format!("shortcuts-group-heading-{}", group.group.slug()))
                        .role(Role::Heading)
                        .aria_label(group.title.to_string())
                        .pt_1()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().primary)
                        .child(group.title.to_string()),
                );
            for entry in &group.entries {
                section = section.child(entry_row(entry, cx));
            }
            body = body.child(section);
        }
    }

    let panel = v_flex()
        .id("shortcuts-overlay-content")
        .test_support()
        .aria_label("Keyboard shortcuts")
        .role(Role::Dialog)
        .focus_trap("shortcuts-overlay-panel", focus)
        .occlude()
        .w_full()
        .max_w(rems(44.0))
        .max_h(px(max_height_px))
        .gap_3()
        .p_4()
        .rounded(rems(RADIUS_CARD_REMS))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_lg()
        .text_color(cx.theme().foreground)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            h_flex()
                .w_full()
                .items_center()
                .gap_3()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .text_lg()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child("Keyboard shortcuts"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("Press ? or Esc to close. Rebind keys in Settings."),
                        ),
                )
                .child(
                    Button::new("shortcuts-overlay-close")
                        .ghost()
                        .small()
                        .icon(IconName::X)
                        .w(px(HIT_TARGET_MIN_PX))
                        .h(px(HIT_TARGET_MIN_PX))
                        .accessibility_label("Close keyboard shortcuts")
                        .tooltip("Close (Esc)")
                        .on_click(move |_, window, cx| close_button_handler(window, cx)),
                ),
        )
        .child(body);

    div()
        .id("shortcuts-overlay-backdrop")
        .test_support()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p(rems(2.0))
        .bg(cx.theme().background.alpha(0.78))
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            backdrop_close(window, cx);
        })
        .child(panel)
        .into_any_element()
}
