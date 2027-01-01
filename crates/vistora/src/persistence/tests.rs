use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::super::services::MediaKind;
use super::super::services::ProfileContext;
use super::super::services::error::ServiceError;
use super::super::services::profile::settings_service::UserSettings;
use super::super::services::ratings_service::{RatingChange, RatingValue};
use super::super::services::watchlist_service::{WatchlistChange, WatchlistItem};
use super::payload::StateFile;
use super::*;
use playr::backend::history::HistoryEntry;

fn test_ctx(slug: &str, root: &str) -> ProfileContext {
    ProfileContext::with_state_root(Some(slug.to_string()), Some(PathBuf::from(root)))
}

fn settings(player: &str) -> PersistPayload {
    PersistPayload::Settings(Box::new(UserSettings {
        player: player.to_string(),
        ..UserSettings::default()
    }))
}

fn payload_label(payload: &PersistPayload) -> String {
    match payload {
        PersistPayload::Settings(settings) => settings.player.clone(),
        PersistPayload::SearchRecents(rows) | PersistPayload::CommandRecents(rows) => {
            rows.first().cloned().unwrap_or_default()
        }
        PersistPayload::History(entries) => entries
            .iter()
            .map(|entry| entry.title.as_str())
            .collect::<Vec<_>>()
            .join(","),
        PersistPayload::Watchlist(_) | PersistPayload::Ratings(_) => String::new(),
        PersistPayload::ViewingResume(updates) => updates
            .iter()
            .map(|update| update.key.infohash().to_string())
            .collect::<Vec<_>>()
            .join(","),
        PersistPayload::Downloads(entries) => entries
            .iter()
            .map(|entry| entry.title.as_str())
            .collect::<Vec<_>>()
            .join(","),
    }
}

mod flush;
mod queue;
