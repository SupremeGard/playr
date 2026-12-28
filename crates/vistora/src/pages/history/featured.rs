use crate::components::page_chrome::portrait_artwork;
use crate::components::poster_card::{
    OpenHandler, PlayHandler, cream_button, format_runtime_secs, media_from_title,
    play_button_label,
};
use crate::services::display_title::clean_stored_display_title;
use crate::services::episode_label::compact_episode_label;
use crate::services::history_service::{
    HistoryItem, hero_match, progress_fraction, resumable_position_secs,
};
use crate::services::{MediaKind, MediaRef};
use crate::state::ui_copy::{progress_caption, resume_at_label};
use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::Button;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, rems};

pub(super) fn enriched_media(item: &HistoryItem, pool: &[&MediaRef]) -> MediaRef {
    let mut media = hero_match(item, pool)
        .cloned()
        .unwrap_or_else(|| media_from_title(&item.title, "History"));
    media.title = clean_stored_display_title(&item.title);
    media.source_label = "History".to_string();
    media.episode_label.clone_from(&item.episode_label);
    if item.kind == MediaKind::Episode {
        media.kind = MediaKind::Episode;
    }
    media.play_target = Some(item.title.clone());
    let resume_position = resumable_position_secs(item);
    media.progress =
        resume_position.and_then(|position| progress_fraction(Some(position), item.duration_secs));
    media.resume_position_secs = resume_position;
    media
}

pub(super) fn featured_meta(media: &MediaRef) -> Vec<String> {
    let mut meta = Vec::new();
    if let Some(episode) = media
        .episode_label
        .as_deref()
        .map(compact_episode_label)
        .filter(|label| !label.is_empty())
    {
        meta.push(episode);
    }
    if let Some(year) = media.year {
        meta.push(year.to_string());
    }
    if let Some(runtime_secs) = media.runtime_secs {
        meta.push(format_runtime_secs(runtime_secs));
    }
    if !media.genres.is_empty() {
        meta.push(media.genres.join(" · "));
    }
    if let Some(rating) = media.rating {
        meta.push(format!("{rating:.1}/10"));
    }
    meta
}

fn featured_progress(media: &MediaRef, cx: &mut App) -> Option<AnyElement> {
    let fraction = media.progress?.clamp(0.0, 1.0);
    Some(
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(resume_at_label(media.resume_position_secs).to_uppercase()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(progress_caption(fraction).to_uppercase()),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h_1()
                    .rounded_full()
                    .bg(cx.theme().border)
                    .child(
                        div()
                            .h_1()
                            .rounded_full()
                            .bg(cx.theme().primary)
                            .w(gpui_kit::relative(fraction)),
                    ),
            )
            .into_any_element(),
    )
}

fn featured_actions(
    media: &MediaRef,
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let play_media = media.clone();
    let play = on_play.clone();
    let open_media = media.clone();
    let open = on_open.clone();
    let resume_label = play_button_label(media.resume_position_secs).to_uppercase();
    h_flex()
        .gap_3()
        .pt_2()
        .child(
            cream_button("continue-featured-play", cx)
                .icon(IconName::Play)
                .label(resume_label)
                .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
        )
        .child(
            Button::new("continue-featured-details")
                .outline()
                .label("DETAILS")
                .on_click(move |_, window, cx| open(open_media.clone(), window, cx)),
        )
}

pub(super) fn featured_panel(
    media: &MediaRef,
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut text = v_flex().gap_2().flex_1().min_w_0();
    text = text.child(
        div()
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().primary)
            .child("NOW PLAYING"),
    );
    text = text.child(
        div()
            .text_size(rems(1.75))
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child(media.title.clone()),
    );
    let meta = featured_meta(media);
    if !meta.is_empty() {
        text = text.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(meta.join(" · ")),
        );
    }
    if !media.overview.is_empty() {
        text = text.child(
            div()
                .text_sm()
                .line_clamp(2)
                .overflow_hidden()
                .text_color(cx.theme().muted_foreground)
                .child(media.overview.clone()),
        );
    }
    if let Some(progress) = featured_progress(media, cx) {
        text = text.child(progress);
    }
    text = text.child(featured_actions(media, on_play, on_open, cx));
    h_flex()
        .items_start()
        .gap_6()
        .p_6()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(portrait_artwork(media, cx))
        .child(text)
}
