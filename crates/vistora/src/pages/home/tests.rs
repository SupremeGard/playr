use std::time::{Duration, SystemTime};

use super::*;
use crate::services::visibility_service::Visibility;

fn history_item(title: &str) -> HistoryItem {
    HistoryItem {
        title: title.to_string(),
        kind: MediaKind::Movie,
        episode_label: None,
        position_secs: None,
        played_at: 100,
        tmdb_id: None,
        genres: Vec::new(),
        duration_secs: None,
        completed: None,
        watched_secs: 0,
        play_count: 0,
    }
}

fn media(title: &str, genres: &[&str]) -> MediaRef {
    MediaRef {
        id: format!("cand-{title}"),
        title: title.to_string(),
        kind: MediaKind::Movie,
        genres: genres.iter().map(ToString::to_string).collect(),
        ..MediaRef::default()
    }
}

fn in_progress_item(title: &str, position: Option<u64>, duration: Option<u64>) -> HistoryItem {
    HistoryItem {
        position_secs: position,
        duration_secs: duration,
        ..history_item(title)
    }
}

fn completed_item(title: &str) -> HistoryItem {
    HistoryItem {
        completed: Some(true),
        ..history_item(title)
    }
}

mod derive;
mod recommendations;

#[cfg(feature = "vistora-tests")]
mod ui;
