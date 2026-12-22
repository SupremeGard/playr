use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use tracing::debug;

use super::{
    CACHE_FORMAT_VERSION, EPISODE_CACHE_TTL_SECS, EpisodeInfo, optional_string_field, u32_field,
};

pub(super) fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

#[must_use]
pub(crate) const fn cache_fresh(fetched_at: u64, now: u64) -> bool {
    now.saturating_sub(fetched_at) < EPISODE_CACHE_TTL_SECS
}

#[must_use]
pub(crate) fn episodes_cache_path(show_id: u64, cache_dir: Option<PathBuf>) -> PathBuf {
    cache_dir
        .unwrap_or_default()
        .join(format!("tvmaze-episodes-{show_id}.json"))
}

/// Directory holding cached TVMaze episode lists.
#[must_use]
#[cfg(any(feature = "frontend-api", test))]
pub fn cache_dir() -> PathBuf {
    default_cache_dir()
}

/// Whether `name` is a TVMaze episode cache file name.
#[must_use]
#[cfg(any(feature = "frontend-api", test))]
pub fn is_episode_cache_file_name(name: &str) -> bool {
    let Some(inner) = name
        .strip_prefix("tvmaze-episodes-")
        .and_then(|rest| rest.strip_suffix(".json"))
    else {
        return false;
    };
    !inner.is_empty() && inner.bytes().all(|byte| byte.is_ascii_digit())
}

pub(super) fn default_cache_dir() -> PathBuf {
    if let Ok(value) = env::var("PLAYR_TVMAZE_CACHE_DIR") {
        let value = value.trim();
        if !value.is_empty() {
            return PathBuf::from(value);
        }
    }
    crate::history::canonical_history_path()
        .parent()
        .map_or_else(PathBuf::new, Path::to_path_buf)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CachedEpisodes {
    pub(super) fetched_at: u64,
    pub(super) episodes: Vec<EpisodeInfo>,
}

pub(super) fn encode_episodes_cache(episodes: &[EpisodeInfo], fetched_at: u64) -> Value {
    let mut object = Map::new();
    object.insert("version".to_string(), Value::from(CACHE_FORMAT_VERSION));
    object.insert("fetched_at".to_string(), Value::from(fetched_at));
    object.insert(
        "episodes".to_string(),
        Value::Array(
            episodes
                .iter()
                .map(|episode| {
                    let mut entry = Map::new();
                    entry.insert("season".to_string(), Value::from(episode.season));
                    entry.insert("episode".to_string(), Value::from(episode.episode));
                    entry.insert(
                        "name".to_string(),
                        episode
                            .name
                            .as_ref()
                            .map_or(Value::Null, |name| Value::String(name.clone())),
                    );
                    entry.insert(
                        "image".to_string(),
                        episode
                            .image
                            .as_ref()
                            .map_or(Value::Null, |url| Value::String(url.clone())),
                    );
                    entry.insert(
                        "runtime".to_string(),
                        episode.runtime.map_or(Value::Null, Value::from),
                    );
                    entry.insert(
                        "airdate".to_string(),
                        episode
                            .airdate
                            .as_ref()
                            .map_or(Value::Null, |date| Value::String(date.clone())),
                    );
                    Value::Object(entry)
                })
                .collect(),
        ),
    );
    Value::Object(object)
}

pub(super) fn decode_episodes_cache(value: &Value) -> Option<CachedEpisodes> {
    let object = value.as_object()?;
    let version = object.get("version").and_then(Value::as_u64);
    if version != Some(CACHE_FORMAT_VERSION) {
        debug!(
            version = ?object.get("version"),
            supported = CACHE_FORMAT_VERSION,
            "tvmaze cache: missing or unsupported version; treating as missing"
        );
        return None;
    }
    let Some(fetched_at) = object.get("fetched_at").and_then(Value::as_u64) else {
        debug!("tvmaze cache: missing or non-integer fetched_at; treating as missing");
        return None;
    };
    let Some(raw_episodes) = object.get("episodes").and_then(Value::as_array) else {
        debug!("tvmaze cache: missing or non-array episodes; treating as missing");
        return None;
    };
    let mut episodes = Vec::with_capacity(raw_episodes.len());
    for raw in raw_episodes {
        match decode_cached_episode(raw) {
            Some(episode) => episodes.push(episode),
            None => {
                debug!(entry = %raw, "tvmaze cache: skipping malformed episode entry");
            }
        }
    }
    Some(CachedEpisodes {
        fetched_at,
        episodes,
    })
}

fn decode_cached_episode(entry: &Value) -> Option<EpisodeInfo> {
    let season = u32_field(entry, "season")?;
    let episode = u32_field(entry, "episode")?;
    let name = match entry.get("name") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let name = value.as_str()?.trim();
            if name.is_empty() {
                None
            } else {
                Some(name.to_string())
            }
        }
    };
    Some(EpisodeInfo {
        season,
        episode,
        name,
        image: optional_string_field(entry, "image"),
        runtime: u32_field(entry, "runtime"),
        airdate: optional_string_field(entry, "airdate"),
    })
}

pub(super) fn load_episode_cache(path: &Path) -> Option<CachedEpisodes> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) => {
            debug!(path = %path.display(), %error, "tvmaze cache: not readable; treating as missing");
            return None;
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => decode_episodes_cache(&value),
        Err(error) => {
            debug!(path = %path.display(), %error, "tvmaze cache: unparseable JSON; treating as missing");
            None
        }
    }
}

pub(super) fn write_episode_cache(
    path: &Path,
    episodes: &[EpisodeInfo],
    fetched_at: u64,
) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(&encode_episodes_cache(episodes, fetched_at))
        .map_err(|source| std::io::Error::new(std::io::ErrorKind::InvalidData, source))?;
    let text = format!("{text}\n");

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    crate::util::atomic_write_unique(path, text.as_bytes(), crate::util::FileMode::User)
}
