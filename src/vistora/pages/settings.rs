//! Settings page: editable playback preferences (persisted via
//! `settings_service`) plus the live environment diagnostics snapshot,
//! grouped under section headings (§14): Profiles, Playback, Subtitles,
//! Library, Discovery, Network, Security, Storage, Diagnostics. Since
//! issue #80 B7f the frame summary panels (PLAYBACK/LIBRARY) and the
//! heading block lead the page, with every retained code section
//! below them in panels — presentation order only; handlers, inputs
//! and state are unchanged. The
//! Profiles section (issue #57) lists local profiles, creates/renames/
//! deletes their metadata and switches profiles (choice persisted, then
//! the shell restarts). Nothing here
//! pretends a preference exists when it does not: values map 1:1 onto
//! `playr` CLI flags at playback/search time, and there is deliberately
//! no General section — no persisted theme/appearance/startup/
//! language/notification setting exists to put in one (sidebar collapse
//! is view state, not a setting). Storage (issue #68) shows cache
//! sizes from the diagnostics snapshot and offers confirmed manual
//! clears (artwork/TVMaze caches — pattern-scoped, never state
//! files), an age-gated expired-temp cleanup, the configurable
//! artwork cap, and GUI backup/restore over the core `backup`
//! writer; the shell owns every filesystem effect.

use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    div, rems, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, ScrollAnchor,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window,
};

use crate::vistora::components::sidebar::SelectHandler;
use crate::vistora::navigation::Page;
use crate::vistora::player_ui_state::format_subtitle_offset;
use crate::vistora::services::artwork_service;
use crate::vistora::services::diagnostics_service::{adult_blocking_status, Diagnostics};
use crate::vistora::services::profile_service::{Avatar, PinStatus, Profile};
use crate::vistora::services::settings_service::{
    sanitize_autoplay_countdown_secs, sanitize_subtitle_size, UserSettings,
};
use crate::vistora::services::storage_service;
use crate::vistora::theme::avatar_color;

/// §14 section headings, in render order. No General heading: no
/// persisted general preference (theme/appearance/startup/language/
/// notifications) exists in `settings_service` to group under it.
const SECTION_TITLES: [&str; 9] = [
    "Profiles",
    "Playback",
    "Subtitles",
    "Library",
    "Discovery",
    "Network",
    "Security",
    "Storage",
    "Diagnostics",
];

/// Profile management help (issue #57): what is separate, what switching
/// actually does, and what is cosmetic.
const PROFILES_HELP: &str = "Each profile keeps its own watch history, watchlist, search recents and settings. The default profile is this install's existing data and can never be deleted. Switching saves the choice and restarts Vistora — playback stops and the new profile's state loads. Display names and the bundled avatar colours are cosmetic; a profile's slug is permanent in this version. A profile may also have a PIN (hashed with Argon2id, never stored in plaintext): a PIN-protected profile asks for its PIN at startup before any of its history or settings load, and wrong PINs are throttled with a growing wait that resets on restart. The PIN only gates this app — the profile files themselves are not encrypted, so anyone with access to the files can remove a PIN from profile.json.";

/// Per-section help, split out of the former single help paragraph;
/// every factual claim from it is preserved under its owning section.
const PLAYBACK_HELP: &str = "Player may embed arguments (e.g. “mpv --fs”; split on whitespace, so quoted paths with spaces will break). Quality cycles Auto → 720p → 1080p → 2160p. Playback cycles Integrated only → Integrated + VLC fallback → Always external: the integrated player plays first, VLC is only offered when the integrated player can’t play the stream, and Always external is the compatibility mode that always launches the external player. Autoplay next episode applies to integrated playback only and plays the verified next episode when playback ends. On Linux, PLAYR_VISTORA_WAYLAND=1 opts into a native Wayland window, where the integrated player is unavailable and playback falls back to the external offer.";
/// Torrent-only scope and the override of per-title remembered choices.
const SUBTITLES_HELP: &str =
    "Subtitle language applies to torrent plays only, and when set it overrides any per-title remembered choice. Subtitle size cycles 100% → 125% → 150% and subtitle delay steps within ±10s in 0.5s steps; both are starting defaults for each player session and can also be changed during playback.";
/// Separator and `PLAYR_LIBRARY` precedence (the configured folders win
/// while set).
const LIBRARY_HELP: &str =
    "Library folders are separated by “;” and override PLAYR_LIBRARY while set. Content hashing for duplicate candidates is off by default; when turned on, the Library duplicates view can hash same-size candidate files by SHA-256 in the background (never during playback) to verify exact duplicates. Hashing is grouping only \u{2014} no file is ever deleted, moved, or changed.";
/// Includes the plaintext-storage disclosure for the saved key.
const DISCOVERY_HELP: &str = "The TMDB API key (free at themoviedb.org) enables trending rows, ratings, cast and poster enrichment; it is stored in plaintext in vistora-settings.json — the TMDB_API_KEY environment variable works too, and a saved key here wins over it.";
/// yt-dlp fallback behaviour plus VPN-interface auto-detection.
const NETWORK_HELP: &str = "A custom yt-dlp binary disables the managed-copy fallback. VPN interface: exact adapter name as listed in the diagnostics below; blank auto-detects tun*/wg* and known desktop VPN adapters (Surfshark/Nord/Mullvad/…) while they are Up.";
/// Locked adult blocking: scope, machine-admin override, blocked-source
/// list location/ownership, and the details-page reporting path.
const SECURITY_HELP: &str = "Adult blocking is always on and cannot be turned off here: adult/porn content is blocked in search, library, history and playback, even when a search asks for it. Only the machine admin can override it via the PLAYR_MODERATION_ADMIN=1 environment variable (for support use); the blocked-source list lives in blocked-sources.txt next to the settings file and is admin-edited. Suspicious titles can be flagged for admin review with “Report adult content” on the details page.";
/// Cache-cap range, manual clears, temp sweep and backup scope
/// (issue #68).
const STORAGE_HELP: &str = "Poster and backdrop artwork is cached in this directory and swept automatically, oldest first and never touching files modified within the last 24 hours, when the total grows past the cap below (default 512 MiB; 16–8192 MiB; a changed cap applies from the next startup's sweep). Clearing is manual and confirmed: it removes only this app's own cache files — for TVMaze only its episode-cache files — and never history, settings, watchlist or media. “Clean expired temps” removes only entries older than 24 hours under this app's own temp folders (playr-remux, playr-torrent, playr-moderation, player HTML and merged-download leftovers); the same sweep also runs automatically at startup. Backup exports the active profile's history, watchlist, settings and search recents to the file below with API keys and PIN material stripped; importing replaces those files after confirmation. Backups cover the active profile only.";
/// Probe caveats that used to trail the whole page.
const DIAGNOSTICS_HELP: &str = "Player detection probes via `sh` on Windows, so “not detected” there can be a false negative; magnet playback stays behind the embedded engine's VPN gate. The WebView row reports this session's last integrated-player build outcome (no probe build is attempted for diagnostics) and the torrent row shows live engine stats while a torrent is serving. `playr doctor` prints the same diagnostics in the terminal.";

