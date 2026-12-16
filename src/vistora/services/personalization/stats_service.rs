//! Pure statistics aggregation over playback facts (issue #66).
//!
//! [`compute`] derives every number on the Statistics page from the
//! history rows the shell already holds — nothing derived is persisted.
//! The function is pure and deterministic: the current time is injected
//! as `now_secs` (no clock reads inside), so tests fix it and the shell
//! passes the real time at render.
//!
//! # Profile isolation invariant
//!
//! This service has no profile concept and performs no loading: it
//! aggregates exactly the slice it is given. Callers MUST pass only the
//! active profile's history. The Vistora shell upholds that upstream —
//! its history vec is loaded by `load_history` only for the unlocked
//! active profile (never while a PIN gate is up or profile boot failed)
//! and replaced wholesale on profile switch — so statistics can never
//! mix profiles, and while locked they are never computed at all (the
//! gated content is not rendered). That invariant lives in the shell;
//! it is stated here so no future caller re-derives it by loading
//! history itself.
//!
//! # Honesty rules (tracked vs untracked facts)
//!
//! History rows predate playback-facts tracking (#53): legacy and
//! external-player plays carry `play_count == 0`, `watched_secs == 0`
//! and usually unknown duration/completion. Every metric below is
//! defined so untracked rows contribute only what is genuinely known
//! and are counted separately (`tracked_entries` vs
//! `untracked_entries`) so the UI can label coverage instead of
//! presenting tracked-only numbers as totals. Unknown is never guessed.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::super::MediaKind;
use super::super::history_service::{HistoryItem, history_item_is_completed};

/// Monthly/yearly activity counts cap for the "top" lists.
const TOP_CAP: usize = 8;
/// Months in the rolling activity window (current month inclusive).
const MONTHLY_WINDOW: i64 = 12;

/// One activity bucket: a `YYYY-MM` month or a `YYYY` year label and
/// the number of history *entries* played then (entries, not
/// `play_count`-weighted plays — see [`compute`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActivityBucket {
    /// `YYYY-MM` on monthly buckets, `YYYY` on yearly ones (UTC).
    pub label: String,
    /// Entries whose `played_at` falls in the bucket.
    pub count: u64,
}

/// One most-watched title: display title plus its summed tracked
/// `play_count` (see [`compute`] for the grouping rule).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MostWatchedTitle {
    /// Title as recorded (from the row with the largest play count).
    pub title: String,
    /// Summed tracked plays across grouped rows.
    pub play_count: u32,
}

/// Everything the Statistics page renders, derived by [`compute`].
/// Every field is honest-or-empty: counts distinguish tracked from
/// untracked history so the UI labels coverage rather than faking
/// totals over rows that recorded no facts.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct StatsSnapshot {
    /// Sum of `watched_secs` over all entries (untracked entries
    /// contribute their recorded `0`). Labelled "tracked watch time"
    /// in the UI: legacy/external plays were never timed.
    pub total_watched_secs: u64,
    /// All entries inspected.
    pub total_entries: usize,
    /// Entries with tracked facts (`play_count > 0`).
    pub tracked_entries: usize,
    /// Entries without tracked facts (`play_count == 0`: legacy rows
    /// predating #53 and external-player plays).
    pub untracked_entries: usize,
    /// Sum of `play_count` over tracked entries (plays, not entries).
    pub total_plays_tracked: u64,
    /// Distinct normalized titles played (tracked and untracked).
    pub unique_titles_played: usize,
    /// Movie rows known completed (see [`compute`]).
    pub movies_completed: usize,
    /// Episode rows known completed (see [`compute`]).
    pub episodes_completed: usize,
    /// Display titles of series with at least one in-progress episode
    /// row (see [`compute`] for the precise definition), sorted by
    /// normalized title.
    pub series_in_progress: Vec<String>,
    /// `(genre, weighted count)` pairs, count descending then genre
    /// name ascending, capped at 8.
    pub top_genres: Vec<(String, u64)>,
    /// Entry counts for the last 12 UTC calendar months ending at
    /// `now_secs`' month, chronological, zero-filled.
    pub monthly_activity: Vec<ActivityBucket>,
    /// Entry counts per UTC year present in the (non-future) history,
    /// chronological; years with no entries are omitted.
    pub yearly_activity: Vec<ActivityBucket>,
    /// Mean per-entry completion percent over entries with a known
    /// positive duration; `None` when no such entry exists.
    pub avg_completion_pct: Option<f64>,
    /// Titles ranked by summed tracked `play_count`, descending with
    /// title-ascending ties, capped at 8.
    pub most_watched: Vec<MostWatchedTitle>,
}

