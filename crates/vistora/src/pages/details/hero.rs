use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, TestSupportExt as _, div, rgb,
};

use crate::components::poster_card::{PlayHandler, WatchlistHandler};
use crate::services::MediaRef;
use crate::services::ratings_service::RatingValue;
use crate::theme::{
    FONT_DISPLAY, HERO_SCRIM, HERO_SCRIM_BOTTOM_END_ALPHA, HERO_SCRIM_LEFT_END_ALPHA,
    HERO_SCRIM_LEFT_START_ALPHA,
};

use super::super::details_layout::DetailsLayout;
use super::actions::{ActionRowInputs, action_row};
use super::ratings::rating_row;
use super::{BackHandler, DownloadHandler, RatingHandler, ReportHandler};

pub(super) enum MetaEntry {
    Text(String),
    Rating(f64),
}

fn meta_plain(meta: &[MetaEntry]) -> String {
    meta.iter()
        .map(|entry| match entry {
            MetaEntry::Text(text) => text.clone(),
            MetaEntry::Rating(rating) => format!("{rating:.1}/10"),
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

fn meta_row(meta: &[MetaEntry], cx: &mut App) -> impl IntoElement {
    let foreground = cx.theme().foreground;
    let mut row = h_flex()
        .id("details-meta")
        .role(Role::Label)
        .aria_label(meta_plain(meta))
        .test_support()
        .gap_2()
        .flex_wrap();
    for entry in meta {
        let content: AnyElement = match entry {
            MetaEntry::Text(text) => div()
                .text_xs()
                .text_color(foreground)
                .child(text.clone())
                .into_any_element(),
            MetaEntry::Rating(rating) => h_flex()
                .items_center()
                .gap_1()
                .child(
                    Icon::new(IconName::Star)
                        .size_3()
                        .text_color(cx.theme().primary),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(foreground)
                        .child(format!("{rating:.1}/10")),
                )
                .into_any_element(),
        };
        row = row.child(
            div()
                .rounded_full()
                .bg(cx.theme().background.alpha(0.55))
                .border_1()
                .border_color(cx.theme().border.alpha(0.35))
                .px_2()
                .py_0p5()
                .child(content),
        );
    }
    row
}

pub(super) struct HeroInputs<'a> {
    pub(super) media: &'a MediaRef,
    pub(super) meta: &'a [MetaEntry],
    pub(super) in_watchlist: bool,
    pub(super) rating: Option<RatingValue>,
    pub(super) play_label: &'a str,
    pub(super) layout: DetailsLayout,
    pub(super) on_play: &'a PlayHandler,
    pub(super) on_toggle_watchlist: &'a WatchlistHandler,
    pub(super) on_rate: &'a RatingHandler,
    pub(super) on_report: &'a ReportHandler,
    pub(super) on_download: &'a DownloadHandler,
}

fn people_row(
    label: &'static str,
    people: &[String],
    foreground: gpui_kit::Hsla,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .gap_1()
        .flex_wrap()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(foreground.alpha(0.85))
                .child(people.join(", ")),
        )
}

fn info_block(inputs: &HeroInputs<'_>, cx: &mut App) -> impl IntoElement {
    let HeroInputs {
        media,
        meta,
        in_watchlist,
        rating,
        play_label,
        layout,
        on_play,
        on_toggle_watchlist,
        on_rate,
        on_report,
        on_download,
    } = inputs;
    let media = *media;
    let in_watchlist = *in_watchlist;
    let rating = *rating;
    let play_label = *play_label;
    let layout = *layout;
    let on_play = *on_play;
    let on_toggle_watchlist = *on_toggle_watchlist;
    let on_rate = *on_rate;
    let on_report = *on_report;
    let on_download = *on_download;
    let foreground = cx.theme().foreground;
    let title = div()
        .id("details-title")
        .role(Role::Heading)
        .aria_label(media.title.clone())
        .test_support()
        .w_full()
        .min_w_0()
        .when_some(layout.hero_text_max_width_rems(), |this, max| {
            this.max_w(gpui_kit::rems(max))
        })
        .font_family(FONT_DISPLAY)
        .text_size(gpui_kit::rems(layout.title_size_rems))
        .font_bold()
        .line_height(gpui_kit::relative(1.05))
        .line_clamp(2)
        .overflow_hidden()
        .text_color(foreground)
        .child(media.title.clone());
    let mut block = v_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .child(title)
        .child(meta_row(meta, cx));
    if !media.overview.is_empty() {
        block = block.child(
            div()
                .w_full()
                .when_some(layout.hero_text_max_width_rems(), |this, max| {
                    this.max_w(gpui_kit::rems(max - 6.0))
                })
                .text_size(gpui_kit::rems(0.9375))
                .line_height(gpui_kit::relative(1.45))
                .line_clamp(4)
                .overflow_hidden()
                .text_color(foreground.alpha(0.85))
                .child(media.overview.clone()),
        );
    }
    for (label, people) in [("Cast:", &media.cast), ("Director:", &media.director)] {
        if !people.is_empty() {
            block = block.child(people_row(label, people, foreground, cx));
        }
    }
    if media.overview.trim().is_empty() && media.cast.is_empty() && media.director.is_empty() {
        block = block.child(
            div()
                .id("details-empty-note")
                .role(Role::Status)
                .aria_label("No additional details available.")
                .test_support()
                .text_sm()
                .text_color(foreground.alpha(0.75))
                .child("No additional details available."),
        );
    }
    block
        .child(action_row(
            &ActionRowInputs {
                media,
                in_watchlist,
                play_label,
                on_play,
                on_toggle_watchlist,
                on_report,
                on_download,
            },
            cx,
        ))
        .child(rating_row(media, rating, on_rate, cx))
}

fn hero_background_layer(media: &MediaRef, cx: &mut App) -> AnyElement {
    let foreground = cx.theme().foreground;
    let artwork = media
        .backdrop_path
        .as_ref()
        .or(media.poster_path.as_ref())
        .cloned();
    artwork.map_or_else(
        || {
            let initial = media
                .title
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('•')
                .to_uppercase()
                .to_string();
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .bg(gpui_kit::linear_gradient(
                    135.,
                    gpui_kit::linear_color_stop(cx.theme().primary.alpha(0.24), 0.),
                    gpui_kit::linear_color_stop(cx.theme().background, 1.),
                ))
                .child(
                    div()
                        .absolute()
                        .right(gpui_kit::rems(3.0))
                        .bottom(gpui_kit::rems(1.0))
                        .font_family(FONT_DISPLAY)
                        .line_height(gpui_kit::relative(0.8))
                        .text_size(gpui_kit::rems(19.375))
                        .font_bold()
                        .text_color(foreground.alpha(0.06))
                        .child(initial),
                )
                .into_any_element()
        },
        |path| {
            gpui_kit::img(path)
                .absolute()
                .inset_0()
                .w_full()
                .h_full()
                .object_fit(gpui_kit::ObjectFit::Cover)
                .into_any_element()
        },
    )
}

fn hero_scrims() -> Vec<AnyElement> {
    vec![
        div()
            .absolute()
            .inset_0()
            .bg(gpui_kit::linear_gradient(
                90.,
                gpui_kit::linear_color_stop(rgb(HERO_SCRIM).alpha(HERO_SCRIM_LEFT_START_ALPHA), 0.),
                gpui_kit::linear_color_stop(rgb(HERO_SCRIM).alpha(HERO_SCRIM_LEFT_END_ALPHA), 1.),
            ))
            .into_any_element(),
        div()
            .absolute()
            .inset_0()
            .bg(gpui_kit::linear_gradient(
                180.,
                gpui_kit::linear_color_stop(rgb(HERO_SCRIM).alpha(0.), 0.),
                gpui_kit::linear_color_stop(rgb(HERO_SCRIM).alpha(HERO_SCRIM_BOTTOM_END_ALPHA), 1.),
            ))
            .into_any_element(),
    ]
}

pub(super) struct BackControlInputs<'a> {
    pub(super) label: &'a str,
    pub(super) focus_handle: &'a gpui_kit::FocusHandle,
    pub(super) on_back: &'a BackHandler,
}

