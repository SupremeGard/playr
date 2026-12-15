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
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, rems, AnyElement, App, IntoElement, ParentElement as _, Styled as _, StyledImage as _,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use super::home::{hero_match, progress_fraction};
use super::PlayHandler;
use crate::vistora::components::poster_card::{
    cream_button, format_runtime_secs, media_from_title, poster_card, OpenHandler, WatchlistHandler,
};
use crate::vistora::components::states::{empty_state_with_icon, loading_state};
use crate::vistora::services::history_service::{format_position, HistoryItem};
use crate::vistora::services::stats_service::{format_tracked_duration, StatsSnapshot};
use crate::vistora::services::MediaRef;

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

/// Page heading block (B7d frame): amber eyebrow, 30px title, muted
/// subtitle — frame strings passed verbatim by the caller.
fn heading_block(eyebrow: &str, title: &str, subtitle: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child(eyebrow.to_string()),
        )
        .child(
            div()
                .text_size(rems(1.875))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(subtitle.to_string()),
        )
}

/// Portrait artwork for the Continue featured panel (frame
/// `rems(10)` × `rems(15)`): poster (backdrop fallback) covering the
/// box, else the A22 typographic fallback.
fn portrait_artwork(media: &MediaRef, cx: &mut App) -> AnyElement {
    let layer = media
        .poster_path
        .as_ref()
        .or(media.backdrop_path.as_ref())
        .map_or_else(
            || {
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui_kit::linear_gradient(
                        180.,
                        gpui_kit::linear_color_stop(cx.theme().sidebar, 0.),
                        gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_3()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_center()
                            .line_clamp(3)
                            .overflow_hidden()
                            .text_color(cx.theme().foreground)
                            .child(media.title.clone()),
                    )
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
        );
    div()
        .relative()
        .w(rems(10.))
        .h(rems(15.))
        .flex_shrink_0()
        .rounded_lg()
        .overflow_hidden()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .child(layer)
        .into_any_element()
}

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
    if item.kind_label == "episode" {
        media.kind_label = "series".to_string();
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
#[allow(
    clippy::too_many_lines,
    reason = "one linear featured panel; splitting would scatter the same theme lookups"
)]
fn featured_panel(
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
    // Progress row + bar only when the fraction is honestly known
    // (position and duration both recorded); never fabricated.
    if let Some(fraction) = media.progress {
        let fraction = fraction.clamp(0.0, 1.0);
        text = text.child(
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
        );
        text = text.child(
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
        );
    }
    // Cream RESUME (B6 cream scope: featured/resume panels, as the
    // Home hero PLAY), label from the shared `play_button_label`
    // rule, caps-transformed (A16).
    let resume_label = super::details::play_button_label(item.position_secs).to_uppercase();
    text = text.child(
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
            ),
    );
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

/// One History stat card (B7d frame): caps label, large value, muted
/// sublabel, all bound to the shell-computed snapshot.
fn stat_card(label: &str, value: String, sub: String, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .flex_1()
        .min_w_0()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_size(rems(1.75))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(value),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(sub),
        )
}

/// "Across N tracked entry/entries" sublabel (1-entry singular).
fn tracked_entries_sub(tracked: usize) -> String {
    format!(
        "Across {tracked} tracked entr{}",
        if tracked == 1 { "y" } else { "ies" }
    )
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

/// Render History (or Continue Watching when `continue_only`).
/// `pool` enriches the Continue featured panel/cards; `stats` binds
/// the History stat cards. Both are computed by the shell.
#[allow(clippy::too_many_arguments)]
#[allow(
    clippy::too_many_lines,
    reason = "one render fn for both modes (Continue featured/rows, History cards/groups); splitting would bury the mode branch"
)]
pub fn render(
    items: &[HistoryItem],
    state: &LoadState,
    continue_only: bool,
    pool: &[&MediaRef],
    snapshot: &StatsSnapshot,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_play: PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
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
        let in_progress: Vec<&HistoryItem> =
            items.iter().filter(|item| is_in_progress(item)).collect();
        if in_progress.is_empty() {
            return page.child(empty_state_with_icon(
                "Nothing to continue",
                "Titles you play through playr are recorded here with their resume position and next episode.",
                IconName::Clock,
                None,
                cx,
            ));
        }
        let featured = in_progress[0];
        let featured_media = enriched_media(featured, pool);
        page = page.child(featured_panel(
            featured,
            &featured_media,
            &on_play,
            &on_open,
            cx,
        ));
        // Remaining in-progress rows (the exact featured row excluded
        // by position in the in-progress list), as landscape cards
        // in one horizontal scroll row under the frame heading row.
        let remaining: Vec<&HistoryItem> = in_progress.iter().skip(1).copied().collect();
        if !remaining.is_empty() {
            page = page.child(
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
                    ),
            );
            page = page.child(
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
                    })),
            );
        }
        return page;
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
    // Stat cards bound to the shell snapshot (B7d frame).
    page = page.child(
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
            )),
    );
    // One panel, two honest groups (B6 A23): tracked rows carry the
    // play-count pill; older/untracked rows list individually with
    // Play only (retained functionality the frame does not draw).
    // Row sublabels are the honest meta format for every row — the
    // frame's "Most watched title" is a sample annotation, not data.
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
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("RECENT ACTIVITY"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Tracked"),
                    ),
            )
            .children(
                tracked
                    .iter()
                    .map(|item| history_row(item, true, &on_play, cx).into_any_element()),
            );
    }
    if !untracked.is_empty() {
        if !tracked.is_empty() {
            panel = panel.child(div().h_1().w_full().bg(cx.theme().border));
        }
        panel = panel
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("OLDER OR EXTERNAL"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("Not tracked"),
                    ),
            )
            .children(
                untracked
                    .iter()
                    .map(|item| history_row(item, false, &on_play, cx).into_any_element()),
            );
    }
    page = page.child(panel);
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
