use std::collections::HashMap;
use std::path::PathBuf;

use super::super::ProfileContext;
use super::super::error::{Result, ServiceError};
use super::super::save_json_to;
use super::super::{MediaKind, kind_label_for};
use crate::services::display_title::clean_stored_display_title;
use crate::services::episode_label::{episode_code, episode_label_for};
use playr::backend::history::{self, HistoryKind};

pub(crate) use playr::backend::history::{HistoryEntry, SubtitlePref};

mod progress;
mod viewing_resume;

pub(crate) use progress::{
    completed_episode_coords, completed_watched_keys, format_position, hero_match,
    history_item_is_completed, is_in_progress, is_resumable_position, progress_fraction,
    resumable_position_secs,
};
pub(crate) use viewing_resume::{
    TorrentResumeKey, ViewingResumeStore, ViewingResumeUpdate,
    apply_updates as apply_viewing_resume_updates, load as load_viewing_resume,
    resolve_viewing_resume,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HistoryItem {
    pub title: String,
    pub kind: MediaKind,
    pub episode_label: Option<String>,
    pub position_secs: Option<u64>,
    pub played_at: u64,
    pub tmdb_id: Option<String>,
    pub genres: Vec<String>,
    pub duration_secs: Option<u64>,
    pub completed: Option<bool>,
    pub watched_secs: u64,
    pub play_count: u32,
}

impl HistoryItem {
    #[must_use]
    pub const fn kind_text(&self) -> &'static str {
        match self.kind {
            MediaKind::Episode => "episode",
            other => kind_label_for(other),
        }
    }

    fn from_entry(entry: &history::HistoryEntry) -> Self {
        let episode_label = episode_label_for(entry.season, entry.episode);
        let kind = match entry.kind {
            HistoryKind::Movie => MediaKind::Movie,
            HistoryKind::Episode => MediaKind::Episode,
        };
        Self {
            title: clean_stored_display_title(&entry.title),
            kind,
            episode_label,
            position_secs: entry.position_secs,
            played_at: entry.played_at,
            tmdb_id: entry.tmdb_id.clone(),
            genres: entry.genres.clone(),
            duration_secs: entry.duration_secs,
            completed: entry.completed,
            watched_secs: entry.watched_secs,
            play_count: entry.play_count,
        }
    }
}

fn checked_history_path(ctx: &ProfileContext) -> Option<PathBuf> {
    let path = ctx.history_path();
    history::validate_profile_containment(&path).ok()?;
    Some(path)
}

fn load_checked(ctx: &ProfileContext) -> Option<history::History> {
    checked_history_path(ctx).map(|path| history::load(&path))
}

pub(crate) fn apply_plays(ctx: &ProfileContext, entries: &[history::HistoryEntry]) -> Result<()> {
    let Some(path) = checked_history_path(ctx) else {
        return Ok(());
    };
    history::ensure_profile_containment(&path).map_err(ServiceError::Containment)?;
    let mut loaded = history::load(&path);
    let mut changed = false;
    for entry in entries {
        changed |= loaded.record(entry.clone());
    }
    if !changed {
        return Ok(());
    }
    save_json_to(
        &path,
        &loaded.to_json_value(),
        playr::backend::util::FileMode::User,
    )
}

fn kind_season_episode(episode_label: Option<&str>) -> (HistoryKind, Option<u32>, Option<u32>) {
    let Some(info) = episode_label.map(playr::backend::release::parse) else {
        return (HistoryKind::Movie, None, None);
    };
    match info.season {
        Some(season) => (HistoryKind::Episode, Some(season), info.episode),
        None => (HistoryKind::Movie, None, None),
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PlayFacts {
    pub duration_secs: Option<u64>,
    pub completed: Option<bool>,
    pub watched_secs: u64,
}

pub(crate) struct PlayMetadata<'a> {
    pub(crate) title: &'a str,
    pub(crate) episode_label: Option<&'a str>,
    pub(crate) position_secs: u64,
    pub(crate) tmdb_id: Option<&'a str>,
    pub(crate) genres: &'a [String],
    pub(crate) subtitle_pref: Option<history::SubtitlePref>,
    pub(crate) facts: PlayFacts,
}

#[cfg(test)]
pub(crate) fn record_play_with_facts(ctx: &ProfileContext, metadata: &PlayMetadata<'_>) {
    let entry = play_entry_with_facts(metadata);
    if let Err(error) = apply_plays(ctx, &[entry]) {
        tracing::debug!(%error, "could not record watch history play");
    }
}

fn play_entry(
    title: &str,
    episode_label: Option<&str>,
    position_secs: u64,
    tmdb_id: Option<&str>,
    genres: &[String],
) -> history::HistoryEntry {
    let (kind, season, episode) = kind_season_episode(episode_label);
    history::HistoryEntry::now_with_position(
        title.to_owned(),
        kind,
        season,
        episode,
        Some(position_secs),
    )
    .with_tmdb_id(tmdb_id.map(ToString::to_string))
    .with_genres(genres.to_vec())
}

pub(crate) fn play_entry_with_facts(metadata: &PlayMetadata<'_>) -> history::HistoryEntry {
    play_entry(
        metadata.title,
        metadata.episode_label,
        metadata.position_secs,
        metadata.tmdb_id,
        metadata.genres,
    )
    .with_subtitle_pref(metadata.subtitle_pref.clone())
    .with_duration_secs(metadata.facts.duration_secs)
    .with_completed(metadata.facts.completed)
    .with_watched_secs(metadata.facts.watched_secs)
}

#[must_use]
pub(crate) fn list_recent(ctx: &ProfileContext) -> Vec<HistoryItem> {
    let Some(loaded) = load_checked(ctx) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = loaded.entries.iter().collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.played_at));
    entries.into_iter().map(HistoryItem::from_entry).collect()
}

