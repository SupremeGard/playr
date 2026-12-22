use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::super::super::error::ServiceError;
use super::super::super::watchlist_service::WatchlistItem;
use super::super::super::{MediaKind, MediaRef, ProfileContext};
use super::super::super::{StateHomeGuard, corrupt_backups};
use super::json::*;
use super::model::*;
use super::store::*;
use super::*;

mod behavior;
mod serialization;

fn media(id: &str, title: &str) -> MediaRef {
    MediaRef {
        id: id.to_string(),
        title: title.to_string(),
        kind: MediaKind::Movie,
        play_target: Some(title.to_string()),
        ..MediaRef::default()
    }
}

fn ids(collection: &Collection) -> Vec<&str> {
    collection.member_ids()
}

fn alice_path(dir: &Path) -> PathBuf {
    dir.join("profiles")
        .join("alice")
        .join("vistora-collections.json")
}
