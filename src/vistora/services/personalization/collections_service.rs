//! Manual collections (issue #59): named, ordered, per-profile lists of
//! titles, persisted beside the watchlist in one small JSON file
//! (`<state-home>/playr/vistora-collections.json`, or
//! `profiles/<slug>/vistora-collections.json` for a named profile — the
//! exact profile-path rules `watchlist_service` uses).
//!
//! The file is a JSON array of collections. Membership *identity* is the
//! [`MediaRef::id`] string (the same key the watchlist uses), and member
//! order is the array order in [`Collection::members`]. Each member also
//! carries the watchlist-style display snapshot (title/kind/year/play
//! target) captured when it was added, so a member whose ref is not in
//! any currently loaded pool still renders as an honest monogram title
//! card instead of a raw id — exactly the watchlist page's precedent —
//! and never with fabricated artwork. The snapshot's `id` is the
//! identity; `member_ids()` is its ordered projection, also written to
//! the file as `member_ids` for readability (on load the `members`
//! objects win; a hand-written file with only `member_ids` still loads).
//!
//! Persistence mirrors `watchlist_service` (issue #51): atomic writes via
//! `util::atomic_write_unique`, corrupt-file quarantine via
//! `history::quarantine_corrupt`, and profile-symlink containment on
//! every save (the threaded [`ProfileContext`] is valid by
//! construction). Bounds mirror the other small stores: at most
//! [`MAX_COLLECTIONS`] collections per profile, [`MAX_MEMBERS_PER_COLLECTION`]
//! members each, names trimmed to [`MAX_COLLECTION_NAME_CHARS`] chars.
//! Deleting a collection only rewrites this file — media files and other
//! profiles' collections are never touched.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use super::super::ProfileContext;
use super::super::error::{Result, ServiceError};
use super::super::watchlist_service::WatchlistItem;
use super::super::{MediaKind, MediaRef, kind_label_for};
use super::super::{profile_scoped_path, save_json_to};
use crate::history;

/// Collections file name, beside the history/watchlist files.
pub(crate) const COLLECTIONS_FILE: &str = "vistora-collections.json";

/// Maximum number of collections kept per profile (the store is one small
/// JSON file; 100 named lists is far beyond a watchlist-scale library).
pub(crate) const MAX_COLLECTIONS: usize = 100;
/// Maximum members in one collection.
pub(crate) const MAX_MEMBERS_PER_COLLECTION: usize = 1000;
/// Maximum collection-name length, in characters, after trimming and
/// whitespace-folding.
pub(crate) const MAX_COLLECTION_NAME_CHARS: usize = 80;
/// Sanity bound for a member id (`MediaRef.id`: a path, title key, TMDB
/// key, or magnet URI — all far below this; keeps a hand-edited file
/// from growing without bound on load).
pub(crate) const MAX_MEMBER_ID_CHARS: usize = 4096;

/// Process-wide sequence for generated collection ids (mirrors the
/// player-HTML/remux unique-name counters): id + pid + nanos + sequence
/// makes collisions effectively impossible without a randomness source.
static COLLECTION_ID_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// One ordered member of a collection: identity (`id`, the
/// [`MediaRef::id`] key) plus the display snapshot captured at add time,
/// mirroring [`WatchlistItem`] field for field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CollectionMember {
    /// Stable media id (path, magnet, TMDB key, or title key).
    pub id: String,
    /// Display title captured when the member was added.
    pub title: String,
    /// Serialization mirror only (boundary-owned, issue #90): the
    /// exact `kind_label` spelling written to disk by `to_json` and
    /// restored by `from_json`; producers derive it from `kind` via
    /// `kind_label_for`. Runtime code must never read this field —
    /// match on `kind` instead. It is retained rather than derived
    /// solely from `kind` on save because [`MediaKind`] cannot
    /// losslessly represent every spelling found in existing files
    /// (`"episode"` in this store, unknown labels such as
    /// `"podcast"`): deriving on save would rewrite those spellings
    /// and, after reload, their structured kind.
    pub kind_label: String,
    /// Structured kind (issue #90): producers set it from the
    /// `MediaRef` structured kind; loaded from the legacy
    /// `kind_label` via [`MediaKind::from_legacy_label`],
    /// [`MediaKind::Generic`] when unrecognised/empty (lossy on
    /// reload: `LocalVideo`/`ExternalRef` → `Movie`,
    /// `Season`/`Episode` → `Series`). This is the runtime kind;
    /// `kind_label` above is only its persisted spelling mirror.
    pub kind: MediaKind,
    /// Release year, when known.
    pub year: Option<i64>,
    /// Playback target to hand the playback service, when confirmed.
    pub play_target: Option<String>,
}

