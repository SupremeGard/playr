//! Persistent watchlist (VISTORA-only state, never read by the CLI).
//!
//! One small JSON file next to the watch history
//! (`<state-home>/playr/vistora-watchlist.json`), written atomically via a
//! sibling temp file + rename, mirroring `history::save`.

use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

use super::MediaRef;
use crate::history;

/// One saved title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchlistItem {
    /// Stable id (path, magnet, or normalized title key).
    pub id: String,
    /// Display title.
    pub title: String,
    /// `movie` or `series`.
    pub kind_label: String,
    /// Release year, when known.
    pub year: Option<i64>,
    /// Playback target to hand the playback service, when confirmed.
    pub play_target: Option<String>,
}

impl From<&MediaRef> for WatchlistItem {
    fn from(media: &MediaRef) -> Self {
        Self {
            id: media.id.clone(),
            title: media.title.clone(),
            kind_label: media.kind_label.clone(),
            year: media.year,
            play_target: media.play_target.clone(),
        }
    }
}

/// The watchlist file for this process.
#[must_use]
pub fn watchlist_path() -> PathBuf {
    history::default_history_path().parent().map_or_else(
        || PathBuf::from("vistora-watchlist.json"),
        |dir| dir.join("vistora-watchlist.json"),
    )
}

/// Load the watchlist; a missing/corrupt file loads as empty.
#[must_use]
pub fn list() -> Vec<WatchlistItem> {
    let Ok(text) = fs::read_to_string(watchlist_path()) else {
        return Vec::new();
    };
    let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    rows.iter().filter_map(from_json).collect()
}

fn from_json(value: &Value) -> Option<WatchlistItem> {
    let object = value.as_object()?;
    let string = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    Some(WatchlistItem {
        id: string("id")?,
        title: string("title")?,
        kind_label: string("kind_label").unwrap_or_default(),
        year: object.get("year").and_then(Value::as_i64),
        play_target: string("play_target"),
    })
}

fn to_json(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id,
        "title": item.title,
        "kind_label": item.kind_label,
        "year": item.year,
        "play_target": item.play_target,
    })
}

/// Whether `id` is watchlisted.
#[must_use]
pub fn contains(id: &str) -> bool {
    list().iter().any(|item| item.id == id)
}

/// Add `media` (no-op when already saved). Committed to disk immediately.
///
/// # Errors
/// `Err(message)` when the file cannot be written.
pub fn add(media: &MediaRef) -> Result<(), String> {
    let mut items = list();
    if items.iter().any(|item| item.id == media.id) {
        return Ok(());
    }
    items.push(WatchlistItem::from(media));
    save(&items)
}

/// Remove the entry with `id`.
///
/// # Errors
/// `Err(message)` when the file cannot be written.
pub fn remove(id: &str) -> Result<(), String> {
    let mut items = list();
    items.retain(|item| item.id != id);
    save(&items)
}

fn save(items: &[WatchlistItem]) -> Result<(), String> {
    let path = watchlist_path();
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let value = Value::Array(items.iter().map(to_json).collect());
    let text = serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, format!("{text}\n")).map_err(|e| e.to_string())?;
    fs::rename(&temp, &path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        e.to_string()
    })
}
