//! History page: real watch history with resume positions, plus the
//! Continue Watching surface (issue #80 B7d): a featured resume panel
//! over the remaining in-progress cards on Continue, and stat cards
//! plus tracked/older groups on History.
//!
//! The tracked predicate is the one `stats_service::compute` uses
//! (`play_count > 0`, its tracked/untracked split) — never
//! `watched_secs > 0`, because a tracked play can record 0 watched
//! seconds when session timing was unavailable.

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, rems};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use crate::vistora::components::page_chrome::{
    heading_block, portrait_artwork, stat_card, tracked_entries_sub,
};
use crate::vistora::components::poster_card::{
    OpenHandler, PlayHandler, WatchlistHandler, cream_button, format_runtime_secs,
    media_from_title, play_button_label, poster_card,
};
use crate::vistora::components::states::{LoadState, empty_state_with_icon, loading_state};
use crate::vistora::services::history_service::{
    HistoryItem, format_position, hero_match, is_in_progress, progress_fraction,
};
use crate::vistora::services::stats_service::{StatsSnapshot, format_tracked_duration};
use crate::vistora::services::{MediaKind, MediaRef};

/// One history row enriched from the pool (the Home
/// `continue_watching_items` rule): pool facts flow through, history
/// identity (title, source, episode, play target, progress, resume
/// position) always wins.
fn enriched_media(item: &HistoryItem, pool: &[&MediaRef]) -> MediaRef {
    let mut media = hero_match(item, pool)
        .cloned()
        .unwrap_or_else(|| media_from_title(&item.title, "History"));
    media.title.clone_from(&item.title);
    media.source_label = "History".to_string();
    media.episode_label.clone_from(&item.episode_label);
    if item.kind == MediaKind::Episode {
        media.kind = MediaKind::Episode;
    }
    media.play_target = Some(item.title.clone());
    media.progress = progress_fraction(item.position_secs, item.duration_secs);
    media.resume_position_secs = item.position_secs;
    media
}

