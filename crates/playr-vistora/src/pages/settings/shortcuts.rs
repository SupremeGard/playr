use std::rc::Rc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _};
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};

use crate::services::playback::player_keymap::{
    KeyChord, ShortcutAction, ShortcutGroup, ShortcutSettings,
};
use crate::state::player_shortcuts::{
    ShortcutEditingState, ShortcutFeedback, ShortcutFeedbackKind,
};
use crate::theme::HIT_TARGET_MIN_PX;

use super::SettingsHandler;

pub(super) const SHORTCUTS_HELP: &str = "Shortcuts apply while the player owns keyboard focus; text fields, modals, the palette, and the PIN gate keep their keys. Choose the Vistora, mpv-inspired, or VLC-inspired preset, then rebind any action: press a key to capture it, Escape cancels capture, and reserved keys (Escape, Tab, Enter, Backspace, / for header search, text editing, quit, palette) are rejected. A key already used elsewhere is reassigned to the edited action and removed from its old owner; Unbind clears an action and Reset restores that action from the current preset. Changes preview immediately in the player and are saved with SAVE SETTINGS. Press ? in the player to open the shortcuts overlay; wheel seeking and volume are unchanged.";

pub(crate) type ShortcutActionHandler = Rc<dyn Fn(ShortcutAction, &mut Window, &mut App)>;
type WindowActionHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub(crate) struct ShortcutSettingsHandlers {
    pub(crate) cycle_preset: SettingsHandler,
    pub(crate) reset_all: SettingsHandler,
    pub(crate) rebind: ShortcutActionHandler,
    pub(crate) unbind: ShortcutActionHandler,
    pub(crate) reset: ShortcutActionHandler,
    pub(crate) cancel_capture: SettingsHandler,
}

fn window_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    accessibility_label: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    handler: WindowActionHandler,
) -> Button {
    Button::new(id)
        .small()
        .label(label)
        .h(px(HIT_TARGET_MIN_PX))
        .min_w(px(HIT_TARGET_MIN_PX))
        .px(rems(1.0))
        .accessibility_label(accessibility_label)
        .tooltip(tooltip)
        .on_click(move |_, window, cx| handler(window, cx))
}

fn feedback_row(feedback: &ShortcutFeedback, cx: &App) -> AnyElement {
    let (color, role) = match feedback.kind {
        ShortcutFeedbackKind::Info => (cx.theme().muted_foreground, Role::Status),
        ShortcutFeedbackKind::Conflict => (cx.theme().primary, Role::Note),
        ShortcutFeedbackKind::Error => (cx.theme().danger, Role::Note),
    };
    div()
        .id("settings-shortcut-feedback")
        .test_support()
        .role(role)
        .aria_label(feedback.text.clone())
        .w_full()
        .text_xs()
        .text_color(color)
        .child(feedback.text.clone())
        .into_any_element()
}

fn key_chips(action: ShortcutAction, keys: &[String], cx: &App) -> AnyElement {
    let joined = if keys.is_empty() {
        "Unbound".to_string()
    } else {
        keys.join(" · ")
    };
    let mut row = h_flex()
        .id(format!("settings-shortcut-keys-{}", action.id()))
        .test_support()
        .role(Role::Label)
        .aria_label(format!("{}: {joined}", action.label()))
        .flex_wrap()
        .items_center()
        .gap_1()
        .min_w_0();
    if keys.is_empty() {
        row = row.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Unbound"),
        );
    } else {
        for key in keys {
            row = row.child(
                div()
                    .px(rems(0.5))
                    .py(rems(0.125))
                    .rounded(rems(0.375))
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .whitespace_nowrap()
                    .child(key.clone()),
            );
        }
    }
    row.into_any_element()
}

