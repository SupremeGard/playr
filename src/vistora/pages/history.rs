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

/// Whether a history row belongs in "Continue watching" (#56): an
/// episode that has been started (episodes track position per episode),
/// or any row with a resume point. Rows known to be completed are
/// excluded even when a stale resume point survived, so a finished
/// title never nags for attention. Unknown completion (`None`) keeps
/// the row resumable rather than hiding real progress.
#[must_use]
pub fn is_in_progress(item: &HistoryItem) -> bool {
    if item.completed == Some(true) {
        return false;
    }
    item.position_secs.is_some() || item.kind_label == "episode"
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
        items.iter().filter(|item| is_in_progress(item)).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn item(position: Option<u64>, completed: Option<bool>, kind: &str) -> HistoryItem {
        HistoryItem {
            title: "Title".to_string(),
            kind_label: kind.to_string(),
            episode_label: None,
            position_secs: position,
            played_at: 0,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed,
            watched_secs: 0,
            play_count: 0,
        }
    }

    #[test]
    fn is_in_progress_excludes_completed_even_with_a_resume_point() {
        assert!(!is_in_progress(&item(Some(60), Some(true), "movie")));
        assert!(!is_in_progress(&item(Some(60), Some(true), "episode")));
    }

    #[test]
    fn is_in_progress_keeps_started_rows_and_unknown_completion() {
        assert!(is_in_progress(&item(Some(60), None, "movie")));
        assert!(is_in_progress(&item(Some(60), Some(false), "movie")));
        // Episodes are tracked per episode, so an episode row is
        // resumable even before the player reports a position.
        assert!(is_in_progress(&item(None, None, "episode")));
        // An untouched, never-started movie is not in progress.
        assert!(!is_in_progress(&item(None, None, "movie")));
    }
}
