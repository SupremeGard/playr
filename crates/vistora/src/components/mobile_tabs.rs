use gpui_kit::TestSupportExt as _;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div,
    rems,
};

use crate::components::nav::{PRIMARY_NAV, is_active};
use crate::components::sidebar::SelectHandler;
use crate::navigation::Page;
use crate::theme::BOTTOM_NAV_HEIGHT_REMS;

pub(crate) fn render(current: Page, on_select: SelectHandler, cx: &mut App) -> AnyElement {
    let mut bar = h_flex()
        .id("mobile-tab-bar")
        .w_full()
        .h(rems(BOTTOM_NAV_HEIGHT_REMS))
        .flex_shrink_0()
        .items_center()
        .justify_around()
        .gap_1()
        .px_2()
        .bg(cx.theme().background)
        .border_t_1()
        .border_color(cx.theme().border)
        .test_support();
    for destination in PRIMARY_NAV {
        let active = is_active(destination, current);
        let handler = on_select.clone();
        let page = destination.page;
        let color = if active {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        };
        let label = div()
            .text_size(rems(0.6875))
            .text_color(color)
            .child(destination.label);
        let label = if active {
            label.font_bold()
        } else {
            label.font_semibold()
        };
        let tab = Button::new(format!("bottom-nav-{}", destination.id))
            .ghost()
            .flex_1()
            .h(rems(2.75))
            .rounded(cx.theme().radius)
            .toggled(active)
            .accessibility_label(destination.label)
            .child(
                v_flex()
                    .items_center()
                    .justify_center()
                    .gap(rems(0.125))
                    .child(Icon::new(destination.icon).size_4().text_color(color))
                    .child(label),
            )
            .on_click(move |_, window, cx| handler(page, window, cx));
        bar = bar.child(tab);
    }
    bar.into_any_element()
}
