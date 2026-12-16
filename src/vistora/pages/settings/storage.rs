//! Storage section for the Settings page (issue #68): artwork and
//! TVMaze cache sizes, the artwork cap, confirmed cache clears and
//! temp cleanup, and GUI backup/restore. The shell owns every
//! filesystem effect; this module only dispatches actions.

use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div};

use crate::vistora::services::artwork_service;
use crate::vistora::services::diagnostics_service::Diagnostics;
use crate::vistora::services::storage_service;

use super::confirmations::storage_confirm_panel;
use super::section;

/// Cache-cap range, manual clears, temp sweep and backup scope
/// (issue #68).
pub(super) const STORAGE_HELP: &str = "Poster and backdrop artwork is cached in this directory and swept automatically, oldest first and never touching files modified within the last 24 hours, when the total grows past the cap below (default 512 MiB; 16–8192 MiB; a changed cap applies from the next startup's sweep). Clearing is manual and confirmed: it removes only this app's own cache files — for TVMaze only its episode-cache files — and never history, settings, watchlist or media. “Clean expired temps” removes only entries older than 24 hours under this app's own temp folders (playr-remux, playr-torrent, playr-moderation, player HTML and merged-download leftovers); the same sweep also runs automatically at startup. Backup exports the active profile's history, watchlist, settings and search recents to the file below with API keys and PIN material stripped; importing replaces those files after confirmation. Backups cover the active profile only.";
/// Storage actions (issue #68). The page only dispatches; the shell
/// executes every filesystem effect (background, PIN/boot-guarded)
/// and reports counts back through [`StorageSection::message`].
/// Destructive actions are two-step: a `Begin*` shows the confirm
/// panel, the matching `Confirm*` runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StorageAction {
    /// Show the artwork-cache clear confirmation.
    BeginClearArtwork,
    /// Clear the artwork cache (confirmed).
    ConfirmClearArtwork,
    /// Show the TVMaze-cache clear confirmation.
    BeginClearTvmaze,
    /// Clear the TVMaze episode cache (confirmed).
    ConfirmClearTvmaze,
    /// Show the expired-temps cleanup confirmation.
    BeginCleanTemps,
    /// Sweep expired temps (confirmed).
    ConfirmCleanTemps,
    /// Show the backup-import (force-replace) confirmation.
    BeginImport,
    /// Import the backup at the path field (confirmed, force).
    ConfirmImport,
    /// Dismiss the pending confirmation panel.
    CancelConfirm,
    /// Export a backup to the path field (no confirmation: the
    /// atomic core writer replaces only that destination file).
    ExportBackup,
}

/// Pending destructive-action confirmation shown by the Storage
/// section (issue #68), mirroring the collection two-step delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StorageConfirm {
    /// Artwork-cache clear awaiting confirmation.
    ClearArtwork,
    /// TVMaze-cache clear awaiting confirmation.
    ClearTvmaze,
    /// Expired-temps sweep awaiting confirmation.
    CleanTemps,
    /// Backup import (force replace) awaiting confirmation.
    ImportBackup,
}

/// Storage action callback (shell owns state and filesystem).
pub(crate) type StorageActionHandler = Rc<dyn Fn(StorageAction, &mut Window, &mut App)>;

/// Everything the Storage section renders, bundled like
/// [`super::profiles::ProfilesSection`] (issue #68). All state is owned
/// by the shell.
pub(crate) struct StorageSection<'a> {
    /// Retained artwork-cap (MiB) field, saved with the settings form.
    pub cap_input: &'a Entity<InputState>,
    /// Retained backup destination/source path field (prefilled with
    /// the default beside the state files; blank means the default).
    pub backup_input: &'a Entity<InputState>,
    /// Pending two-step confirmation, when any.
    pub confirm: Option<StorageConfirm>,
    /// Last storage-operation result (counts removed/restored).
    pub message: Option<&'a str>,
    /// Dispatches every storage action to the shell.
    pub on_action: StorageActionHandler,
}
/// Human-readable byte size (`512 B`, `1.5 KiB`, `512.0 MiB`, …).
/// Delegates to the one implementation in `storage_service`
/// (issue #68), shared with the Library duplicates view (#62) and
/// the diagnostics summaries.
pub(crate) fn format_bytes(bytes: u64) -> String {
    storage_service::format_bytes(bytes)
}

/// Artwork-cache size-row value from the diagnostics snapshot
/// (#70): the background-computed total, or an honest
/// not-created-yet. The page never walks the filesystem itself.
fn artwork_cache_label(bytes: Option<u64>) -> String {
    bytes.map_or_else(|| "Not created yet".to_string(), format_bytes)
}

