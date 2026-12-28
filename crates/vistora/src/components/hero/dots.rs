use gpui_kit::base::h_flex;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Selectable as _, ThemeStyled as _};
use gpui_kit::{AnyElement, App, Entity, IntoElement, ParentElement as _, Styled as _, div, rems};

use super::layout::HeroLayout;
use super::rotation::HeroState;
use crate::state::home_state::HeroSlide;
use crate::theme::RADIUS_PILL_REMS;

pub(super) fn hero_dots(
    slides: &[HeroSlide],
    active_index: usize,
    state: &Entity<HeroState>,
    layout: HeroLayout,
    cx: &mut App,
) -> AnyElement {
    let mut dots = h_flex()
        .absolute()
        .right(rems(layout.padding_rems))
        .bottom(rems(layout.dots_bottom_rems()))
        .items_center()
        .gap(rems(0.375));
    for (index, slide) in slides.iter().enumerate() {
        let active = index == active_index;
        let state = state.clone();
        let dot_color = if active {
            cx.theme().primary
        } else {
            cx.theme().foreground.alpha(0.28)
        };
        dots = dots.child(
            Button::new(format!("hero-dot-{index}"))
                .ghost()
                .selected(active)
                .toggled(active)
                .bg(cx.theme().transparent)
                .p_0()
                .h(rems(1.5))
                .w(rems(2.0))
                .rounded_full_style(cx)
                .accessibility_label(format!("Show slide {}: {}", index + 1, slide.media.title))
                .child(
                    div()
                        .w(rems(1.75))
                        .h(rems(0.25))
                        .rounded(rems(RADIUS_PILL_REMS))
                        .bg(dot_color),
                )
                .on_click(move |_, _window, cx| {
                    state.update(cx, |state, cx| state.select(index, cx));
                }),
        );
    }
    dots.into_any_element()
}