/// Save / cycle-quality callback (shell owns the settings state).
pub type SettingsHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Profile-row actions (issue #57). The page only dispatches; the shell
/// reads its retained inputs and calls `profile_service` — this page never
/// touches profile state or the filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileAction {
    /// Read the create inputs and create a profile.
    Create,
    /// Cycle the avatar choice for the next created profile.
    NextAvatar,
    /// Show the rename panel for this slug.
    BeginRename(String),
    /// Apply the rename input to the pending target.
    ApplyRename,
    /// Close the rename panel.
    CancelRename,
    /// Show the typed-confirmation delete panel for this slug.
    BeginDelete(String),
    /// Delete the pending target if the typed slug matches.
    ConfirmDelete,
    /// Close the delete panel.
    CancelDelete,
    /// Cycle an existing profile's avatar and persist it.
    CycleAvatar(String),
    /// Persist this profile as the boot selection and restart.
    Switch(String),
    /// Show the PIN panel for this slug (issue #58).
    BeginPin(String),
    /// Close the PIN panel.
    CancelPin,
    /// Set/change/reset the pending target's PIN from the panel inputs.
    ApplyPin,
    /// Remove the pending target's PIN (current PIN required).
    RemovePin,
}

/// Human-readable PIN status for a profile row (issue #58).
#[must_use]
pub const fn pin_status_label(status: PinStatus) -> &'static str {
    match status {
        PinStatus::Unprotected => "No PIN",
        PinStatus::Protected => "PIN protected",
        PinStatus::Corrupt => "PIN damaged",
    }
}

/// Profile action callback (shell owns state and filesystem).
pub type ProfileActionHandler = Rc<dyn Fn(ProfileAction, &mut Window, &mut App)>;

/// Everything the Profiles section renders, bundled so the page signature
/// stays readable (issue #57). All state is owned by the shell.
pub struct ProfilesSection<'a> {
    /// Listed profiles, default first.
    pub profiles: &'a [Profile],
    /// Active profile slug (`""` for the default profile).
    pub current_slug: &'a str,
    /// `profiles/` entries skipped because they are not valid profiles.
    pub ignored_entries: usize,
    /// Avatar choice applied to the next created profile.
    pub new_avatar: Avatar,
    /// Pending rename target slug.
    pub rename_target: Option<&'a str>,
    /// Pending delete-confirmation target slug.
    pub delete_target: Option<&'a str>,
    /// Last profile-operation message (validation errors included).
    pub message: Option<&'a str>,
    /// Retained slug field for profile creation.
    pub new_slug_input: &'a Entity<InputState>,
    /// Retained display-name field for profile creation.
    pub new_name_input: &'a Entity<InputState>,
    /// Retained display-name field for the rename panel.
    pub rename_input: &'a Entity<InputState>,
    /// Retained typed-confirmation field for the delete panel.
    pub delete_input: &'a Entity<InputState>,
    /// Pending PIN-panel target slug (issue #58).
    pub pin_target: Option<&'a str>,
    /// Retained current-PIN field for the PIN panel (masked).
    pub pin_current_input: &'a Entity<InputState>,
    /// Retained new-PIN field for the PIN panel (masked).
    pub pin_new_input: &'a Entity<InputState>,
    /// Retained confirm-PIN field for the PIN panel (masked).
    pub pin_confirm_input: &'a Entity<InputState>,
    /// Dispatches every profile action to the shell.
    pub on_action: ProfileActionHandler,
}

