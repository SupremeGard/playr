//! Shared loading / empty / error surfaces, so every page fails the same
//! honest way (never a spinner that implies progress, never fake content).

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div};

/// Genuine loading indicator with the operation named.
pub(crate) fn loading_state(what: &str, cx: &mut App) -> impl IntoElement {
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
pub(crate) fn skeleton_row(title: &str, count: usize, cx: &mut App) -> impl IntoElement {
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
        // Slabs match the landscape card artwork geometry (B7c:
        // `rems(15.375)` × `rems(8.25)`, as in `poster_card`).
        .child(h_flex().gap_3().children((0..count).map(|_| {
            div()
                .w(gpui_kit::rems(15.375))
                .h(gpui_kit::rems(8.25))
                .flex_shrink_0()
                .rounded_lg()
                .bg(slab_bg)
                .into_any_element()
        })))
}

/// Empty-collection panel chrome shared by [`empty_state`] and
/// [`empty_state_with_icon`]: secondary fill, border token, `rounded_lg`,
/// `p_6`, `gap_2` (approved home-empty.svg panel geometry, T9b). The
/// optional icon sits above the title and the optional action below
/// the body, each rendered only when supplied.
fn empty_panel(
    title: &str,
    body: &str,
    icon: Option<IconName>,
    action: Option<AnyElement>,
    cx: &mut App,
) -> impl IntoElement {
    let mut panel = v_flex()
        .gap_2()
        .p_6()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border);
    if let Some(icon) = icon {
        panel = panel.child(
            Icon::new(icon)
                .size_8()
                .text_color(cx.theme().muted_foreground),
        );
    }
    panel = panel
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
        );
    if let Some(action) = action {
        // Natural-width row wrapper (B7c): a bare action child of the
        // column panel stretches to the full panel width.
        panel = panel.child(h_flex().child(action));
    }
    panel
}

/// Empty collection with the next useful action named.
pub(crate) fn empty_state(title: &str, body: &str, cx: &mut App) -> impl IntoElement {
    empty_panel(title, body, None, None, cx)
}

/// Empty collection with a muted object icon above the title and an
/// optional action (e.g. a navigation button) below the body, inside
/// the same panel chrome as [`empty_state`].
pub(crate) fn empty_state_with_icon(
    title: &str,
    body: &str,
    icon: IconName,
    action: Option<AnyElement>,
    cx: &mut App,
) -> impl IntoElement {
    empty_panel(title, body, Some(icon), action, cx)
}

/// Recoverable error: what happened, and that retrying is safe.
pub(crate) fn error_state(message: &str, cx: &mut App) -> impl IntoElement {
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

/// History load lifecycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LoadState {
    /// Still loading.
    Loading,
    /// Loaded (possibly empty).
    Ready,
}