impl From<&MediaRef> for CollectionMember {
    fn from(media: &MediaRef) -> Self {
        // A blank title would render an empty card; the id is the only
        // honest text available (title-keyed ids *are* the title).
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
    /// The same snapshot in watchlist shape, so the shell can reuse the
    /// watchlist display-visibility predicate for unresolved members.
    fn from(member: &CollectionMember) -> Self {
        Self {
            id: member.id.clone(),
            title: member.title.clone(),
            kind_label: member.kind_label.clone(),
            kind: member.kind,
            year: member.year,
            play_target: member.play_target.clone(),
            // A collection snapshot is not a watchlist save (B7d):
            // no save timestamp is claimed for it.
            added_at: 0,
        }
    }
}

/// One named, ordered collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Collection {
    /// Stable generated id (`collection-<pid>-<nanos>-<seq>`).
    pub id: String,
    /// Display name (trimmed/folded, ≤ [`MAX_COLLECTION_NAME_CHARS`]).
    pub name: String,
    /// Ordered members; order is the user's curated order.
    pub members: Vec<CollectionMember>,
    /// Creation time (unix seconds), when recorded.
    pub created_at: Option<u64>,
}

/// Direction for one reorder step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MoveDirection {
    /// Swap with the previous member.
    Up,
    /// Swap with the next member.
    Down,
}

/// Validate a member id for storage: trimmed, non-empty, bounded.
///
/// # Errors
/// `ServiceError::Message` for blank or overlong ids (a title with no
/// stable identity can never be a collection member — it would collide
/// with every other such row).
fn validate_member_id(raw: &str) -> Result<String> {
    let id = raw.trim();
    if id.is_empty() {
        return Err(ServiceError::Message(
            "This title has no stable id to save in a collection".to_string(),
        ));
    }
    if id.chars().count() > MAX_MEMBER_ID_CHARS {
        return Err(ServiceError::Message(format!(
            "This title's id is too long to save in a collection (max {MAX_MEMBER_ID_CHARS} characters)"
        )));
    }
    Ok(id.to_string())
}

impl Collection {
    /// Member ids in curated order (the identity projection of
    /// [`Collection::members`]).
    #[must_use]
    pub fn member_ids(&self) -> Vec<&str> {
        self.members
            .iter()
            .map(|member| member.id.as_str())
            .collect()
    }

    /// Whether `member_id` is in this collection.
    #[must_use]
    pub fn contains_member(&self, member_id: &str) -> bool {
        self.members.iter().any(|member| member.id == member_id)
    }

    /// Position of `member_id` in curated order, when present.
    #[must_use]
    pub fn member_index(&self, member_id: &str) -> Option<usize> {
        self.members
            .iter()
            .position(|member| member.id == member_id)
    }

    /// Append `media`'s snapshot, preserving curated order.
    ///
    /// # Errors
    /// `ServiceError::Message` when the id is blank/overlong, the title
    /// is already a member (duplicate membership is rejected, never
    /// duplicated), or the collection holds
    /// [`MAX_MEMBERS_PER_COLLECTION`] members.
    pub fn add_member(&mut self, media: &MediaRef) -> Result<()> {
        let member = CollectionMember::from(media);
        let id = validate_member_id(&member.id)?;
        if self.contains_member(&id) {
            return Err(ServiceError::Message(format!(
                "“{}” is already in this collection",
                member.title
            )));
        }
        if self.members.len() >= MAX_MEMBERS_PER_COLLECTION {
            return Err(ServiceError::Message(format!(
                "A collection can hold at most {MAX_MEMBERS_PER_COLLECTION} titles"
            )));
        }
        let mut member = member;
        member.id = id;
        self.members.push(member);
        Ok(())
    }

    /// Remove the member with `member_id`; returns whether one was
    /// present. Remaining members keep their relative order.
    pub fn remove_member(&mut self, member_id: &str) -> bool {
        let Some(index) = self.member_index(member_id) else {
            return false;
        };
        self.members.remove(index);
        true
    }

    /// Swap the member with its neighbour in `direction`. Returns
    /// whether the collection changed (`false` at the edges and for
    /// absent members — never a guess).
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

