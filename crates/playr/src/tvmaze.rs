use serde_json::Value;
use tracing::debug;

#[cfg(test)]
use std::env;
#[cfg(test)]
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::search::{env_or, get_text, percent_encode};

const DEFAULT_API: &str = "https://api.tvmaze.com";

pub(crate) const EPISODE_CACHE_TTL_SECS: u64 = 7 * 24 * 60 * 60;

const CACHE_FORMAT_VERSION: u64 = 1;

/// Identified TVMaze show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowRef {
    /// TVMaze show identifier.
    pub id: u64,
    /// Show name.
    pub name: String,
    /// Poster URL, when available.
    pub image: Option<String>,
}

/// TVMaze episode metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EpisodeInfo {
    /// Season number.
    pub season: u32,
    /// Episode number.
    pub episode: u32,
    /// Episode title, when available.
    pub name: Option<String>,
    /// Episode image URL, when available.
    pub image: Option<String>,
    /// Runtime in minutes, when available.
    pub runtime: Option<u32>,
    /// Original air date string, when available.
    pub airdate: Option<String>,
}

#[must_use]
pub(crate) fn parse_show_search(value: &Value) -> Option<ShowRef> {
    let hits = value.as_array()?;
    let mut best: Option<(f64, ShowRef)> = None;
    for hit in hits {
        let Some(show) = parse_show_ref(hit.get("show")) else {
            continue;
        };
        let score = hit
            .get("score")
            .and_then(Value::as_f64)
            .unwrap_or(f64::NEG_INFINITY);
        let replace = match &best {
            None => true,
            Some((best_score, _)) => score > *best_score,
        };
        if replace {
            best = Some((score, show));
        }
    }
    best.map(|(_, show)| show)
}

fn parse_show_ref(show: Option<&Value>) -> Option<ShowRef> {
    let show = show?;
    let id = show.get("id").and_then(Value::as_u64)?;
    let name = show.get("name").and_then(Value::as_str)?.trim();
    if name.is_empty() {
        return None;
    }
    let image = show
        .get("image")
        .and_then(|image| image.get("original").or_else(|| image.get("medium")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(ToString::to_string);
    Some(ShowRef {
        id,
        name: name.to_string(),
        image,
    })
}

#[must_use]
pub(crate) fn parse_episodes(value: &Value) -> Vec<EpisodeInfo> {
    let Some(entries) = value.as_array() else {
        return Vec::new();
    };
    let mut episodes: Vec<EpisodeInfo> = entries.iter().filter_map(parse_episode).collect();
    episodes.sort_by_key(|episode| (episode.season, episode.episode));
    episodes
}

fn parse_episode(entry: &Value) -> Option<EpisodeInfo> {
    let season = u32_field(entry, "season")?;
    let episode = u32_field(entry, "number")?;
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string);
    Some(EpisodeInfo {
        season,
        episode,
        name,
        image: episode_image(entry),
        runtime: u32_field(entry, "runtime"),
        airdate: optional_string_field(entry, "airdate"),
    })
}

fn optional_string_field(entry: &Value, key: &str) -> Option<String> {
    entry
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn episode_image(entry: &Value) -> Option<String> {
    let image = entry.get("image")?;
    let usable = |candidate: Option<&Value>| {
        candidate.and_then(Value::as_str).and_then(|url| {
            let url = url.trim();
            (!url.is_empty()).then(|| url.to_string())
        })
    };
    usable(image.get("medium")).or_else(|| usable(image.get("original")))
}

fn u32_field(entry: &Value, key: &str) -> Option<u32> {
    entry
        .get(key)?
        .as_u64()
        .and_then(|number| u32::try_from(number).ok())
}

/// Next episode after `(season, episode)` in an episode list.
#[must_use]
pub fn next_after(episodes: &[EpisodeInfo], season: u32, episode: u32) -> Option<(u32, u32)> {
    episodes
        .iter()
        .map(|entry| (entry.season, entry.episode))
        .filter(|candidate| *candidate > (season, episode))
        .min()
}

#[must_use]
pub(crate) fn episode_title(episodes: &[EpisodeInfo], season: u32, episode: u32) -> Option<&str> {
    episodes
        .iter()
        .find(|entry| entry.season == season && entry.episode == episode)
        .and_then(|entry| entry.name.as_deref())
}

fn api_base() -> String {
    env_or("PLAYR_TVMAZE_API", DEFAULT_API)
        .trim_end()
        .trim_end_matches('/')
        .to_string()
}

fn search_url(title: &str) -> String {
    search_url_with_base(&api_base(), title)
}

fn search_url_with_base(base: &str, title: &str) -> String {
    format!(
        "{base}/search/shows?q={}",
        percent_encode(title.trim(), false)
    )
}

fn episodes_url(show_id: u64) -> String {
    episodes_url_with_base(&api_base(), show_id)
}

fn episodes_url_with_base(base: &str, show_id: u64) -> String {
    format!("{base}/shows/{show_id}/episodes")
}

fn get_json(url: &str) -> Result<Value> {
    let text = get_text(url)?;
    serde_json::from_str(&text).map_err(|source| Error::SearchJson {
        service: "TVMaze",
        source,
    })
}

/// Search TVMaze for the best matching show title.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] or [`Error::SearchJson`] when the
/// TVMaze request fails.
pub fn search_show(title: &str) -> Result<Option<ShowRef>> {
    if title.trim().is_empty() {
        return Ok(None);
    }
    let value = get_json(&search_url(title))?;
    Ok(parse_show_search(&value))
}

fn fetch_episodes_from_api(show_id: u64) -> Result<Vec<EpisodeInfo>> {
    let value = get_json(&episodes_url(show_id))?;
    Ok(parse_episodes(&value))
}

/// Fetch episode metadata for a TVMaze show, using the disk cache when fresh.
///
/// # Errors
///
/// Returns [`Error::SearchRequestFailed`] or [`Error::SearchJson`] when the
/// TVMaze request fails and no cached episode list is available.
pub fn episodes(show_id: u64) -> Result<Vec<EpisodeInfo>> {
    let cache_path = episodes_cache_path(show_id, Some(default_cache_dir()));
    let cached = load_episode_cache(&cache_path);
    if let Some(entry) = &cached
        && cache_fresh(entry.fetched_at, now_secs())
    {
        debug!(
            show_id,
            fetched_at = entry.fetched_at,
            "tvmaze cache: fresh episode list served from cache"
        );
        return Ok(entry.episodes.clone());
    }

    match fetch_episodes_from_api(show_id) {
        Ok(episodes) => {
            if episodes.is_empty() {
                debug!(
                    show_id,
                    "tvmaze cache: empty episode list from API; returning it uncached"
                );
            } else if let Err(error) = write_episode_cache(&cache_path, &episodes, now_secs()) {
                debug!(path = %cache_path.display(), %error, "tvmaze cache: could not write cache; returning fetched list anyway");
            }
            Ok(episodes)
        }
        Err(error) => match cached {
            Some(entry) => {
                debug!(show_id, fetched_at = entry.fetched_at, %error, "tvmaze cache: fetch failed; serving stale episode list");
                Ok(entry.episodes)
            }
            None => Err(error),
        },
    }
}

mod cache;
#[cfg(test)]
use cache::{CachedEpisodes, decode_episodes_cache, encode_episodes_cache};
#[cfg(any(feature = "frontend-api", test))]
pub use cache::{cache_dir, is_episode_cache_file_name};
use cache::{
    cache_fresh, default_cache_dir, episodes_cache_path, load_episode_cache, now_secs,
    write_episode_cache,
};

#[cfg(test)]
mod tests;
