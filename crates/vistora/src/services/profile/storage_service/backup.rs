use std::path::{Path, PathBuf};

use super::super::super::error::{Result, ServiceError};
use crate::services::text::plural;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ImportOutcome {
    pub(crate) message: String,
    pub(crate) settings_restored: bool,
}

#[must_use]
pub(crate) fn default_backup_path(state_dir: &Path) -> PathBuf {
    state_dir.join("playr-backup.json")
}

#[must_use]
pub(crate) fn resolve_backup_path(input: &str, state_dir: &Path) -> PathBuf {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        default_backup_path(state_dir)
    } else {
        PathBuf::from(trimmed)
    }
}

fn count_phrase(count: Option<usize>, one: &str, many: &str) -> String {
    count.map_or_else(
        || "absent".to_string(),
        |n| format!("{n} {}", plural(n == 1, one, many)),
    )
}

fn fields_count(count: Option<usize>) -> String {
    count.map_or_else(|| "absent".to_string(), |n| n.to_string())
}

fn from_backup_error(error: playr::backend::error::Error) -> ServiceError {
    match error {
        playr::backend::error::Error::Io(inner) => ServiceError::Io(inner),
        other => {
            let text = other.to_string();
            if matches!(other, playr::backend::error::Error::BackupInvalid { .. }) {
                ServiceError::Validation(text)
            } else {
                ServiceError::External(text)
            }
        }
    }
}

pub(crate) fn export_to(state_dir: &Path, destination: &Path) -> Result<String> {
    let summary =
        playr::backend::backup::export_backup(state_dir, destination).map_err(from_backup_error)?;
    Ok(format!(
        "Backup written to {} (history: {}, watchlist: {}, settings: {} fields, search recents: {}, collections: {}, ratings: {}, command recents: {}, profile: {} fields)",
        destination.display(),
        count_phrase(summary.history_entries, "entry", "entries"),
        count_phrase(summary.watchlist_items, "item", "items"),
        fields_count(summary.settings_fields),
        count_phrase(summary.search_recents, "recent", "recents"),
        count_phrase(summary.collections, "collection", "collections"),
        count_phrase(summary.ratings, "rating", "ratings"),
        count_phrase(summary.command_recents, "recent", "recents"),
        fields_count(summary.profile_fields),
    ))
}

pub(crate) fn import_from(
    state_dir: &Path,
    source: &Path,
    mode: playr::backend::backup::ImportMode,
) -> Result<ImportOutcome> {
    let summary = playr::backend::backup::import_backup(state_dir, source, mode)
        .map_err(from_backup_error)?;
    Ok(ImportOutcome {
        message: format!(
            "Restored backup (history: {}, watchlist: {}, settings: {} fields, search recents: {}, collections: {}, ratings: {}, command recents: {}, profile: {} fields)",
            count_phrase(summary.history_entries, "entry", "entries"),
            count_phrase(summary.watchlist_items, "item", "items"),
            fields_count(summary.settings_fields),
            count_phrase(summary.search_recents, "recent", "recents"),
            count_phrase(summary.collections, "collection", "collections"),
            count_phrase(summary.ratings, "rating", "ratings"),
            count_phrase(summary.command_recents, "recent", "recents"),
            fields_count(summary.profile_fields),
        ),
        settings_restored: summary.settings_fields.is_some(),
    })
}

pub(crate) fn import_overwrite(state_dir: &Path, source: &Path) -> Result<ImportOutcome> {
    import_from(
        state_dir,
        source,
        playr::backend::backup::ImportMode::Overwrite,
    )
}