/// TVMaze cache row value (issue #68): size plus file count, or the
/// honest not-created state while the snapshot is still probing.
fn tvmaze_cache_label(bytes: Option<u64>, files: Option<u64>) -> String {
    match (bytes, files) {
        (Some(bytes), Some(files)) => format!("{} ({files} files)", format_bytes(bytes)),
        _ => "Not created yet".to_string(),
    }
}
/// One small Storage-section button wired to the shell handler.
pub(super) fn storage_button(
    id: &str,
    label: &str,
    action: StorageAction,
    on_action: &StorageActionHandler,
) -> gpui_kit::AnyElement {
    let handler = Rc::clone(on_action);
    Button::new(id.to_string())
        .ghost()
        .small()
        .label(label.to_uppercase())
        .on_click(move |_, window, cx| handler(action, window, cx))
        .into_any_element()
}
/// The Storage section (issue #68): cache sizes from the background
/// diagnostics snapshot, the artwork cap field (saved with the form
/// above), confirmed clears/cleanup, and GUI backup/restore. The
/// page touches no filesystem beyond the cache-dir *path* display;
/// the shell executes and reports counts.
pub(super) fn render_storage_section(
    section: &StorageSection<'_>,
    diagnostics: Option<&Diagnostics>,
    cx: &mut App,
) -> impl IntoElement {
    let cache_dir_label = artwork_service::cache_dir().display().to_string();
    let artwork_size = diagnostics.map_or_else(
        || "Loading…".to_string(),
        |diag| artwork_cache_label(diag.artwork_cache_bytes),
    );
    let tvmaze_size = diagnostics.map_or_else(
        || "Loading…".to_string(),
        |diag| tvmaze_cache_label(diag.tvmaze_cache_bytes, diag.tvmaze_cache_files),
    );
    let tools_size = diagnostics.map_or_else(
        || "Loading…".to_string(),
        |diag| artwork_cache_label(diag.tools_cache_bytes),
    );

    let mut body = v_flex()
        .gap_3()
        .child(section::section_header(
            section::SECTION_TITLES[7],
            STORAGE_HELP,
            cx,
        ))
        .child(section::row(
            "Artwork cache directory",
            &cache_dir_label,
            cx,
        ))
        .child(section::row("Artwork cache size", &artwork_size, cx))
        .child(section::edit_row(
            "Artwork cache cap (MiB)",
            section.cap_input,
            cx,
        ))
        .child(
            h_flex()
                .gap_2()
                .child(storage_button(
                    "storage-clear-artwork",
                    "Clear artwork cache…",
                    StorageAction::BeginClearArtwork,
                    &section.on_action,
                ))
                .child(storage_button(
                    "storage-clear-tvmaze",
                    "Clear TVMaze cache…",
                    StorageAction::BeginClearTvmaze,
                    &section.on_action,
                ))
                .child(storage_button(
                    "storage-clean-temps",
                    "Clean expired temps…",
                    StorageAction::BeginCleanTemps,
                    &section.on_action,
                )),
        )
        .child(section::row("TVMaze cache", &tvmaze_size, cx))
        .child(section::row("Provisioned tools cache", &tools_size, cx))
        .child(section::edit_row("Backup file", section.backup_input, cx))
        .child(
            h_flex()
                .gap_2()
                .child(storage_button(
                    "storage-export-backup",
                    "Export backup",
                    StorageAction::ExportBackup,
                    &section.on_action,
                ))
                .child(storage_button(
                    "storage-import-backup",
                    "Import backup…",
                    StorageAction::BeginImport,
                    &section.on_action,
                )),
        );

    if let Some(message) = section.message {
        body = body.child(
            div()
                .text_sm()
                .text_color(cx.theme().primary)
                .child(message.to_string()),
        );
    }
    if let Some(confirm) = section.confirm {
        body = body.child(storage_confirm_panel(section, confirm, cx));
    }
    section::retained_panel(cx).child(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_scales_by_unit() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1023), "1023 B");
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(512 * 1024 * 1024), "512.0 MiB");
    }

    #[test]
    fn tvmaze_cache_label_shows_size_and_count() {
        assert_eq!(tvmaze_cache_label(Some(1536), Some(3)), "1.5 KiB (3 files)");
        assert_eq!(tvmaze_cache_label(None, None), "Not created yet");
        assert_eq!(tvmaze_cache_label(Some(10), None), "Not created yet");
    }

    #[test]
    fn artwork_cache_label_formats_snapshot_values() {
        assert_eq!(artwork_cache_label(Some(123)), "123 B");
        assert_eq!(artwork_cache_label(Some(0)), "0 B");
        assert_eq!(artwork_cache_label(None), "Not created yet");
    }
}
