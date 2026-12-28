use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use crate::components::page_chrome::{heading_block, stat_card, tracked_entries_sub};
use crate::components::poster_card::{
    OpenHandler, PlayHandler, WatchlistHandler, media_from_title, poster_card,
};
use crate::components::states::{LoadState, empty_state_with_icon, loading_state};
use crate::services::display_title::clean_stored_display_title;
use crate::services::history_service::{
    HistoryItem, format_position, is_in_progress, resumable_position_secs,
};
use crate::services::stats_service::{StatsSnapshot, format_tracked_duration};
use crate::services::{MediaKind, MediaRef};
use crate::state::ui_copy::{
    CONTINUE_WATCHING_LABEL, NOTHING_TO_CONTINUE_LABEL, TRACKED_PLAYS_LABEL,
};

mod featured;

use featured::{enriched_media, featured_panel};

fn play_pill(play_count: u32, cx: &mut App) -> impl IntoElement {
    let label = if play_count == 1 {
        "1 play".to_string()
    } else {
        format!("{play_count} plays")
    };
    div()
        .rounded_full()
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .px_2()
        .py_0p5()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child(label),
        )
}

fn history_row_meta(item: &HistoryItem) -> Vec<String> {
    let mut meta = vec![item.kind_text().to_string()];
    if let Some(episode) = &item.episode_label {
        meta.push(episode.clone());
    }
    if let Some(position) = resumable_position_secs(item) {
        meta.push(format!("Resumes at {}", format_position(Some(position))));
    }
    meta
}

fn history_row_media(item: &HistoryItem) -> MediaRef {
    let mut media = media_from_title(&item.title, "History");
    media.title = clean_stored_display_title(&item.title);
    media.episode_label.clone_from(&item.episode_label);
    if item.kind == MediaKind::Episode {
        media.kind = MediaKind::Episode;
    }
    media
}

fn history_row(
    item: &HistoryItem,
    show_pill: bool,
    on_play: &PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let media = history_row_media(item);
    let play_media = media.clone();
    let play = on_play.clone();
    let meta = history_row_meta(item);
    let mut row = h_flex()
        .items_center()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(media.title.clone()),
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
        );
    if show_pill {
        row = row.child(play_pill(item.play_count, cx));
    }
    row
}

struct ContinueBodyInputs<'a> {
    items: &'a [HistoryItem],
    pool: &'a [&'a MediaRef],
    watchlisted: &'a dyn Fn(&str) -> bool,
    on_open: &'a OpenHandler,
    on_toggle_watchlist: &'a WatchlistHandler,
    on_play: &'a PlayHandler,
}

fn continue_body(inputs: &ContinueBodyInputs<'_>, cx: &mut App) -> Vec<AnyElement> {
    let ContinueBodyInputs {
        items,
        pool,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        on_play,
    } = inputs;
    let on_open = *on_open;
    let on_toggle_watchlist = *on_toggle_watchlist;
    let on_play = *on_play;
    let in_progress: Vec<&HistoryItem> = items.iter().filter(|item| is_in_progress(item)).collect();
    if in_progress.is_empty() {
        return vec![
            empty_state_with_icon(
                NOTHING_TO_CONTINUE_LABEL,
                "Titles you play through playr are recorded here with their resume position and next episode.",
                IconName::Clock,
                None,
                cx,
            )
            .into_any_element(),
        ];
    }
    let featured = in_progress[0];
    let featured_media = enriched_media(featured, pool);
    let mut body = vec![featured_panel(&featured_media, on_play, on_open, cx).into_any_element()];
    let remaining: Vec<&HistoryItem> = in_progress.iter().skip(1).copied().collect();
    if !remaining.is_empty() {
        body.push(
            h_flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .text_base()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("MORE FROM YOUR HISTORY"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("Based on your recent titles"),
                )
                .into_any_element(),
        );
        body.push(
            h_flex()
                .id("continue-more-row")
                .restrict_scroll_to_axis()
                .gap_3()
                .overflow_x_scrollbar()
                .children(remaining.iter().map(|item| {
                    let media = enriched_media(item, pool);
                    poster_card(
                        media.clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    )
                    .with_play(on_play.clone())
                    .into_any_element()
                }))
                .into_any_element(),
        );
    }
    body
}

