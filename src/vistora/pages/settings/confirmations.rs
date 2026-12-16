//! Shared confirmation-panel chrome for the Settings page:
//! the primary/ghost/danger action button, the flat panel shell,
//! and the two-step confirmation panels built on them.

use std::rc::Rc;

use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, div};

use super::profiles::{ProfileAction, ProfileActionHandler, ProfilesSection};
use super::storage::{StorageAction, StorageConfirm, StorageSection, storage_button};

/// Variant for [`action_button`]: the commit action of a panel is
/// primary, ordinary dismissals are ghost, and an irreversible
/// destructive commit is danger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ActionButtonKind {
    Primary,
    Ghost,
    Danger,
}

/// One action button wired to the shell's profile-action handler.
pub(super) fn action_button(
    id: &str,
    label: &str,
    kind: ActionButtonKind,
    action: ProfileAction,
    on_action: &ProfileActionHandler,
) -> gpui_kit::AnyElement {
    let handler = Rc::clone(on_action);
    // Visible button labels render caps (issue #80 B6 A16); callers
    // keep passing sentence-case strings.
    let button = Button::new(id.to_string())
        .small()
        .label(label.to_uppercase())
        .on_click(move |_, window, cx| handler(action.clone(), window, cx));
    match kind {
        ActionButtonKind::Primary => button.primary(),
        ActionButtonKind::Ghost => button.ghost(),
        ActionButtonKind::Danger => button.danger(),
    }
    .into_any_element()
}

/// Shared flat panel shell for the Profiles sub-panels.
pub(super) fn profile_panel_shell(title: String, cx: &mut App) -> gpui_kit::Div {
    let _ = cx;
    div()
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title),
        )
}
/// Two-step confirmation panel for a pending destructive storage
/// action (issue #68), mirroring the collection/profile panels.
pub(super) fn storage_confirm_panel(
    section: &StorageSection<'_>,
    confirm: StorageConfirm,
    cx: &mut App,
) -> impl IntoElement {
    let (title, body, confirm_label, confirm_action) = match confirm {
        StorageConfirm::ClearArtwork => (
            "Clear artwork cache?",
            "Removes only this app's cached poster/backdrop images from the directory above. They re-download on demand; your library and history are untouched.",
            "Clear artwork cache",
            StorageAction::ConfirmClearArtwork,
        ),
        StorageConfirm::ClearTvmaze => (
            "Clear TVMaze cache?",
            "Removes only TVMaze episode-cache files (tvmaze-episodes-*.json). History, settings and watchlist are never touched; episode lists re-fetch when needed.",
            "Clear TVMaze cache",
            StorageAction::ConfirmClearTvmaze,
        ),
        StorageConfirm::CleanTemps => (
            "Clean expired temps?",
            "Removes only entries older than 24 hours under playr-remux/, playr-remux-* session dirs, playr-torrent/ and playr-moderation/, plus aged player-HTML and merged-download leftovers in the temp folder. Live sessions (younger than 24 hours) are kept. The same sweep also runs automatically at startup.",
            "Clean expired temps",
            StorageAction::ConfirmCleanTemps,
        ),
        StorageConfirm::ImportBackup => (
            "Restore backup?",
            "Replaces the active profile's history, watchlist, settings and search-recents files present in the backup at the path above (absent sections are left untouched; API keys and PIN material are never restored). This cannot be undone without another backup.",
            "Restore backup",
            StorageAction::ConfirmImport,
        ),
    };
    profile_panel_shell(title.to_string(), cx)
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(body),
        )
        .child(
            h_flex()
                .gap_2()
                .child(storage_button(
                    "storage-confirm",
                    confirm_label,
                    confirm_action,
                    &section.on_action,
                ))
                .child(storage_button(
                    "storage-confirm-cancel",
                    "Cancel",
                    StorageAction::CancelConfirm,
                    &section.on_action,
                )),
        )
}

/// Rename display-name panel for the pending target.
pub(super) fn profile_rename_panel(
    section: &ProfilesSection<'_>,
    target: &str,
    cx: &mut App,
) -> impl IntoElement {
    let label = section
        .profiles
        .iter()
        .find(|profile| profile.slug == target)
        .map_or_else(|| target.to_string(), |profile| profile.label().to_string());
    profile_panel_shell(format!("Rename display name for {label}"), cx)
        .child(Input::new(section.rename_input).id("profile-rename-name"))
        .child(
            h_flex()
                .gap_2()
                .child(action_button(
                    "profile-rename-save",
                    "Save name",
                    ActionButtonKind::Primary,
                    ProfileAction::ApplyRename,
                    &section.on_action,
                ))
                .child(action_button(
                    "profile-rename-cancel",
                    "Cancel",
                    ActionButtonKind::Ghost,
                    ProfileAction::CancelRename,
                    &section.on_action,
                )),
        )
}

/// Typed-confirmation delete panel for the pending target.
pub(super) fn profile_delete_panel(
    section: &ProfilesSection<'_>,
    target: &str,
    cx: &mut App,
) -> impl IntoElement {
    profile_panel_shell(format!("Delete profile \u{201c}{target}\u{201d} permanently?"), cx)
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "This removes only profiles/{target}/ (history, watchlist, recents, settings, metadata). Type {target} to confirm."
                )),
        )
        .child(Input::new(section.delete_input).id("profile-delete-confirm"))
        .child(
            h_flex()
                .gap_2()
                .child(action_button(
                    "profile-delete-confirm-button",
                    "Delete permanently",
                    ActionButtonKind::Danger,
                    ProfileAction::ConfirmDelete,
                    &section.on_action,
                ))
                .child(action_button(
                    "profile-delete-cancel",
                    "Cancel",
                    ActionButtonKind::Ghost,
                    ProfileAction::CancelDelete,
                    &section.on_action,
                )),
        )
}
