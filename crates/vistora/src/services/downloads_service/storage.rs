use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

#[cfg(all(test, feature = "vistora-tests"))]
use super::test_support::{BlockingOp, observe};

use super::super::error::Result;
use super::super::{ProfileContext, guarded_profile_path, load_json_from, save_json_array_to};
use super::{
    DOWNLOADS_FILE, DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus,
    TorrentSessionMeta, UNTITLED, normalize_infohash, verified_completion_status,
};

fn origin_to_json(origin: &DownloadOrigin) -> Value {
    let (kind, value) = match origin {
        DownloadOrigin::Title { query } => ("title", query.as_str()),
        DownloadOrigin::Magnet { magnet } => ("magnet", magnet.as_str()),
        DownloadOrigin::Link { url } => ("link", url.as_str()),
    };
    let mut object = Map::new();
    object.insert("type".to_string(), Value::String(kind.to_string()));
    object.insert("value".to_string(), Value::String(value.to_string()));
    Value::Object(object)
}

fn origin_from_json(value: &Value) -> Option<DownloadOrigin> {
    let object = value.as_object()?;
    let kind = object.get("type")?.as_str()?;
    let value = object.get("value")?.as_str()?;
    if value.trim().is_empty() {
        return None;
    }
    match kind {
        "title" => Some(DownloadOrigin::Title {
            query: value.to_string(),
        }),
        "magnet" => Some(DownloadOrigin::Magnet {
            magnet: value.to_string(),
        }),
        "link" => Some(DownloadOrigin::Link {
            url: value.to_string(),
        }),
        _ => None,
    }
}

fn pending_outcome(progress_bytes: u64, total_bytes: u64, paused: bool) -> Value {
    let mut object = Map::new();
    object.insert("state".to_string(), Value::String("pending".to_string()));
    object.insert("progress_bytes".to_string(), Value::from(progress_bytes));
    object.insert("total_bytes".to_string(), Value::from(total_bytes));
    object.insert("paused".to_string(), Value::Bool(paused));
    Value::Object(object)
}

fn completed_outcome(path: &Path, state: &str) -> Value {
    let mut object = Map::new();
    object.insert("state".to_string(), Value::String(state.to_string()));
    object.insert(
        "path".to_string(),
        Value::String(path.to_string_lossy().into_owned()),
    );
    Value::Object(object)
}

fn outcome_to_json(status: &DownloadStatus) -> Value {
    match status {
        DownloadStatus::Completed { path } => completed_outcome(path, "completed"),
        DownloadStatus::Seeding { path, .. } => completed_outcome(path, "seeding"),
        DownloadStatus::Failed { message } => {
            let mut object = Map::new();
            object.insert("state".to_string(), Value::String("failed".to_string()));
            object.insert("message".to_string(), Value::String(message.clone()));
            Value::Object(object)
        }
        DownloadStatus::Resolving => pending_outcome(0, 0, false),
        DownloadStatus::Checking {
            progress_bytes,
            total_bytes,
        }
        | DownloadStatus::Downloading {
            progress_bytes,
            total_bytes,
            ..
        } => pending_outcome(*progress_bytes, *total_bytes, false),
        DownloadStatus::Paused {
            progress_bytes,
            total_bytes,
        } => pending_outcome(*progress_bytes, *total_bytes, true),
        DownloadStatus::Cancelling => pending_outcome(0, 0, true),
    }
}

fn pending_resume_on_load(value: Option<&Value>) -> bool {
    let Some(object) = value.and_then(Value::as_object) else {
        return false;
    };
    object.get("state").and_then(Value::as_str) == Some("pending")
        && object.get("paused").and_then(Value::as_bool) == Some(false)
}

fn outcome_from_json(value: Option<&Value>, expected_len: Option<u64>) -> Option<DownloadStatus> {
    let Some(value) = value.filter(|value| !value.is_null()) else {
        return Some(DownloadStatus::Paused {
            progress_bytes: 0,
            total_bytes: 0,
        });
    };
    let object = value.as_object()?;
    match object.get("state")?.as_str()? {
        "completed" | "seeding" => {
            let path = object
                .get("path")
                .and_then(Value::as_str)
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)?;
            Some(verified_completion_status(&path, expected_len))
        }
        "failed" => Some(DownloadStatus::Failed {
            message: object
                .get("message")
                .and_then(Value::as_str)
                .filter(|message| !message.trim().is_empty())
                .unwrap_or("Download failed")
                .to_string(),
        }),
        "pending" => Some(DownloadStatus::Paused {
            progress_bytes: object
                .get("progress_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            total_bytes: object
                .get("total_bytes")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        }),
        _ => None,
    }
}

