use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::super::super::error::{Result, ServiceError};
use super::super::super::settings_service;
use super::model::{
    Avatar, DEFAULT_PROFILE_SLUG, MAX_DISPLAY_NAME_CHARS, Metadata, PROFILE_METADATA_FILE,
    PROFILES_DIR, Profile, ProfileList,
};
use super::pin::{
    PIN_INCORRECT_MESSAGE, PinCredential, PinVerify, hash_pin, pin_phc_is_valid, verify_pin_phc,
};
use crate::history;

/// The state directory holding settings/profile metadata: the canonical
/// settings file's parent (or the current directory when it has none).
fn settings_dir(canonical_settings: &Path) -> PathBuf {
    canonical_settings.parent().map_or_else(
        || PathBuf::from("."),
        |parent| {
            if parent.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                parent.to_path_buf()
            }
        },
    )
}

/// `profiles/` beside `canonical_settings`.
#[must_use]
pub(crate) fn profiles_root_for(canonical_settings: &Path) -> PathBuf {
    settings_dir(canonical_settings).join(PROFILES_DIR)
}

/// Validate a service slug argument: `Ok("")` for the default profile,
/// `Ok(slug)` for a valid slug, `Err(..)` for an explicit invalid value.
///
/// # Errors
/// `ServiceError::Validation` for an explicit invalid slug.
fn resolve_slug(slug: &str) -> Result<String> {
    history::resolve_profile_strict(Some(slug))
        .map(Option::unwrap_or_default)
        .map_err(|bad| ServiceError::Validation(format!("invalid profile slug {bad:?}")))
}

/// Metadata path for `slug`: beside the canonical settings for the default
/// profile, `profiles/<slug>/profile.json` for a named one. Pure path
/// arithmetic; rejects invalid slugs (never a traversal).
pub(crate) fn metadata_path_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
) -> Result<PathBuf> {
    let slug = resolve_slug(slug)?;
    if slug.is_empty() {
        Ok(settings_dir(canonical_settings).join(PROFILE_METADATA_FILE))
    } else {
        Ok(profiles_root.join(slug).join(PROFILE_METADATA_FILE))
    }
}

/// Sanitize a display name: trim, fold control characters/whitespace runs to
/// single spaces, then cap at `MAX_DISPLAY_NAME_CHARS` characters. An empty
/// result means "no display name".
#[must_use]
pub(crate) fn sanitize_display_name(raw: &str) -> String {
    let folded: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed = folded.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed
        .chars()
        .take(MAX_DISPLAY_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// Metadata from a JSON value; never panics, unknown/missing fields default.
#[must_use]
pub(super) fn metadata_from_json(value: &Value) -> Metadata {
    let Some(object) = value.as_object() else {
        return Metadata::default();
    };
    Metadata {
        display_name: sanitize_display_name(
            object
                .get("display_name")
                .and_then(Value::as_str)
                .unwrap_or(""),
        ),
        avatar: Avatar::parse(object.get("avatar").and_then(Value::as_str).unwrap_or("")),
        created_at: object.get("created_at").and_then(Value::as_u64),
        // Issue #58: absent/`null` = unprotected (legacy); a valid
        // Argon2id PHC string = protected; anything else present is a
        // corrupt credential block that fails closed (kept verbatim).
        pin: match object.get("pin_phc") {
            None | Some(Value::Null) => PinCredential::None,
            Some(Value::String(phc)) if pin_phc_is_valid(phc) => PinCredential::Valid(phc.clone()),
            Some(other) => PinCredential::Corrupt(other.clone()),
        },
    }
}

/// Metadata as its persisted JSON object. The `pin_phc` key is omitted
/// entirely for unprotected profiles (legacy files stay byte-identical
/// in shape); a corrupt block is re-emitted verbatim so a rewrite can
/// never silently strip it (issue #58 fail-closed rule).
#[must_use]
pub(super) fn metadata_to_json(metadata: &Metadata) -> Value {
    let mut object = serde_json::Map::new();
    object.insert(
        "display_name".to_string(),
        Value::String(metadata.display_name.clone()),
    );
    object.insert(
        "avatar".to_string(),
        Value::String(metadata.avatar.id().to_string()),
    );
    object.insert(
        "created_at".to_string(),
        metadata.created_at.map_or(Value::Null, Value::from),
    );
    match &metadata.pin {
        PinCredential::None => {}
        PinCredential::Valid(phc) => {
            object.insert("pin_phc".to_string(), Value::String(phc.clone()));
        }
        PinCredential::Corrupt(raw) => {
            object.insert("pin_phc".to_string(), raw.clone());
        }
    }
    Value::Object(object)
}

#[must_use]
fn now_unix_secs() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_secs())
}

