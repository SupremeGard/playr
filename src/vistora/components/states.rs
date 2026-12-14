//! Shared loading / empty / error surfaces, so every page fails the same
//! honest way (never a spinner that implies progress, never fake content).

use gpui_kit::base::v_flex;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _};

/// Genuine loading indicator with the operation named.
pub fn loading_state(what: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_3()
        .p_6()
        .items_center()
        .child(Spinner::new())
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!("Loading {what}…")),
        )
}

/// Skeleton row for content that is genuinely still loading (#56):
/// the section title, a restrained caption, and neutral placeholder
/// slabs. Slabs are visibly inert (no poster shapes implying data) and
/// disappear once real rows arrive, so nothing is faked.
pub fn skeleton_row(title: &str, count: usize, cx: &mut App) -> impl IntoElement {
    use gpui_kit::base::h_flex;
    let slab_bg = cx.theme().border;
    v_flex()
        .gap_3()
        .child(
            div()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Loading…"),
        )
        .child(h_flex().gap_3().children((0..count).map(|_| {
            div()
                .w_48()
                .h_56()
                .flex_shrink_0()
                .rounded_lg()
                .bg(slab_bg)
                .into_any_element()
        })))
}

/// Empty collection with the next useful action named.
pub fn empty_state(title: &str, body: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_2()
        .p_6()
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(body.to_string()),
        )
}

/// Recoverable error: what happened, and that retrying is safe.
pub fn error_state(message: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_2()
        .p_6()
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().danger)
                .child("Something went wrong"),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(message.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Nothing was changed. Try again."),
        )
}