pub(super) fn entry_to_json(entry: &DownloadEntry) -> Value {
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(entry.id.clone()));
    object.insert("title".to_string(), Value::String(entry.title.clone()));
    object.insert("origin".to_string(), origin_to_json(&entry.origin));
    object.insert(
        "kind".to_string(),
        Value::String(entry.kind.as_str().to_string()),
    );
    object.insert(
        "season".to_string(),
        entry.season.map_or(Value::Null, Value::from),
    );
    object.insert(
        "episode".to_string(),
        entry.episode.map_or(Value::Null, Value::from),
    );
    object.insert(
        "episode_label".to_string(),
        entry
            .episode_label
            .clone()
            .map_or(Value::Null, Value::String),
    );
    object.insert(
        "poster_path".to_string(),
        entry.poster_path.as_ref().map_or(Value::Null, |path| {
            Value::String(path.to_string_lossy().into_owned())
        }),
    );
    object.insert(
        "folder".to_string(),
        Value::String(entry.folder.to_string_lossy().into_owned()),
    );
    if let Some(infohash) = &entry.session.infohash {
        object.insert("infohash".to_string(), Value::String(infohash.clone()));
    }
    if let Some(file_index) = entry.session.file_index {
        object.insert("file_index".to_string(), Value::from(file_index));
    }
    if let Some(file_len) = entry.session.file_len {
        object.insert("file_len".to_string(), Value::from(file_len));
    }
    if let Some(torrent_path) = &entry.session.torrent_path {
        object.insert(
            "torrent_path".to_string(),
            Value::String(torrent_path.to_string_lossy().into_owned()),
        );
    }
    if let Some(completed_path) = &entry.session.completed_path {
        object.insert(
            "completed_path".to_string(),
            Value::String(completed_path.to_string_lossy().into_owned()),
        );
    }
    object.insert(
        "seeding_prompt".to_string(),
        Value::Bool(entry.seeding_prompt),
    );
    object.insert("outcome".to_string(), entry_outcome_to_json(entry));
    Value::Object(object)
}

fn entry_outcome_to_json(entry: &DownloadEntry) -> Value {
    if matches!(entry.status, DownloadStatus::Checking { .. })
        && entry.session.was_seeding
        && entry.session.torrent_path.is_some()
        && let Some(path) = entry.session.completed_path.as_deref()
    {
        return completed_outcome(path, "seeding");
    }
    outcome_to_json(&entry.status)
}

fn optional_label(object: &Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(ToString::to_string)
}

fn optional_u32(object: &Map<String, Value>, key: &str) -> Option<u32> {
    object
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
}

fn optional_u64(object: &Map<String, Value>, key: &str) -> Option<u64> {
    object.get(key).and_then(Value::as_u64)
}

fn entry_from_json(value: &Value) -> Option<DownloadEntry> {
    let object = value.as_object()?;
    let id = optional_label(object, "id")?;
    let title = optional_label(object, "title").unwrap_or_else(|| UNTITLED.to_string());
    let origin = origin_from_json(object.get("origin")?)?;
    let kind = DownloadKind::from_key(object.get("kind")?.as_str()?)?;
    let poster_path = optional_label(object, "poster_path").map(PathBuf::from);
    let folder = optional_label(object, "folder").map(PathBuf::from)?;
    let mut infohash = optional_label(object, "infohash").and_then(|raw| normalize_infohash(&raw));
    if infohash.is_none()
        && let DownloadOrigin::Magnet { magnet } = &origin
    {
        infohash = TorrentSessionMeta::infohash_from_magnet(magnet);
    }
    let was_seeding = object
        .get("outcome")
        .and_then(Value::as_object)
        .and_then(|outcome| outcome.get("state"))
        .and_then(Value::as_str)
        == Some("seeding");
    let session = TorrentSessionMeta {
        infohash,
        file_index: optional_u32(object, "file_index"),
        file_len: optional_u64(object, "file_len"),
        torrent_path: optional_label(object, "torrent_path").map(PathBuf::from),
        completed_path: optional_label(object, "completed_path").map(PathBuf::from),
        was_seeding,
        resume_on_load: pending_resume_on_load(object.get("outcome")),
    };
    let status = outcome_from_json(object.get("outcome"), session.file_len)?;
    let mut session = session;
    if session.completed_path.is_none()
        && let DownloadStatus::Completed { path } = &status
    {
        session.completed_path = Some(path.clone());
    }
    Some(DownloadEntry {
        id,
        title,
        origin,
        kind,
        season: optional_u32(object, "season"),
        episode: optional_u32(object, "episode"),
        episode_label: optional_label(object, "episode_label"),
        poster_path,
        folder,
        status,
        session,
        seeding_prompt: object
            .get("seeding_prompt")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

fn decode_entries(value: &Value) -> Option<Vec<DownloadEntry>> {
    let rows = value.as_array()?;
    Some(rows.iter().filter_map(entry_from_json).collect())
}

#[must_use]
pub(crate) fn load(ctx: &ProfileContext) -> Vec<DownloadEntry> {
    let Ok(path) = guarded_profile_path(ctx, DOWNLOADS_FILE) else {
        return Vec::new();
    };
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::LoadDownloads, &path.to_string_lossy());
    load_from(&path)
}

pub(super) fn load_from(path: &Path) -> Vec<DownloadEntry> {
    load_json_from(path, decode_entries).unwrap_or_default()
}

pub(crate) fn save(ctx: &ProfileContext, entries: &[DownloadEntry]) -> Result<()> {
    let path = guarded_profile_path(ctx, DOWNLOADS_FILE)?;
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::SaveDownloads, &path.to_string_lossy());
    save_to(&path, entries)
}

pub(super) fn save_to(path: &Path, entries: &[DownloadEntry]) -> Result<()> {
    save_json_array_to(path, entries.iter().map(entry_to_json))
}