fn group_header(title: &str, note: &str, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(note.to_string()),
        )
}

fn stat_cards_row(snapshot: &StatsSnapshot, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_stretch()
        .gap_4()
        .child(stat_card(
            TRACKED_PLAYS_LABEL,
            snapshot.total_plays_tracked.to_string(),
            tracked_entries_sub(snapshot.tracked_entries),
            cx,
        ))
        .child(stat_card(
            "HISTORY ENTRIES",
            snapshot.total_entries.to_string(),
            format!(
                "{} tracked · {} untracked",
                snapshot.tracked_entries, snapshot.untracked_entries
            ),
            cx,
        ))
        .child(stat_card(
            "WATCH TIME",
            format_tracked_duration(snapshot.total_watched_secs),
            "Tracked playback".to_string(),
            cx,
        ))
}

fn history_panel(items: &[HistoryItem], on_play: &PlayHandler, cx: &mut App) -> impl IntoElement {
    let tracked: Vec<&HistoryItem> = items.iter().filter(|item| item.play_count > 0).collect();
    let untracked: Vec<&HistoryItem> = items.iter().filter(|item| item.play_count == 0).collect();
    let mut panel = v_flex()
        .gap_3()
        .p_5()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border);
    if !tracked.is_empty() {
        panel = panel
            .child(group_header("RECENT ACTIVITY", "Tracked", cx))
            .children(
                tracked
                    .iter()
                    .map(|item| history_row(item, true, on_play, cx).into_any_element()),
            );
    }
    if !untracked.is_empty() {
        if !tracked.is_empty() {
            panel = panel.child(div().h_1().w_full().bg(cx.theme().border));
        }
        panel = panel
            .child(group_header("OLDER OR EXTERNAL", "Not tracked", cx))
            .children(
                untracked
                    .iter()
                    .map(|item| history_row(item, false, on_play, cx).into_any_element()),
            );
    }
    panel
}

fn history_body(
    items: &[HistoryItem],
    snapshot: &StatsSnapshot,
    on_play: &PlayHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    vec![
        stat_cards_row(snapshot, cx).into_any_element(),
        history_panel(items, on_play, cx).into_any_element(),
    ]
}

pub(crate) struct HistoryRenderInputs<'a> {
    pub(crate) items: &'a [HistoryItem],
    pub(crate) state: &'a LoadState,
    pub(crate) continue_only: bool,
    pub(crate) pool: &'a [&'a MediaRef],
    pub(crate) snapshot: &'a StatsSnapshot,
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: OpenHandler,
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    pub(crate) on_play: PlayHandler,
}

pub(crate) fn render(inputs: &HistoryRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let items = inputs.items;
    let state = inputs.state;
    let continue_only = inputs.continue_only;
    let pool = inputs.pool;
    let snapshot = inputs.snapshot;
    let watchlisted = inputs.watchlisted;
    let on_open = &inputs.on_open;
    let on_toggle_watchlist = &inputs.on_toggle_watchlist;
    let on_play = &inputs.on_play;
    let mut page = v_flex().gap_4().p_6();
    page = page.child(if continue_only {
        heading_block(
            "IN PROGRESS",
            CONTINUE_WATCHING_LABEL,
            "Pick up where you left off. Your playback position is saved.",
            cx,
        )
        .into_any_element()
    } else {
        heading_block(
            "YOUR ACTIVITY",
            "Watch history",
            "Your recent playback, with tracked and older entries clearly separated.",
            cx,
        )
        .into_any_element()
    });
    if *state == LoadState::Loading && items.is_empty() {
        return page.child(loading_state("history", cx));
    }
    if continue_only {
        let inputs = ContinueBodyInputs {
            items,
            pool,
            watchlisted,
            on_open,
            on_toggle_watchlist,
            on_play,
        };
        return page.children(continue_body(&inputs, cx));
    }

    if items.is_empty() {
        return page.child(empty_state_with_icon(
            "No history yet",
            "Titles you play through playr are recorded here with their resume position and next episode.",
            IconName::Clock,
            None,
            cx,
        ));
    }
    page = page.children(history_body(items, snapshot, on_play, cx));
    page
}

#[cfg(test)]
mod tests;
