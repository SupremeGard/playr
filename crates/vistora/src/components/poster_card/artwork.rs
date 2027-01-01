use std::path::PathBuf;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, TestSupportExt as _, div,
    relative, rems,
};

use super::{ARTWORK_SCRIM_ALPHA, HOVER_BRIGHTEN_ALPHA, OVERLAY_BACKDROP_ALPHA};
use crate::services::MediaRef;
use crate::services::episode_label::compact_episode_label;
use crate::state::ui_copy::quality_text;
use crate::theme::{FONT_DISPLAY, RADIUS_PILL_REMS};

pub(crate) fn caption_zone(title: &str, subline: &str, cx: &App) -> AnyElement {
    v_flex()
        .gap(rems(0.125))
        .px(rems(0.125))
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_size(rems(0.90625))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .whitespace_nowrap()
                .text_ellipsis()
                .child(title.to_string()),
        )
        .when(!subline.is_empty(), |this| {
            this.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_size(rems(0.8125))
                    .text_color(cx.theme().muted_foreground)
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(subline.to_string()),
            )
        })
        .into_any_element()
}

pub(crate) fn artwork_layer(image_path: Option<&PathBuf>, cx: &mut App) -> AnyElement {
    image_path.map_or_else(
        || {
            div()
                .absolute()
                .inset_0()
                .bg(gpui_kit::linear_gradient(
                    160.,
                    gpui_kit::linear_color_stop(cx.theme().primary.alpha(0.26), 0.),
                    gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                ))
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

pub(crate) fn artwork_hover_layer(group: &'static str, cx: &App) -> AnyElement {
    div()
        .absolute()
        .inset_0()
        .bg(cx.theme().foreground.alpha(HOVER_BRIGHTEN_ALPHA))
        .opacity(0.0)
        .group_hover(group, |style| style.opacity(1.0))
        .into_any_element()
}

pub(crate) fn artwork_scrim(height_fraction: f32, cx: &App) -> AnyElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .h(relative(height_fraction))
        .bg(gpui_kit::linear_gradient(
            180.,
            gpui_kit::linear_color_stop(cx.theme().background.alpha(0.0), 0.),
            gpui_kit::linear_color_stop(cx.theme().background.alpha(ARTWORK_SCRIM_ALPHA), 1.),
        ))
        .into_any_element()
}

pub(super) fn artwork_title(media: &MediaRef, width_rems: f32, cx: &mut App) -> AnyElement {
    let title_size_rems = (width_rems / 8.0).clamp(1.0, 1.5);
    let mut title = v_flex().items_start().gap(rems(0.125));
    if let Some(episode) = media
        .episode_label
        .as_deref()
        .map(compact_episode_label)
        .filter(|label| !label.is_empty())
    {
        title = title.child(
            div()
                .text_size(rems(0.8125))
                .font_semibold()
                .line_height(relative(1.0))
                .text_color(cx.theme().primary)
                .child(episode),
        );
    }
    title = title.child(
        div()
            .font_family(FONT_DISPLAY)
            .text_size(rems(title_size_rems))
            .font_bold()
            .line_height(relative(1.0))
            .line_clamp(3)
            .overflow_hidden()
            .text_color(cx.theme().foreground)
            .child(media.title.clone()),
    );
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .flex()
        .flex_col()
        .justify_end()
        .px(rems(0.75))
        .pb(rems(2.75))
        .child(title)
        .into_any_element()
}

const BADGE_INSET_REMS: f32 = 0.625;
const BADGE_PADDING_X_REMS: f32 = 0.5;
const BADGE_PADDING_Y_REMS: f32 = 0.125;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BadgeCorner {
    TopLeft,
    TopRight,
}

pub(crate) fn artwork_badge_shell(corner: BadgeCorner, background: Hsla) -> Div {
    let shell = div()
        .absolute()
        .top(rems(BADGE_INSET_REMS))
        .rounded(rems(RADIUS_PILL_REMS))
        .bg(background)
        .px(rems(BADGE_PADDING_X_REMS))
        .py(rems(BADGE_PADDING_Y_REMS));
    match corner {
        BadgeCorner::TopLeft => shell.left(rems(BADGE_INSET_REMS)),
        BadgeCorner::TopRight => shell.right(rems(BADGE_INSET_REMS)),
    }
}

pub(super) fn rating_or_quality_pill(media: &MediaRef, cx: &mut App) -> Option<AnyElement> {
    let content = if let Some(rating) = media.rating {
        h_flex()
            .items_center()
            .gap(rems(0.25))
            .child(
                Icon::new(IconName::Star)
                    .size_3()
                    .text_color(cx.theme().primary),
            )
            .child(
                div()
                    .text_size(rems(0.75))
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child(format!("{rating:.1}")),
            )
            .into_any_element()
    } else {
        let quality = media.quality?;
        div()
            .text_size(rems(0.75))
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child(quality_text(quality))
            .into_any_element()
    };
    Some(
        artwork_badge_shell(
            BadgeCorner::TopRight,
            cx.theme().background.alpha(OVERLAY_BACKDROP_ALPHA),
        )
        .h_flex()
        .child(content)
        .into_any_element(),
    )
}

pub(super) fn new_badge(media_id: &str, cx: &App) -> AnyElement {
    artwork_badge_shell(BadgeCorner::TopLeft, cx.theme().primary)
        .id(format!("poster-new-{media_id}"))
        .role(Role::Label)
        .aria_label("New")
        .test_support()
        .text_size(rems(0.75))
        .font_bold()
        .text_color(cx.theme().primary_foreground)
        .child("New")
        .into_any_element()
}

pub(crate) fn render_progress(media: &MediaRef, cx: &App) -> Option<AnyElement> {
    let fraction = media.progress?.clamp(0.0, 1.0);
    Some(
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(rems(0.1875))
            .bg(cx.theme().foreground.alpha(0.25))
            .child(div().h_full().bg(cx.theme().primary).w(relative(fraction)))
            .into_any_element(),
    )
}

pub(crate) fn hover_play_overlay(group: &'static str, size_rems: f32, cx: &App) -> AnyElement {
    h_flex()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .opacity(0.0)
        .group_hover(group, |style| style.opacity(1.0))
        .child(
            h_flex()
                .items_center()
                .justify_center()
                .size(rems(size_rems))
                .rounded(rems(RADIUS_PILL_REMS))
                .bg(cx.theme().button_primary)
                .child(
                    Icon::new(IconName::Play)
                        .size_4()
                        .text_color(cx.theme().button_primary_foreground),
                ),
        )
        .into_any_element()
}
