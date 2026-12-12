//! History reads over `crate::history` (the CLI's watch history, shared).
//!
//! Loading is filesystem work and belongs on a background executor; the
//! pure derivations (`next_episode`, watched checks) are safe anywhere and
//! are exposed over an in-memory snapshot.

use std::path::PathBuf;

use crate::history::{self, HistoryKind};

/// One history row as the UI renders it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryItem {
    /// Title as played.
    pub title: String,
    /// `movie` or `episode`.
    pub kind_label: String,
    /// `S01E02` for episodes with numbers, else `None`.
    pub episode_label: Option<String>,
    /// Resume position in seconds, when the player reported one.
    pub position_secs: Option<u64>,
    /// When it was played, in Unix seconds.
    pub played_at: u64,
}

impl HistoryItem {
    fn from_entry(entry: &history::HistoryEntry) -> Self {
        let episode_label = match (entry.season, entry.episode) {
            (Some(season), Some(episode)) => Some(format!("S{season:02}E{episode:02}")),
            (Some(season), None) => Some(format!("S{season:02}")),
            _ => None,
        };
        Self {
            title: entry.title.clone(),
            kind_label: match entry.kind {
                HistoryKind::Movie => "movie".to_string(),
                HistoryKind::Episode => "episode".to_string(),
            },
            episode_label,
            position_secs: entry.position_secs,
            played_at: entry.played_at,
        }
    }
}

/// The history file the CLI also uses (`history::default_history_path`).
#[must_use]
pub fn history_path() -> PathBuf {
    history::default_history_path()
}

/// Load history, most recently played first.
#[must_use]
pub fn list_recent() -> Vec<HistoryItem> {
    let loaded = history::load(&history_path());
    let mut entries: Vec<_> = loaded.entries.iter().collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.played_at));
    entries.into_iter().map(HistoryItem::from_entry).collect()
}

/// The `(season, episode)` to watch next for `title`, per `history.rs`.
#[must_use]
pub fn next_episode(title: &str) -> Option<(u32, u32)> {
    history::load(&history_path()).next_episode(title)
}

/// Watched `(season, episode)` pairs for `title`, sorted and deduplicated.
///
/// Reads numeric coordinates straight from the history core (never parses
/// the `SxxExx` display label), for the episode service's watched marking.
#[must_use]
pub fn watched_episodes(title: &str) -> Vec<(u32, u32)> {
    let loaded = history::load(&history_path());
    let needle = crate::util::normalize(title);
    let mut pairs: Vec<(u32, u32)> = loaded
        .entries
        .iter()
        .filter(|entry| entry.kind == HistoryKind::Episode)
        .filter(|entry| crate::util::normalize(&entry.title) == needle)
        .filter_map(|entry| Some((entry.season?, entry.episode?)))
        .collect();
    pairs.sort_unstable();
    pairs.dedup();
    pairs
}

/// The greatest watched `(season, episode)` for `title`, when any.
#[must_use]
pub fn greatest_watched(title: &str) -> Option<(u32, u32)> {
    watched_episodes(title).into_iter().max()
}

/// Format a resume position as `1:23:04` (or empty when unknown).
#[must_use]
pub fn format_position(position_secs: Option<u64>) -> String {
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
        format!("{minutes}:{seconds:02}")
    }
}
