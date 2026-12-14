//! Statistics page (issue #66): watch time, completions, genres and
//! activity derived on render from the shell's history vector by
//! `services::stats_service::compute`.
//!
//! Profile isolation: the shell only ever holds the *active*
//! profile's history (loaded unlocked, never while the PIN gate is
//! up — see the invariant documented on `stats_service::compute`),
//! and the gate replaces this surface while locked, so the numbers
//! here can never mix profiles. Charts are hand-rolled relative-width
//! bars in the `poster_card`/player-seek pattern — no chart
//! dependency, and every non-computable metric is labelled rather
//! than faked (see the coverage note under the title).

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _};

use super::history::LoadState;
use crate::vistora::components::states::{empty_state, loading_state};
use crate::vistora::services::stats_service::{
    format_tracked_duration, ActivityBucket, StatsSnapshot,
};

/// Coverage caveat under the title: what the tracked numbers below
/// are actually based on. Pure so the honest-labelling copy is
/// testable without rendering.
fn coverage_note(stats: &StatsSnapshot) -> String {
    if stats.tracked_entries == 0 && stats.untracked_entries > 0 {
        format!(
            "Based on {} older entries with no playback tracking: tracked \
             watch time, tracked plays and most-watched read 0 and average \
             completion is unavailable — nothing below guesses at plays \
             that were never measured.",
            stats.untracked_entries
        )
    } else if stats.untracked_entries > 0 {
        format!(
            "Based on {} tracked entries ({} tracked plays); {} older or \
             external-player entries aren't tracked, so watch time and play \
             counts cover tracked viewing only.",
            stats.tracked_entries, stats.total_plays_tracked, stats.untracked_entries
        )
    } else {
        format!(
            "Based on {} tracked entries ({} tracked plays), all recorded \
             with playback facts.",
            stats.tracked_entries, stats.total_plays_tracked
        )
    }
}

/// Bar fill fraction for `value` against the section max, clamped to
/// `0.0..=1.0`; a zero max (nothing played in the window) draws
/// empty tracks instead of dividing by zero.
#[allow(
    clippy::cast_precision_loss,
    reason = "bar widths are display-grade; counts are small entry tallies"
)]
fn bar_fraction(value: u64, max: u64) -> f32 {
    if max == 0 {
        0.0
    } else {
        (value as f32 / max as f32).clamp(0.0, 1.0)
    }
}

/// One labelled bar row: name, track with a primary fill sized by
/// `fraction`, and the exact value as text (the bar never stands
/// alone without its number).
fn bar_row(label: String, fraction: f32, value: String, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w_40()
                .flex_shrink_0()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .h_2()
                .rounded_full()
                .bg(cx.theme().border)
                .child(
                    div()
                        .h_2()
                        .rounded_full()
                        .bg(cx.theme().primary)
                        .w(gpui_kit::relative(fraction)),
                ),
        )
        .child(
            div()
                .w_20()
                .flex_shrink_0()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(value),
        )
}

/// Section heading in the page's type scale.
fn section_heading(title: &str, cx: &mut App) -> impl IntoElement {
    div()
        .text_lg()
        .font_semibold()
        .text_color(cx.theme().foreground)
        .child(title.to_string())
}

/// Muted explanatory line under a section heading.
fn section_note(text: &str, cx: &mut App) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_string())
}

/// Muted "nothing computable here" line for an empty section.
fn empty_line(text: &str, cx: &mut App) -> impl IntoElement {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.to_string())
}

/// Activity buckets as scaled bar rows (also the yearly section).
fn activity_rows(buckets: &[ActivityBucket], cx: &mut App) -> impl IntoElement {
    let max = buckets.iter().map(|bucket| bucket.count).max().unwrap_or(0);
    let mut section = v_flex().gap_2();
    for bucket in buckets {
        section = section.child(bar_row(
            bucket.label.clone(),
            bar_fraction(bucket.count, max),
            bucket.count.to_string(),
            cx,
        ));
    }
    section
}