fn back_control(back: &BackControlInputs<'_>, cx: &mut App) -> impl IntoElement {
    let handler = back.on_back.clone();
    h_flex()
        .self_start()
        .rounded_lg()
        .bg(cx.theme().background.alpha(0.55))
        .border_1()
        .border_color(cx.theme().border.alpha(0.55))
        .child(
            Button::new("details-back")
                .ghost()
                .icon(IconName::ArrowLeft)
                .label("BACK")
                .track_focus(back.focus_handle)
                .accessibility_label(back.label.to_string())
                .tooltip(back.label.to_string())
                .on_click(move |_, window, cx| handler(window, cx)),
        )
}

pub(super) fn render_hero(
    inputs: &HeroInputs<'_>,
    back: &BackControlInputs<'_>,
    cx: &mut App,
) -> impl IntoElement {
    let layout = inputs.layout;
    div()
        .relative()
        .flex()
        .flex_col()
        .justify_between()
        .w_full()
        .min_w_0()
        .min_h(gpui_kit::rems(layout.hero_min_height_rems()))
        .overflow_hidden()
        .child(hero_background_layer(inputs.media, cx))
        .children(hero_scrims())
        .child(
            v_flex()
                .relative()
                .w_full()
                .min_w_0()
                .items_start()
                .px(gpui_kit::rems(layout.padding_rems))
                .pt(gpui_kit::rems(layout.hero_top_rems()))
                .child(back_control(back, cx)),
        )
        .child(
            v_flex()
                .relative()
                .w_full()
                .min_w_0()
                .px(gpui_kit::rems(layout.padding_rems))
                .pt(gpui_kit::rems(layout.hero_info_top_rems()))
                .pb(gpui_kit::rems(layout.hero_bottom_rems()))
                .child(info_block(inputs, cx)),
        )
}
