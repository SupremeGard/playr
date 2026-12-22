use std::borrow::Borrow;
use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::HistoryItem;
use crate::services::catalog_service::{watched_key_title, watched_key_tmdb};
use crate::services::{MediaKind, MediaRef, episode_label};

const RESUME_MIN_POSITION_SECS: u64 = 3;

const RESUME_NEAR_END_TOLERANCE_SECS: u64 = 5;

#[must_use]
pub(crate) const fn is_resumable_position(position_secs: u64) -> bool {
    position_secs > RESUME_MIN_POSITION_SECS
}

const fn position_reaches_end(position_secs: u64, duration_secs: u64) -> bool {
    duration_secs > 0
        && (position_secs >= duration_secs
            || (is_resumable_position(position_secs)
                && position_secs.saturating_add(RESUME_NEAR_END_TOLERANCE_SECS) >= duration_secs))
}

#[must_use]
pub(crate) fn history_item_is_completed(item: &HistoryItem) -> bool {
    if item.completed == Some(true) {
        return true;
    }
    item.position_secs
        .zip(item.duration_secs)
        .is_some_and(|(position, duration)| position_reaches_end(position, duration))
}

#[must_use]
pub(crate) fn resumable_position_fields(
    position_secs: Option<u64>,
    duration_secs: Option<u64>,
    completed: Option<bool>,
) -> Option<u64> {
    if completed == Some(true) {
        return None;
    }
    let position = position_secs?;
    if !is_resumable_position(position) {
        return None;
    }
    if duration_secs.is_some_and(|duration| position_reaches_end(position, duration)) {
        return None;
    }
    Some(position)
}

#[must_use]
pub(crate) fn resumable_position_secs(item: &HistoryItem) -> Option<u64> {
    resumable_position_fields(item.position_secs, item.duration_secs, item.completed)
}

#[must_use]
pub(crate) fn completed_watched_keys(items: &[HistoryItem]) -> HashSet<String> {
    let mut keys = HashSet::new();
    for item in items {
        if !history_item_is_completed(item) {
            continue;
        }
        let title_key = watched_key_title(&item.title);
        if title_key != "title:" {
            keys.insert(title_key);
        }
        if let Some(tmdb) = item
            .tmdb_id
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
        {
            let bucket = if item.kind == MediaKind::Episode {
                "series"
            } else {
                "movie"
            };
            keys.insert(watched_key_tmdb(bucket, tmdb));
        }
    }
    keys
}

#[must_use]
pub(crate) fn completed_episode_coords(
    items: &[HistoryItem],
) -> BTreeMap<String, BTreeSet<(u32, u32)>> {
    let mut coords: BTreeMap<String, BTreeSet<(u32, u32)>> = BTreeMap::new();
    for item in items {
        if !history_item_is_completed(item) {
            continue;
        }
        let Some((season, episode)) = item
            .episode_label
            .as_deref()
            .and_then(episode_label::episode_coords)
        else {
            continue;
        };
        coords
            .entry(playr::backend::normalize(&item.title))
            .or_default()
            .insert((season, episode));
    }
    coords
}

#[must_use]
pub(crate) fn format_position(position_secs: Option<u64>) -> String {
    let Some(mut secs) = position_secs else {
        return String::new();
    };
    let hours = secs / 3600;
    secs %= 3600;
    let minutes = secs / 60;
    let seconds = secs % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

pub(crate) fn hero_match<'a, B: Borrow<MediaRef>>(
    latest: &HistoryItem,
    pool: &'a [B],
) -> Option<&'a MediaRef> {
    let wanted = playr::backend::normalize(&latest.title);
    if wanted.is_empty() {
        return None;
    }
    pool.iter().find_map(|media| {
        let media: &MediaRef = media.borrow();
        (playr::backend::normalize(&media.title) == wanted && latest.kind.shares_bucket(media.kind))
            .then_some(media)
    })
}

pub(crate) fn progress_fraction(
    position_secs: Option<u64>,
    duration_secs: Option<u64>,
) -> Option<f32> {
    let position = position_secs?;
    let duration = duration_secs?;
    if duration == 0 {
        return None;
    }
    #[expect(
        clippy::cast_precision_loss,
        reason = "u64 playback position/duration seconds convert to f64 for the display resume fraction; any precision loss is irrelevant after clamping to 0.0..=1.0 on the next line"
    )]
    let fraction = position as f64 / duration as f64;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "fraction is clamped to 0.0..=1.0 immediately before the f64-to-f32 cast, so truncation cannot overflow; only overlay display precision is lost"
    )]
    Some(fraction.clamp(0.0, 1.0) as f32)
}

#[must_use]
pub(crate) fn is_in_progress(item: &HistoryItem) -> bool {
    !history_item_is_completed(item)
        && (item.position_secs.is_some() || item.kind == MediaKind::Episode)
}
