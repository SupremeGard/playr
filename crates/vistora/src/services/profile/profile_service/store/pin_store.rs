use std::path::Path;

use super::super::super::super::error::{Result, ServiceError};
use super::super::model::Profile;
use super::super::pin::{
    PIN_INCORRECT_MESSAGE, PinCredential, PinVerify, hash_pin, verify_pin_phc,
};
use super::metadata::{metadata_path_in, read_metadata, resolve_slug, write_metadata};
use playr::backend::history;

/// Containment + existence gate shared by the PIN mutators: a named
/// profile must be a real contained directory; the default profile
/// always exists (its metadata lives beside the canonical settings).
pub(crate) fn ensure_pin_target(profiles_root: &Path, slug: &str) -> Result<()> {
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

/// Verify `pin` against the stored credential for `slug`.
/// Runs the KDF on the caller's thread — the Vistora shell runs this on
/// its background executor. Never logs the PIN, hash, or salt.
pub(crate) fn verify_pin_in(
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
/// block. Refuses on an already-protected profile — changing
/// it requires the current PIN ([`change_pin_in`]). Only the Argon2id
/// PHC output is stored, via the 0600 atomic metadata write.
pub(crate) fn set_pin_in(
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
pub(crate) fn change_pin_in(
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

/// Remove a profile's PIN, requiring the current PIN. The
/// `pin_phc` key disappears from the metadata file entirely.
pub(crate) fn remove_pin_in(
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