/// Read metadata for `slug`, quarantining a corrupt file (missing is a
/// metadata-less profile, not an error). Named profiles are containment
/// checked before the read.
pub(super) fn load_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    }
    let path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let metadata = read_metadata(&path);
    Ok(metadata.profile_for(&slug))
}

/// Read and sanitize metadata at `path`; corrupt content is quarantined so
/// the next save cannot destroy the only copy.
fn read_metadata(path: &Path) -> Metadata {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() => metadata_from_json(&value),
            Ok(_) | Err(_) => {
                history::quarantine_corrupt(path);
                Metadata::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            history::quarantine_corrupt(path);
            Metadata::default()
        }
        Err(_) => Metadata::default(),
    }
}

/// Atomically write metadata at `path` (parent created when needed).
fn write_metadata(path: &Path, metadata: &Metadata) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(&metadata_to_json(metadata))?;
    crate::util::atomic_write_unique(
        path,
        format!("{text}\n").as_bytes(),
        crate::util::FileMode::OwnerOnly,
    )?;
    Ok(())
}

/// Enumerate the profiles root for tests/seams (pure paths, no environment).
pub(super) fn list_in(canonical_settings: &Path, profiles_root: &Path) -> ProfileList {
    let mut list = ProfileList::default();
    list.profiles.push(
        load_in(canonical_settings, profiles_root, DEFAULT_PROFILE_SLUG)
            .unwrap_or_else(|_| Profile::new(DEFAULT_PROFILE_SLUG)),
    );

    // A symlinked root must not be walked (its entries are not our state).
    let root_ok = fs::symlink_metadata(profiles_root)
        .is_ok_and(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink());
    if !root_ok {
        if profiles_root.exists() {
            list.ignored_entries += 1;
        }
        return list;
    }

    let Ok(entries) = fs::read_dir(profiles_root) else {
        list.ignored_entries += 1;
        return list;
    };
    let mut named: Vec<Profile> = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            list.ignored_entries += 1;
            continue;
        };
        let name = entry.file_name();
        let Some(slug) = name.to_str() else {
            list.ignored_entries += 1;
            continue;
        };
        if !file_type.is_dir() || !history::valid_profile_slug(slug) {
            list.ignored_entries += 1;
            continue;
        }
        match load_in(canonical_settings, profiles_root, slug) {
            Ok(profile) => named.push(profile),
            Err(_) => list.ignored_entries += 1,
        }
    }
    named.sort_by(|left, right| left.slug.cmp(&right.slug));
    list.profiles.extend(named);
    list
}

/// Create a named profile's directory and metadata; history/watchlist
/// files are created lazily by their own services (never here).
pub(super) fn create_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    display_name: &str,
    avatar: Avatar,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    if slug.is_empty() {
        return Err(ServiceError::Validation(
            "the default profile always exists and cannot be created".to_string(),
        ));
    }
    let profile_dir =
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    if profile_dir.exists() || metadata_path.exists() {
        return Err(ServiceError::Validation(format!(
            "profile {slug:?} already exists"
        )));
    }
    history::ensure_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    let metadata = Metadata {
        display_name: sanitize_display_name(display_name),
        avatar,
        created_at: now_unix_secs(),
        pin: PinCredential::None,
    };
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Rename a profile's display name (the slug stays immutable). Works for
/// the default profile too; never creates a named profile directory.
pub(super) fn rename_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    display_name: &str,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        let profile_dir =
            history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
        if !profile_dir.is_dir() {
            return Err(ServiceError::NotFound(format!(
                "profile {slug:?} does not exist"
            )));
        }
    }
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    metadata.display_name = sanitize_display_name(display_name);
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Persist an avatar choice for `slug`, preserving display name/creation time.
pub(super) fn set_avatar_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    avatar: Avatar,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        let profile_dir =
            history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
        if !profile_dir.is_dir() {
            return Err(ServiceError::NotFound(format!(
                "profile {slug:?} does not exist"
            )));
        }
    }
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    metadata.avatar = avatar;
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Containment + existence gate shared by the PIN mutators: a named
/// profile must be a real contained directory; the default profile
/// always exists (its metadata lives beside the canonical settings).
fn ensure_pin_target(profiles_root: &Path, slug: &str) -> Result<()> {
    if slug.is_empty() {
        return Ok(());
    }
    let profile_dir =
        history::check_profile_dir(profiles_root, slug).map_err(ServiceError::Containment)?;
    if !profile_dir.is_dir() {
        return Err(ServiceError::NotFound(format!(
            "profile {slug:?} does not exist"
        )));
    }
    Ok(())
}