/// Storage actions (issue #68). The page only dispatches; the shell
/// executes every filesystem effect (background, PIN/boot-guarded)
/// and reports counts back through [`StorageSection::message`].
/// Destructive actions are two-step: a `Begin*` shows the confirm
/// panel, the matching `Confirm*` runs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageAction {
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
pub enum StorageConfirm {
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
pub type StorageActionHandler = Rc<dyn Fn(StorageAction, &mut Window, &mut App)>;

/// Everything the Storage section renders, bundled like
/// [`ProfilesSection`] (issue #68). All state is owned by the shell.
pub struct StorageSection<'a> {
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

/// One circular monogram badge in a bundled avatar colour.
fn avatar_badge(profile: &Profile, cx: &mut App) -> impl IntoElement {
    div()
        .size(gpui_kit::px(28.))
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(avatar_color(profile.avatar.color_index()))
        .text_color(cx.theme().background)
        .text_sm()
        .font_semibold()
        .child(profile.initial())
}

/// Action buttons for one profile row (switch hidden for the current
/// profile, delete hidden for the default profile — neither may be
/// offered where it cannot run).
fn profile_row_actions(
    profile: &Profile,
    is_current: bool,
    on_action: &ProfileActionHandler,
) -> impl IntoElement {
    let mut actions: Vec<gpui_kit::AnyElement> = Vec::new();
    let slug = profile.slug.clone();
    if !is_current {
        let handler = Rc::clone(on_action);
        let target = slug.clone();
        actions.push(
            Button::new(format!("profile-switch-{}", profile.slug))
                .small()
                .label("SWITCH & RESTART")
                .on_click(move |_, window, cx| {
                    handler(ProfileAction::Switch(target.clone()), window, cx);
                })
                .into_any_element(),
        );
    }
    {
        let handler = Rc::clone(on_action);
        let target = slug.clone();
        actions.push(
            Button::new(format!("profile-rename-{}", profile.slug))
                .ghost()
                .small()
                .label("RENAME")
                .on_click(move |_, window, cx| {
                    handler(ProfileAction::BeginRename(target.clone()), window, cx);
                })
                .into_any_element(),
        );
    }
    {
        let handler = Rc::clone(on_action);
        let target = slug.clone();
        actions.push(
            Button::new(format!("profile-avatar-{}", profile.slug))
                .ghost()
                .small()
                .label(format!("Avatar: {}", profile.avatar.label()).to_uppercase())
                .tooltip("Cycle this profile's bundled avatar colour")
                .on_click(move |_, window, cx| {
                    handler(ProfileAction::CycleAvatar(target.clone()), window, cx);
                })
                .into_any_element(),
        );
    }
    {
        let handler = Rc::clone(on_action);
        let target = slug.clone();
        actions.push(
            Button::new(format!("profile-pin-{}", profile.slug))
                .ghost()
                .small()
                .label("PIN…")
                .tooltip("Set, change or remove this profile's PIN")
                .on_click(move |_, window, cx| {
                    handler(ProfileAction::BeginPin(target.clone()), window, cx);
                })
                .into_any_element(),
        );
    }
    if !profile.is_default() {
        let handler = Rc::clone(on_action);
        let target = slug.clone();
        actions.push(
            Button::new(format!("profile-delete-{}", profile.slug))
                .ghost()
                .small()
                .label("DELETE")
                .on_click(move |_, window, cx| {
                    handler(ProfileAction::BeginDelete(target.clone()), window, cx);
                })
                .into_any_element(),
        );
    }
    h_flex().items_center().gap_2().children(actions)
}

/// One profile row: badge, labels, current marker, and its actions.
fn profile_row(
    profile: &Profile,
    current_slug: &str,
    on_action: &ProfileActionHandler,
    cx: &mut App,
) -> impl IntoElement {
    let is_current = profile.slug == current_slug;

    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(avatar_badge(profile, cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(profile.label().to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "{} · {}",
                            if profile.is_default() {
                                "Default profile — canonical install".to_string()
                            } else {
                                format!("Slug: {}", profile.slug)
                            },
                            pin_status_label(profile.pin_status)
                        )),
                ),
        )
        .when(is_current, |row| {
            // Neutral CURRENT badge (issue #80 B7f, B6 A24): bordered
            // pill on the background token, not amber — the amber
            // solid read as the row's primary action and competed
            // with SWITCH & RESTART.
            row.child(
                div()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .text_color(cx.theme().muted_foreground)
                    .text_xs()
                    .font_semibold()
                    .child("CURRENT"),
            )
        })
        .child(profile_row_actions(profile, is_current, on_action))
}

/// The Profiles section: current/list, create form, and the conditional
/// rename/delete panels.
fn render_profiles(section: &ProfilesSection<'_>, cx: &mut App) -> impl IntoElement {
    let mut body = v_flex()
        .gap_3()
        .child(section_header(SECTION_TITLES[0], PROFILES_HELP, cx));

    if let Some(message) = section.message {
        body = body.child(
            div()
                .text_sm()
                .text_color(cx.theme().primary)
                .child(message.to_string()),
        );
    }
    if section.ignored_entries > 0 {
        body = body.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "{} entries in the profiles folder are not valid profile directories and are ignored.",
                    section.ignored_entries
                )),
        );
    }

    for profile in section.profiles {
        body = body.child(profile_row(
            profile,
            section.current_slug,
            &section.on_action,
            cx,
        ));
    }

    body = body.child(profile_create_panel(section, cx));
    if let Some(target) = section.rename_target {
        body = body.child(profile_rename_panel(section, target, cx));
    }
    if let Some(target) = section.delete_target {
        body = body.child(profile_delete_panel(section, target, cx));
    }
    if let Some(target) = section.pin_target {
        body = body.child(profile_pin_panel(section, target, cx));
    }
    body
}

/// Variant for [`action_button`]: the commit action of a panel is
/// primary, ordinary dismissals are ghost, and an irreversible
/// destructive commit is danger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionButtonKind {
    Primary,
    Ghost,
    Danger,
}

/// One action button wired to the shell's profile-action handler.
fn action_button(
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
fn profile_panel_shell(title: String, cx: &mut App) -> gpui_kit::Div {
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

/// Create-profile form panel.
fn profile_create_panel(section: &ProfilesSection<'_>, cx: &mut App) -> impl IntoElement {
    let avatar_button = {
        let handler = Rc::clone(&section.on_action);
        Button::new("profile-new-avatar")
            .small()
            .label(format!("Avatar: {}", section.new_avatar.label()).to_uppercase())
            .on_click(move |_, window, cx| handler(ProfileAction::NextAvatar, window, cx))
    };
    profile_panel_shell("Create profile".to_string(), cx)
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Slug: 1–32 lowercase letters, digits or dashes, starting and ending with a letter or digit. The slug is permanent."),
        )
        .child(Input::new(section.new_slug_input).id("profile-new-slug"))
        .child(Input::new(section.new_name_input).id("profile-new-name"))
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(avatar_button)
                .child(action_button(
                    "profile-create",
                    "Create profile",
                    ActionButtonKind::Primary,
                    ProfileAction::Create,
                    &section.on_action,
                )),
        )
}

