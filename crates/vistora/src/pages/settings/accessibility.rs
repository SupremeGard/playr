use gpui_kit::TestSupportExt as _;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div, px, rems,
};

use crate::services::playback::player_accessibility::AccessibilitySettings;
use crate::theme::HIT_TARGET_MIN_PX;

use super::SettingsHandler;

pub(super) const ACCESSIBILITY_HELP: &str = "Text size scales the whole interface from 85% to 150% (default 100%). High contrast strengthens text, controls, and borders for WCAG AA readability. Reduce motion follows the system GPUI setting by default, can be forced on, or set to full motion; the VISTORA reduce-motion environment override still wins. Changes preview immediately and are saved with SAVE SETTINGS.";

#[derive(Clone)]
pub(crate) struct AccessibilitySettingsHandlers {
    pub(crate) cycle_text_scale: SettingsHandler,
    pub(crate) toggle_high_contrast: SettingsHandler,
    pub(crate) cycle_reduce_motion: SettingsHandler,
}

struct AccessibilityRowInputs {
    id: &'static str,
    title: &'static str,
    detail: String,
    button_id: &'static str,
    button_label: String,
    accessibility_label: String,
    tooltip: &'static str,
    on_click: SettingsHandler,
}

fn accessibility_row(inputs: AccessibilityRowInputs, cx: &mut App) -> impl IntoElement {
    let AccessibilityRowInputs {
        id,
        title,
        detail,
        button_id,
        button_label,
        accessibility_label,
        tooltip,
        on_click,
    } = inputs;
    h_flex()
        .id(id)
        .test_support()
        .flex_wrap()
        .items_center()
        .gap_3()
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
                        .child(title.to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(detail),
                ),
        )
        .child(
            Button::new(button_id)
                .small()
                .label(button_label)
                .h(px(HIT_TARGET_MIN_PX))
                .min_w(px(HIT_TARGET_MIN_PX))
                .px(rems(1.25))
                .accessibility_label(accessibility_label)
                .tooltip(tooltip)
                .on_click(move |_, window, cx| on_click(window, cx)),
        )
}

pub(super) fn render_accessibility(
    settings: &AccessibilitySettings,
    handlers: &AccessibilitySettingsHandlers,
    cx: &mut App,
) -> impl IntoElement {
    let settings = settings.sanitized();
    let scale = settings.text_scale_percent;
    let reduce_motion = settings.reduce_motion;
    super::section::retained_panel(cx)
        .child(super::section::section_header(
            "Accessibility",
            ACCESSIBILITY_HELP,
            cx,
        ))
        .child(accessibility_row(
            AccessibilityRowInputs {
                id: "settings-accessibility-text-scale",
                title: "Text size",
                detail: format!(
                    "Scale text, controls, and spacing from 85% to 150% (currently {scale}%)."
                ),
                button_id: "settings-text-scale",
                button_label: format!("{scale}%"),
                accessibility_label: format!("Text size {scale}%. Change text size"),
                tooltip: "Change text size",
                on_click: handlers.cycle_text_scale.clone(),
            },
            cx,
        ))
        .child(accessibility_row(
            AccessibilityRowInputs {
                id: "settings-accessibility-high-contrast",
                title: "High contrast",
                detail: "Stronger text, focus rings, and borders against darker surfaces."
                    .to_string(),
                button_id: "settings-high-contrast",
                button_label: super::playback::on_off_label(settings.high_contrast).to_string(),
                accessibility_label: format!(
                    "High contrast {}. Toggle high contrast",
                    super::playback::on_off_label(settings.high_contrast)
                ),
                tooltip: "Toggle high contrast",
                on_click: handlers.toggle_high_contrast.clone(),
            },
            cx,
        ))
        .child(accessibility_row(
            AccessibilityRowInputs {
                id: "settings-accessibility-reduce-motion",
                title: "Reduce motion",
                detail: format!("Currently {}.", reduce_motion.label()),
                button_id: "settings-reduce-motion",
                button_label: reduce_motion.label().to_string(),
                accessibility_label: format!(
                    "Reduce motion: {}. Change reduce motion setting",
                    reduce_motion.label()
                ),
                tooltip: "Change reduce motion setting",
                on_click: handlers.cycle_reduce_motion.clone(),
            },
            cx,
        ))
}