/// Verify `pin` against the stored credential for `slug` (issue #58).
/// Runs the KDF on the caller's thread — the Vistora shell runs this on
/// its background executor. Never logs the PIN, hash, or salt.
pub(super) fn verify_pin_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    pin: &str,
) -> Result<PinVerify> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    }
    let path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let metadata = read_metadata(&path);
    Ok(match &metadata.pin {
        PinCredential::None => PinVerify::Unprotected,
        PinCredential::Corrupt(_) => PinVerify::Corrupt,
        PinCredential::Valid(phc) => {
            if verify_pin_phc(pin, phc) {
                PinVerify::Correct
            } else {
                PinVerify::Incorrect
            }
        }
    })
}

/// Set a PIN on an unprotected profile, or reset a corrupt credential
/// block (issue #58). Refuses on an already-protected profile — changing
/// it requires the current PIN ([`change_pin_in`]). Only the Argon2id
/// PHC output is stored, via the 0600 atomic metadata write.
pub(super) fn set_pin_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    pin: &str,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    ensure_pin_target(profiles_root, &slug)?;
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    if matches!(metadata.pin, PinCredential::Valid(_)) {
        return Err(ServiceError::Validation(
            "profile already has a PIN; enter the current PIN to change it".to_string(),
        ));
    }
    metadata.pin = PinCredential::Valid(hash_pin(pin)?);
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Change a protected profile's PIN, requiring the current PIN. Any
/// failure other than a new-PIN policy violation collapses to the
/// generic [`PIN_INCORRECT_MESSAGE`] (wrong current PIN, unprotected or
/// corrupt credential alike).
fn change_pin_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    current_pin: &str,
    new_pin: &str,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    ensure_pin_target(profiles_root, &slug)?;
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    let stored = match &metadata.pin {
        PinCredential::Valid(phc) => phc.clone(),
        PinCredential::None | PinCredential::Corrupt(_) => {
            return Err(ServiceError::IncorrectPin(
                PIN_INCORRECT_MESSAGE.to_string(),
            ));
        }
    };
    if !verify_pin_phc(current_pin, &stored) {
        return Err(ServiceError::IncorrectPin(
            PIN_INCORRECT_MESSAGE.to_string(),
        ));
    }
    metadata.pin = PinCredential::Valid(hash_pin(new_pin)?);
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Remove a profile's PIN, requiring the current PIN (issue #58). The
/// `pin_phc` key disappears from the metadata file entirely.
fn remove_pin_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
    current_pin: &str,
) -> Result<Profile> {
    let slug = resolve_slug(slug)?;
    ensure_pin_target(profiles_root, &slug)?;
    let metadata_path = metadata_path_in(canonical_settings, profiles_root, &slug)?;
    let mut metadata = read_metadata(&metadata_path);
    let stored = match &metadata.pin {
        PinCredential::Valid(phc) => phc.clone(),
        PinCredential::None | PinCredential::Corrupt(_) => {
            return Err(ServiceError::IncorrectPin(
                PIN_INCORRECT_MESSAGE.to_string(),
            ));
        }
    };
    if !verify_pin_phc(current_pin, &stored) {
        return Err(ServiceError::IncorrectPin(
            PIN_INCORRECT_MESSAGE.to_string(),
        ));
    }
    metadata.pin = PinCredential::None;
    write_metadata(&metadata_path, &metadata)?;
    Ok(metadata.profile_for(&slug))
}