/// Rename display-name panel for the pending target.
fn profile_rename_panel(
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
fn profile_delete_panel(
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

/// PIN panel for the pending target (issue #58): the fields offered follow
/// the profile's stored status — set (unprotected), change/remove with the
/// current PIN (protected), or reset (corrupt block). The shell reads the
/// masked inputs and calls `profile_service`; PINs are never displayed or
/// echoed back here.
fn profile_pin_panel(
    section: &ProfilesSection<'_>,
    target: &str,
    cx: &mut App,
) -> impl IntoElement {
    let profile = section
        .profiles
        .iter()
        .find(|profile| profile.slug == target);
    let (label, status) = profile.map_or_else(
        || (target.to_string(), PinStatus::Unprotected),
        |profile| (profile.label().to_string(), profile.pin_status),
    );
    let mut panel = profile_panel_shell(format!("PIN for {label}"), cx).child(
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(match status {
                PinStatus::Unprotected => "At startup this profile will ask for its PIN before any of its state loads. At least 4 characters.",
                PinStatus::Protected => "Enter the current PIN to change or remove it. At least 4 characters for a new PIN.",
                PinStatus::Corrupt => "This profile's stored PIN data is damaged, so it stays locked. Setting a new PIN replaces the damaged data.",
            }),
    );
    if status.is_protected() {
        panel = panel.child(Input::new(section.pin_current_input).id("profile-pin-current"));
    }
    panel = panel
        .child(Input::new(section.pin_new_input).id("profile-pin-new"))
        .child(Input::new(section.pin_confirm_input).id("profile-pin-confirm"));
    let apply_label = match status {
        PinStatus::Protected => "Change PIN",
        PinStatus::Corrupt => "Reset PIN",
        PinStatus::Unprotected => "Set PIN",
    };
    let mut buttons = h_flex().gap_2().child(action_button(
        "profile-pin-apply",
        apply_label,
        ActionButtonKind::Primary,
        ProfileAction::ApplyPin,
        &section.on_action,
    ));
    if status.is_protected() {
        buttons = buttons.child(action_button(
            "profile-pin-remove",
            "Remove PIN",
            ActionButtonKind::Ghost,
            ProfileAction::RemovePin,
            &section.on_action,
        ));
    }
    buttons = buttons.child(action_button(
        "profile-pin-cancel",
        "Cancel",
        ActionButtonKind::Ghost,
        ProfileAction::CancelPin,
        &section.on_action,
    ));
    panel.child(buttons)
}

/// Boot PIN gate (issue #58): a full-surface lock screen shown instead of
/// the shell until the active profile's PIN verifies. Presentational only
/// — the shell owns the input, the throttle, and every load deferred
/// behind this gate. A corrupt credential shows no input at all (nothing
/// can verify against it; it fails closed).
pub fn render_pin_gate(
    label: &str,
    message: Option<&str>,
    corrupt: bool,
    verifying: bool,
    input: &Entity<InputState>,
    on_unlock: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut card = v_flex()
        .gap_3()
        .p_6()
        .w(gpui_kit::px(360.))
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Profile locked"),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "{label} needs its PIN before its history and settings load."
                )),
        );
    if corrupt {
        card = card.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("This profile's stored PIN data is damaged, so nothing can unlock it. Remove or fix the pin_phc entry in this profile's profile.json, or unlock another profile and reset the PIN from Settings → Profiles."),
        );
    } else {
        card = card.child(Input::new(input).id("pin-gate-input")).child(
            div().child(
                Button::new("pin-gate-unlock")
                    .primary()
                    .label(if verifying { "CHECKING…" } else { "UNLOCK" })
                    .on_click(move |_, window, cx| on_unlock(window, cx)),
            ),
        );
    }
    if let Some(message) = message {
        card = card.child(
            div()
                .text_sm()
                .text_color(cx.theme().primary)
                .child(message.to_string()),
        );
    }
    div()
        .flex_1()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(card)
}

/// One read-only settings row: label + current effective value.
fn row(label: &str, value: &str, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(value.to_string()),
        )
}

/// One editable row: label + retained text input.
fn edit_row(label: &str, input: &Entity<InputState>, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(div().flex_1().min_w_0().child(Input::new(input)))
}

/// One cycle/toggle row: label + small button showing the current
/// value, invoking `on_click` (issue #55 rows reuse the existing
/// quality/playback cycle-button pattern).
fn cycle_row(
    id: &'static str,
    label: &str,
    value: String,
    on_click: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(
            // Cycle values are visible button labels: caps at render
            // (the label fns keep their sentence-case strings).
            Button::new(id)
                .small()
                .label(value.to_uppercase())
                .on_click(move |_, window, cx| on_click(window, cx)),
        )
}

/// Subtitle-delay stepper row (issue #55): "-" / value / "+"
/// buttons stepping the stored default in 0.5s steps.
fn subtitle_delay_row(
    value: String,
    on_down: SettingsHandler,
    on_up: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Subtitle delay"),
        )
        .child(
            Button::new("settings-subtitle-delay-down")
                .small()
                .label("-")
                .tooltip("Subtitles earlier (0.5s)")
                .accessibility_label("Subtitles earlier (0.5s)")
                .on_click(move |_, window, cx| on_down(window, cx)),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(value),
        )
        .child(
            Button::new("settings-subtitle-delay-up")
                .small()
                .label("+")
                .tooltip("Subtitles later (0.5s)")
                .accessibility_label("Subtitles later (0.5s)")
                .on_click(move |_, window, cx| on_up(window, cx)),
        )
}

/// Frame panel chrome (issue #80 B7f, from `settings.svg`): secondary
/// fill, border, rounded-lg, `p_5` (SVG panel padding measures 18px;
/// `p_5` is the nearest scale step). Callers append rows.
fn frame_panel(title: &str, cx: &mut App) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_3()
        .p_5()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_size(rems(0.9375))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
}

/// Retained-section panel wrap (issue #80 B7f): the existing bordered
/// row cards grouped inside one secondary/border/rounded panel, so
/// the code sections keep their rows verbatim under frame chrome.
fn retained_panel(cx: &mut App) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
}

/// One frame summary row: label + sublabel left (flex_1), pill right.
fn frame_row(
    label: &str,
    sublabel: &str,
    pill: gpui_kit::AnyElement,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(cx.theme().foreground)
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(sublabel.to_string()),
                ),
        )
        .child(pill)
}

