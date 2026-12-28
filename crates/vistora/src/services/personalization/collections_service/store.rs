use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;

use super::super::super::MediaRef;
use super::super::super::error::{Result, ServiceError};
#[cfg(test)]
use super::super::super::profile_scoped_path;
use super::super::super::{
    ProfileContext, guarded_profile_path, load_json_from, now_unix_secs, save_json_array_to,
};
use super::json::{decode_loaded, to_json};
use super::model::{
    COLLECTIONS_FILE, Collection, MAX_COLLECTIONS, MoveDirection, generated_collection_id,
    sanitize_collection_name,
};

#[must_use]
#[cfg(test)]
pub(crate) fn collections_path_for_profile(
    state_home: Option<&Path>,
    profile: Option<&str>,
) -> PathBuf {
    profile_scoped_path(state_home, COLLECTIONS_FILE, profile)
}

#[must_use]
pub(crate) fn list(ctx: &ProfileContext) -> Vec<Collection> {
    let Ok(path) = guarded_profile_path(ctx, COLLECTIONS_FILE) else {
        return Vec::new();
    };
    list_from(&path)
}

pub(super) fn list_from(path: &Path) -> Vec<Collection> {
    load_json_from(path, decode_loaded).unwrap_or_default()
}

pub(super) fn save_to(path: &Path, collections: &[Collection]) -> Result<()> {
    save_json_array_to(path, collections.iter().map(to_json))
}

pub(super) fn with_mutation_path<T>(
    ctx: &ProfileContext,
    f: impl FnOnce(&Path) -> Result<T>,
) -> Result<T> {
    let path = guarded_profile_path(ctx, COLLECTIONS_FILE)?;
    f(&path)
}

pub(super) fn create_pure(collections: &[Collection], name: &str) -> Result<Collection> {
    let name = sanitize_collection_name(name)?;
    if collections.len() >= MAX_COLLECTIONS {
        return Err(ServiceError::Validation(format!(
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

pub(super) fn find_mut<'a>(
    collections: &'a mut [Collection],
    id: &str,
) -> Result<&'a mut Collection> {
    collections
        .iter_mut()
        .find(|collection| collection.id == id)
        .ok_or_else(|| ServiceError::NotFound("Collection not found".to_string()))
}

pub(super) fn create_in(path: &Path, name: &str) -> Result<Collection> {
    let mut collections = list_from(path);
    let created = create_pure(&collections, name)?;
    collections.push(created.clone());
    save_to(path, &collections)?;
    Ok(created)
}

pub(super) fn create_with_member_in(
    path: &Path,
    name: &str,
    media: &MediaRef,
) -> Result<Collection> {
    let mut collections = list_from(path);
    let mut created = create_pure(&collections, name)?;
    created.add_member(media)?;
    collections.push(created.clone());
    save_to(path, &collections)?;
    Ok(created)
}

pub(super) fn rename_in(path: &Path, id: &str, name: &str) -> Result<Collection> {
    let name = sanitize_collection_name(name)?;
    let mut collections = list_from(path);
    let collection = find_mut(&mut collections, id)?;
    collection.name = name;
    let renamed = collection.clone();
    save_to(path, &collections)?;
    Ok(renamed)
}

pub(super) fn delete_in(path: &Path, id: &str) -> Result<()> {
    let mut collections = list_from(path);
    let Some(index) = collections
        .iter()
        .position(|collection| collection.id == id)
    else {
        return Err(ServiceError::NotFound("Collection not found".to_string()));
    };
    collections.remove(index);
    save_to(path, &collections)
}

#[cfg(test)]
pub(super) fn add_member_in(path: &Path, id: &str, media: &MediaRef) -> Result<Collection> {
    let mut collections = list_from(path);
    let updated = {
        let collection = find_mut(&mut collections, id)?;
        collection.add_member(media)?;
        collection.clone()
    };
    save_to(path, &collections)?;
    Ok(updated)
}

pub(super) fn remove_member_in(path: &Path, id: &str, member_id: &str) -> Result<Collection> {
    let mut collections = list_from(path);
    let updated = {
        let collection = find_mut(&mut collections, id)?;
        if !collection.remove_member(member_id) {
            return Err(ServiceError::NotFound(
                "That title is not in this collection".to_string(),
            ));
        }
        collection.clone()
    };
    save_to(path, &collections)?;
    Ok(updated)
}

pub(super) fn move_member_in(
    path: &Path,
    id: &str,
    member_id: &str,
    direction: MoveDirection,
) -> Result<Collection> {
    let mut collections = list_from(path);
    let updated = {
        let collection = find_mut(&mut collections, id)?;
        if collection.member_index(member_id).is_none() {
            return Err(ServiceError::NotFound(
                "That title is not in this collection".to_string(),
            ));
        }
        collection.move_member(member_id, direction);
        collection.clone()
    };
    save_to(path, &collections)?;
    Ok(updated)
}

pub(super) fn toggle_member_in(path: &Path, id: &str, media: &MediaRef) -> Result<Collection> {
    let mut collections = list_from(path);
    let updated = {
        let collection = find_mut(&mut collections, id)?;
        collection.toggle_member(media)?;
        collection.clone()
    };
    save_to(path, &collections)?;
    Ok(updated)
}
