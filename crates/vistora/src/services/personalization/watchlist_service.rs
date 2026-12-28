use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::super::MediaRef;
use super::super::ProfileContext;
use super::super::error::Result;
use super::super::{MediaKind, kind_label_for};
use super::super::{guarded_profile_path, load_json_from, profile_scoped_path, save_json_array_to};
use crate::services::display_title::clean_stored_display_title;

const FILE_NAME: &str = "vistora-watchlist.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WatchlistItem {
    pub id: String,
    pub title: String,
    pub kind_label: String,
    pub kind: MediaKind,
    pub year: Option<i64>,
    pub play_target: Option<String>,
    pub added_at: u64,
}

fn unix_now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

impl From<&MediaRef> for WatchlistItem {
    fn from(media: &MediaRef) -> Self {
        Self {
            id: media.id.clone(),
            title: clean_stored_display_title(&media.title),
            kind_label: kind_label_for(media.kind).to_string(),
            kind: media.kind,
            year: media.year,
            play_target: media.play_target.clone(),
            added_at: unix_now_secs(),
        }
    }
}

pub(crate) fn media_ref_from_snapshot(item: &WatchlistItem, source_label: &str) -> MediaRef {
    MediaRef {
        id: item.id.clone(),
        title: item.title.clone(),
        year: item.year,
        kind: item.kind,
        source_label: source_label.to_string(),
        play_target: item.play_target.clone(),
        ..MediaRef::default()
    }
}

#[must_use]
pub(crate) fn watchlist_path_for_profile(
    state_home: Option<&Path>,
    profile: Option<&str>,
) -> PathBuf {
    profile_scoped_path(state_home, FILE_NAME, profile)
}

#[must_use]
pub(crate) fn list(ctx: &ProfileContext) -> Vec<WatchlistItem> {
    let Ok(path) = guarded_profile_path(ctx, FILE_NAME) else {
        return Vec::new();
    };
    list_from(&path)
}

fn list_from(path: &Path) -> Vec<WatchlistItem> {
    load_json_from(path, decode_loaded).unwrap_or_default()
}

fn decode_loaded(value: &Value) -> Option<Vec<WatchlistItem>> {
    let rows = value.as_array()?;
    Some(rows.iter().filter_map(from_json).collect())
}

fn from_json(value: &Value) -> Option<WatchlistItem> {
    let object = value.as_object()?;
    let string = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    let kind_label = string("kind_label").unwrap_or_default();
    Some(WatchlistItem {
        id: string("id")?,
        title: clean_stored_display_title(&string("title")?),
        kind: MediaKind::from_legacy_label(&kind_label).unwrap_or(MediaKind::Generic),
        kind_label,
        year: object.get("year").and_then(Value::as_i64),
        play_target: string("play_target"),
        added_at: object.get("added_at").and_then(Value::as_u64).unwrap_or(0),
    })
}

fn to_json(item: &WatchlistItem) -> Value {
    json!({
        "id": item.id,
        "title": item.title,
        "kind_label": item.kind_label,
        "year": item.year,
        "play_target": item.play_target,
        "added_at": item.added_at,
    })
}

#[must_use]
#[cfg(test)]
pub(crate) fn contains(ctx: &ProfileContext, id: &str) -> bool {
    list(ctx).iter().any(|item| item.id == id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WatchlistChange {
    Add(WatchlistItem),
    Remove(String),
}

fn apply_changes_to_items(items: &mut Vec<WatchlistItem>, changes: &[WatchlistChange]) {
    for change in changes {
        match change {
            WatchlistChange::Add(item) => {
                if !items.iter().any(|existing| existing.id == item.id) {
                    items.push(item.clone());
                }
            }
            WatchlistChange::Remove(id) => {
                items.retain(|existing| existing.id != id.as_str());
            }
        }
    }
}

pub(crate) fn apply_changes(ctx: &ProfileContext, changes: &[WatchlistChange]) -> Result<()> {
    let path = guarded_profile_path(ctx, FILE_NAME)?;
    let mut items = list_from(&path);
    apply_changes_to_items(&mut items, changes);
    save_to(&path, &items)
}

#[cfg(test)]
pub(crate) fn add(ctx: &ProfileContext, media: &MediaRef) -> Result<()> {
    apply_changes(ctx, &[WatchlistChange::Add(WatchlistItem::from(media))])
}

#[cfg(test)]
pub(crate) fn remove(ctx: &ProfileContext, id: &str) -> Result<()> {
    apply_changes(ctx, &[WatchlistChange::Remove(id.to_string())])
}

fn save_to(path: &Path, items: &[WatchlistItem]) -> Result<()> {
    save_json_array_to(path, items.iter().map(to_json))
}

#[cfg(test)]
mod tests;