/// Frame value pill (issue #80 B7f, `settings.svg` pills: dark fill,
/// border, amber text): a bordered secondary wrapper div carrying a
/// ghost small button with primary text, so the pill colours are
/// exact at rest (wrapper pattern precedent: the player Back scrim).
fn frame_pill(
    id: &'static str,
    label: String,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut App,
) -> gpui_kit::AnyElement {
    div()
        .rounded_md()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            Button::new(id)
                .ghost()
                .small()
                .label(label)
                .text_color(cx.theme().primary)
                .on_click(on_click),
        )
        .into_any_element()
}

/// Scroll-to + focus handler for a frame pill targeting a retained
/// edit row (issue #80 B7f): the row carries a [`ScrollAnchor`] bound
/// to the page scroll handle; clicking scrolls it to the viewport
/// top on the next frame and focuses its input.
fn scroll_and_focus(
    anchor: ScrollAnchor,
    input: Entity<InputState>,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window: &mut Window, cx: &mut App| {
        anchor.scroll_to(window, cx);
        // `Focusable::focus_handle` + `FocusHandle::focus` is the
        // shell's input-focus idiom (app.rs pin-gate/search focus).
        let handle = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
        handle.focus(window, cx);
    }
}

/// Wrap a retained row as a scroll target: element id plus the
/// [`ScrollAnchor`] the frame pills scroll to. `anchor_scroll` is a
/// `StatefulInteractiveElement` method (pinned gpui-pre
/// `elements/div.rs`), so it attaches after `.id()`.
fn anchored_row(id: &'static str, anchor: ScrollAnchor, row: impl IntoElement) -> impl IntoElement {
    div().id(id).anchor_scroll(Some(anchor)).child(row)
}

/// One §14 section heading with its short help text.
fn section_header(title: &str, help: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .pt_2()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(help.to_string()),
        )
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

/// VPN diagnostics line: detected state, or — when not connected —
/// the verbatim Up-adapter list so an exact name can be copied into
/// the VPN interface field above (desktop VPNs).
fn vpn_status(diag: &Diagnostics) -> String {
    if diag.vpn_connected {
        let ifaces = if diag.vpn_interfaces.is_empty() {
            "connected".to_string()
        } else {
            diag.vpn_interfaces.join(", ")
        };
        format!("Detected ({ifaces})")
    } else if diag.vpn_interfaces.is_empty() {
        if cfg!(any(target_os = "linux", target_os = "windows")) {
            "Not detected".to_string()
        } else {
            "Detection not implemented on this platform".to_string()
        }
    } else {
        format!(
            "Not detected (Up adapters: {})",
            diag.vpn_interfaces.join(", ")
        )
    }
}

/// Diagnostics snapshot rows (or the probing placeholder). The
/// moderation-status row lives under Security in `render`, not here.
fn render_diagnostics(diagnostics: Option<&Diagnostics>, cx: &mut App) -> impl IntoElement {
    let mut section = v_flex().gap_3();
    if let Some(diag) = diagnostics {
        let vpn = vpn_status(diag);
        let presence = |present: bool| if present { "Detected" } else { "Not detected" };
        section = section
            .child(row("Environment", &diag.headline(), cx))
            .child(row("Player (vlc)", presence(diag.player_present), cx))
            .child(row("Player (mpv)", presence(diag.mpv_present), cx))
            .child(row(
                "yt-dlp",
                diag.ytdlp_version.as_deref().unwrap_or("Not detected"),
                cx,
            ))
            .child(row(
                "ffmpeg",
                diag.ffmpeg_version.as_deref().unwrap_or("Not detected"),
                cx,
            ))
            .child(row("VPN", &vpn, cx))
            .child(row("WebView", &diag.webview_status, cx))
            .child(row("Torrent engine", &diag.torrent_status, cx))
            .child(row(
                "Moderation verdict cache",
                &format!("{} entries (in memory only)", diag.verdict_cache_entries),
                cx,
            ))
            .child(row("Watch history file", &diag.history_file, cx))
            .child(row("Watchlist file", &diag.watchlist_file, cx));
    } else {
        section = section.child(row("Environment", "Probing tools…", cx));
    }
    section
}

/// One small Storage-section button wired to the shell handler.
fn storage_button(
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

/// Two-step confirmation panel for a pending destructive storage
/// action (issue #68), mirroring the collection/profile panels.
fn storage_confirm_panel(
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
            "Removes only entries older than 24 hours under playr-remux/, playr-torrent/ and playr-moderation/, plus aged player-HTML and merged-download leftovers in the temp folder. Live sessions (younger than 24 hours) are kept. The same sweep also runs automatically at startup.",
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

/// The Storage section (issue #68): cache sizes from the background
/// diagnostics snapshot, the artwork cap field (saved with the form
/// above), confirmed clears/cleanup, and GUI backup/restore. The
/// page touches no filesystem beyond the cache-dir *path* display;
/// the shell executes and reports counts.
fn render_storage_section(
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
        .child(section_header(SECTION_TITLES[7], STORAGE_HELP, cx))
        .child(row("Artwork cache directory", &cache_dir_label, cx))
        .child(row("Artwork cache size", &artwork_size, cx))
        .child(edit_row("Artwork cache cap (MiB)", section.cap_input, cx))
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
        .child(row("TVMaze cache", &tvmaze_size, cx))
        .child(row("Provisioned tools cache", &tools_size, cx))
        .child(edit_row("Backup file", section.backup_input, cx))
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
    body
}

/// Generic On/Off toggle label (issues #55/#62).
#[must_use]
pub const fn on_off_label(enabled: bool) -> &'static str {
    if enabled {
        "On"
    } else {
        "Off"
    }
}

/// Autoplay-next toggle label (issue #55).
#[must_use]
pub const fn autoplay_next_label(enabled: bool) -> &'static str {
    on_off_label(enabled)
}

