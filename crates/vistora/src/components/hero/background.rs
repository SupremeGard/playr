use gpui_kit::base::StyledExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, Styled as _, StyledImage as _, div, rems,
};

use crate::services::MediaRef;
use crate::theme::FONT_DISPLAY;

pub(super) fn hero_background(media: &MediaRef, cx: &mut App) -> AnyElement {
    media
        .backdrop_path
        .as_ref()
        .or(media.poster_path.as_ref())
        .map_or_else(
            || {
                let initial: String = media
                    .title
                    .chars()
                    .find(|ch| ch.is_alphanumeric())
                    .map_or_else(|| "•".to_string(), |ch| ch.to_uppercase().collect());
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .bg(gpui_kit::linear_gradient(
                        135.,
                        gpui_kit::linear_color_stop(cx.theme().primary.alpha(0.28), 0.),
                        gpui_kit::linear_color_stop(cx.theme().background, 1.),
                    ))
                    .child(
                        div()
                            .absolute()
                            .right(rems(4.))
                            .bottom(rems(2.))
                            .font_family(FONT_DISPLAY)
                            .text_size(rems(18.))
                            .font_bold()
                            .text_color(cx.theme().foreground.alpha(0.08))
                            .child(initial),
                    )
                    .into_any_element()
            },
            |path| {
                gpui_kit::img(path.clone())
                    .absolute()
                    .inset_0()
                    .w_full()
                    .h_full()
                    .object_fit(gpui_kit::ObjectFit::Cover)
                    .into_any_element()
            },
        )
}

pub(super) fn hero_scrim(angle: f32, from_alpha: f32, to_alpha: f32, cx: &App) -> AnyElement {
    let background = cx.theme().background;
    div()
        .absolute()
        .inset_0()
        .bg(gpui_kit::linear_gradient(
            angle,
            gpui_kit::linear_color_stop(background.alpha(from_alpha), 0.),
            gpui_kit::linear_color_stop(background.alpha(to_alpha), 1.),
        ))
        .into_any_element()
}
