use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::super::error::{Result, ServiceError};
use super::super::super::watchlist_service::WatchlistItem;
use super::super::super::{MediaKind, MediaRef, kind_label_for};

pub(crate) const COLLECTIONS_FILE: &str = "vistora-collections.json";

pub(crate) const MAX_COLLECTIONS: usize = 100;
pub(crate) const MAX_MEMBERS_PER_COLLECTION: usize = 1000;
pub(crate) const MAX_COLLECTION_NAME_CHARS: usize = 80;
pub(crate) const MAX_MEMBER_ID_CHARS: usize = 4096;

pub(super) static COLLECTION_ID_COUNTER: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CollectionMember {
    pub id: String,
    pub title: String,
    pub kind_label: String,
    pub kind: MediaKind,
    pub year: Option<i64>,
    pub play_target: Option<String>,
}

impl From<&MediaRef> for CollectionMember {
    fn from(media: &MediaRef) -> Self {
        let title = if media.title.trim().is_empty() {
            media.id.clone()
        } else {
            media.title.clone()
        };
        Self {
            id: media.id.trim().to_string(),
            title,
            kind_label: kind_label_for(media.kind).to_string(),
            kind: media.kind,
            year: media.year,
            play_target: media
                .play_target
                .clone()
                .filter(|target| !target.trim().is_empty()),
        }
    }
}

impl From<&CollectionMember> for WatchlistItem {
    fn from(member: &CollectionMember) -> Self {
        Self {
            id: member.id.clone(),
            title: member.title.clone(),
            kind_label: member.kind_label.clone(),
            kind: member.kind,
            year: member.year,
            play_target: member.play_target.clone(),
            added_at: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Collection {
    pub id: String,
    pub name: String,
    pub members: Vec<CollectionMember>,
    pub created_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoveDirection {
    Up,
    Down,
}

pub(super) fn validate_member_id(raw: &str) -> Result<String> {
    let id = raw.trim();
    if id.is_empty() {
        return Err(ServiceError::Validation(
            "This title has no stable id to save in a collection".to_string(),
        ));
    }
    if id.chars().count() > MAX_MEMBER_ID_CHARS {
        return Err(ServiceError::Validation(format!(
            "This title's id is too long to save in a collection (max {MAX_MEMBER_ID_CHARS} characters)"
        )));
    }
    Ok(id.to_string())
}

impl Collection {
    #[must_use]
    pub fn member_ids(&self) -> Vec<&str> {
        self.members
            .iter()
            .map(|member| member.id.as_str())
            .collect()
    }

    #[must_use]
    pub fn contains_member(&self, member_id: &str) -> bool {
        self.members.iter().any(|member| member.id == member_id)
    }

    #[must_use]
    pub fn member_index(&self, member_id: &str) -> Option<usize> {
        self.members
            .iter()
            .position(|member| member.id == member_id)
    }

    pub fn add_member(&mut self, media: &MediaRef) -> Result<()> {
        let member = CollectionMember::from(media);
        let id = validate_member_id(&member.id)?;
        if self.contains_member(&id) {
            return Err(ServiceError::Validation(format!(
                "“{}” is already in this collection",
                member.title
            )));
        }
        if self.members.len() >= MAX_MEMBERS_PER_COLLECTION {
            return Err(ServiceError::Validation(format!(
                "A collection can hold at most {MAX_MEMBERS_PER_COLLECTION} titles"
            )));
        }
        let mut member = member;
        member.id = id;
        self.members.push(member);
        Ok(())
    }

    pub fn remove_member(&mut self, member_id: &str) -> bool {
        let Some(index) = self.member_index(member_id) else {
            return false;
        };
        self.members.remove(index);
        true
    }

    pub fn move_member(&mut self, member_id: &str, direction: MoveDirection) -> bool {
        let Some(index) = self.member_index(member_id) else {
            return false;
        };
        match direction {
            MoveDirection::Up if index > 0 => {
                self.members.swap(index, index - 1);
                true
            }
            MoveDirection::Down if index + 1 < self.members.len() => {
                self.members.swap(index, index + 1);
                true
            }
            MoveDirection::Up | MoveDirection::Down => false,
        }
    }

    pub fn toggle_member(&mut self, media: &MediaRef) -> Result<bool> {
        let id = validate_member_id(&media.id)?;
        if self.remove_member(&id) {
            Ok(false)
        } else {
            self.add_member(media)?;
            Ok(true)
        }
    }
}

pub(crate) fn sanitize_collection_name(raw: &str) -> Result<String> {
    let name = normalize_name(raw);
    if name.is_empty() {
        return Err(ServiceError::Validation(
            "Collection name must not be empty".to_string(),
        ));
    }
    if name.chars().count() > MAX_COLLECTION_NAME_CHARS {
        return Err(ServiceError::Validation(format!(
            "Collection name must be at most {MAX_COLLECTION_NAME_CHARS} characters"
        )));
    }
    Ok(name)
}

pub(super) fn normalize_name(raw: &str) -> String {
    let folded: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn loaded_name(raw: &str) -> String {
    normalize_name(raw)
        .chars()
        .take(MAX_COLLECTION_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

pub(super) fn new_collection_id(pid: u32, nanos: u128, seq: usize) -> String {
    format!("collection-{pid}-{nanos}-{seq}")
}

pub(super) fn generated_collection_id() -> String {
    let seq = COLLECTION_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    new_collection_id(std::process::id(), nanos, seq)
}