/// Autoplay-next countdown label (issue #67): sanitized seconds,
/// with `0` named honestly as the immediate legacy behaviour.
#[must_use]
pub fn autoplay_countdown_label(secs: u32) -> String {
    let secs = sanitize_autoplay_countdown_secs(secs);
    if secs == 0 {
        "Immediate (0s)".to_string()
    } else {
        format!("{secs}s")
    }
}

/// Subtitle-size default label (issue #55), sanitized to `50..=300%`.
#[must_use]
pub fn subtitle_size_label(size: u32) -> String {
    format!("{}%", sanitize_subtitle_size(size))
}

/// Subtitle-delay default label (issue #55): snapped/clamped like
/// the player UI (`0.0s`, `+0.5s`, `-1.0s`).
#[must_use]
pub fn subtitle_delay_label(secs: f64) -> String {
    format_subtitle_offset(secs)
}

/// Frame heading block (`settings.svg` 12:798–801): eyebrow, H1,
/// subtitle — byte-exact frame copy.
fn frame_heading_block(cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child("PREFERENCES"),
        )
        .child(
            div()
                .text_size(rems(1.875))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Settings"),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Tune playback, library, and appearance for your setup."),
        )
}

/// Frame heading block + PLAYBACK/LIBRARY summary panels (issue #80
/// B7f, `settings.svg`): the heading leads the page; the panels are
/// summaries whose pills map 1:1 onto retained code rows (quality
/// cycle), scroll-and-focus retained edit rows (subtitles/library/
/// TMDB), or navigate (history). No Resume row (B6 A1) and no
/// APPEARANCE panel (A2/A3) — no such settings exist.
#[allow(
    clippy::too_many_arguments,
    reason = "one pill per retained row; the wiring is the point of this helper"
)]
fn frame_heading_and_panels(
    quality_label: String,
    on_cycle_quality: SettingsHandler,
    subtitle_pill_label: String,
    subtitle_anchor: ScrollAnchor,
    subtitle_input: Entity<InputState>,
    library_anchor: ScrollAnchor,
    library_input: Entity<InputState>,
    tmdb_anchor: ScrollAnchor,
    tmdb_input: Entity<InputState>,
    on_select_page: SelectHandler,
    cx: &mut App,
) -> impl IntoElement {
    let quality_on_click = on_cycle_quality.clone();
    let on_cycle_quality_pill =
        move |_event: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            quality_on_click(window, cx);
        };
    let review_select = on_select_page.clone();
    let on_review = move |_event: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
        review_select(Page::History, window, cx);
    };
    v_flex()
        .gap_4()
        .child(frame_heading_block(cx))
        // (b) Frame summary panels: PLAYBACK + LIBRARY side by side.
        // No Resume row (B6 A1) and no APPEARANCE panel (A2/A3). The
        // quality pill is the 1:1 mapping (same `settings-quality`
        // id and cycle handler; the retained duplicate is removed).
        .child(
            h_flex()
                .items_stretch()
                .gap_3()
                .child(
                    frame_panel("PLAYBACK", cx)
                        .child(frame_row(
                            "Video quality",
                            "Choose an automatic quality",
                            frame_pill(
                                "settings-quality",
                                quality_label,
                                on_cycle_quality_pill,
                                cx,
                            ),
                            cx,
                        ))
                        .child(frame_row(
                            "Subtitles",
                            "Default subtitle preference",
                            frame_pill(
                                "settings-frame-subtitles",
                                subtitle_pill_label,
                                scroll_and_focus(subtitle_anchor, subtitle_input),
                                cx,
                            ),
                            cx,
                        )),
                )
                .child(
                    frame_panel("LIBRARY", cx)
                        .child(frame_row(
                            "Local folders",
                            "Manage media sources",
                            frame_pill(
                                "settings-frame-library",
                                "MANAGE".to_string(),
                                scroll_and_focus(library_anchor, library_input),
                                cx,
                            ),
                            cx,
                        ))
                        .child(frame_row(
                            "Search providers",
                            "Catalog and link sources",
                            frame_pill(
                                "settings-frame-discovery",
                                "CONFIGURE".to_string(),
                                scroll_and_focus(tmdb_anchor, tmdb_input),
                                cx,
                            ),
                            cx,
                        ))
                        .child(frame_row(
                            "Playback history",
                            "Tracking preferences",
                            frame_pill(
                                "settings-frame-history",
                                "REVIEW".to_string(),
                                on_review,
                                cx,
                            ),
                            cx,
                        )),
                ),
        )
}

/// Retained Playback + Subtitles panel (issue #80 B7f): every code
/// row in code order with handlers unchanged; the quality row lives
/// in the frame panel instead (no duplicate here).
#[allow(
    clippy::too_many_arguments,
    reason = "one row per settings handler; grouping would hide the wiring"
)]
fn retained_playback_panel(
    settings: &UserSettings,
    player_input: &Entity<InputState>,
    subtitle_input: &Entity<InputState>,
    subtitle_anchor: ScrollAnchor,
    on_cycle_playback: SettingsHandler,
    on_toggle_autoplay: SettingsHandler,
    on_cycle_autoplay_countdown: SettingsHandler,
    on_cycle_subtitle_size: SettingsHandler,
    on_subtitle_delay_down: SettingsHandler,
    on_subtitle_delay_up: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    retained_panel(cx)
        .child(section_header(SECTION_TITLES[1], PLAYBACK_HELP, cx))
        .child(edit_row("Default player", player_input, cx))
        .child(cycle_row(
            "settings-playback",
            "Playback",
            settings.playback_mode.label().to_string(),
            on_cycle_playback,
            cx,
        ))
        .child(cycle_row(
            "settings-autoplay-next",
            "Autoplay next episode",
            autoplay_next_label(settings.autoplay_next_episode).to_string(),
            on_toggle_autoplay,
            cx,
        ))
        .child(cycle_row(
            "settings-autoplay-countdown",
            "Autoplay countdown",
            autoplay_countdown_label(settings.autoplay_countdown_secs),
            on_cycle_autoplay_countdown,
            cx,
        ))
        .child(section_header(SECTION_TITLES[2], SUBTITLES_HELP, cx))
        .child(anchored_row(
            "settings-row-subtitle-language",
            subtitle_anchor,
            edit_row("Subtitle language", subtitle_input, cx),
        ))
        .child(cycle_row(
            "settings-subtitle-size",
            "Subtitle size",
            subtitle_size_label(settings.subtitle_size),
            on_cycle_subtitle_size,
            cx,
        ))
        .child(subtitle_delay_row(
            subtitle_delay_label(settings.subtitle_delay_secs),
            on_subtitle_delay_down,
            on_subtitle_delay_up,
            cx,
        ))
}

