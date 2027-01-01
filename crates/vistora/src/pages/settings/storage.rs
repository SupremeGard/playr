use std::rc::Rc;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div};

use crate::services::artwork_service;
use crate::services::diagnostics_service::Diagnostics;
use crate::services::storage_service;
use crate::state::settings_form_state::StorageConfirm;

use super::confirmations::storage_confirm_panel;
use super::section::{self, SettingsSection};

pub(super) const STORAGE_HELP: &str = "Poster and backdrop artwork is cached in this directory and swept automatically, oldest first and never touching files modified within the last 24 hours, when the total grows past the cap below (default 512 MiB; 16–8192 MiB; a changed cap applies from the next startup's sweep). Clearing is manual and confirmed: it removes only this app's own cache files — for TVMaze only its episode-cache files — and never history, settings, watchlist or media. “Clean expired temps” removes only entries older than 24 hours under this app's own temp folders (playr-remux, playr-torrent, playr-moderation, player HTML and merged-download leftovers); the same sweep also runs automatically at startup. Backup exports the active profile's history, watchlist, settings, search recents, collections, ratings, command recents and profile details to the file below with API keys and PIN material stripped (the profile PIN stays local); importing replaces those files after confirmation. Backups cover the active profile only.";
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StorageAction {
    BeginClearArtwork,
    ConfirmClearArtwork,
    BeginClearTvmaze,
    ConfirmClearTvmaze,
    BeginCleanTemps,
    ConfirmCleanTemps,
    BeginImport,
    ConfirmImport,
    CancelConfirm,
    ExportBackup,
}

pub(crate) type StorageActionHandler = Rc<dyn Fn(StorageAction, &mut Window, &mut App)>;

pub(crate) struct StorageSection<'a> {
    pub cap_input: &'a Entity<InputState>,
    pub backup_input: &'a Entity<InputState>,
    pub confirm: Option<StorageConfirm>,
    pub message: Option<&'a str>,
    pub on_action: StorageActionHandler,
}
fn artwork_cache_label(bytes: Option<u64>) -> String {
    bytes.map_or_else(
        || "Not created yet".to_string(),
        storage_service::format_bytes,
    )
}

fn tvmaze_cache_label(bytes: Option<u64>, files: Option<u64>) -> String {
    match (bytes, files) {
        (Some(bytes), Some(files)) => {
            format!("{} ({files} files)", storage_service::format_bytes(bytes))
        }
        _ => "Not created yet".to_string(),
    }
}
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
            SettingsSection::Storage,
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
                .flex_wrap()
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
                .flex_wrap()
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
