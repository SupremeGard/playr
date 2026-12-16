//! Profiles section for the Settings page (issue #57): the profile
//! list and row actions, and the create-profile form. Rename, delete
//! and PIN panels live in `confirmations` and `pin`; the shell owns
//! all profile state and filesystem effects.

use std::rc::Rc;

use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div};

use crate::vistora::services::profile_service::{Avatar, Profile};
use crate::vistora::theme::avatar_color;

use super::confirmations;
use super::pin::{self, pin_status_label};
use super::section;

/// Profile management help (issue #57): what is separate, what switching
/// actually does, and what is cosmetic.
pub(super) const PROFILES_HELP: &str = "Each profile keeps its own watch history, watchlist, search recents and settings. The default profile is this install's existing data and can never be deleted. Switching saves the choice and restarts Vistora — playback stops and the new profile's state loads. Display names and the bundled avatar colours are cosmetic; a profile's slug is permanent in this version. A profile may also have a PIN (hashed with Argon2id, never stored in plaintext): a PIN-protected profile asks for its PIN at startup before any of its history or settings load, and wrong PINs are throttled with a growing wait that resets on restart. The PIN only gates this app — the profile files themselves are not encrypted, so anyone with access to the files can remove a PIN from profile.json.";
/// Profile-row actions (issue #57). The page only dispatches; the shell
/// reads its retained inputs and calls `profile_service` — this page never
/// touches profile state or the filesystem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProfileAction {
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
/// Profile action callback (shell owns state and filesystem).
pub(crate) type ProfileActionHandler = Rc<dyn Fn(ProfileAction, &mut Window, &mut App)>;

/// Everything the Profiles section renders, bundled so the page signature
/// stays readable (issue #57). All state is owned by the shell.
pub(crate) struct ProfilesSection<'a> {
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
pub(super) fn render_profiles(section: &ProfilesSection<'_>, cx: &mut App) -> impl IntoElement {
    let mut body = v_flex().gap_3().child(section::section_header(
        section::SECTION_TITLES[0],
        PROFILES_HELP,
        cx,
    ));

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
        body = body.child(confirmations::profile_rename_panel(section, target, cx));
    }
    if let Some(target) = section.delete_target {
        body = body.child(confirmations::profile_delete_panel(section, target, cx));
    }
    if let Some(target) = section.pin_target {
        body = body.child(pin::profile_pin_panel(section, target, cx));
    }
    body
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
    confirmations::profile_panel_shell("Create profile".to_string(), cx)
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
                .child(confirmations::action_button(
                    "profile-create",
                    "Create profile",
                    confirmations::ActionButtonKind::Primary,
                    ProfileAction::Create,
                    &section.on_action,
                )),
        )
}