/// Render Settings with editable preferences and diagnostics.
#[allow(
    clippy::too_many_arguments,
    reason = "Settings page wiring in one signature: UserSettings, six retained edit inputs (player/subtitle/library/yt-dlp/TMDB/VPN), diagnostics/profiles/storage sections, the save/cycle/toggle SettingsHandlers for its rows, page_scroll, and select handler"
)]
pub fn render(
    settings: &UserSettings,
    player_input: &Entity<InputState>,
    subtitle_input: &Entity<InputState>,
    library_input: &Entity<InputState>,
    ytdlp_input: &Entity<InputState>,
    tmdb_input: &Entity<InputState>,
    vpn_input: &Entity<InputState>,
    diagnostics: Option<&Diagnostics>,
    profiles: &ProfilesSection<'_>,
    storage: &StorageSection<'_>,
    on_save: SettingsHandler,
    on_cycle_quality: SettingsHandler,
    on_cycle_playback: SettingsHandler,
    on_toggle_autoplay: SettingsHandler,
    on_cycle_autoplay_countdown: SettingsHandler,
    on_toggle_hash_duplicates: SettingsHandler,
    on_cycle_subtitle_size: SettingsHandler,
    on_subtitle_delay_down: SettingsHandler,
    on_subtitle_delay_up: SettingsHandler,
    page_scroll: ScrollHandle,
    on_select_page: SelectHandler,
    cx: &mut App,
) -> impl IntoElement {
    // Frame quality display (issue #80 B7f): `AUTO` iff the stored
    // cap is the best-available variant (`quality_cap: None`, the
    // old "Best available" label); a cap renders caps-transformed.
    let quality_label = settings.quality_cap.map_or_else(
        || "AUTO".to_string(),
        |cap| format!("{cap}p cap").to_uppercase(),
    );
    // Derived Subtitles pill (B6 A4): the retained subtitle-language
    // field's current value, caps-transformed; blank reads `OFF`.
    let subtitle_value = subtitle_input.read(cx).value().trim().to_string();
    let subtitle_pill_label = if subtitle_value.is_empty() {
        "OFF".to_string()
    } else {
        subtitle_value.to_uppercase()
    };
    // Scroll targets for the frame pills: one anchor per retained
    // edit row, all bound to the page scroll handle (crate
    // `ScrollAnchor::for_handle` in pinned gpui-pre
    // `elements/div.rs`; the anchor form reaches rows nested inside
    // the page, unlike child indexes).
    let subtitle_anchor = ScrollAnchor::for_handle(page_scroll.clone());
    let library_anchor = ScrollAnchor::for_handle(page_scroll.clone());
    let tmdb_anchor = ScrollAnchor::for_handle(page_scroll.clone());

    let mut page = v_flex().gap_4().p_6();
    page = page.child(frame_heading_and_panels(
        quality_label,
        on_cycle_quality,
        subtitle_pill_label,
        subtitle_anchor.clone(),
        subtitle_input.clone(),
        library_anchor.clone(),
        library_input.clone(),
        tmdb_anchor.clone(),
        tmdb_input.clone(),
        on_select_page,
        cx,
    ));

    // Profiles (issue #57): they decide whose history/settings the
    // rest of this page edits.
    page = page.child(render_profiles(profiles, cx));

    // Retained editable preferences (issue #80 B7f): every code row
    // survives below the frame panels, in code order, with handlers
    // and inputs unchanged — only the quality row moved up into the
    // frame PLAYBACK panel (no duplicate). Playback + Subtitles
    // share one retained panel; the frame pills' scroll targets
    // (subtitle language, library folders, TMDB key) carry anchors.
    page = page.child(retained_playback_panel(
        settings,
        player_input,
        subtitle_input,
        subtitle_anchor,
        on_cycle_playback,
        on_toggle_autoplay,
        on_cycle_autoplay_countdown,
        on_cycle_subtitle_size,
        on_subtitle_delay_down,
        on_subtitle_delay_up,
        cx,
    ));

    page = page.child(
        retained_panel(cx)
            .child(section_header(SECTION_TITLES[3], LIBRARY_HELP, cx))
            .child(anchored_row(
                "settings-row-library-folders",
                library_anchor,
                edit_row("Library folders", library_input, cx),
            ))
            .child(cycle_row(
                "settings-hash-duplicates",
                "Hash duplicate candidates",
                on_off_label(settings.hash_duplicates).to_string(),
                on_toggle_hash_duplicates,
                cx,
            )),
    );

    page = page.child(
        retained_panel(cx)
            .child(section_header(SECTION_TITLES[4], DISCOVERY_HELP, cx))
            .child(anchored_row(
                "settings-row-tmdb-key",
                tmdb_anchor,
                edit_row("TMDB API key", tmdb_input, cx),
            )),
    );

    // Network, then Save immediately after it (code position kept).
    page = page
        .child(
            retained_panel(cx)
                .child(section_header(SECTION_TITLES[5], NETWORK_HELP, cx))
                .child(edit_row("yt-dlp binary", ytdlp_input, cx))
                .child(edit_row("VPN interface", vpn_input, cx)),
        )
        .child(
            div().child(
                Button::new("settings-save")
                    .primary()
                    .label("SAVE SETTINGS")
                    .on_click(move |_, window, cx| on_save(window, cx)),
            ),
        )
        .child(section_header(SECTION_TITLES[6], SECURITY_HELP, cx))
        // Locked indicator, not a toggle: normal users cannot disable
        // adult filtering (STRICT mode). Only the machine admin can
        // override, via the moderation env (see the Security help above).
        .child(row("Adult blocking", &adult_blocking_status(), cx));

    // Moderation diagnostics row, grouped under Security (moved out of
    // the diagnostics snapshot block).
    if let Some(diag) = diagnostics {
        page = page.child(row("Adult-content blocking", &diag.moderation_status, cx));
    }

    page = page
        .child(retained_panel(cx).child(render_storage_section(storage, diagnostics, cx)))
        .child(
            retained_panel(cx)
                .child(section_header(SECTION_TITLES[8], DIAGNOSTICS_HELP, cx))
                .child(render_diagnostics(diagnostics, cx)),
        );

    page
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn section_titles_are_in_s14_order_without_general() {
        assert_eq!(
            SECTION_TITLES,
            [
                "Profiles",
                "Playback",
                "Subtitles",
                "Library",
                "Discovery",
                "Network",
                "Security",
                "Storage",
                "Diagnostics",
            ]
        );
    }

    /// Every factual caveat from the former single help paragraph (plus
    /// the trailing diagnostics note) survives the split, under some
    /// section's help text.
    #[test]
    fn split_help_preserves_every_caveat() {
        let all = [
            PROFILES_HELP,
            PLAYBACK_HELP,
            SUBTITLES_HELP,
            LIBRARY_HELP,
            DISCOVERY_HELP,
            NETWORK_HELP,
            SECURITY_HELP,
            STORAGE_HELP,
            DIAGNOSTICS_HELP,
        ]
        .join("\n");
        for needle in [
            "split on whitespace, so quoted paths with spaces will break",
            "Quality cycles Auto → 720p → 1080p → 2160p",
            "Integrated only → Integrated + VLC fallback → Always external",
            "PLAYR_VISTORA_WAYLAND=1",
            "integrated player is unavailable",
            "Subtitle language applies to torrent plays only",
            "overrides any per-title remembered choice",
            "Library folders are separated by “;” and override PLAYR_LIBRARY while set",
            "stored in plaintext in vistora-settings.json",
            "TMDB_API_KEY environment variable works too, and a saved key here wins over it",
            "A custom yt-dlp binary disables the managed-copy fallback",
            "blank auto-detects tun*/wg* and known desktop VPN adapters",
            "Adult blocking is always on and cannot be turned off here",
            "blocked in search, library, history and playback, even when a search asks for it",
            "PLAYR_MODERATION_ADMIN=1 environment variable (for support use)",
            "blocked-sources.txt next to the settings file and is admin-edited",
            "“Report adult content” on the details page",
            "probes via `sh` on Windows, so “not detected” there can be a false negative",
            "magnet playback stays behind the embedded engine's VPN gate",
            "`playr doctor` prints the same diagnostics in the terminal",
            "Switching saves the choice and restarts Vistora",
            "The default profile is this install's existing data and can never be deleted",
        ] {
            assert!(all.contains(needle), "help lost caveat: {needle}");
        }
    }

    #[test]
    fn caveats_live_under_their_owning_section() {
        assert!(PLAYBACK_HELP.contains("PLAYR_VISTORA_WAYLAND=1"));
        assert!(SUBTITLES_HELP.contains("torrent plays only"));
        assert!(LIBRARY_HELP.contains("PLAYR_LIBRARY"));
        assert!(DISCOVERY_HELP.contains("plaintext"));
        assert!(NETWORK_HELP.contains("managed-copy fallback"));
        assert!(SECURITY_HELP.contains("PLAYR_MODERATION_ADMIN=1"));
        assert!(DIAGNOSTICS_HELP.contains("playr doctor"));
    }

    #[test]
    fn pin_status_labels_cover_every_state() {
        assert_eq!(pin_status_label(PinStatus::Unprotected), "No PIN");
        assert_eq!(pin_status_label(PinStatus::Protected), "PIN protected");
        assert_eq!(pin_status_label(PinStatus::Corrupt), "PIN damaged");
    }

    #[test]
    fn issue55_playback_row_labels_reflect_stored_values() {
        assert_eq!(autoplay_next_label(true), "On");
        assert_eq!(autoplay_next_label(false), "Off");
        assert_eq!(autoplay_countdown_label(0), "Immediate (0s)");
        assert_eq!(autoplay_countdown_label(10), "10s");
        assert_eq!(autoplay_countdown_label(999), "30s");
        assert_eq!(subtitle_size_label(100), "100%");
        assert_eq!(subtitle_size_label(0), "50%");
        assert_eq!(subtitle_size_label(999), "300%");
        assert_eq!(subtitle_delay_label(0.0), "0.0s");
        assert_eq!(subtitle_delay_label(-1.5), "-1.5s");
        assert_eq!(subtitle_delay_label(99.0), "+10.0s");
    }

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
    fn storage_help_states_cap_clears_sweep_and_backup_scope() {
        // Issue #68: the help must not claim "no manual clear" any
        // more, and must name the containment/backup limits.
        assert!(!STORAGE_HELP.contains("no manual clear"), "{STORAGE_HELP}");
        for needle in [
            "default 512 MiB; 16–8192 MiB",
            "only this app's own cache files",
            "never history, settings, watchlist or media",
            "older than 24 hours",
            "also runs automatically at startup",
            "API keys and PIN material stripped",
            "active profile only",
        ] {
            assert!(STORAGE_HELP.contains(needle), "STORAGE_HELP lost: {needle}");
        }
        assert!(DIAGNOSTICS_HELP.contains("last integrated-player build outcome"));
        assert!(DIAGNOSTICS_HELP.contains("live engine stats"));
    }

    #[test]
    fn artwork_cache_label_formats_snapshot_values() {
        assert_eq!(artwork_cache_label(Some(123)), "123 B");
        assert_eq!(artwork_cache_label(Some(0)), "0 B");
        assert_eq!(artwork_cache_label(None), "Not created yet");
    }
}