/// Aggregate `history` (the active profile's rows only — see the
/// module-level profile invariant) as of `now_secs` into a snapshot.
///
/// Metric definitions:
///
/// - `total_watched_secs`: saturating sum of every entry's
///   `watched_secs`. Untracked entries record `0`, so this is tracked
///   watch time only; the UI labels it as such.
/// - tracked/untracked split: `play_count > 0` vs `== 0`.
///   `total_plays_tracked` sums `play_count` over tracked entries.
/// - completions: [`history_item_is_completed`] (recorded
///   `completed == Some(true)`, or position at/past a known positive
///   duration), split by structured kind (`MediaKind::Episode`)
///   vs movie. Unknown facts never count as completed.
/// - `series_in_progress`: episode rows grouped by normalized title
///   (`util::normalize`). A series qualifies when at least one of its
///   episode rows is in progress, where in-progress means *both*
///   not completed per [`history_item_is_completed`] *and* in progress
///   per `pages::history::is_in_progress` semantics (not known
///   `completed == Some(true)`, and started — a resume position, or,
///   for episodes, merely tracked per-episode). For episode rows the
///   second clause reduces to "compatibility with not-completed", so
///   the operative rule is: any non-completed episode row qualifies
///   its series; a series whose episode rows are all completed (by
///   either completion signal) is excluded. History alone cannot
///   know about unwatched or unaired episodes, so this says nothing
///   about a series' remaining episodes — only that started episode
///   viewing is unfinished. Display title comes from the most
///   recently played row in the group (`played_at` max, ties to the
///   lexicographically smallest title).
/// - `top_genres`: per entry, each distinct genre (trimmed,
///   case-insensitive dedupe within the entry; blank genres skipped)
///   gains weight `max(play_count, 1)` — legacy `play_count == 0`
///   weighs 1, i.e. "played at least once", the only honest reading.
///   Display name is the first-seen trimmed form. Sorted count desc,
///   then name asc; capped at 8.
/// - activity buckets count *entries* (one per history row) by
///   `played_at` in UTC — deliberately not `play_count`-weighted,
///   because rows are deduped and a replay bumps `play_count`
///   without a new played-at-dated row for the earlier plays.
///   Only entries with `played_at <= now_secs` are bucketed: a
///   future-dated row (clock moved backwards, corrupt file) has no
///   honest bucket. Monthly covers the last 12 calendar months
///   ending at `now_secs`' month inclusive, zero-filled. Yearly has
///   one bucket per year present among bucketed entries.
/// - `avg_completion_pct`: per entry with `duration_secs == Some(d)`,
///   `d > 0`: `min(watched_secs, d) / d * 100` (watched clamped at
///   the duration — accumulated replays can exceed one runtime).
///   Plain mean over those entries; `None` if there are none. This
///   covers only the duration-known subset, which the UI labels.
/// - `most_watched`: tracked rows (`play_count > 0`) grouped by
///   normalized title with `play_count` summed across the group's
///   rows (a series' episode plays add up under its title). Display
///   title is taken from the row with the largest `play_count` (ties:
///   smallest title). Sorted plays desc, normalized title asc; cap 8.
///   Untracked rows are excluded — their play count is unknown, not
///   zero, and ranking them would fabricate a rank.
/// - title-based metrics (`unique_titles_played`, `most_watched`,
///   `series_in_progress`) skip rows whose normalized title is empty
///   (corrupt/blank rows still count in entry, watch-time, genre and
///   activity metrics).
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "MONTHLY_WINDOW is a small positive constant"
)]
pub(crate) fn compute(history: &[HistoryItem], now_secs: u64) -> StatsSnapshot {
    // Monthly skeleton: the 12 calendar months ending at now's month.
    let (now_year, now_month) = month_key(now_secs);
    let window_start = month_add(now_year, now_month, -(MONTHLY_WINDOW - 1));
    let monthly_keys: Vec<(i64, u32)> = (0..MONTHLY_WINDOW)
        .map(|offset| month_add(window_start.0, window_start.1, offset))
        .collect();
    let mut accumulator = ComputeAccumulator {
        snapshot: StatsSnapshot {
            total_entries: history.len(),
            ..StatsSnapshot::default()
        },
        window_start,
        monthly_keys,
        monthly_counts: vec![0_u64; MONTHLY_WINDOW as usize],
        yearly_counts: BTreeMap::new(),
        // genre key (trimmed, lowercased) -> (first-seen display, count)
        genre_counts: HashMap::new(),
        // normalized series title -> aggregation (BTreeMap: sorted output)
        series: BTreeMap::new(),
        // normalized title -> aggregation for most-watched
        most_watched: BTreeMap::new(),
        unique_titles: HashSet::new(),
        completion_sum: 0.0_f64,
        completion_entries: 0_u64,
    };
    for item in history {
        accumulator.accumulate(item, now_secs);
    }
    accumulator.finish()
}

/// Mutable aggregation state while scanning [`compute`].
struct ComputeAccumulator {
    snapshot: StatsSnapshot,
    window_start: (i64, u32),
    monthly_keys: Vec<(i64, u32)>,
    monthly_counts: Vec<u64>,
    yearly_counts: BTreeMap<i64, u64>,
    genre_counts: HashMap<String, (String, u64)>,
    series: BTreeMap<String, SeriesAgg>,
    most_watched: BTreeMap<String, MostWatchedAgg>,
    unique_titles: HashSet<String>,
    completion_sum: f64,
    completion_entries: u64,
}

