use gpui_kit::base::h_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _};

use crate::services::MediaRef;
use crate::services::ratings_service::RatingValue;

use super::RatingHandler;

pub(super) const fn like_button_label(rating: Option<RatingValue>) -> &'static str {
    match rating {
        Some(RatingValue::Like) => "Liked",
        _ => "Like",
    }
}

pub(super) const fn dislike_button_label(rating: Option<RatingValue>) -> &'static str {
    match rating {
        Some(RatingValue::Dislike) => "Not recommended",
        _ => "Don't recommend",
    }
}

pub(super) fn rating_row(
    media: &MediaRef,
    rating: Option<RatingValue>,
    on_rate: &RatingHandler,
    cx: &mut App,
) -> impl IntoElement {
    let like_media = media.clone();
    let like = on_rate.clone();
    let dislike_media = media.clone();
    let dislike = on_rate.clone();
    let on_scrim = cx.theme().foreground.alpha(0.85);
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            Button::new("details-like")
                .ghost()
                .small()
                .rounded_full_style(cx)
                .text_color(on_scrim)
                .label(like_button_label(rating))
                .on_click(move |_, window, cx| {
                    like(like_media.clone(), RatingValue::Like, window, cx);
                }),
        )
        .child(
            Button::new("details-dislike")
                .ghost()
                .small()
                .rounded_full_style(cx)
                .text_color(on_scrim)
                .label(dislike_button_label(rating))
                .on_click(move |_, window, cx| {
                    dislike(dislike_media.clone(), RatingValue::Dislike, window, cx);
                }),
        )
}
