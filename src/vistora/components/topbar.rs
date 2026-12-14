//! Top bar: sidebar toggle, the universal search field, and the current
//! profile chip (issue #57).
//!
//! The search field is a retained `InputState` owned by the shell view; this
//! component only renders it (with the search affordance) and forwards the
//! toggle command. Submitting (Enter) and the debounced search on edits
//! are handled by the shell's subscription, not here; recent searches
//! are listed on the Search page, not in a dropdown here. The field's
//! element id (`search-input`) is load-bearing for UI tests.
//!
//! The profile chip is display-only: it comes from the active profile's
//! metadata (`profile_service::Profile`) and changing profiles happens on
//! Settings → Profiles (which restarts the process).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{
    div, px, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    Window,
};

use crate::vistora::services::profile_service::Profile;
use crate::vistora::theme::avatar_color;

/// Toggle-sidebar callback (owned by the shell view).
pub type ToggleHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Render the top bar. `profile` is the active profile's metadata; the chip
/// shows its display name (or slug/Default) and bundled avatar colour.
pub fn render(
    search: &Entity<InputState>,
    profile: &Profile,
    on_toggle_sidebar: ToggleHandler,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .bg(cx.theme().sidebar)
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            Button::new("toggle-sidebar")
                .ghost()
                .icon(IconName::PanelLeft)
                .tooltip("Toggle sidebar")
                .on_click(move |_, window, cx| on_toggle_sidebar(window, cx)),
        )
        .child(
            div().flex_1().min_w_0().child(
                Input::new(search)
                    .id("search-input")
                    .prefix(Icon::new(IconName::Search).small())
                    .cleanable(true),
            ),
        )
        .child(
            h_flex()
                .id("current-profile-chip")
                .flex_shrink_0()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded_lg()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .size(px(26.))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(avatar_color(profile.avatar.color_index()))
                        .text_color(cx.theme().background)
                        .text_sm()
                        .font_semibold()
                        .child(profile.initial()),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .gap_0()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child(profile.label().to_string()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(if profile.is_default() {
                                    "Default profile".to_string()
                                } else {
                                    format!("Profile · {}", profile.slug)
                                }),
                        ),
                ),
        )
}
