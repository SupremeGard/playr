//! Shared persistence helper for Vistora service JSON stores.

use std::path::Path;

/// Write `value` to `path` atomically as pretty JSON plus a trailing
/// newline: profile containment first, then parent creation, then a
/// unique sibling temp file renamed over `path`. `mode` creates
/// the file `0600` on unix for [`crate::util::FileMode::OwnerOnly`]
/// (settings); profile stores pass [`crate::util::FileMode::User`].
///
/// # Errors
/// `ServiceError::Containment` when profile containment refuses the
/// path, `ServiceError::Io` when the directory or file cannot be
/// written, or `ServiceError::Json` when serialization fails.
pub(crate) fn save_json_to(
    path: &Path,
    value: &serde_json::Value,
    mode: crate::util::FileMode,
) -> super::error::Result<()> {
    crate::history::ensure_profile_containment(path)
        .map_err(super::error::ServiceError::Containment)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let text = serde_json::to_string_pretty(value)?;
    crate::util::atomic_write_unique(path, format!("{text}\n").as_bytes(), mode)?;
    Ok(())
}
