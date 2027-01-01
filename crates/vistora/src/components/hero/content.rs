use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, relative, rems,
};

use super::hero_play_label;
use super::layout::{
    HERO_CONTENT_MAX_WIDTH_REMS, HERO_OVERVIEW_MAX_WIDTH_REMS, HERO_PROGRESS_MAX_WIDTH_REMS,
    HeroLayout,
};
use crate::components::controls::{primary_button, secondary_button};
use crate::components::poster_card::{OpenHandler, PlayHandler, format_runtime_secs};
use crate::services::MediaRef;
use crate::services::episode_label::format_episode_line;
use crate::state::home_state::HeroSlide;
use crate::state::ui_copy::{progress_caption, resume_at_label};
use crate::theme::{FONT_DISPLAY, RADIUS_PILL_REMS};

pub(super) struct HeroBody<'a> {
    pub(super) slide: &'a HeroSlide,
    pub(super) on_play: &'a PlayHandler,
    pub(super) on_open: &'a OpenHandler,
    pub(super) layout: HeroLayout,
}

fn eyebrow_pill(label: &str, cx: &App) -> AnyElement {
    div()
        .self_start()
        .rounded(rems(RADIUS_PILL_REMS))
        .bg(cx.theme().primary)
        .px(rems(0.625))
        .py(rems(0.1875))
        .text_size(rems(0.75))
        .font_bold()
        .text_color(cx.theme().primary_foreground)
        .child(label.to_string())
        .into_any_element()
}

fn hero_meta_row(media: &MediaRef, cx: &mut App) -> Option<AnyElement> {
    let mut row = h_flex()
        .flex_wrap()
        .items_center()
        .gap(rems(0.75))
        .text_size(rems(0.875))
        .text_color(cx.theme().muted_foreground);
    let mut has_content = false;
    if let Some(rating) = media.rating {
        has_content = true;
        row = row.child(
            h_flex()
                .items_center()
                .gap(rems(0.25))
                .rounded(rems(RADIUS_PILL_REMS))
                .bg(cx.theme().foreground.alpha(0.12))
                .px(rems(0.5))
                .py(rems(0.125))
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
                ),
        );
    }
    if let Some(year) = media.year {
        has_content = true;
        row = row.child(div().child(year.to_string()));
    }
    if let Some(runtime_secs) = media.runtime_secs {
        has_content = true;
        row = row.child(div().child(format_runtime_secs(runtime_secs)));
    }
    if !media.genres.is_empty() {
        has_content = true;
        let genres = media
            .genres
            .iter()
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
            .join(" · ");
        row = row.child(div().child(genres));
    }
    if let Some(label) = media.episode_label.as_deref() {
        let line = format_episode_line(label);
        if !line.is_empty() {
            has_content = true;
            row = row.child(div().child(line));
        }
    }
    has_content.then(|| row.into_any_element())
}

fn hero_progress_block(media: &MediaRef, cx: &mut App) -> Option<AnyElement> {
    let position = media.resume_position_secs;
    let progress = media.progress.map(|fraction| fraction.clamp(0.0, 1.0));
    if position.is_none() && progress.is_none() {
        return None;
    }
    let resume_label = position.map(|secs| resume_at_label(Some(secs)));
    let percent_label = progress.map(progress_caption);
    let left = resume_label.or_else(|| percent_label.clone())?;
    let right = if position.is_some() {
        percent_label
    } else {
        None
    };
    let mut labels = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(rems(0.75))
        .text_size(rems(0.75))
        .text_color(cx.theme().foreground.alpha(0.85))
        .child(div().child(left));
    if let Some(right) = right {
        labels = labels.child(div().text_color(cx.theme().muted_foreground).child(right));
    }
    let mut block = v_flex()
        .w_full()
        .max_w(rems(HERO_PROGRESS_MAX_WIDTH_REMS))
        .gap(rems(0.375))
        .child(labels);
    if let Some(fraction) = progress {
        block = block.child(
            div()
                .w_full()
                .h(rems(0.1875))
                .rounded(rems(RADIUS_PILL_REMS))
                .bg(cx.theme().foreground.alpha(0.25))
                .child(
                    div()
                        .h_full()
                        .rounded(rems(RADIUS_PILL_REMS))
                        .bg(cx.theme().primary)
                        .w(relative(fraction)),
                ),
        );
    }
    Some(block.into_any_element())
}

fn hero_actions(
    media: &MediaRef,
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> AnyElement {
    let play_media = media.clone();
    let play = Rc::clone(on_play);
    let open_media = media.clone();
    let open = Rc::clone(on_open);
    let play_label = hero_play_label(media.resume_position_secs);
    h_flex()
        .flex_wrap()
        .items_center()
        .gap(rems(0.625))
        .pt(rems(0.5))
        .child(
            primary_button("hero-play", cx)
                .icon(IconName::Play)
                .label(play_label)
                .on_click(move |_, window, cx| {
                    play(play_media.clone(), window, cx);
                }),
        )
        .child(
            secondary_button("hero-details", cx)
                .label("More info")
                .on_click(move |_, window, cx| {
                    open(open_media.clone(), window, cx);
                }),
        )
        .into_any_element()
}

pub(super) fn hero_body(body: &HeroBody<'_>, cx: &mut App) -> AnyElement {
    let media = &body.slide.media;
    let layout = body.layout;
    let mut content = v_flex()
        .relative()
        .flex_1()
        .min_w_0()
        .max_w(rems(HERO_CONTENT_MAX_WIDTH_REMS))
        .gap(rems(0.5))
        .pt(rems(1.25))
        .pb(rems(layout.body_bottom_padding_rems()))
        .child(eyebrow_pill(&body.slide.eyebrow, cx))
        .child(
            div()
                .font_family(FONT_DISPLAY)
                .text_size(rems(layout.title_size_rems()))
                .font_bold()
                .line_height(relative(0.95))
                .line_clamp(2)
                .overflow_hidden()
                .text_color(cx.theme().foreground)
                .child(media.title.clone()),
        );
    if let Some(meta) = hero_meta_row(media, cx) {
        content = content.child(meta);
    }
    if !media.overview.trim().is_empty() {
        content = content.child(
            div()
                .max_w(rems(HERO_OVERVIEW_MAX_WIDTH_REMS))
                .text_size(rems(0.9375))
                .line_height(relative(1.45))
                .line_clamp(3)
                .overflow_hidden()
                .text_color(cx.theme().foreground.alpha(0.85))
                .child(media.overview.clone()),
        );
    }
    if let Some(progress) = hero_progress_block(media, cx) {
        content = content.child(progress);
    }
    h_flex()
        .w_full()
        .px(rems(layout.padding_rems))
        .child(content.child(hero_actions(media, body.on_play, body.on_open, cx)))
        .into_any_element()
}
