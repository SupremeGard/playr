use std::collections::{BTreeMap, HashMap, HashSet};

use super::super::MediaKind;
use super::super::history_service::{HistoryItem, history_item_is_completed, is_in_progress};

const TOP_CAP: usize = 8;
const MONTHLY_WINDOW: i64 = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ActivityBucket {
    pub label: String,
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MostWatchedTitle {
    pub title: String,
    pub play_count: u32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct StatsSnapshot {
    pub total_watched_secs: u64,
    pub total_entries: usize,
    pub tracked_entries: usize,
    pub untracked_entries: usize,
    pub total_plays_tracked: u64,
    pub unique_titles_played: usize,
    pub movies_completed: usize,
    pub episodes_completed: usize,
    pub series_in_progress: Vec<String>,
    pub top_genres: Vec<(String, u64)>,
    pub monthly_activity: Vec<ActivityBucket>,
    pub yearly_activity: Vec<ActivityBucket>,
    pub avg_completion_pct: Option<f64>,
    pub most_watched: Vec<MostWatchedTitle>,
}

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "MONTHLY_WINDOW is a small positive constant"
)]
pub(crate) fn compute(history: &[HistoryItem], now_secs: u64) -> StatsSnapshot {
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
        genre_counts: HashMap::new(),
        series: BTreeMap::new(),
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

        let normalized_title = playr::backend::normalize(&item.title);
        if !normalized_title.is_empty() {
            self.unique_titles.insert(normalized_title.clone());
        }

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
            if is_in_progress(item) {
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

#[derive(Debug, Default)]
struct SeriesAgg {
    display_title: String,
    display_played_at: u64,
    in_progress: bool,
}

#[derive(Debug, Default)]
struct MostWatchedAgg {
    plays: u64,
    display_title: String,
    best_play_count: u32,
}

fn month_add(year: i64, month: u32, delta: i64) -> (i64, u32) {
    let total = year * 12 + i64::from(month - 1) + delta;
    let month = u32::try_from(total.rem_euclid(12) + 1).expect("month in 1..=12");
    (total.div_euclid(12), month)
}

fn months_between(from: (i64, u32), to: (i64, u32)) -> i64 {
    (to.0 - from.0) * 12 + i64::from(to.1) - i64::from(from.1)
}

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

#[must_use]
pub(crate) const fn month_key(now_secs: u64) -> (i64, u32) {
    let (year, month, _) = civil_from_unix_secs(now_secs);
    (year, month)
}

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

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    reason = "Hinnant intermediates are bounded: doe in [0, 146096], yoe in [0, 399] (fits i64 by construction), day/month in 1..=31/1..=12"
)]
const fn civil_from_days(z_in: i64) -> (i64, u32, u32) {
    let z = z_in + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100 + yoe / 400);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests;