    /// Details-page toggle: add `media` when absent, remove it when
    /// present. Returns whether the title is a member afterwards.
    ///
    /// # Errors
    /// Propagates [`Collection::add_member`] errors
    /// (`ServiceError::Message`) on the add path.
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

/// Trim, fold control characters/whitespace runs to single spaces, and
/// enforce the name limits (mirrors `profile_service::sanitize_display_name`,
/// but rejects instead of truncating so an overlong name is told, not
/// silently cut).
///
/// # Errors
/// `ServiceError::Message` when the normalized name is empty or longer
/// than [`MAX_COLLECTION_NAME_CHARS`] characters.
pub(crate) fn sanitize_collection_name(raw: &str) -> Result<String> {
    let name = normalize_name(raw);
    if name.is_empty() {
        return Err(ServiceError::Message(
            "Collection name must not be empty".to_string(),
        ));
    }
    if name.chars().count() > MAX_COLLECTION_NAME_CHARS {
        return Err(ServiceError::Message(format!(
            "Collection name must be at most {MAX_COLLECTION_NAME_CHARS} characters"
        )));
    }
    Ok(name)
}

/// Trim + fold control characters/whitespace runs to single spaces.
fn normalize_name(raw: &str) -> String {
    let folded: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The load-time name rule: normalized and capped (a hand-edited long
/// name truncates rather than dropping the whole collection).
fn loaded_name(raw: &str) -> String {
    normalize_name(raw)
        .chars()
        .take(MAX_COLLECTION_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// Pure generated-id construction (`collection-<pid>-<nanos>-<seq>`).
fn new_collection_id(pid: u32, nanos: u128, seq: usize) -> String {
    format!("collection-{pid}-{nanos}-{seq}")
}

fn generated_collection_id() -> String {
    let seq = COLLECTION_ID_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    new_collection_id(std::process::id(), nanos, seq)
}

fn now_unix_secs() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_secs())
}

/// The collections file for `profile`: the canonical sibling path for
/// the default profile (`None`, empty, or invalid) and
/// `profiles/<slug>/vistora-collections.json` for a valid named profile.
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) fn collections_path_for_profile(profile: Option<&str>) -> PathBuf {
    profile_scoped_path(COLLECTIONS_FILE, profile)
}

/// Load the collections for `ctx`'s profile; a missing/corrupt file
/// loads as empty (issue #51 front-door guards, mirroring
/// `watchlist_service::list`).
#[must_use]
pub(crate) fn list(ctx: &ProfileContext) -> Vec<Collection> {
    let path = ctx.path(COLLECTIONS_FILE);
    if history::validate_profile_containment(&path).is_err() {
        return Vec::new();
    }
    list_from(&path)
}

/// Load the collections at `path`; see [`list`] for the fallback rules.
///
/// A file that exists but is unparseable (invalid UTF-8/JSON or a
/// non-array top level) is quarantined once via
/// [`history::quarantine_corrupt`]; individually bad entries are
/// skipped/sanitized by [`sanitize_loaded`] without quarantining.
fn list_from(path: &Path) -> Vec<Collection> {
    match fs::read_to_string(path) {
        Ok(text) => {
            if let Ok(Value::Array(rows)) = serde_json::from_str::<Value>(&text) {
                sanitize_loaded(rows.iter().filter_map(from_json).collect())
            } else {
                history::quarantine_corrupt(path);
                Vec::new()
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            history::quarantine_corrupt(path);
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}

/// Bound and sanitize freshly parsed collections: blank/duplicate
/// collection ids and blank names drop, names cap, members dedupe
/// (first wins — order is user data), drop blank/overlong ids, and
/// truncate at the documented limits.
fn sanitize_loaded(collections: Vec<Collection>) -> Vec<Collection> {
    let mut out: Vec<Collection> = Vec::new();
    for collection in collections {
        let id = collection.id.trim().to_string();
        let name = loaded_name(&collection.name);
        if id.is_empty() || name.is_empty() || out.iter().any(|kept| kept.id == id) {
            continue;
        }
        let mut members: Vec<CollectionMember> = Vec::new();
        for member in collection.members {
            let member_id = member.id.trim().to_string();
            if member_id.is_empty()
                || member_id.chars().count() > MAX_MEMBER_ID_CHARS
                || members.iter().any(|kept| kept.id == member_id)
            {
                continue;
            }
            let title = member.title.trim().to_string();
            members.push(CollectionMember {
                title: if title.is_empty() {
                    member_id.clone()
                } else {
                    title
                },
                id: member_id,
                kind_label: member.kind_label,
                kind: member.kind,
                year: member.year,
                play_target: member
                    .play_target
                    .filter(|target| !target.trim().is_empty()),
            });
            if members.len() >= MAX_MEMBERS_PER_COLLECTION {
                break;
            }
        }
        out.push(Collection {
            id,
            name,
            members,
            created_at: collection.created_at,
        });
        if out.len() >= MAX_COLLECTIONS {
            break;
        }
    }
    out
}

fn member_from_json(value: &Value) -> Option<CollectionMember> {
    let object = value.as_object()?;
    let string = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    let kind_label = string("kind_label").unwrap_or_default();
    Some(CollectionMember {
        id: string("id")?,
        title: string("title").unwrap_or_default(),
        kind: MediaKind::from_legacy_label(&kind_label).unwrap_or(MediaKind::Generic),
        kind_label,
        year: object.get("year").and_then(Value::as_i64),
        play_target: string("play_target").filter(|target| !target.trim().is_empty()),
    })
}

fn from_json(value: &Value) -> Option<Collection> {
    let object = value.as_object()?;
    let string = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    // The `members` snapshot objects are authoritative; a file with
    // only `member_ids` (hand-written, or an older shape) still loads,
    // with each id as its own fallback title.
    let members = object.get("members").and_then(Value::as_array).map_or_else(
        || {
            object
                .get("member_ids")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |rows| {
                    rows.iter()
                        .filter_map(Value::as_str)
                        .map(|id| CollectionMember {
                            id: id.to_string(),
                            title: id.to_string(),
                            kind_label: String::new(),
                            kind: MediaKind::Generic,
                            year: None,
                            play_target: None,
                        })
                        .collect()
                })
        },
        |rows| rows.iter().filter_map(member_from_json).collect(),
    );
    Some(Collection {
        id: string("id")?,
        name: string("name")?,
        members,
        created_at: object.get("created_at").and_then(Value::as_u64),
    })
}

fn member_to_json(member: &CollectionMember) -> Value {
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(member.id.clone()));
    object.insert("title".to_string(), Value::String(member.title.clone()));
    object.insert(
        "kind_label".to_string(),
        Value::String(member.kind_label.clone()),
    );
    object.insert(
        "year".to_string(),
        member.year.map_or(Value::Null, Value::from),
    );
    object.insert(
        "play_target".to_string(),
        member
            .play_target
            .clone()
            .map_or(Value::Null, Value::String),
    );
    Value::Object(object)
}

fn to_json(collection: &Collection) -> Value {
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(collection.id.clone()));
    object.insert("name".to_string(), Value::String(collection.name.clone()));
    object.insert(
        "member_ids".to_string(),
        Value::Array(
            collection
                .member_ids()
                .into_iter()
                .map(|id| Value::String(id.to_string()))
                .collect(),
        ),
    );
    object.insert(
        "members".to_string(),
        Value::Array(collection.members.iter().map(member_to_json).collect()),
    );
    object.insert(
        "created_at".to_string(),
        collection.created_at.map_or(Value::Null, Value::from),
    );
    Value::Object(object)
}

/// Write `collections` to `path` atomically (unique O_EXCL temp +
/// rename, issue #51); a symlinked `profiles/<slug>` ancestor of
/// `path` is rejected before any directory creation or write.
fn save_to(path: &Path, collections: &[Collection]) -> Result<()> {
    save_json_to(
        path,
        &Value::Array(collections.iter().map(to_json).collect()),
        crate::util::FileMode::User,
    )
}

/// The fail-closed mutation gate (issue #51): the threaded `ctx` is
/// valid by construction, and a failed containment check still
/// refuses before any load-modify-write.
fn with_mutation_path<T>(ctx: &ProfileContext, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let path = ctx.path(COLLECTIONS_FILE);
    history::validate_profile_containment(&path).map_err(ServiceError::Containment)?;
    f(&path)
}

/// Build a fresh empty collection for `collections` (pure except id
/// generation): name sanitized, count limit enforced.
fn create_pure(collections: &[Collection], name: &str) -> Result<Collection> {
    let name = sanitize_collection_name(name)?;
    if collections.len() >= MAX_COLLECTIONS {
        return Err(ServiceError::Message(format!(
            "You can have at most {MAX_COLLECTIONS} collections"
        )));
    }
    Ok(Collection {
        id: generated_collection_id(),
        name,
        members: Vec::new(),
        created_at: now_unix_secs(),
    })
}

fn find_mut<'a>(collections: &'a mut [Collection], id: &str) -> Result<&'a mut Collection> {
    collections
        .iter_mut()
        .find(|collection| collection.id == id)
        .ok_or_else(|| ServiceError::Message("Collection not found".to_string()))
}