/// Delete exactly one named profile's directory, after canonical
/// containment. The default profile is refused: its files are the
/// canonical pre-profile install's history/settings and are never touched.
pub(super) fn delete_in(canonical_settings: &Path, profiles_root: &Path, slug: &str) -> Result<()> {
    let slug = resolve_slug(slug)?;
    if slug.is_empty() {
        return Err(ServiceError::Validation(
            "refusing to delete the default profile: its files are the canonical install"
                .to_string(),
        ));
    }
    let _ = canonical_settings;
    let profile_dir =
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
    if !profile_dir.is_dir() {
        return Err(ServiceError::NotFound(format!(
            "profile {slug:?} does not exist"
        )));
    }
    let canonical_root = fs::canonicalize(profiles_root).map_err(|error| {
        ServiceError::io_with_context(
            format!("cannot resolve {}: {error}", profiles_root.display()),
            &error,
        )
    })?;
    let canonical_dir = fs::canonicalize(&profile_dir).map_err(|error| {
        ServiceError::io_with_context(
            format!("cannot resolve {}: {error}", profile_dir.display()),
            &error,
        )
    })?;
    if canonical_dir.parent() != Some(canonical_root.as_path()) {
        return Err(ServiceError::Containment(format!(
            "refusing to delete {}: not a direct child of {}",
            profile_dir.display(),
            profiles_root.display()
        )));
    }
    fs::remove_dir_all(&canonical_dir).map_err(|error| {
        ServiceError::io_with_context(
            format!("cannot delete {}: {error}", canonical_dir.display()),
            &error,
        )
    })
}

/// Persist `slug` as the boot-time profile in the canonical settings file,
/// preserving every other key. Refuses a named profile that does not exist
/// and invalid slugs; removes the key's value for the default profile.
pub(super) fn set_default_in(
    canonical_settings: &Path,
    profiles_root: &Path,
    slug: &str,
) -> Result<()> {
    let slug = resolve_slug(slug)?;
    if !slug.is_empty() {
        let profile_dir =
            history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
        if !profile_dir.is_dir() {
            return Err(ServiceError::NotFound(format!(
                "profile {slug:?} does not exist"
            )));
        }
    }
    let mut object = read_settings_object(canonical_settings)?;
    object.insert("profile".to_string(), Value::String(slug));
    if let Some(parent) = canonical_settings.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(object))?;
    crate::util::atomic_write_unique(
        canonical_settings,
        format!("{text}\n").as_bytes(),
        crate::util::FileMode::OwnerOnly,
    )?;
    Ok(())
}

/// The canonical settings object (preserved for [`set_default_in`]); a
/// corrupt file is quarantined first, a missing one starts empty.
fn read_settings_object(canonical_settings: &Path) -> Result<serde_json::Map<String, Value>> {
    match fs::read_to_string(canonical_settings) {
        Ok(text) => {
            if let Ok(Value::Object(object)) = serde_json::from_str::<Value>(&text) {
                Ok(object)
            } else {
                history::quarantine_corrupt(canonical_settings);
                Ok(serde_json::Map::new())
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Map::new()),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            history::quarantine_corrupt(canonical_settings);
            Ok(serde_json::Map::new())
        }
        Err(error) => Err(ServiceError::io_with_context(
            format!("cannot read {}: {error}", canonical_settings.display()),
            &error,
        )),
    }
}

/// The `(canonical_settings, profiles_root)` pair under the carried
/// state home `state_home` (issue #85) every wrapper below resolves
/// its paths from — boot-captured, never a per-call env read. The
/// target slug is a separate argument: profile operations routinely
/// act on a profile other than the boot-selected one.
fn canonical_and_root(state_home: Option<&Path>) -> (PathBuf, PathBuf) {
    let canonical = settings_service::canonical_settings_path(state_home);
    let root = profiles_root_for(&canonical);
    (canonical, root)
}

/// List profiles under the carried state home `state_home`.
#[must_use]
pub(crate) fn list(state_home: Option<&Path>) -> ProfileList {
    let (canonical, root) = canonical_and_root(state_home);
    list_in(&canonical, &root)
}

/// Load one profile's metadata under `state_home`.
///
/// # Errors
/// An invalid slug or a symlinked `profiles/<slug>`.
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

