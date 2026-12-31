use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, Styled as _, TestSupportExt as _, div, rems,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use crate::components::page_chrome::{heading_block, stat_card, tracked_entries_sub};
use crate::components::poster_card::{
    OpenHandler, POSTER_WIDTH_REMS, PlayHandler, WatchlistHandler, poster_card,
};
use crate::components::poster_row::rail_heading;
use crate::components::states::{LoadState, empty_state_with_icon, loading_state};
use crate::services::MediaRef;
use crate::services::history_service::{HistoryItem, is_in_progress};
use crate::services::stats_service::{StatsSnapshot, format_tracked_duration};
use crate::services::text::plural;
use crate::state::ui_copy::{
    CONTINUE_WATCHING_LABEL, NOTHING_TO_CONTINUE_LABEL, TRACKED_PLAYS_LABEL, play_aria_label,
};
use crate::theme::page_padding_rems;

mod featured;

use featured::{enriched_media, featured_panel};

fn history_card_facts(item: &HistoryItem) -> Vec<String> {
    let plays = match item.play_count {
        0 => "Not tracked".to_string(),
        count => format!("{count} {}", plural(count == 1, "play", "plays")),
    };
    vec![item.kind_text().to_string(), plays]
}

fn split_history(items: &[HistoryItem]) -> (Vec<&HistoryItem>, Vec<&HistoryItem>) {
    items.iter().partition(|item| item.play_count > 0)
}

struct HistoryCardInputs<'a> {
    pool: &'a [&'a MediaRef],
    watchlisted: &'a dyn Fn(&str) -> bool,
    on_open: &'a OpenHandler,
    on_toggle_watchlist: &'a WatchlistHandler,
    on_play: &'a PlayHandler,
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

fn history_card(item: &HistoryItem, inputs: &HistoryCardInputs<'_>, cx: &mut App) -> AnyElement {
    let HistoryCardInputs {
        pool,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        on_play,
    } = inputs;
    let on_open = *on_open;
    let on_toggle_watchlist = *on_toggle_watchlist;
    let on_play = *on_play;
    let media = enriched_media(item, pool);
    let play_media = media.clone();
    let play = on_play.clone();
    let facts = history_card_facts(item).join(" · ");
    let play_label = play_aria_label(&media.title);
    v_flex()
        .w(rems(POSTER_WIDTH_REMS))
        .min_w_0()
        .flex_shrink_0()
        .justify_between()
        .gap_2()
        .child(
            poster_card(
                media.clone(),
                watchlisted(&media.id),
                on_open.clone(),
                on_toggle_watchlist.clone(),
            )
            .with_focus_key(format!("history-card-{}", media.id)),
        )
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .child(facts),
                )
                .child(
                    Button::new(format!("history-play-{}", item.title))
                        .primary()
                        .small()
                        .label("Play")
                        .accessibility_label(play_label)
                        .on_click(move |_, window, cx| play(play_media.clone(), window, cx)),
                ),
        )
        .into_any_element()
}

fn history_card_grid(
    items: &[&HistoryItem],
    inputs: &HistoryCardInputs<'_>,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .items_stretch()
        .gap_3()
        .children(
            items
                .iter()
                .copied()
                .map(|item| history_card(item, inputs, cx)),
        )
}

fn group_header(title: &str, note: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .w_full()
        .gap(rems(0.25))
        .child(rail_heading(title, None, cx))
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(note.to_string()),
        )
}

struct HistorySectionInputs<'a> {
    id: &'a str,
    title: &'a str,
    note: &'a str,
    items: &'a [&'a HistoryItem],
}

fn history_section(
    section: HistorySectionInputs<'_>,
    inputs: &HistoryCardInputs<'_>,
    cx: &mut App,
) -> impl IntoElement {
    v_flex()
        .id(section.id.to_string())
        .test_support()
        .w_full()
        .min_w_0()
        .gap_3()
        .child(group_header(section.title, section.note, cx))
        .child(history_card_grid(section.items, inputs, cx))
}

fn stat_cell(card: impl IntoElement) -> impl IntoElement {
    v_flex().flex_1().min_w(rems(12.)).child(card)
}

fn stat_cards_row(snapshot: &StatsSnapshot, cx: &mut App) -> impl IntoElement {
    h_flex()
        .w_full()
        .min_w_0()
        .flex_wrap()
        .items_stretch()
        .gap_4()
        .child(stat_cell(stat_card(
            TRACKED_PLAYS_LABEL,
            snapshot.total_plays_tracked.to_string(),
            tracked_entries_sub(snapshot.tracked_entries),
            cx,
        )))
        .child(stat_cell(stat_card(
            "HISTORY ENTRIES",
            snapshot.total_entries.to_string(),
            format!(
                "{} tracked · {} untracked",
                snapshot.tracked_entries, snapshot.untracked_entries
            ),
            cx,
        )))
        .child(stat_cell(stat_card(
            "WATCH TIME",
            format_tracked_duration(snapshot.total_watched_secs),
            "Tracked playback".to_string(),
            cx,
        )))
}

fn history_body(
    items: &[HistoryItem],
    snapshot: &StatsSnapshot,
    inputs: &HistoryCardInputs<'_>,
    cx: &mut App,
) -> Vec<AnyElement> {
    let (tracked, untracked) = split_history(items);
    let mut body = v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(1.5))
        .child(stat_cards_row(snapshot, cx));
    if !tracked.is_empty() {
        body = body.child(history_section(
            HistorySectionInputs {
                id: "history-section-tracked",
                title: "Recent activity",
                note: "Tracked",
                items: &tracked,
            },
            inputs,
            cx,
        ));
    }
    if !untracked.is_empty() {
        body = body.child(history_section(
            HistorySectionInputs {
                id: "history-section-untracked",
                title: "Older or external",
                note: "Not tracked",
                items: &untracked,
            },
            inputs,
            cx,
        ));
    }
    vec![body.into_any_element()]
}

pub(crate) struct HistoryRenderInputs<'a> {
    pub(crate) items: &'a [HistoryItem],
    pub(crate) state: &'a LoadState,
    pub(crate) continue_only: bool,
    pub(crate) pool: &'a [&'a MediaRef],
    pub(crate) snapshot: &'a StatsSnapshot,
    pub(crate) viewport_width: f32,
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
    let padding_rems = page_padding_rems(inputs.viewport_width);
    let mut page = v_flex()
        .w_full()
        .min_w_0()
        .gap_4()
        .px(rems(padding_rems))
        .pt(rems(1.5))
        .pb(rems(4.0));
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
    let card_inputs = HistoryCardInputs {
        pool,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        on_play,
    };
    page = page.children(history_body(items, snapshot, &card_inputs, cx));
    page
}

#[cfg(test)]
mod tests;
