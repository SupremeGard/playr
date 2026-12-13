//! Top bar: sidebar toggle plus the universal search field.
//!
//! The field is a retained `InputState` owned by the shell view; this
//! component only renders it (with the search affordance) and forwards the
//! toggle command. Submitting (Enter) and the debounced search on edits
//! are handled by the shell's subscription, not here; recent searches
//! are listed on the Search page, not in a dropdown here. The field's
//! element id (`search-input`) is load-bearing for UI tests.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::h_flex;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{div, App, Entity, IntoElement, ParentElement as _, Styled as _, Window};

/// Toggle-sidebar callback (owned by the shell view).
pub type ToggleHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Render the top bar.
pub fn render(
    search: &Entity<InputState>,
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
}
