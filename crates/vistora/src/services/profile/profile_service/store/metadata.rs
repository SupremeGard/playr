use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::super::super::super::error::{Result, ServiceError};
use super::super::super::super::now_unix_secs;
use super::super::model::{
    Avatar, DEFAULT_PROFILE_SLUG, MAX_DISPLAY_NAME_CHARS, Metadata, PROFILE_METADATA_FILE,
    PROFILES_DIR, Profile, ProfileList,
};
use super::super::pin::{PinCredential, pin_phc_is_valid};
use playr::backend::history;

/// The state directory holding settings/profile metadata: the canonical
/// settings file's parent (or the current directory when it has none).
pub(crate) fn settings_dir(canonical_settings: &Path) -> PathBuf {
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
pub(crate) fn resolve_slug(slug: &str) -> Result<String> {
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
pub(crate) fn metadata_from_json(value: &Value) -> Metadata {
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
/// never silently strip it (fail-closed rule).
#[must_use]
pub(crate) fn metadata_to_json(metadata: &Metadata) -> Value {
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

/// Read metadata for `slug`, quarantining a corrupt file (missing is a
/// metadata-less profile, not an error). Named profiles are containment
/// checked before the read.
pub(crate) fn load_in(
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

/// Synthetic invalid `pin_phc` written when metadata rewritten after a
/// whole-file corruption: it keeps the profile's `PinStatus::Corrupt`
/// state without fabricating a usable credential.
const CORRUPT_METADATA_PIN: &str = "<corrupt metadata>";

fn corrupt_marker_path(path: &Path) -> PathBuf {
    let mut marker = path.as_os_str().to_os_string();
    marker.push(".corrupt");
    PathBuf::from(marker)
}

fn corrupt_metadata() -> Metadata {
    Metadata {
        pin: PinCredential::Corrupt(Value::String(CORRUPT_METADATA_PIN.to_string())),
        ..Metadata::default()
    }
}

fn quarantine_corrupt_metadata(path: &Path) -> Metadata {
    let marker = corrupt_marker_path(path);
    let marker_written = fs::symlink_metadata(&marker).is_ok()
        || playr::backend::util::atomic_write_unique(
            &marker,
            b"corrupt profile metadata\n",
            playr::backend::util::FileMode::OwnerOnly,
        )
        .is_ok();
    if marker_written {
        history::quarantine_corrupt(path);
    }
    corrupt_metadata()
}

/// Read and sanitize metadata at `path`. Missing metadata is an
/// unprotected new profile; corrupt or unreadable metadata fails closed
/// as `Corrupt`. Corrupt files are quarantined with a marker so later
/// reads stay locked instead of treating the missing file as a new
/// unprotected profile.
pub(crate) fn read_metadata(path: &Path) -> Metadata {
    if fs::symlink_metadata(corrupt_marker_path(path)).is_ok() {
        return corrupt_metadata();
    }
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() => metadata_from_json(&value),
            Ok(_) | Err(_) => quarantine_corrupt_metadata(path),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Metadata::default(),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            quarantine_corrupt_metadata(path)
        }
        Err(_) => corrupt_metadata(),
    }
}

/// Atomically write metadata at `path` (parent created when needed).
pub(crate) fn write_metadata(path: &Path, metadata: &Metadata) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(&metadata_to_json(metadata))?;
    playr::backend::util::atomic_write_unique(
        path,
        format!("{text}\n").as_bytes(),
        playr::backend::util::FileMode::OwnerOnly,
    )?;
    match fs::remove_file(corrupt_marker_path(path)) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

/// Enumerate the profiles root for tests/seams (pure paths, no environment).
pub(crate) fn list_in(canonical_settings: &Path, profiles_root: &Path) -> ProfileList {
    let mut list = ProfileList::default();
    list.profiles.push(
        load_in(canonical_settings, profiles_root, DEFAULT_PROFILE_SLUG)
            .unwrap_or_else(|_| Profile::new(DEFAULT_PROFILE_SLUG)),
    );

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
pub(crate) fn create_in(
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
pub(crate) fn rename_in(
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
pub(crate) fn set_avatar_in(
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

/// Delete exactly one named profile's directory, after canonical
/// containment. The default profile is refused: its files are the
/// canonical pre-profile install's history/settings and are never touched.
pub(crate) fn delete_in(profiles_root: &Path, slug: &str) -> Result<()> {
    let slug = resolve_slug(slug)?;
    if slug.is_empty() {
        return Err(ServiceError::Validation(
            "refusing to delete the default profile: its files are the canonical install"
                .to_string(),
        ));
    }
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
pub(crate) fn set_default_in(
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
    playr::backend::util::atomic_write_unique(
        canonical_settings,
        format!("{text}\n").as_bytes(),
        playr::backend::util::FileMode::OwnerOnly,
    )?;
    Ok(())
}

/// The canonical settings object (preserved for [`set_default_in`]); a
/// corrupt file is quarantined first, a missing one starts empty.
pub(crate) fn read_settings_object(
    canonical_settings: &Path,
) -> Result<serde_json::Map<String, Value>> {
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