#[must_use]
pub(crate) fn watched_episodes(ctx: &ProfileContext, title: &str) -> Vec<(u32, u32)> {
    let Some(loaded) = load_checked(ctx) else {
        return Vec::new();
    };
    watched_from_entries(&loaded.entries, title)
}

fn watched_from_entries(entries: &[history::HistoryEntry], title: &str) -> Vec<(u32, u32)> {
    let needle = playr::backend::normalize(title);
    let mut pairs: Vec<(u32, u32)> = entries
        .iter()
        .filter(|entry| entry.kind == HistoryKind::Episode)
        .filter(|entry| playr::backend::normalize(&entry.title) == needle)
        .filter_map(|entry| Some((entry.season?, entry.episode?)))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    pairs
}

#[must_use]
pub(crate) fn resume_position_from_items(
    items: &[HistoryItem],
    title: &str,
    episode_label: Option<&str>,
) -> Option<u64> {
    let key = resume_label_key(episode_label);
    resume_positions_from_items(items, title).get(&key).copied()
}

#[must_use]
pub(crate) fn media_torrent_resume_key(
    media: &crate::services::MediaRef,
) -> Option<TorrentResumeKey> {
    let infohash = media.external_ids.infohash.as_deref()?;
    let file_index = media.torrent_file_index?;
    TorrentResumeKey::new(infohash, file_index)
}

fn resume_label_key(episode_label: Option<&str>) -> String {
    let coords = episode_label
        .map(playr::backend::release::parse)
        .and_then(|info| Some((info.season?, info.episode?)));
    match coords {
        Some((season, episode)) => episode_code(season, episode),
        None => String::new(),
    }
}

#[cfg(test)]
#[must_use]
pub(crate) fn resume_position_secs(
    ctx: &ProfileContext,
    title: &str,
    episode_label: Option<&str>,
) -> Option<u64> {
    let loaded = load_checked(ctx)?;
    resume_from_entries(&loaded.entries, title, episode_label)
}

fn titles_match_for_resume(a: &str, b: &str) -> bool {
    let parsed_a = playr::backend::release::parse(a);
    let parsed_b = playr::backend::release::parse(b);
    let clean_a = playr::backend::normalize(&parsed_a.clean_title);
    let clean_b = playr::backend::normalize(&parsed_b.clean_title);
    if clean_a.is_empty() || clean_b.is_empty() {
        return playr::backend::normalize(a) == playr::backend::normalize(b);
    }
    if clean_a != clean_b {
        return false;
    }
    match (parsed_a.year, parsed_b.year) {
        (Some(year_a), Some(year_b)) => year_a == year_b,
        _ => true,
    }
}

#[cfg(test)]
fn resume_from_entries(
    entries: &[history::HistoryEntry],
    title: &str,
    episode_label: Option<&str>,
) -> Option<u64> {
    let episode_coords = episode_label.and_then(crate::services::episode_label::episode_coords);
    let is_candidate = |entry: &history::HistoryEntry| {
        if !titles_match_for_resume(&entry.title, title) {
            return false;
        }
        match episode_coords {
            Some((season, episode)) => {
                entry.kind == HistoryKind::Episode
                    && entry.season == Some(season)
                    && entry.episode == Some(episode)
            }
            None => entry.kind == HistoryKind::Movie,
        }
    };
    entries
        .iter()
        .filter(|entry| is_candidate(entry))
        .filter(|entry| entry.position_secs.is_some())
        .max_by_key(|entry| entry.played_at)
        .and_then(|entry| {
            progress::resumable_position_fields(
                entry.position_secs,
                entry.duration_secs,
                entry.completed,
            )
        })
}

#[must_use]
pub(crate) fn resume_positions_from_items(
    items: &[HistoryItem],
    title: &str,
) -> HashMap<String, u64> {
    let mut best: HashMap<String, &HistoryItem> = HashMap::new();
    for item in items {
        if !titles_match_for_resume(&item.title, title) || item.position_secs.is_none() {
            continue;
        }
        let label = match item.kind {
            MediaKind::Movie => String::new(),
            MediaKind::Episode => {
                let Some(episode_label) = item.episode_label.as_deref() else {
                    continue;
                };
                let Some((season, episode)) =
                    crate::services::episode_label::episode_coords(episode_label)
                else {
                    continue;
                };
                episode_code(season, episode)
            }
            _ => continue,
        };
        let replaces = best
            .get(&label)
            .is_none_or(|previous| item.played_at >= previous.played_at);
        if replaces {
            best.insert(label, item);
        }
    }
    best.into_iter()
        .filter_map(|(label, item)| resumable_position_secs(item).map(|secs| (label, secs)))
        .collect()
}

#[cfg(test)]
mod tests;