impl ComputeAccumulator {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "single-pass aggregation; the month offset is range-checked before indexing and percents are display-grade f64"
    )]
    fn accumulate(&mut self, item: &HistoryItem, now_secs: u64) {
        self.snapshot.total_watched_secs = self
            .snapshot
            .total_watched_secs
            .saturating_add(item.watched_secs);
        if item.play_count > 0 {
            self.snapshot.tracked_entries += 1;
            self.snapshot.total_plays_tracked = self
                .snapshot
                .total_plays_tracked
                .saturating_add(u64::from(item.play_count));
        } else {
            self.snapshot.untracked_entries += 1;
        }

        let completed = history_item_is_completed(item);
        if completed {
            if item.kind == MediaKind::Episode {
                self.snapshot.episodes_completed += 1;
            } else {
                self.snapshot.movies_completed += 1;
            }
        }

        if let Some(duration) = item.duration_secs.filter(|duration| *duration > 0) {
            let watched = item.watched_secs.min(duration);
            self.completion_sum += watched as f64 / duration as f64 * 100.0;
            self.completion_entries += 1;
        }

        let normalized_title = crate::util::normalize(&item.title);
        if !normalized_title.is_empty() {
            self.unique_titles.insert(normalized_title.clone());
        }

        // Genres: distinct per entry (case-insensitive), weighted by
        // play_count with legacy rows weighing 1.
        let weight = u64::from(item.play_count.max(1));
        let mut seen_genres: HashSet<String> = HashSet::new();
        for genre in &item.genres {
            let trimmed = genre.trim();
            if trimmed.is_empty() {
                continue;
            }
            let key = trimmed.to_lowercase();
            if !seen_genres.insert(key.clone()) {
                continue;
            }
            let entry = self
                .genre_counts
                .entry(key)
                .or_insert_with(|| (trimmed.to_string(), 0));
            entry.1 = entry.1.saturating_add(weight);
        }

        // Activity: entries (not plays) by played_at; future-dated
        // rows have no honest bucket.
        if item.played_at <= now_secs {
            let (year, month, _) = civil_from_unix_secs(item.played_at);
            let year_count = self.yearly_counts.entry(year).or_insert(0);
            *year_count = year_count.saturating_add(1);
            let offset = months_between(self.window_start, (year, month));
            if (0..MONTHLY_WINDOW).contains(&offset) {
                let bucket = &mut self.monthly_counts[offset as usize];
                *bucket = bucket.saturating_add(1);
            }
        }

        if normalized_title.is_empty() {
            return;
        }

        if item.kind == MediaKind::Episode {
            let agg = self.series.entry(normalized_title.clone()).or_default();
            if item.played_at > agg.display_played_at
                || (item.played_at == agg.display_played_at && item.title < agg.display_title)
            {
                agg.display_title.clone_from(&item.title);
                agg.display_played_at = item.played_at;
            }
            if episode_row_is_in_progress(item) {
                agg.in_progress = true;
            }
        }

        if item.play_count > 0 {
            let agg = self.most_watched.entry(normalized_title).or_default();
            agg.plays = agg.plays.saturating_add(u64::from(item.play_count));
            if item.play_count > agg.best_play_count
                || (item.play_count == agg.best_play_count && item.title < agg.display_title)
            {
                agg.display_title.clone_from(&item.title);
                agg.best_play_count = item.play_count;
            }
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "percents are display-grade f64")]
    fn finish(self) -> StatsSnapshot {
        let mut snapshot = self.snapshot;
        snapshot.unique_titles_played = self.unique_titles.len();
        snapshot.series_in_progress = self
            .series
            .into_values()
            .filter(|agg| agg.in_progress)
            .map(|agg| agg.display_title)
            .collect();

        let mut genres: Vec<(String, u64)> = self.genre_counts.into_values().collect();
        genres.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
        genres.truncate(TOP_CAP);
        snapshot.top_genres = genres;

        snapshot.monthly_activity = self
            .monthly_keys
            .into_iter()
            .zip(self.monthly_counts)
            .map(|((year, month), count)| ActivityBucket {
                label: format!("{year:04}-{month:02}"),
                count,
            })
            .collect();
        snapshot.yearly_activity = self
            .yearly_counts
            .into_iter()
            .map(|(year, count)| ActivityBucket {
                label: format!("{year:04}"),
                count,
            })
            .collect();

        snapshot.avg_completion_pct = if self.completion_entries > 0 {
            Some(self.completion_sum / self.completion_entries as f64)
        } else {
            None
        };

        let mut ranked: Vec<(String, MostWatchedAgg)> = self.most_watched.into_iter().collect();
        ranked.sort_by(|left, right| {
            right
                .1
                .plays
                .cmp(&left.1.plays)
                .then_with(|| left.0.cmp(&right.0))
        });
        ranked.truncate(TOP_CAP);
        snapshot.most_watched = ranked
            .into_iter()
            .map(|(_, agg)| MostWatchedTitle {
                title: agg.display_title,
                play_count: u32::try_from(agg.plays).unwrap_or(u32::MAX),
            })
            .collect();

        snapshot
    }
}