fn create_in(path: &Path, name: &str) -> Result<Collection> {
    let mut collections = list_from(path);
    let created = create_pure(&collections, name)?;
    collections.push(created.clone());
    save_to(path, &collections)?;
    Ok(created)
}

fn create_with_member_in(path: &Path, name: &str, media: &MediaRef) -> Result<Collection> {
    let mut collections = list_from(path);
    let mut created = create_pure(&collections, name)?;
    created.add_member(media)?;
    collections.push(created.clone());
    save_to(path, &collections)?;
    Ok(created)
}

fn rename_in(path: &Path, id: &str, name: &str) -> Result<Collection> {
    let name = sanitize_collection_name(name)?;
    let mut collections = list_from(path);
    let collection = find_mut(&mut collections, id)?;
    collection.name = name;
    let renamed = collection.clone();
    save_to(path, &collections)?;
    Ok(renamed)
}

fn delete_in(path: &Path, id: &str) -> Result<()> {
    let mut collections = list_from(path);
    let Some(index) = collections
        .iter()
        .position(|collection| collection.id == id)
    else {
        return Err(ServiceError::Message("Collection not found".to_string()));
    };
    collections.remove(index);
    save_to(path, &collections)
}

#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
fn add_member_in(path: &Path, id: &str, media: &MediaRef) -> Result<Collection> {
    let mut collections = list_from(path);
    let updated = {
        let collection = find_mut(&mut collections, id)?;
        collection.add_member(media)?;
        collection.clone()
    };
    save_to(path, &collections)?;
    Ok(updated)
}

fn remove_member_in(path: &Path, id: &str, member_id: &str) -> Result<Collection> {
    let mut collections = list_from(path);
    let updated = {
        let collection = find_mut(&mut collections, id)?;
        if !collection.remove_member(member_id) {
            return Err(ServiceError::Message(
                "That title is not in this collection".to_string(),
            ));
        }
        collection.clone()
    };
    save_to(path, &collections)?;
    Ok(updated)
}

fn move_member_in(
    path: &Path,
    id: &str,
    member_id: &str,
    direction: MoveDirection,
) -> Result<Collection> {
    let mut collections = list_from(path);
    let updated = {
        let collection = find_mut(&mut collections, id)?;
        if collection.member_index(member_id).is_none() {
            return Err(ServiceError::Message(
                "That title is not in this collection".to_string(),
            ));
        }
        // An edge move is a persisted no-op (still Ok): the stored
        // order simply does not change.
        collection.move_member(member_id, direction);
        collection.clone()
    };
    save_to(path, &collections)?;
    Ok(updated)
}

fn toggle_member_in(path: &Path, id: &str, media: &MediaRef) -> Result<Collection> {
    let mut collections = list_from(path);
    let updated = {
        let collection = find_mut(&mut collections, id)?;
        collection.toggle_member(media)?;
        collection.clone()
    };
    save_to(path, &collections)?;
    Ok(updated)
}