/// Rename a profile's display name under `state_home`.
///
/// # Errors
/// Invalid slug, missing named profile, or a path-containment failure.
pub(crate) fn rename_display(
    state_home: Option<&Path>,
    slug: &str,
    display_name: &str,
) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    rename_in(&canonical, &root, slug, display_name)
}

/// Delete one named profile's directory under `state_home`.
///
/// # Errors
/// The default profile, an invalid/missing slug, or a containment failure.
pub(crate) fn delete(state_home: Option<&Path>, slug: &str) -> Result<()> {
    let (canonical, root) = canonical_and_root(state_home);
    delete_in(&canonical, &root, slug)
}

/// Persist an avatar choice for one profile under `state_home`.
///
/// # Errors
/// Invalid/missing slug (named) or a containment failure.
pub(crate) fn set_avatar(state_home: Option<&Path>, slug: &str, avatar: Avatar) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    set_avatar_in(&canonical, &root, slug, avatar)
}

/// Verify `pin` for a profile under `state_home` (issue #58).
///
/// # Errors
/// An invalid slug or a containment failure. A wrong PIN is
/// [`PinVerify::Incorrect`], never an `Err` carrying credential material.
pub(crate) fn verify_pin(state_home: Option<&Path>, slug: &str, pin: &str) -> Result<PinVerify> {
    let (canonical, root) = canonical_and_root(state_home);
    verify_pin_in(&canonical, &root, slug, pin)
}

/// Set (or reset a corrupt) PIN for a profile under `state_home`
/// (issue #58). The PIN is hashed with Argon2id before anything
/// reaches disk.
///
/// # Errors
/// Invalid/missing slug (named), an already-protected profile, a PIN
/// policy violation, or a write failure.
pub fn set_pin(state_home: Option<&Path>, slug: &str, pin: &str) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    set_pin_in(&canonical, &root, slug, pin)
}

/// Change a profile's PIN under `state_home`, requiring the current one (issue #58).
///
/// # Errors
/// Invalid/missing slug (named), `ServiceError::IncorrectPin` (whose
/// Display is always [`PIN_INCORRECT_MESSAGE`]) for a wrong current PIN,
/// a new-PIN policy violation, or a write failure.
pub(crate) fn change_pin(
    state_home: Option<&Path>,
    slug: &str,
    current_pin: &str,
    new_pin: &str,
) -> Result<Profile> {
    let (canonical, root) = canonical_and_root(state_home);
    change_pin_in(&canonical, &root, slug, current_pin, new_pin)
}