/// Continue featured panel (B7d frame): portrait poster, NOW PLAYING
/// eyebrow, title, enriched meta, overview, and the resume/progress
/// row plus bar (only when the fraction is known), followed by the
/// cream RESUME and outline DETAILS actions.
/// Featured-panel meta facts (year · runtime · genres · rating),
/// in display order. Pure formatting over the enriched media.
fn featured_meta(media: &MediaRef) -> Vec<String> {
    let mut meta = Vec::new();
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

/// Featured-panel progress row + bar, only when the fraction is
/// honestly known (position and duration both recorded); never
/// fabricated.
fn featured_progress(item: &HistoryItem, media: &MediaRef, cx: &mut App) -> Option<AnyElement> {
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
                            .child(
                                format!("Resume at {}", format_position(item.position_secs))
                                    .to_uppercase(),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{:.0}% watched", fraction * 100.0).to_uppercase()),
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

/// Featured-panel actions: cream RESUME (B6 cream scope:
/// featured/resume panels, as the Home hero PLAY), label from the
/// shared `play_button_label` rule, caps-transformed (A16), plus the
/// outline DETAILS button.
fn featured_actions(
    item: &HistoryItem,
    media: &MediaRef,
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let play_media = media.clone();
    let play = on_play.clone();
    let open_media = media.clone();
    let open = on_open.clone();
    let resume_label = play_button_label(item.position_secs).to_uppercase();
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

fn featured_panel(
    item: &HistoryItem,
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
            .child(item.title.clone()),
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
    if let Some(progress) = featured_progress(item, media, cx) {
        text = text.child(progress);
    }
    text = text.child(featured_actions(item, media, on_play, on_open, cx));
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

/// Neutral play-count pill (B7d frame tokenisation): background fill,
/// border, primary text — amber text on a neutral surface, never an
/// amber outline fill.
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

/// One History row: title + honest meta (kind, episode, resume
/// position), the retained Play action, and — for tracked rows —
/// the play-count pill beside it.
fn history_row(
    item: &HistoryItem,
    show_pill: bool,
    on_play: &PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut media = media_from_title(&item.title, "History");
    if item.kind == MediaKind::Episode {
        media.kind = MediaKind::Episode;
    }
    let play_media = media.clone();
    let play = on_play.clone();
    let mut meta = vec![item.kind_text().to_string()];
    if let Some(episode) = &item.episode_label {
        meta.push(episode.clone());
    }
    if let Some(position) = item.position_secs {
        meta.push(format!("Resumes at {}", format_position(Some(position))));
    }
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
        );
    if show_pill {
        row = row.child(play_pill(item.play_count, cx));
    }
    row
}

/// Continue-body inputs, bundled so the section helper stays
/// within the argument budget and [`render`] keeps one signature
/// for both modes: the in-progress items, the enrichment pool, the
/// watchlisted predicate, and the shell-owned card handlers.
struct ContinueBodyInputs<'a> {
    /// History items to filter to in-progress entries.
    items: &'a [HistoryItem],
    /// Display-filtered pool enriching the featured panel/cards.
    pool: &'a [&'a MediaRef],
    /// Watchlisted predicate for the remaining poster cards.
    watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler for the remaining cards.
    on_open: &'a OpenHandler,
    /// Watchlist-toggle handler for the remaining cards.
    on_toggle_watchlist: &'a WatchlistHandler,
    /// Play handler (featured RESUME and remaining cards).
    on_play: &'a PlayHandler,
}

/// Continue Watching body sections (featured panel plus the
/// remaining in-progress scroll row), in page order.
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
                "Nothing to continue",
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
    let mut body =
        vec![featured_panel(featured, &featured_media, on_play, on_open, cx).into_any_element()];
    // Remaining in-progress rows (the exact featured row excluded by
    // position in the in-progress list), as landscape cards in one
    // horizontal scroll row under the frame heading row.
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

/// One panel group heading row (title left, muted note right).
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

/// Stat cards bound to the shell snapshot (B7d frame).
fn stat_cards_row(snapshot: &StatsSnapshot, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_stretch()
        .gap_4()
        .child(stat_card(
            "TRACKED PLAYS",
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

/// History panel: one panel, two honest groups (B6 A23) — tracked
/// rows carry the play-count pill; older/untracked rows list
/// individually with Play only.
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

/// History body sections: the stat-cards row over the grouped panel.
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

/// Inputs for [`render`], bundled so the page entry point stays
/// within the argument budget for both History and Continue Watching:
/// the history slice and load/derived state, the enrichment pool, the
/// watchlisted predicate, and the shell-owned handlers.
pub(crate) struct HistoryRenderInputs<'a> {
    /// History rows from the shell.
    pub(crate) items: &'a [HistoryItem],
    /// History load lifecycle.
    pub(crate) state: &'a LoadState,
    /// Whether to render the Continue Watching surface.
    pub(crate) continue_only: bool,
    /// Display-filtered pool enriching the Continue featured panel/cards.
    pub(crate) pool: &'a [&'a MediaRef],
    /// Shell-computed stats binding the History stat cards.
    pub(crate) snapshot: &'a StatsSnapshot,
    /// Watchlisted predicate for poster cards.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    pub(crate) on_open: OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    /// Play handler.
    pub(crate) on_play: PlayHandler,
}

/// Render History (or Continue Watching when `continue_only`).
/// `pool` enriches the Continue featured panel/cards; `stats` binds
/// the History stat cards. Both are computed by the shell.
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
            "Continue watching",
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
mod tests {
    use super::*;

    fn item(position: Option<u64>, completed: Option<bool>, kind: &str) -> HistoryItem {
        HistoryItem {
            title: "Title".to_string(),
            kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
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
    fn tracked_entries_sublabel_pluralizes() {
        assert_eq!(tracked_entries_sub(1), "Across 1 tracked entry");
        assert_eq!(tracked_entries_sub(3), "Across 3 tracked entries");
    }

    #[test]
    fn enriched_media_carries_history_resume_facts_and_identity() {
        let mut row = item(Some(54), None, "movie");
        row.duration_secs = Some(600);
        let media = enriched_media(&row, &[]);
        assert_eq!(media.resume_position_secs, Some(54));
        assert_eq!(media.progress, Some(0.09));
        assert_eq!(media.source_label, "History");
        assert_eq!(media.play_target.as_deref(), Some("Title"));
    }
}
