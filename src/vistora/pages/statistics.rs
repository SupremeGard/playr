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

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, div};

use crate::vistora::components::states::{LoadState, empty_state_with_icon, loading_state};
use crate::vistora::services::stats_service::{
    ActivityBucket, StatsSnapshot, format_tracked_duration,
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
        // B7d (B6 A23): the frame's mixed-branch wording verbatim,
        // bound to the same counts.
        format!(
            "Based on {} tracked entries and {} tracked plays; {} older or external-player entries are not tracked.",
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
#[expect(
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
                .text_size(gpui_kit::rems(1.875))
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

/// One frame metric card (B7d): caps label, large value, muted sub.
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
                .text_size(gpui_kit::rems(1.75))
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

/// Panel heading row: semibold title + muted inline note (B7d frame
/// breakdown panels).
fn panel_heading(title: &str, note: &str, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_baseline()
        .gap_2()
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

/// One plain breakdown row (B7d/A23): label left, muted value right,
/// no index and no bars — the numbers already state the weight.
fn plain_row(label: String, value: String, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(label),
        )
        .child(
            div()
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
#[expect(
    clippy::too_many_lines,
    reason = "one render fn lays out every stat section in order, like the other pages; shrink tracked by the size-budget.toml ratchet (scripts/size-budget.py)"
)]
pub(crate) fn render(stats: &StatsSnapshot, load: &LoadState, cx: &mut App) -> impl IntoElement {
    let mut page = v_flex().gap_4().p_6();
    page = page.child(heading_block(
        "YOUR ACTIVITY",
        "Statistics",
        "A clear view of what you have watched and how you watch it.",
        cx,
    ));
    if *load == LoadState::Loading && stats.total_entries == 0 {
        return page.child(loading_state("statistics", cx));
    }
    if stats.total_entries == 0 {
        return page.child(empty_state_with_icon(
            "No statistics yet",
            "Play something through playr and your tracked watch time, completions and favourite genres will appear here.",
            IconName::ChartColumn,
            None,
            cx,
        ));
    }

    // Coverage panel (B7d/A23): the coverage note in the frame's
    // bordered panel; wording per branch from `coverage_note`.
    page = page.child(
        div()
            .p_4()
            .rounded_lg()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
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

    // Metric cards (B7d frame, replacing the old Overview rows).
    // Average completion keeps its honest unavailable state: when no
    // entry reported a duration the value reads "Not available" at
    // text_base (a 28px number would fabricate one) — B6 A23.
    let completion_card = match stats.avg_completion_pct {
        Some(pct) => stat_card(
            "AVERAGE COMPLETION",
            format!("{pct:.1}%"),
            format!(
                "{} movie{} · {} episode{} completed",
                stats.movies_completed,
                if stats.movies_completed == 1 { "" } else { "s" },
                stats.episodes_completed,
                if stats.episodes_completed == 1 {
                    ""
                } else {
                    "s"
                },
            ),
            cx,
        )
        .into_any_element(),
        None => v_flex()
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
                    .child("AVERAGE COMPLETION"),
            )
            .child(
                div()
                    .text_base()
                    .font_semibold()
                    .text_color(cx.theme().foreground)
                    .child("Not available"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("No entries with a known duration"),
            )
            .into_any_element(),
    };
    page = page.child(
        h_flex()
            .items_stretch()
            .gap_4()
            .child(stat_card(
                "TRACKED WATCH TIME",
                format_tracked_duration(stats.total_watched_secs),
                "Tracked viewing only".to_string(),
                cx,
            ))
            .child(stat_card(
                "TRACKED PLAYS",
                stats.total_plays_tracked.to_string(),
                tracked_entries_sub(stats.tracked_entries),
                cx,
            ))
            .child(stat_card(
                "UNIQUE TITLES PLAYED",
                stats.unique_titles_played.to_string(),
                format!(
                    "From {} history entr{}",
                    stats.total_entries,
                    if stats.total_entries == 1 { "y" } else { "ies" }
                ),
                cx,
            ))
            .child(completion_card),
    );

    // Breakdown pair (B7d/A23): plain rows, no indexes, no bars.
    let mut watched_panel = v_flex()
        .gap_3()
        .flex_1()
        .min_w_0()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(panel_heading(
            "Most watched",
            "Plays recorded in your library",
            cx,
        ));
    if stats.most_watched.is_empty() {
        watched_panel = watched_panel.child(empty_line(
            "No tracked plays yet — titles you replay through the player will rank here. Older plays have no recorded play count to rank by.",
            cx,
        ));
    } else {
        for entry in &stats.most_watched {
            let plays = if entry.play_count == 1 {
                "1 play".to_string()
            } else {
                format!("{} plays", entry.play_count)
            };
            watched_panel = watched_panel.child(plain_row(entry.title.clone(), plays, cx));
        }
    }
    let mut genres_panel = v_flex()
        .gap_3()
        .flex_1()
        .min_w_0()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(panel_heading("Top genres", "Weighted by tracked plays", cx));
    if stats.top_genres.is_empty() {
        genres_panel =
            genres_panel.child(empty_line("No genres recorded in your history yet.", cx));
    } else {
        for (genre, count) in &stats.top_genres {
            genres_panel = genres_panel.child(plain_row(genre.clone(), count.to_string(), cx));
        }
        genres_panel = genres_panel.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Older entries count once each."),
        );
    }
    page = page.child(
        h_flex()
            .items_stretch()
            .gap_4()
            .child(watched_panel)
            .child(genres_panel),
    );

    // Series in progress (B7d frame): amber accent bar inside the
    // panel's left edge, heading + joined titles (or the honest
    // empty line). The old explanatory note is not drawn (frame).
    let series_body = if stats.series_in_progress.is_empty() {
        empty_line("No series with an unfinished episode in your history.", cx).into_any_element()
    } else {
        div()
            .text_sm()
            .text_color(cx.theme().foreground)
            .child(stats.series_in_progress.join(", "))
            .into_any_element()
    };
    page = page.child(
        div()
            .relative()
            .p_4()
            .rounded_lg()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .absolute()
                    .left_3()
                    .top_3()
                    .bottom_3()
                    .w(gpui_kit::px(3.))
                    .rounded_full()
                    .bg(cx.theme().primary),
            )
            .child(
                div().pl_5().child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_base()
                                .font_semibold()
                                .text_color(cx.theme().foreground)
                                .child("Series in progress"),
                        )
                        .child(series_body),
                ),
            ),
    );

    // Activity windows (retained below the fold, B6 A23): same bar
    // rows, each section now in the shared panel chrome.
    let monthly_section = v_flex()
        .gap_2()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(section_heading("Activity by month", cx))
        .child(section_note(
            "Entries played per month over the last 12 months.",
            cx,
        ))
        .child(activity_rows(&stats.monthly_activity, cx));
    page = page.child(monthly_section);

    let mut yearly_section = v_flex()
        .gap_2()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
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
        // B7d/A23: frame mixed-branch wording bound to the same counts.
        assert!(
            mixed.contains("3 tracked entries and 7 tracked plays"),
            "{mixed}"
        );
        assert!(mixed.contains("2 older"), "{mixed}");
        assert!(mixed.contains("are not tracked"), "{mixed}");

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