/// Remove a profile's PIN under `state_home`, requiring the current one (issue #58).
///
/// # Errors
/// Invalid/missing slug (named), `ServiceError::IncorrectPin` (whose
/// Display is always [`PIN_INCORRECT_MESSAGE`]) for a wrong current PIN,
/// or a write failure.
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
/// restarts anyway (issue #85 S9).
///
/// # Errors
/// Invalid slug, missing named profile, or a write failure.
pub fn set_default(state_home: Option<&Path>, slug: &str) -> Result<()> {
    let (canonical, root) = canonical_and_root(state_home);
    set_default_in(&canonical, &root, slug)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::super::model::{Avatar, Metadata};
    use super::super::pin::PinStatus;
    use super::*;

    fn layout() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let canonical = dir.path().join("vistora-settings.json");
        let profiles = dir.path().join(PROFILES_DIR);
        (dir, canonical, profiles)
    }

    fn backup_names(dir: &Path) -> Vec<String> {
        fs::read_dir(dir)
            .expect("read dir")
            .filter_map(std::result::Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(&format!("{PROFILE_METADATA_FILE}.corrupt-")))
            .collect()
    }

    #[test]
    fn list_ignores_non_dirs_and_invalid_slug_entries() {
        let (_dir, canonical, profiles) = layout();
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        fs::write(profiles.join("notes.txt"), "not a profile").expect("write file");
        fs::create_dir_all(profiles.join("Bad Slug")).expect("mkdir invalid");
        fs::create_dir_all(profiles.join("valid-one")).expect("mkdir valid");
        fs::create_dir_all(profiles.join(".hidden")).expect("mkdir hidden");

        let list = list_in(&canonical, &profiles);
        let slugs: Vec<&str> = list
            .profiles
            .iter()
            .map(|profile| profile.slug.as_str())
            .collect();
        assert_eq!(slugs, vec![DEFAULT_PROFILE_SLUG, "valid-one"]);
        assert_eq!(
            list.ignored_entries, 3,
            "file + invalid slug + dot dir are ignored"
        );
    }

    #[cfg(unix)]
    #[test]
    fn list_ignores_symlinked_profile_dirs() {
        let (_dir, canonical, profiles) = layout();
        let outside = tempfile::tempdir().expect("outside");
        let canonical_slug_dir = outside.path().join("profiles").join("alice");
        fs::create_dir_all(&canonical_slug_dir).expect("mkdir outside");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(&canonical_slug_dir, profiles.join("alice"))
            .expect("plant symlink");

        let list = list_in(&canonical, &profiles);
        assert_eq!(list.profiles.len(), 1, "only the default profile");
        assert_eq!(list.ignored_entries, 1, "symlink ignored, never walked");
    }

    #[test]
    fn create_list_rename_delete_roundtrip_without_precreating_history() {
        let (_dir, canonical, profiles) = layout();

        let created = create_in(
            &canonical,
            &profiles,
            "alice",
            "  Alice   Smith ",
            Avatar::Ember,
        )
        .expect("create alice");
        assert_eq!(created.slug, "alice");
        assert_eq!(created.display_name, "Alice Smith");
        assert_eq!(created.avatar, Avatar::Ember);
        assert!(created.created_at.is_some(), "creation time recorded");
        assert!(profiles.join("alice").is_dir());
        assert!(profiles.join("alice").join(PROFILE_METADATA_FILE).is_file());
        assert!(
            !profiles.join("alice").join("history.json").exists(),
            "create must not pre-create history"
        );

        let list = list_in(&canonical, &profiles);
        assert_eq!(list.profiles.len(), 2);
        let listed = list.get("alice").expect("alice listed");
        assert_eq!(listed.display_name, "Alice Smith");
        assert_eq!(listed.avatar, Avatar::Ember);

        let renamed =
            rename_in(&canonical, &profiles, "alice", "Alice B.").expect("rename display name");
        assert_eq!(renamed.display_name, "Alice B.");
        assert_eq!(renamed.slug, "alice", "slug is immutable");
        assert_eq!(
            load_in(&canonical, &profiles, "alice")
                .expect("load alice")
                .display_name,
            "Alice B."
        );

        delete_in(&canonical, &profiles, "alice").expect("delete alice");
        assert!(!profiles.join("alice").exists());
        assert!(list_in(&canonical, &profiles).get("alice").is_none());
    }

    #[test]
    fn create_rejects_default_duplicate_and_invalid_slugs() {
        let (_dir, canonical, profiles) = layout();
        assert!(create_in(&canonical, &profiles, "", "Default", Avatar::Orbit).is_err());
        assert!(create_in(&canonical, &profiles, "Bad Slug", "", Avatar::Orbit).is_err());
        assert!(create_in(&canonical, &profiles, "../escape", "", Avatar::Orbit).is_err());

        create_in(&canonical, &profiles, "alice", "", Avatar::Orbit).expect("create");
        let error = create_in(&canonical, &profiles, "alice", "", Avatar::Orbit)
            .expect_err("duplicate rejected");
        assert!(error.to_string().contains("already exists"), "{error}");
    }

    #[test]
    fn delete_refuses_default_profile_and_leaves_canonical_files_untouched() {
        let (dir, canonical, profiles) = layout();
        fs::write(
            &canonical,
            r#"{"player":"mpv","profile":"","tmdb_api_key":"secret"}"#,
        )
        .expect("write canonical settings");
        fs::write(dir.path().join("history.json"), "canonical history")
            .expect("write canonical history");
        rename_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG, "Owner").expect("name default");
        assert!(dir.path().join(PROFILE_METADATA_FILE).is_file());

        for slug in [DEFAULT_PROFILE_SLUG, "   "] {
            let error = delete_in(&canonical, &profiles, slug).expect_err("default refused");
            assert!(error.to_string().contains("default profile"), "{error}");
        }

        assert!(canonical.is_file());
        assert!(dir.path().join("history.json").is_file());
        assert!(dir.path().join(PROFILE_METADATA_FILE).is_file());
        assert!(!profiles.exists(), "no profiles dir is created by refusal");
    }

    #[test]
    fn delete_refuses_traversal_slugs_and_never_escapes_profiles_root() {
        let (dir, canonical, profiles) = layout();
        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).expect("mkdir outside");
        fs::write(outside.join("marker"), "keep").expect("write marker");

        for slug in ["../outside", "..", "a/b", "Bad"] {
            assert!(
                delete_in(&canonical, &profiles, slug).is_err(),
                "slug {slug:?} must be rejected"
            );
        }
        assert!(outside.join("marker").is_file());
        assert!(outside.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn delete_refuses_symlinked_profile_dir() {
        let (dir, canonical, profiles) = layout();
        let outside = dir.path().join("outside");
        fs::create_dir_all(&outside).expect("mkdir outside");
        fs::write(outside.join("marker"), "keep").expect("write marker");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(&outside, profiles.join("alice")).expect("plant symlink");

        let error = delete_in(&canonical, &profiles, "alice").expect_err("symlink refused");
        assert!(
            matches!(&error, ServiceError::Containment(text) if text.contains("symlink")),
            "{error}"
        );
        assert!(outside.join("marker").is_file());
    }

    #[test]
    fn corrupt_profile_json_is_quarantined_not_overwritten() {
        let (_dir, canonical, profiles) = layout();
        let alice = profiles.join("alice");
        fs::create_dir_all(&alice).expect("mkdir alice");
        let path = alice.join(PROFILE_METADATA_FILE);
        let garbage: &[u8] = b"\xff\xfe not json {";
        fs::write(&path, garbage).expect("write garbage");

        let loaded = load_in(&canonical, &profiles, "alice").expect("load alice");
        assert_eq!(loaded.display_name, "");
        assert_eq!(loaded.avatar, Avatar::Orbit);
        assert!(!path.exists(), "corrupt metadata moved aside");
        assert_eq!(backup_names(&alice).len(), 1, "exactly one quarantine copy");

        // Listing also quarantines a corrupt file exactly once.
        assert_eq!(backup_names(&alice).len(), 1);
        let _ = list_in(&canonical, &profiles);
        assert_eq!(backup_names(&alice).len(), 1);
    }

    #[test]
    fn set_avatar_persists_the_choice_and_preserves_display_name() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
        let updated =
            set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove).expect("set avatar");
        assert_eq!(updated.avatar, Avatar::Grove);
        assert_eq!(updated.display_name, "Alice");
        let loaded = load_in(&canonical, &profiles, "alice").expect("load");
        assert_eq!(loaded.avatar, Avatar::Grove);
        assert_eq!(loaded.display_name, "Alice");

        // The default profile's avatar lives in its canonical-side metadata.
        set_avatar_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG, Avatar::Violet)
            .expect("default avatar");
        assert_eq!(
            load_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG)
                .expect("default")
                .avatar,
            Avatar::Violet
        );
    }

    #[test]
    fn set_default_writes_canonical_settings_and_preserves_other_keys() {
        let (_dir, canonical, profiles) = layout();
        fs::write(
            &canonical,
            r#"{"player":"mpv --fs","profile":"","tmdb_api_key":"secret","custom_key":7}"#,
        )
        .expect("write canonical");
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Tide).expect("create alice");

        set_default_in(&canonical, &profiles, "alice").expect("set alice");
        let value: Value =
            serde_json::from_str(&fs::read_to_string(&canonical).expect("read canonical"))
                .expect("parse canonical");
        assert_eq!(value["profile"], "alice");
        assert_eq!(value["player"], "mpv --fs");
        assert_eq!(value["tmdb_api_key"], "secret");
        assert_eq!(value["custom_key"], 7);

        set_default_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG).expect("back to default");
        let value: Value =
            serde_json::from_str(&fs::read_to_string(&canonical).expect("read canonical"))
                .expect("parse canonical");
        assert_eq!(value["profile"], "");
        assert_eq!(value["tmdb_api_key"], "secret");
    }

    #[test]
    fn set_default_refuses_missing_and_invalid_profiles_without_writing() {
        let (_dir, canonical, profiles) = layout();
        let original = r#"{"player":"mpv","profile":""}"#;
        fs::write(&canonical, original).expect("write canonical");
        fs::create_dir_all(&profiles).expect("mkdir profiles");

        assert!(set_default_in(&canonical, &profiles, "ghost").is_err());
        assert!(set_default_in(&canonical, &profiles, "../escape").is_err());
        assert_eq!(
            fs::read_to_string(&canonical).expect("read canonical"),
            original,
            "failed selection must not rewrite settings"
        );
    }

    #[test]
    fn two_profiles_keep_isolated_metadata_and_deletion_is_scoped() {
        let (dir, canonical, profiles) = layout();
        fs::write(&canonical, r#"{"player":"mpv"}"#).expect("write canonical");
        fs::write(dir.path().join("history.json"), "canonical").expect("write history");
        rename_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG, "Owner").expect("name default");
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Ember).expect("create alice");
        create_in(&canonical, &profiles, "bob", "Bob", Avatar::Grove).expect("create bob");
        fs::write(profiles.join("alice").join("history.json"), "alice history").expect("alice h");
        fs::write(profiles.join("bob").join("history.json"), "bob history").expect("bob h");

        delete_in(&canonical, &profiles, "bob").expect("delete bob");
        assert!(!profiles.join("bob").exists());
        assert!(profiles.join("alice").join("history.json").is_file());
        assert_eq!(
            load_in(&canonical, &profiles, "alice")
                .expect("alice")
                .display_name,
            "Alice"
        );
        assert_eq!(
            load_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG)
                .expect("default")
                .display_name,
            "Owner"
        );
        assert!(canonical.is_file());
        assert!(dir.path().join("history.json").is_file());
    }

    #[test]
    fn metadata_roundtrips_through_json() {
        let metadata = Metadata {
            display_name: "Alice".to_string(),
            avatar: Avatar::Slate,
            created_at: Some(1_700_000_000),
            pin: PinCredential::None,
        };
        assert_eq!(metadata_from_json(&metadata_to_json(&metadata)), metadata);
        assert_eq!(
            metadata_from_json(&metadata_to_json(&Metadata::default())),
            Metadata::default()
        );
        assert_eq!(metadata_from_json(&json!([])), Metadata::default());
    }

    // ---- Issue #58: optional PIN-protected profiles ----

    #[test]
    fn change_and_remove_pin_require_the_current_pin() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
        set_pin_in(&canonical, &profiles, "alice", "1111").expect("set");

        let error = change_pin_in(&canonical, &profiles, "alice", "0000", "2222")
            .expect_err("wrong current refused");
        assert!(
            matches!(&error, ServiceError::IncorrectPin(text) if text == PIN_INCORRECT_MESSAGE),
            "{error}"
        );
        assert_eq!(error.to_string(), PIN_INCORRECT_MESSAGE);
        let error =
            remove_pin_in(&canonical, &profiles, "alice", "0000").expect_err("remove wrong");
        assert!(
            matches!(&error, ServiceError::IncorrectPin(text) if text == PIN_INCORRECT_MESSAGE),
            "{error}"
        );
        assert_eq!(error.to_string(), PIN_INCORRECT_MESSAGE);

        change_pin_in(&canonical, &profiles, "alice", "1111", "2222").expect("change");
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "1111").expect("old"),
            PinVerify::Incorrect
        );
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "2222").expect("new"),
            PinVerify::Correct
        );

        let removed = remove_pin_in(&canonical, &profiles, "alice", "2222").expect("remove");
        assert_eq!(removed.pin_status, PinStatus::Unprotected);
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "2222").expect("after remove"),
            PinVerify::Unprotected
        );
    }

    #[test]
    fn pin_is_preserved_across_rename_and_avatar_changes() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice", Avatar::Orbit).expect("create");
        set_pin_in(&canonical, &profiles, "alice", "1357").expect("set pin");

        rename_in(&canonical, &profiles, "alice", "Alice B.").expect("rename");
        set_avatar_in(&canonical, &profiles, "alice", Avatar::Grove).expect("avatar");

        let loaded = load_in(&canonical, &profiles, "alice").expect("load");
        assert_eq!(loaded.display_name, "Alice B.");
        assert_eq!(loaded.avatar, Avatar::Grove);
        assert_eq!(loaded.pin_status, PinStatus::Protected);
        assert_eq!(
            verify_pin_in(&canonical, &profiles, "alice", "1357").expect("verify"),
            PinVerify::Correct
        );
    }
}
