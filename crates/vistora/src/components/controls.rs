use gpui_kit::TestSupportExt as _;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, ThemeStyled as _};
use gpui_kit::{
    AnyElement, App, ClickEvent, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};

use crate::theme::{
    PANEL_PADDING_REMS, RADIUS_CARD_REMS, RADIUS_PANEL_REMS, RADIUS_PILL_REMS,
    SECONDARY_BUTTON_ALPHA, SECONDARY_BUTTON_HOVER_ALPHA, TONAL_ALPHA,
};

pub(crate) fn primary_button(id: impl Into<gpui_kit::ElementId>, cx: &mut App) -> Button {
    Button::new(id)
        .primary()
        .rounded_full_style(cx)
        .h(rems(2.75))
        .px(rems(1.5))
        .font_semibold()
}

pub(crate) fn secondary_button(id: impl Into<gpui_kit::ElementId>, cx: &mut App) -> Button {
    let foreground = cx.theme().foreground;
    let rest = foreground.alpha(SECONDARY_BUTTON_ALPHA);
    let hover = foreground.alpha(SECONDARY_BUTTON_HOVER_ALPHA);
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rest)
                .foreground(foreground)
                .hover(hover)
                .hover_foreground(foreground)
                .active(hover),
        )
        .bg(rest)
        .text_color(foreground)
        .rounded_full_style(cx)
        .h(rems(2.75))
        .px(rems(1.5))
        .font_semibold()
}

pub(crate) fn chip(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut App,
) -> Button {
    let foreground = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let (fill, ink, active_fill, active_ink, border) = if selected {
        let cream = cx.theme().button_primary;
        let dark = cx.theme().button_primary_foreground;
        (cream, dark, cream, dark, cream)
    } else {
        let rest = cx.theme().secondary;
        (
            rest,
            muted,
            foreground.alpha(SECONDARY_BUTTON_ALPHA),
            foreground,
            cx.theme().border,
        )
    };
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(fill)
                .foreground(ink)
                .hover(active_fill)
                .hover_foreground(active_ink)
                .active(active_fill),
        )
        .bg(fill)
        .text_color(ink)
        .border_1()
        .border_color(border)
        .rounded_full_style(cx)
        .h(rems(2.25))
        .px(rems(0.875))
        .font_semibold()
        .toggled(selected)
        .label(label)
        .on_click(on_click)
}

pub(crate) fn neutral_chip(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    cx: &mut App,
) -> Button {
    let foreground = cx.theme().foreground;
    let rest = cx.theme().popover;
    let hover = cx.theme().secondary;
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(rest)
                .foreground(foreground)
                .hover(hover)
                .hover_foreground(foreground)
                .active(hover),
        )
        .bg(rest)
        .text_color(foreground)
        .border_1()
        .border_color(cx.theme().border)
        .rounded_full_style(cx)
        .h(rems(2.25))
        .px(rems(0.875))
        .font_semibold()
        .label(label)
}

pub(crate) fn pill(label: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .flex_shrink_0()
        .rounded(rems(RADIUS_PILL_REMS))
        .bg(cx.theme().foreground.alpha(TONAL_ALPHA))
        .px(rems(0.625))
        .py(rems(0.125))
        .text_size(rems(0.75))
        .font_semibold()
        .text_color(cx.theme().foreground)
        .whitespace_nowrap()
        .child(label.into())
}

pub(crate) fn panel(cx: &App) -> Div {
    v_flex()
        .p(rems(PANEL_PADDING_REMS))
        .rounded(rems(RADIUS_PANEL_REMS))
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
}

pub(crate) fn panel_surface(cx: &App) -> Div {
    div()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
}

pub(crate) fn compact_panel(cx: &App) -> Div {
    panel_surface(cx).v_flex().p_3()
}

pub(crate) fn compact_row(cx: &App) -> Div {
    panel_surface(cx).h_flex().p_3()
}

pub(crate) fn popover_panel(cx: &App) -> Div {
    v_flex()
        .rounded(rems(RADIUS_PANEL_REMS))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_md()
}

pub(crate) fn skeleton(cx: &App) -> Div {
    div()
        .rounded(rems(RADIUS_CARD_REMS))
        .bg(cx.theme().foreground.alpha(TONAL_ALPHA))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToastKind {
    Info,
    Error,
}

pub(crate) fn status_toast(text: &str, kind: ToastKind, cx: &mut App) -> AnyElement {
    let accent = match kind {
        ToastKind::Info => cx.theme().primary,
        ToastKind::Error => cx.theme().danger,
    };
    h_flex()
        .id("status-toast")
        .items_center()
        .max_w_full()
        .min_w_0()
        .gap(rems(0.5))
        .px(rems(1.25))
        .py(rems(0.5))
        .rounded_full_style(cx)
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_md()
        .test_support()
        .child(
            div()
                .size(rems(0.5))
                .flex_shrink_0()
                .rounded_full_style(cx)
                .bg(accent),
        )
        .child(
            div()
                .min_w_0()
                .text_sm()
                .font_medium()
                .text_color(cx.theme().foreground)
                .whitespace_normal()
                .line_clamp(3)
                .child(text.to_string()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "vistora-tests")]
    use super::{
        ToastKind, chip, compact_panel, compact_row, neutral_chip, panel, panel_surface, pill,
        popover_panel, primary_button, secondary_button, skeleton,
    };

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn shared_controls_construct_with_theme(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|app| {
            gpui_kit::init(app);
            crate::theme::apply(app);
            let _primary = primary_button("test-primary", app);
            let _secondary = secondary_button("test-secondary", app);
            let _chip = chip("test-chip", "Chip", false, |_, _, _| {}, app);
            let _neutral = neutral_chip("test-neutral", "Sort", app);
            let _pill = pill("Movie", app);
            let _panel = panel(app);
            let _surface = panel_surface(app);
            let _compact_panel = compact_panel(app);
            let _compact_row = compact_row(app);
            let _popover = popover_panel(app);
            let _skeleton = skeleton(app);
            let _toast = super::status_toast("Saved", ToastKind::Info, app);
            let _error = super::status_toast("Failed", ToastKind::Error, app);
        });
    }
}