/// Create an empty collection for `ctx`'s profile and persist it.
///
/// # Errors
/// `ServiceError::Message` for a blank/overlong name or the
/// [`MAX_COLLECTIONS`] limit, `ServiceError::Containment` when
/// profile containment refuses the path, or `ServiceError::Io` /
/// `ServiceError::Json` when the file cannot be written.
pub(crate) fn create(ctx: &ProfileContext, name: &str) -> Result<Collection> {
    with_mutation_path(ctx, |path| create_in(path, name))
}

/// Create a collection seeded with `media` (the Details-page
/// "New collection" action) and persist it in one write.
///
/// # Errors
/// As [`create`], plus the `ServiceError::Message` member-validation
/// errors of [`Collection::add_member`].
pub(crate) fn create_with_member(
    ctx: &ProfileContext,
    name: &str,
    media: &MediaRef,
) -> Result<Collection> {
    with_mutation_path(ctx, |path| create_with_member_in(path, name, media))
}

/// Rename the collection `id` and persist it.
///
/// # Errors
/// `ServiceError::Message` for an unknown id or a blank/overlong name,
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
pub(crate) fn rename(ctx: &ProfileContext, id: &str, name: &str) -> Result<Collection> {
    with_mutation_path(ctx, |path| rename_in(path, id, name))
}

/// Delete exactly the collection `id` from this profile's file. Media
/// files and other profiles are never touched.
///
/// # Errors
/// `ServiceError::Message` for an unknown id,
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
pub(crate) fn delete(ctx: &ProfileContext, id: &str) -> Result<()> {
    with_mutation_path(ctx, |path| delete_in(path, id))
}

/// Remove `member_id` from the collection `id` and persist.
///
/// # Errors
/// `ServiceError::Message` for an unknown collection or member,
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
pub(crate) fn remove_member(ctx: &ProfileContext, id: &str, member_id: &str) -> Result<Collection> {
    with_mutation_path(ctx, |path| remove_member_in(path, id, member_id))
}

/// Move `member_id` one step in `direction` within the collection
/// `id`, persist, and return the collection. An edge move persists
/// the unchanged order.
///
/// # Errors
/// `ServiceError::Message` for an unknown collection or member,
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
pub(crate) fn move_member(
    ctx: &ProfileContext,
    id: &str,
    member_id: &str,
    direction: MoveDirection,
) -> Result<Collection> {
    with_mutation_path(ctx, |path| move_member_in(path, id, member_id, direction))
}