fn action_row(
    action: ShortcutAction,
    settings: &ShortcutSettings,
    editing: &ShortcutEditingState,
    handlers: &ShortcutSettingsHandlers,
    cx: &App,
) -> AnyElement {
    let slug = action.id();
    let label = action.label();
    let keys: Vec<String> = settings
        .bindings_for(action)
        .iter()
        .map(KeyChord::label)
        .collect();
    let capturing = editing.is_capturing(action);
    let bound = !keys.is_empty();

    let rebind_handler = Rc::clone(&handlers.rebind);
    let unbind_handler = Rc::clone(&handlers.unbind);
    let reset_handler = Rc::clone(&handlers.reset);
    let rebind_action = action;
    let unbind_action = action;
    let reset_action = action;

    let mut rebind = window_button(
        format!("settings-shortcut-rebind-{slug}"),
        if capturing {
            "Press a key…".to_string()
        } else {
            "Rebind".to_string()
        },
        if capturing {
            format!("Capturing a key for {label}. Press a key or Escape to cancel")
        } else {
            format!("Rebind {label}")
        },
        "Set a new shortcut key",
        Rc::new(move |window, cx| rebind_handler(rebind_action, window, cx)),
    );
    if capturing {
        rebind = rebind.primary();
    }
    let unbind = window_button(
        format!("settings-shortcut-unbind-{slug}"),
        "Unbind".to_string(),
        format!("Unbind {label}"),
        "Remove this shortcut binding",
        Rc::new(move |window, cx| unbind_handler(unbind_action, window, cx)),
    )
    .disabled(!bound);
    let reset = window_button(
        format!("settings-shortcut-reset-{slug}"),
        "Reset".to_string(),
        format!("Reset {label} to preset default"),
        "Reset this shortcut to the preset default",
        Rc::new(move |window, cx| reset_handler(reset_action, window, cx)),
    );

    h_flex()
        .id(format!("settings-shortcut-row-{slug}"))
        .test_support()
        .flex_wrap()
        .items_center()
        .gap_2()
        .w_full()
        .p_2()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(if capturing {
            cx.theme().primary
        } else {
            cx.theme().border
        })
        .child(
            div()
                .id(format!("settings-shortcut-label-{slug}"))
                .test_support()
                .flex_1()
                .min_w(rems(10.0))
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(label),
        )
        .child(key_chips(action, &keys, cx))
        .child(
            h_flex()
                .flex_shrink_0()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(rebind)
                .child(unbind)
                .child(reset),
        )
        .into_any_element()
}

#[expect(
    clippy::too_many_lines,
    reason = "shortcuts settings composes preset controls, feedback, capture banner, and grouped action rows"
)]
pub(crate) fn render_shortcuts(
    settings: &ShortcutSettings,
    editing: &ShortcutEditingState,
    handlers: &ShortcutSettingsHandlers,
    cx: &mut App,
) -> AnyElement {
    let clean = settings.sanitized();
    let preset = clean.preset();
    let mut panel = super::section::retained_panel(cx).child(super::section::section_header(
        "Shortcuts",
        SHORTCUTS_HELP,
        cx,
    ));

    let cycle_preset = Rc::clone(&handlers.cycle_preset);
    let reset_all = Rc::clone(&handlers.reset_all);
    panel = panel.child(
        h_flex()
            .id("settings-shortcut-preset-row")
            .test_support()
            .flex_wrap()
            .items_center()
            .gap_3()
            .w_full()
            .p_3()
            .rounded_lg()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w(rems(12.0))
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("Preset"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!(
                                "Current preset: {}. Preset changes replace every binding.",
                                preset.label()
                            )),
                    ),
            )
            .child(window_button(
                "settings-shortcut-preset",
                preset.label().to_string(),
                format!("Shortcut preset: {}. Change preset", preset.label()),
                "Cycle the shortcut preset",
                cycle_preset,
            ))
            .child(window_button(
                "settings-shortcut-reset-all",
                "Reset all".to_string(),
                format!("Reset all shortcuts to {} defaults", preset.label()),
                "Reset every shortcut to the current preset",
                reset_all,
            )),
    );

    if let Some(feedback) = editing.feedback() {
        panel = panel.child(feedback_row(feedback, cx));
    }
    if let Some(action) = editing.capture_action() {
        let cancel = Rc::clone(&handlers.cancel_capture);
        panel = panel.child(
            h_flex()
                .id("settings-shortcut-capture")
                .test_support()
                .role(Role::Status)
                .aria_label(format!(
                    "Press a key for {}. Escape cancels capture.",
                    action.label()
                ))
                .flex_wrap()
                .items_center()
                .gap_3()
                .w_full()
                .p_3()
                .rounded_lg()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().primary)
                .child(
                    div()
                        .flex_1()
                        .min_w(rems(10.0))
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().primary)
                        .child(format!("Press a key for {}…", action.label())),
                )
                .child(window_button(
                    "settings-shortcut-capture-cancel",
                    "Cancel".to_string(),
                    "Cancel shortcut capture".to_string(),
                    "Cancel shortcut capture (Esc)",
                    cancel,
                )),
        );
    }

    for group in ShortcutGroup::ALL {
        panel = panel.child(
            div()
                .id(format!("settings-shortcuts-group-{}", group.slug()))
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().primary)
                .pt_2()
                .child(group.title()),
        );
        for action in ShortcutAction::ALL
            .into_iter()
            .filter(|action| action.group() == group)
        {
            panel = panel.child(action_row(action, &clean, editing, handlers, cx));
        }
    }
    panel.into_any_element()
}
