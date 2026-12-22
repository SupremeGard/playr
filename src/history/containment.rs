use std::fs;
use std::path::{Path, PathBuf};

use super::profile::valid_profile_slug;

fn profiles_ancestor(path: &Path) -> Option<(PathBuf, String)> {
    use std::path::Component;
    let mut found: Option<(PathBuf, String)> = None;
    let mut prefix = PathBuf::new();
    let mut components = path.components().peekable();
    while let Some(component) = components.next() {
        prefix.push(component.as_os_str());
        if component.as_os_str() == "profiles"
            && let Some(Component::Normal(slug)) = components.clone().next()
            && let Some(slug) = slug.to_str().filter(|s| valid_profile_slug(s))
        {
            found = Some((prefix.clone(), slug.to_string()));
        }
    }
    found
}

/// Validate a profile directory path against symlink and containment rules.
///
/// # Errors
///
/// Returns a detail string when the slug is invalid or the path escapes
/// or is a symlink.
pub fn check_profile_dir(profiles_root: &Path, slug: &str) -> Result<PathBuf, String> {
    if !valid_profile_slug(slug) {
        return Err(format!("invalid profile slug {slug:?}"));
    }
    let profile_dir = profiles_root.join(slug);
    for candidate in [profiles_root, &profile_dir] {
        match fs::symlink_metadata(candidate) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(format!(
                    "refusing to use symlinked profile path {}",
                    candidate.display()
                ));
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(format!(
                    "profile path {} is not a directory",
                    candidate.display()
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("cannot inspect {}: {error}", candidate.display())),
        }
    }
    if profile_dir.exists() {
        let canonical_root = fs::canonicalize(profiles_root)
            .map_err(|e| format!("cannot resolve {}: {e}", profiles_root.display()))?;
        let canonical_dir = fs::canonicalize(&profile_dir)
            .map_err(|e| format!("cannot resolve {}: {e}", profile_dir.display()))?;
        if !canonical_dir.starts_with(&canonical_root) || canonical_dir == canonical_root {
            return Err(format!(
                "profile path {} escapes {}",
                profile_dir.display(),
                profiles_root.display()
            ));
        }
    }
    Ok(profile_dir)
}

/// Ensure a valid profile directory exists and return its path.
///
/// # Errors
///
/// Returns a detail string when validation or directory creation fails.
pub fn ensure_profile_dir(profiles_root: &Path, slug: &str) -> Result<PathBuf, String> {
    let profile_dir = check_profile_dir(profiles_root, slug)?;
    fs::create_dir_all(&profile_dir)
        .map_err(|e| format!("cannot create {}: {e}", profile_dir.display()))?;
    check_profile_dir(profiles_root, slug)?;
    Ok(profile_dir)
}

/// Validate that a profile-scoped file path stays inside its profile.
///
/// # Errors
///
/// Returns a detail string when the profile path fails containment checks.
#[cfg(any(feature = "frontend-api", test))]
pub fn validate_profile_containment(path: &Path) -> Result<(), String> {
    match profiles_ancestor(path) {
        Some((root, slug)) => check_profile_dir(&root, &slug).map(|_| ()),
        None => Ok(()),
    }
}

/// Ensure a profile-scoped file path has a valid, created profile directory.
///
/// # Errors
///
/// Returns a detail string when profile validation or creation fails.
pub fn ensure_profile_containment(path: &Path) -> Result<(), String> {
    match profiles_ancestor(path) {
        Some((root, slug)) => ensure_profile_dir(&root, &slug).map(|_| ()),
        None => Ok(()),
    }
}
