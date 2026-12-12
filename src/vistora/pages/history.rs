//! History page: real watch history with resume positions.

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _};

use super::PlayHandler;
use crate::vistora::components::poster_card::media_from_title;
use crate::vistora::components::states::{empty_state, loading_state};
use crate::vistora::services::history_service::{format_position, HistoryItem};

/// History load lifecycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    /// Still loading.
    Loading,
    /// Loaded (possibly empty).
    Ready,
}

/// Render History (or Continue Watching when `continue_only`).
pub fn render(
    items: &[HistoryItem],
    state: &LoadState,
    continue_only: bool,
    on_play: PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_3().p_6();
    page = page.child(
        div()
            .text_xl()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child(if continue_only {
                "Continue Watching"
            } else {
                "History"
            }),
    );
    if *state == LoadState::Loading && items.is_empty() {
        return page.child(loading_state("history", cx));
    }
    let visible: Vec<&HistoryItem> = if continue_only {
        items
            .iter()
            .filter(|item| item.position_secs.is_some() || item.kind_label == "episode")
            .collect()
    } else {
        items.iter().collect()
    };
    if visible.is_empty() {
        return page.child(empty_state(
            if continue_only {
                "Nothing to continue"
            } else {
                "No history yet"
            },
            "Titles you play through playr are recorded here with their resume position and next episode.",
            cx,
        ));
    }
    for item in visible {
        let mut media = media_from_title(&item.title, "History");
        if item.kind_label == "episode" {
            media.kind_label = "series".to_string();
        }
        let play_media = media.clone();
        let play = on_play.clone();
        let mut meta = vec![item.kind_label.clone()];
        if let Some(episode) = &item.episode_label {
            meta.push(episode.clone());
        }
        if let Some(position) = item.position_secs {
            meta.push(format!("Resumes at {}", format_position(Some(position))));
        }
        page = page.child(
            h_flex()
                .items_center()
                .gap_3()
                .p_3()
                .rounded_lg()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child(item.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(meta.join(" · ")),
                        ),
                )
                .child(
                    Button::new(format!("history-play-{}", item.title))
                        .primary()
                        .small()
                        .label("Play")
                        .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
                ),
        );
    }
    page
}