/// Per-series aggregation while scanning (see [`compute`]).
#[derive(Debug, Default)]
struct SeriesAgg {
    display_title: String,
    display_played_at: u64,
    in_progress: bool,
}

/// Per-title most-watched aggregation while scanning.
#[derive(Debug, Default)]
struct MostWatchedAgg {
    plays: u64,
    display_title: String,
    best_play_count: u32,
}

/// Whether an episode row counts as in progress for
/// [`StatsSnapshot::series_in_progress`]: not completed per
/// [`history_item_is_completed`] (which subsumes the recorded
/// `completed == Some(true)` exclusion), and started per
/// `pages::history::is_in_progress` semantics (a resume position, or
/// — for episodes — merely tracked per episode). The pages predicate
/// is replicated here rather than imported because services never
/// depend on pages; the two must stay in step.
fn episode_row_is_in_progress(item: &HistoryItem) -> bool {
    !history_item_is_completed(item)
        && (item.position_secs.is_some() || item.kind == MediaKind::Episode)
}

/// `(year, month)` shifted by `delta` months (either sign).
fn month_add(year: i64, month: u32, delta: i64) -> (i64, u32) {
    let total = year * 12 + i64::from(month - 1) + delta;
    // rem_euclid(12) + 1 is always in 1..=12, so the conversion fits.
    let month = u32::try_from(total.rem_euclid(12) + 1).expect("month in 1..=12");
    (total.div_euclid(12), month)
}

/// Signed months from `from` to `to` (both `(year, month)`).
fn months_between(from: (i64, u32), to: (i64, u32)) -> i64 {
    (to.0 - from.0) * 12 + i64::from(to.1) - i64::from(from.1)
}

/// Format tracked watch time compactly for stat rows: whole units,
/// floored (`3723` → `"1 h 2 m"`, `3600` → `"1 h"`, `125` → `"2 m"`,
/// `45` → `"45 s"`, `0` → `"0 s"`).
#[must_use]
pub(crate) fn format_tracked_duration(secs: u64) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    if hours > 0 {
        if minutes > 0 {
            format!("{hours} h {minutes} m")
        } else {
            format!("{hours} h")
        }
    } else if minutes > 0 {
        format!("{minutes} m")
    } else {
        format!("{} s", secs % 60)
    }
}

/// UTC `(year, month)` for a Unix timestamp. The shell keys its
/// stats-snapshot cache on this (issue #82): the monthly window (and
/// every other bucket label) can only change when the month rolls
/// over.
#[must_use]
pub(crate) const fn month_key(now_secs: u64) -> (i64, u32) {
    let (year, month, _) = civil_from_unix_secs(now_secs);
    (year, month)
}

/// Civil UTC date `(year, month, day)` for a Unix timestamp, via
/// Howard Hinnant's `civil_from_days` algorithm — pure integer math,
/// no date dependency. `secs` is a `u64`, so the day count always
/// fits comfortably in `i64` (no overflow path).
#[expect(
    clippy::cast_possible_wrap,
    reason = "guarded by the range check below (saturates at i64::MAX)"
)]
const fn civil_from_unix_secs(secs: u64) -> (i64, u32, u32) {
    let days_u64 = secs / 86_400;
    let days = if days_u64 > i64::MAX as u64 {
        i64::MAX
    } else {
        days_u64 as i64
    };
    civil_from_days(days)
}

