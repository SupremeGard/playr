use std::path::{Path, PathBuf};

use super::super::super::error::Result;
use super::super::super::settings_service;
use super::model::{Avatar, Profile, ProfileList};
use super::pin::PinVerify;

mod metadata;
mod pin_store;

pub(crate) use metadata::{
    create_in, delete_in, list_in, load_in, profiles_root_for, rename_in, set_avatar_in,
    set_default_in,
};
#[cfg(test)]
pub(crate) use metadata::{
    metadata_from_json, metadata_path_in, metadata_to_json, sanitize_display_name,
};
pub(crate) use pin_store::{change_pin_in, remove_pin_in, set_pin_in, verify_pin_in};

fn canonical_and_root(state_home: Option<&Path>) -> (PathBuf, PathBuf) {
    let canonical = settings_service::canonical_settings_path(state_home);
    let root = profiles_root_for(&canonical);
    (canonical, root)
}

pub(crate) fn list(state_home: Option<&Path>) -> ProfileList {
    let (canonical, root) = canonical_and_root(state_home);
    list_in(&canonical, &root)
}

pub(crate) fn load(state_home: Option<&Path>, slug: &str) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    load_in(&canonical, &root, slug)
}

/// Create a named profile under `state_home`.
///
/// # Errors
/// Invalid/duplicate slug or a path-containment failure.
pub fn create(
    state_home: Option<&Path>,
    slug: &str,
    display_name: &str,
    avatar: Avatar,
) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    create_in(&canonical, &root, slug, display_name, avatar)
}

pub(crate) fn rename_display(
    state_home: Option<&Path>,
    slug: &str,
    display_name: &str,
) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    rename_in(&canonical, &root, slug, display_name)
}

pub(crate) fn delete(state_home: Option<&Path>, slug: &str) -> Result<()> {
    let (_, root) = canonical_and_root(state_home);
    delete_in(&root, slug)
}

pub(crate) fn set_avatar(state_home: Option<&Path>, slug: &str, avatar: Avatar) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    set_avatar_in(&canonical, &root, slug, avatar)
}

pub(crate) fn verify_pin(state_home: Option<&Path>, slug: &str, pin: &str) -> Result<PinVerify> {
    let (canonical, root) = canonical_and_root(state_home);
    verify_pin_in(&canonical, &root, slug, pin)
}

/// Set (or reset a corrupt) PIN for a profile under `state_home`.
/// The PIN is hashed with Argon2id before anything reaches disk.
///
/// # Errors
/// Invalid/missing slug (named), an already-protected profile, a PIN
/// policy violation, or a write failure.
pub fn set_pin(state_home: Option<&Path>, slug: &str, pin: &str) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    set_pin_in(&canonical, &root, slug, pin)
}

pub(crate) fn change_pin(
    state_home: Option<&Path>,
    slug: &str,
    current_pin: &str,
    new_pin: &str,
) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    change_pin_in(&canonical, &root, slug, current_pin, new_pin)
}

pub(crate) fn remove_pin(
    state_home: Option<&Path>,
    slug: &str,
    current_pin: &str,
) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    remove_pin_in(&canonical, &root, slug, current_pin)
}

/// Persist `slug` as the canonical settings `profile` field under
/// `state_home` (the boot-time selection). Called on an explicit
/// switch only; existing settings values are preserved. No env
/// write: boot re-resolves via `load_for_boot` (env > canonical),
/// and this process's `ProfileContext` is boot-resolved — a switch
/// restarts anyway.
///
/// # Errors
/// Invalid slug, missing named profile, or a write failure.
pub fn set_default(state_home: Option<&Path>, slug: &str) -> Result<()> {
    let (canonical, root) = canonical_and_root(state_home);
    set_default_in(&canonical, &root, slug)
}

#[cfg(test)]
mod tests;