/// Render the Statistics page from a computed snapshot.
#[allow(
    clippy::too_many_lines,
    reason = "one render fn lays out every stat section in order, like the other pages"
)]
pub fn render(stats: &StatsSnapshot, load_state: &LoadState, cx: &mut App) -> impl IntoElement {
    let mut page = v_flex().gap_4().p_6();
    page = page.child(
        div()
            .text_xl()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Statistics"),
    );
    if *load_state == LoadState::Loading && stats.total_entries == 0 {
        return page.child(loading_state("statistics", cx));
    }
    if stats.total_entries == 0 {
        return page.child(empty_state(
            "No statistics yet",
            "Play something through playr and your tracked watch time, completions and favourite genres will appear here.",
            cx,
        ));
    }

    page = page.child(
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(coverage_note(stats)),
    );

    // Distinct state (b): history exists but predates tracking. The
    // computable sections below still render; this box says plainly
    // why the tracked numbers read 0 / unavailable.
    if stats.tracked_entries == 0 {
        page = page.child(
            v_flex()
                .gap_1()
                .p_3()
                .rounded_lg()
                .bg(cx.theme().secondary)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child("Your history predates playback tracking"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(
                            "These plays were recorded before watch-time and play-count facts existed (or in an external player). Activity, genres and series below come from what those rows do know: when you played, what, and its genres.",
                        ),
                ),
        );
    }

    // Overview numbers.
    let average_completion = stats.avg_completion_pct.map_or_else(
        || "Not available (no known durations)".to_string(),
        |pct| format!("{pct:.1}%"),
    );
    let overview: [(&str, String); 7] = [
        (
            "Tracked watch time",
            format_tracked_duration(stats.total_watched_secs),
        ),
        ("Tracked plays", stats.total_plays_tracked.to_string()),
        (
            "History entries",
            format!(
                "{} ({} tracked · {} untracked)",
                stats.total_entries, stats.tracked_entries, stats.untracked_entries
            ),
        ),
        (
            "Unique titles played",
            stats.unique_titles_played.to_string(),
        ),
        ("Movies completed", stats.movies_completed.to_string()),
        ("Episodes completed", stats.episodes_completed.to_string()),
        ("Average completion", average_completion),
    ];
    let mut overview_section = v_flex().gap_2().child(section_heading("Overview", cx));
    for (label, value) in overview {
        overview_section = overview_section.child(
            h_flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w_48()
                        .flex_shrink_0()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(value),
                ),
        );
    }
    if stats.avg_completion_pct.is_none() {
        overview_section = overview_section.child(section_note(
            "Average completion is measured only over entries whose player reported a duration; none of yours did.",
            cx,
        ));
    }
    page = page.child(overview_section);

    // Series in progress.
    let mut series_section = v_flex()
        .gap_2()
        .child(section_heading("Series in progress", cx));
    series_section = series_section.child(section_note(
        "Series with at least one started episode you haven't finished. History can't show episodes that haven't aired or been played yet.",
        cx,
    ));
    if stats.series_in_progress.is_empty() {
        series_section = series_section.child(empty_line(
            "No series with an unfinished episode in your history.",
            cx,
        ));
    } else {
        series_section = series_section.child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(stats.series_in_progress.join(", ")),
        );
    }
    page = page.child(series_section);

    // Top genres.
    let mut genres_section = v_flex().gap_2().child(section_heading("Top genres", cx));
    genres_section = genres_section.child(section_note(
        "Weighted by tracked plays; older entries count once each.",
        cx,
    ));
    if stats.top_genres.is_empty() {
        genres_section =
            genres_section.child(empty_line("No genres recorded in your history yet.", cx));
    } else {
        let max = stats
            .top_genres
            .iter()
            .map(|(_, count)| *count)
            .max()
            .unwrap_or(0);
        for (genre, count) in &stats.top_genres {
            genres_section = genres_section.child(bar_row(
                genre.clone(),
                bar_fraction(*count, max),
                count.to_string(),
                cx,
            ));
        }
    }
    page = page.child(genres_section);

    // Most watched.
    let mut watched_section = v_flex().gap_2().child(section_heading("Most watched", cx));
    if stats.most_watched.is_empty() {
        watched_section = watched_section.child(empty_line(
            "No tracked plays yet — titles you replay through the player will rank here. Older plays have no recorded play count to rank by.",
            cx,
        ));
    } else {
        for (index, entry) in stats.most_watched.iter().enumerate() {
            let plays = if entry.play_count == 1 {
                "1 play".to_string()
            } else {
                format!("{} plays", entry.play_count)
            };
            watched_section = watched_section.child(
                h_flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w_8()
                            .flex_shrink_0()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{}.", index + 1)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(entry.title.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(plays),
                    ),
            );
        }
    }
    page = page.child(watched_section);

    // Activity windows.
    let monthly_section = v_flex()
        .gap_2()
        .child(section_heading("Activity by month", cx))
        .child(section_note(
            "Entries played per month over the last 12 months.",
            cx,
        ))
        .child(activity_rows(&stats.monthly_activity, cx));
    page = page.child(monthly_section);

    let mut yearly_section = v_flex()
        .gap_2()
        .child(section_heading("Activity by year", cx))
        .child(section_note(
            "Entries played per year in your recorded history.",
            cx,
        ));
    if stats.yearly_activity.is_empty() {
        yearly_section = yearly_section.child(empty_line("No plays with a recorded date yet.", cx));
    } else {
        yearly_section = yearly_section.child(activity_rows(&stats.yearly_activity, cx));
    }
    page = page.child(yearly_section);

    page
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(tracked: usize, untracked: usize, plays: u64) -> StatsSnapshot {
        StatsSnapshot {
            total_entries: tracked + untracked,
            tracked_entries: tracked,
            untracked_entries: untracked,
            total_plays_tracked: plays,
            ..StatsSnapshot::default()
        }
    }

    #[test]
    fn bar_fraction_scales_and_clamps_without_dividing_by_zero() {
        assert_eq!(bar_fraction(0, 0), 0.0);
        assert_eq!(bar_fraction(5, 0), 0.0);
        assert_eq!(bar_fraction(0, 10), 0.0);
        assert_eq!(bar_fraction(5, 10), 0.5);
        assert_eq!(bar_fraction(10, 10), 1.0);
        assert_eq!(bar_fraction(15, 10), 1.0);
    }

    #[test]
    fn coverage_note_labels_tracked_and_untracked_coverage() {
        let mixed = coverage_note(&snapshot(3, 2, 7));
        assert!(
            mixed.contains("3 tracked entries (7 tracked plays)"),
            "{mixed}"
        );
        assert!(mixed.contains("2 older"), "{mixed}");
        assert!(mixed.contains("tracked viewing only"), "{mixed}");

        let legacy = coverage_note(&snapshot(0, 4, 0));
        assert!(legacy.contains("4 older entries"), "{legacy}");
        assert!(legacy.contains("never measured"), "{legacy}");

        let all_tracked = coverage_note(&snapshot(5, 0, 9));
        assert!(
            all_tracked.contains("5 tracked entries (9 tracked plays)"),
            "{all_tracked}"
        );
        assert!(all_tracked.contains("all recorded"), "{all_tracked}");
    }
}