/// Hinnant's `civil_from_days`: days since 1970-01-01 → `(y, m, d)`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "Hinnant intermediates are bounded: doe in [0, 146096], yoe in [0, 399] (fits i64 by construction), day/month in 1..=31/1..=12"
)]
const fn civil_from_days(z_in: i64) -> (i64, u32, u32) {
    let z = z_in + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100 + yoe / 400); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vistora::services::history_service::HistoryItem;

    /// 2026-03-10T12:00:00Z — the fixed "now" every test injects.
    const NOW: u64 = 1_773_144_000;
    /// 2025-12-15T12:00:00Z.
    const DEC_2025: u64 = 1_765_800_000;
    /// 2026-01-15T12:00:00Z.
    const JAN_2026: u64 = 1_768_478_400;
    /// 2025-03-10T12:00:00Z (before the 12-month window at NOW).
    const MAR_2025: u64 = 1_741_608_000;
    /// 2026-03-11T12:00:00Z (after NOW).
    const FUTURE: u64 = NOW + 86_400;

    fn item(title: &str, kind: &str, played_at: u64) -> HistoryItem {
        HistoryItem {
            title: title.to_string(),
            kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
            episode_label: None,
            position_secs: None,
            played_at,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        }
    }

    #[test]
    fn empty_history_yields_honest_zero_snapshot() {
        let stats = compute(&[], NOW);
        assert_eq!(stats.total_watched_secs, 0);
        assert_eq!(stats.total_entries, 0);
        assert_eq!(stats.tracked_entries, 0);
        assert_eq!(stats.untracked_entries, 0);
        assert_eq!(stats.total_plays_tracked, 0);
        assert_eq!(stats.unique_titles_played, 0);
        assert_eq!(stats.movies_completed, 0);
        assert_eq!(stats.episodes_completed, 0);
        assert_eq!(stats.series_in_progress, Vec::<String>::new());
        assert_eq!(stats.top_genres, Vec::<(String, u64)>::new());
        assert_eq!(stats.yearly_activity, Vec::<ActivityBucket>::new());
        assert_eq!(stats.most_watched, Vec::<MostWatchedTitle>::new());
        assert_eq!(stats.avg_completion_pct, None);
        // Monthly window is still well-formed: last 12 months ending
        // 2026-03, zero-filled, chronological.
        assert_eq!(stats.monthly_activity.len(), 12);
        assert_eq!(stats.monthly_activity[0].label, "2025-04");
        assert_eq!(stats.monthly_activity[0].count, 0);
        assert_eq!(stats.monthly_activity[11].label, "2026-03");
        assert_eq!(stats.monthly_activity[11].count, 0);
    }

    #[test]
    fn totals_split_tracked_from_untracked_legacy_entries() {
        let mut tracked_a = item("Alpha", "movie", JAN_2026);
        tracked_a.watched_secs = 3600;
        tracked_a.play_count = 3;
        let mut tracked_b = item("Beta", "movie", JAN_2026);
        tracked_b.watched_secs = 600;
        tracked_b.play_count = 1;
        let legacy = item("Old Film", "movie", DEC_2025);
        // Corrupt-ish: watched recorded despite play_count 0. The sum
        // includes what was recorded; the split still labels it
        // untracked so the UI caveat stays honest.
        let mut legacy_watched = item("Old Series Ep", "episode", DEC_2025);
        legacy_watched.watched_secs = 120;
        let stats = compute(&[tracked_a, tracked_b, legacy, legacy_watched], NOW);
        assert_eq!(stats.total_entries, 4);
        assert_eq!(stats.tracked_entries, 2);
        assert_eq!(stats.untracked_entries, 2);
        assert_eq!(stats.total_plays_tracked, 4);
        assert_eq!(stats.total_watched_secs, 3600 + 600 + 120);
        assert_eq!(stats.unique_titles_played, 4);
    }

    #[test]
    fn completions_split_movies_and_episodes_via_the_shared_rule() {
        let mut movie_flag = item("M1", "movie", JAN_2026);
        movie_flag.completed = Some(true);
        let mut movie_position = item("M2", "movie", JAN_2026);
        movie_position.position_secs = Some(5400);
        movie_position.duration_secs = Some(5400);
        let mut episode_flag = item("S", "episode", JAN_2026);
        episode_flag.completed = Some(true);
        // Position at/past duration counts as completed even with an
        // explicit Some(false) — the shared OR rule.
        let mut episode_position = item("S", "episode", JAN_2026);
        episode_position.position_secs = Some(2700);
        episode_position.duration_secs = Some(2700);
        episode_position.completed = Some(false);
        let mut halfway = item("M3", "movie", JAN_2026);
        halfway.position_secs = Some(100);
        halfway.duration_secs = Some(5400);
        let unknown = item("M4", "movie", JAN_2026);
        let stats = compute(
            &[
                movie_flag,
                movie_position,
                episode_flag,
                episode_position,
                halfway,
                unknown,
            ],
            NOW,
        );
        assert_eq!(stats.movies_completed, 2);
        assert_eq!(stats.episodes_completed, 2);
    }

    #[test]
    fn series_in_progress_mixed_included_completed_only_excluded() {
        let mut dark1 = item("Dark", "episode", 100);
        dark1.completed = Some(true);
        let mut dark2 = item("Dark", "episode", 200);
        dark2.position_secs = Some(2700);
        dark2.duration_secs = Some(2700);
        dark2.completed = Some(true);
        // Dark: every episode completed => excluded.
        let mut mixed1 = item("Mixed", "episode", 100);
        mixed1.completed = Some(true);
        let mut mixed2 = item("Mixed", "episode", 300);
        mixed2.position_secs = Some(600);
        mixed2.duration_secs = Some(2700);
        // Mixed: one completed, one started => included.
        let fresh_early = item("Fresh", "episode", 100);
        // Same series, differently-cased title, later play: groups
        // with Fresh and supplies the display title (most recent).
        let fresh_late = item("FRESH", "episode", 200);
        // Both rows completed only via position>=duration with no
        // explicit flag: completed per the shared rule => excluded.
        let mut pos_done = item("PosDone", "episode", 100);
        pos_done.position_secs = Some(2800);
        pos_done.duration_secs = Some(2700);
        // A same-titled movie row never makes its series in progress.
        let mut fresh_movie = item("Fresh", "movie", 400);
        fresh_movie.position_secs = Some(10);
        let stats = compute(
            &[
                dark1,
                dark2,
                mixed1,
                mixed2,
                fresh_early,
                fresh_late,
                pos_done,
                fresh_movie,
            ],
            NOW,
        );
        // Sorted by normalized title: fresh < mixed. Display title is
        // the most recently played row's ("FRESH" at 200).
        assert_eq!(stats.series_in_progress, ["FRESH", "Mixed"]);
    }

    #[test]
    fn top_genres_weighted_by_play_count_with_legacy_weight_one() {
        let mut a = item("A", "movie", JAN_2026);
        a.play_count = 3;
        a.genres = vec!["Drama".to_string(), "Sci-Fi".to_string()];
        let mut b = item("B", "movie", JAN_2026);
        b.play_count = 1;
        b.genres = vec!["Drama".to_string()];
        // Legacy (play_count 0) weighs 1; the within-entry duplicate
        // "drama" (case-insensitive) and the blank genre add nothing.
        let mut legacy = item("C", "movie", JAN_2026);
        legacy.genres = vec![
            "Drama".to_string(),
            "Comedy".to_string(),
            "drama".to_string(),
            "  ".to_string(),
        ];
        let mut d = item("D", "movie", JAN_2026);
        d.play_count = 2;
        d.genres = vec!["Comedy".to_string(), "Action".to_string()];
        let stats = compute(&[a, b, legacy, d], NOW);
        // Drama 3+1+1=5; Comedy 1+2=3; Sci-Fi 3; Action 2.
        // Count desc, then name asc ("Comedy" < "Sci-Fi").
        assert_eq!(
            stats.top_genres,
            [
                ("Drama".to_string(), 5),
                ("Comedy".to_string(), 3),
                ("Sci-Fi".to_string(), 3),
                ("Action".to_string(), 2),
            ]
        );
    }

    #[test]
    fn top_genres_capped_at_eight_with_name_tiebreak() {
        let history: Vec<HistoryItem> = (1..=10)
            .map(|i| {
                let mut entry = item(&format!("T{i:02}"), "movie", JAN_2026);
                entry.play_count = 1;
                entry.genres = vec![format!("Genre{i:02}")];
                entry
            })
            .collect();
        let stats = compute(&history, NOW);
        assert_eq!(stats.top_genres.len(), 8);
        assert_eq!(stats.top_genres[0], ("Genre01".to_string(), 1));
        assert_eq!(stats.top_genres[7], ("Genre08".to_string(), 1));
    }

    #[test]
    fn monthly_and_yearly_activity_cross_year_boundary() {
        // Entries count once each regardless of play_count.
        let mut jan_a = item("A", "movie", JAN_2026);
        jan_a.play_count = 5;
        let jan_b = item("B", "movie", JAN_2026 + 3600);
        let dec = item("C", "movie", DEC_2025);
        let current = item("D", "movie", NOW);
        // Before the 12-month window (2025-04..=2026-03): excluded
        // monthly, still present in its year.
        let old = item("E", "movie", MAR_2025);
        // Future-dated: no honest bucket anywhere.
        let future = item("F", "movie", FUTURE);
        let stats = compute(&[jan_a, jan_b, dec, current, old, future], NOW);
        assert_eq!(stats.monthly_activity.len(), 12);
        let by_label: HashMap<&str, u64> = stats
            .monthly_activity
            .iter()
            .map(|bucket| (bucket.label.as_str(), bucket.count))
            .collect();
        assert_eq!(by_label["2025-12"], 1);
        assert_eq!(by_label["2026-01"], 2);
        assert_eq!(by_label["2026-03"], 1);
        assert_eq!(by_label["2025-04"], 0);
        assert!(
            !by_label.contains_key("2025-03"),
            "2025-03 is outside the 12-month window"
        );
        assert_eq!(
            stats.yearly_activity,
            [
                ActivityBucket {
                    label: "2025".to_string(),
                    count: 2,
                },
                ActivityBucket {
                    label: "2026".to_string(),
                    count: 3,
                },
            ]
        );
    }

    #[test]
    fn month_key_extracts_utc_year_and_month() {
        assert_eq!(month_key(0), (1970, 1));
        // 2026-01-01T00:00:00Z, and mid-month 2026-01-15T00:00:00Z
        // share a key; 2026-03-10 (`NOW`) keys to March instead.
        assert_eq!(month_key(1_767_225_600), (2026, 1));
        assert_eq!(month_key(1_768_435_200), (2026, 1));
        assert_eq!(month_key(NOW), (2026, 3));
        // One second before the 2026 boundary is still December 2025.
        assert_eq!(month_key(1_767_225_599), (2025, 12));
    }

    #[test]
    fn civil_conversion_handles_leap_days_and_century_rules() {
        assert_eq!(civil_from_unix_secs(0), (1970, 1, 1));
        assert_eq!(civil_from_unix_secs(86_399), (1970, 1, 1));
        assert_eq!(civil_from_unix_secs(86_400), (1970, 1, 2));
        // 2024-02-29T12:00Z (leap year) and the day after.
        assert_eq!(civil_from_unix_secs(1_709_208_000), (2024, 2, 29));
        assert_eq!(civil_from_unix_secs(1_709_294_400), (2024, 3, 1));
        // 2000 is a leap year (divisible by 400).
        assert_eq!(civil_from_unix_secs(951_825_600), (2000, 2, 29));
        // 2100 is not (divisible by 100 only): Feb 28 → Mar 1.
        assert_eq!(civil_from_unix_secs(4_107_499_200), (2100, 2, 28));
        assert_eq!(civil_from_unix_secs(4_107_585_600), (2100, 3, 1));
    }

    #[test]
    fn leap_day_entry_buckets_into_february() {
        // now = 2024-03-01T12:00Z; window 2023-04..=2024-03.
        const MAR_2024: u64 = 1_709_294_400;
        let leap = item("Leap", "movie", 1_709_208_000);
        let stats = compute(&[leap], MAR_2024);
        let february = stats
            .monthly_activity
            .iter()
            .find(|bucket| bucket.label == "2024-02")
            .expect("2024-02 bucket present");
        assert_eq!(february.count, 1);
        assert_eq!(stats.yearly_activity.len(), 1);
        assert_eq!(stats.yearly_activity[0].label, "2024");
    }

    #[test]
    fn avg_completion_clamps_watched_at_duration_and_needs_duration() {
        let mut half = item("Half", "movie", JAN_2026);
        half.duration_secs = Some(100);
        half.watched_secs = 50;
        let mut over = item("Over", "movie", JAN_2026);
        over.duration_secs = Some(200);
        over.watched_secs = 300; // replays accumulate past one runtime
        over.position_secs = Some(500); // corrupt-ish past-the-end
        let mut quarter = item("Quarter", "movie", JAN_2026);
        quarter.duration_secs = Some(400);
        quarter.watched_secs = 100;
        let mut positioned = item("Positioned", "movie", JAN_2026);
        positioned.duration_secs = Some(100);
        positioned.watched_secs = 80;
        positioned.position_secs = Some(500);
        // No duration: excluded from the average entirely.
        let mut unknown = item("Unknown", "movie", JAN_2026);
        unknown.watched_secs = 999;
        // Zero duration is not a duration: excluded, never divides.
        let mut zero_duration = item("Zero", "movie", JAN_2026);
        zero_duration.duration_secs = Some(0);
        zero_duration.watched_secs = 10;
        let stats = compute(
            &[half, over, quarter, positioned, unknown, zero_duration],
            NOW,
        );
        // (50 + 100 + 25 + 80) / 4
        let avg = stats.avg_completion_pct.expect("duration-known entries");
        assert!((avg - 63.75).abs() < 1e-9, "avg was {avg}");
        // No duration-known entries at all => honest None.
        let legacy = vec![item("Old", "movie", JAN_2026)];
        assert_eq!(compute(&legacy, NOW).avg_completion_pct, None);
    }

    #[test]
    fn most_watched_groups_by_title_tracked_only_with_ties() {
        let mut gamma_a = item("Gamma", "episode", JAN_2026);
        gamma_a.play_count = 2;
        let mut gamma_b = item("gamma!", "episode", JAN_2026);
        gamma_b.play_count = 3;
        let mut beta = item("Beta", "movie", JAN_2026);
        beta.play_count = 2;
        let mut alpha = item("Alpha", "movie", JAN_2026);
        alpha.play_count = 2;
        let legacy = item("Legacy", "movie", JAN_2026);
        let mut echo = item("Echo", "movie", JAN_2026);
        echo.play_count = 1;
        let stats = compute(&[gamma_a, gamma_b, beta, alpha, legacy, echo], NOW);
        // Gamma: episode rows group under one normalized title (2+3).
        // Alpha/Beta tie at 2 -> title asc. Legacy (unknown plays) out.
        let ranked: Vec<(&str, u32)> = stats
            .most_watched
            .iter()
            .map(|entry| (entry.title.as_str(), entry.play_count))
            .collect();
        assert_eq!(
            ranked,
            [("gamma!", 5), ("Alpha", 2), ("Beta", 2), ("Echo", 1)]
        );
        // Display title comes from the group's largest row ("gamma!").
        assert_eq!(stats.unique_titles_played, 5);
    }

    #[test]
    fn most_watched_capped_at_eight() {
        let history: Vec<HistoryItem> = (1..=10)
            .map(|i| {
                let mut entry = item(&format!("Title{i:02}"), "movie", JAN_2026);
                entry.play_count = 11 - i;
                entry
            })
            .collect();
        let stats = compute(&history, NOW);
        assert_eq!(stats.most_watched.len(), 8);
        assert_eq!(stats.most_watched[0].title, "Title01");
        assert_eq!(stats.most_watched[7].title, "Title08");
    }

    #[test]
    fn all_legacy_history_is_labelled_by_the_counts() {
        let mut episode = item("Old Series", "episode", DEC_2025);
        episode.episode_label = Some("S01E01".to_string());
        episode.genres = vec!["Drama".to_string()];
        let mut movie = item("Old Film", "movie", JAN_2026);
        movie.genres = vec!["Drama".to_string(), "Comedy".to_string()];
        let stats = compute(&[episode, movie], NOW);
        assert_eq!(stats.tracked_entries, 0);
        assert_eq!(stats.untracked_entries, 2);
        assert_eq!(stats.total_plays_tracked, 0);
        assert_eq!(stats.total_watched_secs, 0);
        // Nothing is guessed completed, no average, no ranking...
        assert_eq!(stats.movies_completed, 0);
        assert_eq!(stats.episodes_completed, 0);
        assert_eq!(stats.avg_completion_pct, None);
        assert_eq!(stats.most_watched, Vec::<MostWatchedTitle>::new());
        // ...but what legacy rows do know still computes: activity
        // from played_at, genres at weight 1, series started.
        assert_eq!(
            stats.top_genres,
            [("Drama".to_string(), 2), ("Comedy".to_string(), 1)]
        );
        assert_eq!(stats.series_in_progress, ["Old Series"]);
        assert_eq!(stats.yearly_activity.len(), 2);
    }

    #[test]
    fn corrupt_inputs_never_panic_and_saturate() {
        let mut huge_a = item("Huge", "movie", JAN_2026);
        huge_a.watched_secs = u64::MAX;
        huge_a.play_count = u32::MAX;
        huge_a.duration_secs = Some(100);
        huge_a.position_secs = Some(u64::MAX);
        let mut huge_b = item("Huge", "movie", JAN_2026);
        huge_b.watched_secs = u64::MAX;
        huge_b.play_count = u32::MAX;
        let mut blank = item("   ", "movie", JAN_2026);
        blank.play_count = 7;
        blank.genres = vec!["Drama".to_string()];
        let mut far_future = item("Future", "movie", u64::MAX);
        far_future.play_count = 1;
        let stats = compute(&[huge_a, huge_b, blank, far_future.clone()], NOW);
        // Saturating sums: no wrap, no debug-overflow panic.
        assert_eq!(stats.total_watched_secs, u64::MAX);
        assert_eq!(stats.total_plays_tracked, 2 * u64::from(u32::MAX) + 7 + 1);
        // Blank titles join no title-based metric.
        assert_eq!(stats.unique_titles_played, 2); // Huge + Future
        assert!(
            stats
                .most_watched
                .iter()
                .all(|entry| !entry.title.trim().is_empty())
        );
        // Absurd-but-finite "now": buckets still compute, no panic.
        let at_max = compute(&[far_future], u64::MAX);
        assert_eq!(at_max.monthly_activity.len(), 12);
        assert_eq!(at_max.monthly_activity[11].count, 1);
    }

    #[test]
    fn stats_are_scoped_to_the_passed_slice_only() {
        // Issue #66 profile isolation: compute() sees exactly one
        // profile's rows (the shell's invariant, module docs) — two
        // profiles' histories never blend, and an empty (locked or
        // blocked) slice yields the honest empty snapshot.
        let mut profile_a = item("Alpha Film", "movie", JAN_2026);
        profile_a.watched_secs = 3600;
        profile_a.play_count = 2;
        profile_a.completed = Some(true);
        let mut profile_b = item("Beta Film", "movie", JAN_2026);
        profile_b.watched_secs = 60;
        profile_b.play_count = 1;
        let a = compute(&[profile_a], NOW);
        let b = compute(&[profile_b], NOW);
        assert_eq!(a.total_watched_secs, 3600);
        assert_eq!(a.movies_completed, 1);
        assert_eq!(a.unique_titles_played, 1);
        assert_eq!(b.total_watched_secs, 60);
        assert_eq!(b.movies_completed, 0);
        assert_eq!(
            a.most_watched.first().map(|entry| entry.title.as_str()),
            Some("Alpha Film")
        );
        assert_eq!(
            b.most_watched.first().map(|entry| entry.title.as_str()),
            Some("Beta Film")
        );
        assert_eq!(compute(&[], NOW).total_entries, 0);
    }

    #[test]
    fn tracked_duration_formatting_floors_to_whole_units() {
        assert_eq!(format_tracked_duration(0), "0 s");
        assert_eq!(format_tracked_duration(45), "45 s");
        assert_eq!(format_tracked_duration(59), "59 s");
        assert_eq!(format_tracked_duration(60), "1 m");
        assert_eq!(format_tracked_duration(125), "2 m");
        assert_eq!(format_tracked_duration(3600), "1 h");
        assert_eq!(format_tracked_duration(3723), "1 h 2 m");
        assert_eq!(format_tracked_duration(5400), "1 h 30 m");
        assert_eq!(format_tracked_duration(90_061), "25 h 1 m");
    }
}