/// Toggle `media` in the collection `id` (Details-page add/remove)
/// and persist.
///
/// # Errors
/// `ServiceError::Message` for an unknown collection or member-limit/
/// validation errors on the add path,
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
pub(crate) fn toggle_member(
    ctx: &ProfileContext,
    id: &str,
    media: &MediaRef,
) -> Result<Collection> {
    with_mutation_path(ctx, |path| toggle_member_in(path, id, media))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::super::super::{STATE_HOME_ENV_LOCK, StateHomeGuard, corrupt_backups};
    use super::*;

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

    #[test]
    fn round_trip_create_add_move_remove_rename_delete_persists_each_step() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = alice_path(dir.path());

        // Create: name trimmed/collapsed, no members, creation stamped.
        let created = create_in(&path, "  Sci-Fi   Favourites ").expect("create");
        assert_eq!(created.name, "Sci-Fi Favourites");
        assert_ne!(created.id, "");
        assert!(created.created_at.is_some());
        assert_eq!(created.members, [] as [CollectionMember; 0]);
        assert_eq!(list_from(&path), vec![created.clone()]);

        // Add three members in order; every step reloads from disk.
        add_member_in(&path, &created.id, &media("a", "Alpha")).expect("add a");
        add_member_in(&path, &created.id, &media("b", "Beta")).expect("add b");
        add_member_in(&path, &created.id, &media("c", "Gamma")).expect("add c");
        let loaded = list_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(ids(&loaded[0]), ["a", "b", "c"]);
        // Reloaded members derive the structured kind from the persisted label.
        for member in &loaded[0].members {
            assert_eq!(member.kind, MediaKind::Movie, "member {} kind", member.id);
        }

        // Duplicate membership is rejected deterministically.
        let error = add_member_in(&path, &created.id, &media("a", "Alpha"))
            .expect_err("duplicate rejected");
        assert!(
            matches!(&error, ServiceError::Message(text) if text.contains("already")),
            "{error:?}"
        );
        assert_eq!(ids(&list_from(&path)[0]), ["a", "b", "c"]);

        // Reorder: c up twice (second is the edge no-op), a down once.
        let moved = move_member_in(&path, &created.id, "c", MoveDirection::Up).expect("c up");
        assert_eq!(ids(&moved), ["a", "c", "b"]);
        let moved = move_member_in(&path, &created.id, "c", MoveDirection::Up).expect("c up");
        assert_eq!(ids(&moved), ["c", "a", "b"]);
        let moved = move_member_in(&path, &created.id, "c", MoveDirection::Up).expect("edge");
        assert_eq!(ids(&moved), ["c", "a", "b"], "edge move is a no-op");
        let moved = move_member_in(&path, &created.id, "a", MoveDirection::Down).expect("a down");
        assert_eq!(ids(&moved), ["c", "b", "a"]);
        assert_eq!(ids(&list_from(&path)[0]), ["c", "b", "a"]);

        // Remove one, then removing it again is an error.
        let after = remove_member_in(&path, &created.id, "b").expect("remove b");
        assert_eq!(ids(&after), ["c", "a"]);
        assert!(remove_member_in(&path, &created.id, "b").is_err());

        // Rename persists; blank/overlong names are rejected.
        let renamed = rename_in(&path, &created.id, "Weekend Watch").expect("rename");
        assert_eq!(renamed.name, "Weekend Watch");
        assert_eq!(renamed.id, created.id, "id is stable across rename");
        assert_eq!(list_from(&path)[0].name, "Weekend Watch");
        assert!(rename_in(&path, &created.id, "   ").is_err());
        assert!(rename_in(&path, &created.id, &"x".repeat(81)).is_err());
        assert!(rename_in(&path, "no-such-id", "Name").is_err());

        // Toggle (the Details-page path) adds then removes.
        let toggled =
            toggle_member_in(&path, &created.id, &media("d", "Delta")).expect("toggle add");
        assert_eq!(ids(&toggled), ["c", "a", "d"]);
        let toggled =
            toggle_member_in(&path, &created.id, &media("d", "Delta")).expect("toggle remove");
        assert_eq!(ids(&toggled), ["c", "a"]);

        // Delete removes exactly this collection; a second delete errors.
        delete_in(&path, &created.id).expect("delete");
        assert_eq!(list_from(&path), [] as [Collection; 0]);
        assert!(delete_in(&path, &created.id).is_err());
    }

    #[test]
    fn create_with_member_in_creates_and_seeds_one_member() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = alice_path(dir.path());
        let created = create_with_member_in(&path, "First", &media("a", "Alpha"))
            .expect("create with member");
        assert_eq!(ids(&created), ["a"]);
        assert_eq!(created.members[0].title, "Alpha");
        assert_eq!(ids(&list_from(&path)[0]), ["a"]);
        assert_eq!(
            list_from(&path)[0].members[0].kind,
            MediaKind::Movie,
            "reloaded member kind"
        );
    }

    #[test]
    fn pure_ordering_ops_are_deterministic() {
        let mut collection = Collection {
            id: "c1".to_string(),
            name: "List".to_string(),
            members: Vec::new(),
            created_at: None,
        };
        collection.add_member(&media("a", "Alpha")).expect("add a");
        collection.add_member(&media("b", "Beta")).expect("add b");
        assert!(collection.add_member(&media("a", "Alpha")).is_err());
        assert_eq!(ids(&collection), ["a", "b"]);
        assert!(collection.contains_member("b"));
        assert!(!collection.contains_member("zzz"));
        assert_eq!(collection.member_index("b"), Some(1));

        // Toggle: absent adds, present removes.
        assert!(
            collection
                .toggle_member(&media("c", "Gamma"))
                .expect("toggle add")
        );
        assert_eq!(ids(&collection), ["a", "b", "c"]);
        assert!(
            !collection
                .toggle_member(&media("b", "Beta"))
                .expect("toggle remove")
        );
        assert_eq!(ids(&collection), ["a", "c"]);

        // Moves at the edges and for absent members change nothing.
        assert!(!collection.move_member("a", MoveDirection::Up));
        assert!(!collection.move_member("c", MoveDirection::Down));
        assert!(!collection.move_member("zzz", MoveDirection::Up));
        assert!(collection.move_member("c", MoveDirection::Up));
        assert_eq!(ids(&collection), ["c", "a"]);

        assert!(collection.remove_member("c"));
        assert!(!collection.remove_member("c"));
        assert_eq!(ids(&collection), ["a"]);
    }

    #[test]
    fn sanitize_collection_name_trims_folds_controls_and_enforces_limits() {
        assert_eq!(
            sanitize_collection_name("  My\tList\nName ").expect("normalize"),
            "My List Name"
        );
        for blank in ["", "   ", "\t\n"] {
            assert!(sanitize_collection_name(blank).is_err(), "input {blank:?}");
        }
        let exactly_max = "é".repeat(MAX_COLLECTION_NAME_CHARS);
        assert_eq!(
            sanitize_collection_name(&exactly_max).expect("at limit ok"),
            exactly_max
        );
        let over_max = "é".repeat(MAX_COLLECTION_NAME_CHARS + 1);
        assert!(sanitize_collection_name(&over_max).is_err());
    }

    #[test]
    fn create_enforces_collection_and_member_limits() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = alice_path(dir.path());

        // Seed exactly MAX_COLLECTIONS persisted collections, then refuse.
        let seeded: Vec<Collection> = (0..MAX_COLLECTIONS)
            .map(|index| Collection {
                id: format!("seed-{index}"),
                name: format!("Seed {index}"),
                members: Vec::new(),
                created_at: None,
            })
            .collect();
        save_to(&path, &seeded).expect("seed at limit");
        let error = create_in(&path, "One Too Many").expect_err("collection limit");
        assert!(
            matches!(&error, ServiceError::Message(text) if text.contains("at most")),
            "{error:?}"
        );
        assert_eq!(list_from(&path).len(), MAX_COLLECTIONS);

        // Member limit: 1000 pure adds pass, the 1001st is rejected.
        let mut collection = Collection {
            id: "big".to_string(),
            name: "Big".to_string(),
            members: Vec::new(),
            created_at: None,
        };
        for index in 0..MAX_MEMBERS_PER_COLLECTION {
            collection
                .add_member(&media(&format!("m{index}"), "Title"))
                .expect("add within limit");
        }
        let error = collection
            .add_member(&media("overflow", "Title"))
            .expect_err("member limit");
        assert!(
            matches!(&error, ServiceError::Message(text) if text.contains("at most")),
            "{error:?}"
        );
        assert_eq!(collection.members.len(), MAX_MEMBERS_PER_COLLECTION);
    }

    #[test]
    fn list_from_quarantines_garbage_once_and_returns_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-collections.json");
        let garbage: &[u8] = b"\xff\xfe\x00 not json {";
        fs::write(&path, garbage).expect("write garbage file");

        assert_eq!(list_from(&path), [] as [Collection; 0]);
        assert!(!path.exists(), "corrupt original must be moved aside");
        let backups = corrupt_backups(dir.path(), "vistora-collections.json");
        assert_eq!(backups.len(), 1, "exactly one quarantine backup");
        assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);

        // Second load sees a missing file: no further quarantine.
        assert_eq!(list_from(&path), [] as [Collection; 0]);
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-collections.json").len(),
            1
        );
    }

    #[test]
    fn list_from_quarantines_non_array_json_and_ignores_missing_file() {
        for text in ["{}", "\"nope\"", "42"] {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("vistora-collections.json");
            fs::write(&path, text).expect("write non-array file");
            assert!(list_from(&path).is_empty(), "input: {text}");
            assert!(!path.exists(), "non-array original quarantined: {text}");
            assert_eq!(
                corrupt_backups(dir.path(), "vistora-collections.json").len(),
                1,
                "input: {text}"
            );
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-collections.json");
        assert_eq!(list_from(&path), [] as [Collection; 0]);
        assert_eq!(
            fs::read_dir(dir.path()).expect("read dir").count(),
            0,
            "missing-file load must not create files"
        );
    }

    #[test]
    fn legacy_json_loads_structured_kind_from_kind_label() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-collections.json");
        let text = r#"[
            {"id":"c1","name":"List","created_at":null,"members":[
                {"id":"s1","title":"Series One","kind_label":"series","year":2020,"play_target":null},
                {"id":"p1","title":"Podcast One","kind_label":"podcast","year":null,"play_target":null},
                {"id":"e1","title":"Empty Label","kind_label":"","year":null,"play_target":null}
            ]}
        ]"#;
        fs::write(&path, text).expect("write collections file");

        let loaded = list_from(&path);
        assert_eq!(loaded.len(), 1);
        let members = &loaded[0].members;
        assert_eq!(members.len(), 3);
        // Structured kind derives from the legacy label; unknown/empty
        // labels fall back to Generic and the label stays verbatim.
        assert_eq!(members[0].kind, MediaKind::Series, "series label kind");
        assert_eq!(members[0].kind_label, "series");
        assert_eq!(
            members[1].kind,
            MediaKind::Generic,
            "unknown label kind: {:?}",
            members[1].kind_label
        );
        assert_eq!(members[1].kind_label, "podcast");
        assert_eq!(
            members[2].kind,
            MediaKind::Generic,
            "empty label kind: {:?}",
            members[2].kind_label
        );
        assert_eq!(members[2].kind_label, "");

        // The structured kind is in-memory only: persisted JSON carries
        // just the verbatim kind_label, never a "kind" key.
        // Byte-for-byte: every loaded spelling is re-emitted
        // unchanged on save, including "podcast".
        for (member, expected_spelling) in members.iter().zip(["series", "podcast", ""]) {
            let json = member_to_json(member);
            let object = json.as_object().expect("member object");
            assert!(
                !object.contains_key("kind"),
                "member {} must not persist kind: {object:?}",
                member.id
            );
            assert_eq!(
                object.get("kind_label"),
                Some(&Value::String(expected_spelling.to_string())),
                "member {} label verbatim",
                member.id
            );
            assert_eq!(
                member_from_json(&json).expect("round-trip parses").kind,
                member.kind,
                "member {} kind round-trips",
                member.id
            );
        }
    }

    #[test]
    fn producer_and_watchlist_conversion_keep_structured_kind_without_regenerating_label() {
        // Episode refs carry the legacy "series" label; the structured
        // kind must survive verbatim in both directions instead of being
        // regenerated from (or collapsed via) the label.
        let episode = MediaRef {
            id: "ep1".to_string(),
            title: "Episode One".to_string(),
            kind: MediaKind::Episode,
            ..MediaRef::default()
        };
        let member = CollectionMember::from(&episode);
        assert_eq!(member.kind, MediaKind::Episode);
        assert_eq!(member.kind_label, "series");

        let item = WatchlistItem::from(&member);
        assert_eq!(
            item.kind,
            MediaKind::Episode,
            "watchlist kind must not collapse to Series via the label"
        );
        assert_eq!(item.kind_label, "series");
    }

    #[test]
    fn member_ids_only_from_json_fallback_kind_is_generic() {
        let value = serde_json::json!({
            "id": "c1",
            "name": "List",
            "member_ids": ["a", "b"]
        });
        let loaded = from_json(&value).expect("member_ids-only collection loads");
        assert_eq!(loaded.members.len(), 2);
        for member in &loaded.members {
            assert_eq!(
                member.kind,
                MediaKind::Generic,
                "member {} fallback kind",
                member.id
            );
            assert_eq!(member.kind_label, "", "member {} fallback label", member.id);
        }
    }

    #[test]
    fn list_from_valid_array_sanitizes_bad_entries_without_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-collections.json");
        // Good collection with duplicate/blank members + a nameless entry
        // + a duplicate collection id: bad rows are skipped/sanitized,
        // the file itself stays (partially valid, like the watchlist).
        let text = r#"[
            {"id":"c1","name":"  Keep   Me ","created_at":42,"members":[
                {"id":"a","title":"Alpha","kind_label":"movie","year":2001,"play_target":"Alpha"},
                {"id":"a","title":"Duplicate","kind_label":"movie","year":2002,"play_target":null},
                {"id":"  ","title":"Blank","kind_label":"movie","year":null,"play_target":null},
                {"title":"No id"}
            ]},
            {"id":"c2","created_at":null,"members":[]},
            {"id":"c1","name":"Duplicate Id","created_at":null,"members":[]}
        ]"#;
        fs::write(&path, text).expect("write collections file");

        let loaded = list_from(&path);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Keep Me");
        assert_eq!(loaded[0].created_at, Some(42));
        assert_eq!(ids(&loaded[0]), ["a"]);
        assert_eq!(loaded[0].members[0].title, "Alpha");
        assert!(path.exists(), "partially valid file stays in place");
        assert_eq!(
            corrupt_backups(dir.path(), "vistora-collections.json").len(),
            0
        );
    }

    #[test]
    fn per_profile_files_are_isolated_and_delete_never_touches_the_other_profile() {
        let dir = tempfile::tempdir().expect("tempdir");
        let alice = dir
            .path()
            .join("profiles")
            .join("alice")
            .join("vistora-collections.json");
        let bob = dir
            .path()
            .join("profiles")
            .join("bob")
            .join("vistora-collections.json");

        let alice_collection = create_in(&alice, "Alice List").expect("create alice");
        add_member_in(&alice, &alice_collection.id, &media("a", "Alpha")).expect("alice add");
        let bob_collection = create_in(&bob, "Alice List").expect("create bob");
        add_member_in(&bob, &bob_collection.id, &media("b", "Beta")).expect("bob add");

        delete_in(&alice, &alice_collection.id).expect("delete alice collection");
        assert!(list_from(&alice).is_empty(), "alice collection deleted");
        let bob_loaded = list_from(&bob);
        assert_eq!(bob_loaded.len(), 1, "bob's collections untouched");
        assert_eq!(ids(&bob_loaded[0]), ["b"]);

        // Deleting by bob's id through alice's file is a miss, not a leak.
        assert!(delete_in(&alice, &bob_collection.id).is_err());
        assert_eq!(list_from(&bob).len(), 1);
    }

    #[test]
    fn collections_path_for_profile_keeps_default_canonical_and_nests_named() {
        // Hold the state-home lock so a concurrent temp-state test
        // cannot flip `$XDG_STATE_HOME` between the calls below.
        let _state_lock = STATE_HOME_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(
            collections_path_for_profile(None),
            crate::history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("vistora-collections.json")
        );
        assert_eq!(
            collections_path_for_profile(Some("../x")),
            collections_path_for_profile(None)
        );
        assert_eq!(
            collections_path_for_profile(Some("")),
            collections_path_for_profile(None)
        );
        assert_eq!(
            collections_path_for_profile(Some("alice")),
            crate::history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("profiles")
                .join("alice")
                .join("vistora-collections.json")
        );
    }

    #[test]
    fn ctx_create_list_delete_round_trips_named_profile_under_temp_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        assert_eq!(
            ctx.path(COLLECTIONS_FILE),
            dir.path()
                .join("playr")
                .join("profiles")
                .join("alice")
                .join(COLLECTIONS_FILE)
        );

        let created = create(&ctx, "Trip").expect("create ctx");
        let loaded = list(&ctx);
        assert_eq!(loaded, vec![created.clone()], "one collection: {loaded:?}");
        assert_eq!(loaded[0].name, "Trip");

        delete(&ctx, &created.id).expect("delete ctx");
        assert_eq!(list(&ctx), [] as [Collection; 0]);
    }

    #[cfg(unix)]
    #[test]
    fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let profiles = dir.path().join("profiles");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("plant symlink");
        let path = profiles.join("alice").join("vistora-collections.json");

        let result = save_to(&path, &[]);
        assert!(result.is_err(), "symlinked profile dir must be rejected");
        assert!(
            matches!(result, Err(ServiceError::Containment(_))),
            "symlinked profile dir must fail with Containment: {result:?}"
        );
        assert!(
            !outside.path().join("vistora-collections.json").exists(),
            "no write may escape through the symlink"
        );
    }
}
