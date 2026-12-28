use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, rems,
};

use super::background::{hero_background, hero_scrim};
use super::content::{HeroBody, hero_body};
use super::dots::hero_dots;
use super::layout::{HeroInputs, HeroLayout};
use super::rotation::HeroState;
use super::rotation_allowed;
use crate::theme::{
    HERO_SCRIM_BOTTOM_END_ALPHA, HERO_SCRIM_LEFT_END_ALPHA, HERO_SCRIM_LEFT_START_ALPHA,
};

pub(crate) fn render(inputs: &HeroInputs<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
    if inputs.slides.is_empty() {
        return div().into_any_element();
    }
    let layout = HeroLayout::new(inputs.viewport_width);
    let auto_rotate = rotation_allowed(cx.reduce_motion(), inputs.env_reduce_motion);
    let state = window.use_keyed_state("home-hero-state", cx, |_, _| HeroState::new());
    let index = state.update(cx, |state, cx| {
        state.sync(inputs.slides.len(), auto_rotate, cx)
    });
    let Some(slide) = inputs.slides.get(index).or_else(|| inputs.slides.first()) else {
        return div().into_any_element();
    };
    let body = hero_body(
        &HeroBody {
            slide,
            on_play: inputs.on_play,
            on_open: inputs.on_open,
            layout,
        },
        cx,
    );
    let dots = hero_dots(inputs.slides, index, &state, layout, cx);
    let hover_state = state.clone();
    div()
        .id("home-hero")
        .test_support()
        .relative()
        .flex()
        .flex_col()
        .justify_end()
        .w_full()
        .min_w_0()
        .min_h(rems(layout.min_height_rems()))
        .overflow_hidden()
        .on_hover(move |hovered: &bool, _window, cx| {
            hover_state.update(cx, |state, _| state.set_paused(*hovered));
        })
        .child(hero_background(&slide.media, cx))
        .child(hero_scrim(
            90.,
            HERO_SCRIM_LEFT_START_ALPHA,
            HERO_SCRIM_LEFT_END_ALPHA,
            cx,
        ))
        .child(hero_scrim(180., 0., HERO_SCRIM_BOTTOM_END_ALPHA, cx))
        .child(body)
        .child(dots)
        .into_any_element()
}
