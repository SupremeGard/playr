use std::rc::Rc;

use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, FocusHandle, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div,
};

use crate::services::profile_service::{Avatar, Profile};
use crate::state::settings_form_state::SettingsNavigationState;
use crate::theme::avatar_color;

use super::confirmations;
use super::pin::{self, pin_status_label};
use super::section;

pub(super) const PROFILES_HELP: &str = "Each profile keeps its own watch history, watchlist, search recents and settings. The default profile is this install's existing data and can never be deleted. Switching saves the choice and restarts Vistora — playback stops and the new profile's state loads. Display names and the bundled avatar colours are cosmetic; a profile's slug is permanent in this version. A profile may also have a PIN (hashed with Argon2id, never stored in plaintext): a PIN-protected profile asks for its PIN at startup before any of its history or settings load, and wrong PINs are throttled with a growing wait that resets on restart. The PIN only gates this app's UI — profile files are not encrypted, so anyone with filesystem access can bypass, remove or change a PIN, or corrupt profile metadata. Damaged PIN metadata fails closed at startup and can be reset from this panel after confirmation, or by fixing profile.json manually.";
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProfileAction {
    Create,
    NextAvatar,
    BeginRename(String),
    ApplyRename,
    CancelRename,
    BeginDelete(String),
    ConfirmDelete,
    CancelDelete,
    CycleAvatar(String),
    Switch(String),
    BeginPin(String),
    CancelPin,
    ApplyPin,
    ConfirmPinReset,
    CancelPinReset,
    RemovePin,
}
pub(crate) type ProfileActionHandler = Rc<dyn Fn(ProfileAction, &mut Window, &mut App)>;

pub(crate) struct ProfilesSection<'a> {
    pub profiles: &'a [Profile],
    pub current_slug: &'a str,
    pub ignored_entries: usize,
    pub new_avatar: Avatar,
    pub rename_target: Option<&'a str>,
    pub delete_target: Option<&'a str>,
    pub message: Option<&'a str>,
    pub new_slug_input: &'a Entity<InputState>,
    pub new_name_input: &'a Entity<InputState>,
    pub rename_input: &'a Entity<InputState>,
    pub delete_input: &'a Entity<InputState>,
    pub pin_target: Option<&'a str>,
    pub pin_reset_armed: bool,
    pub pin_current_input: &'a Entity<InputState>,
    pub pin_new_input: &'a Entity<InputState>,
    pub pin_confirm_input: &'a Entity<InputState>,
    pub on_action: ProfileActionHandler,
}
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

fn profile_row_actions(
    profile: &Profile,
    is_current: bool,
    on_action: &ProfileActionHandler,
    switch_focus: Option<&FocusHandle>,
) -> impl IntoElement {
    let mut actions: Vec<gpui_kit::AnyElement> = Vec::new();
    let slug = profile.slug.clone();
    if !is_current {
        let handler = Rc::clone(on_action);
        let target = slug.clone();
        let mut switch = Button::new(format!("profile-switch-{}", profile.slug))
            .small()
            .label("SWITCH & RESTART")
            .accessibility_label(format!("Switch to {}", profile.label()))
            .on_click(move |_, window, cx| {
                handler(ProfileAction::Switch(target.clone()), window, cx);
            });
        if let Some(focus) = switch_focus {
            switch = switch.track_focus(focus);
        }
        actions.push(switch.into_any_element());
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
    h_flex()
        .items_center()
        .gap_2()
        .flex_wrap()
        .children(actions)
}

fn profile_row(
    profile: &Profile,
    current_slug: &str,
    on_action: &ProfileActionHandler,
    switch_focus: Option<&FocusHandle>,
    cx: &mut App,
) -> impl IntoElement {
    let is_current = profile.slug == current_slug;

    h_flex()
        .items_center()
        .flex_wrap()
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
        .child(profile_row_actions(
            profile,
            is_current,
            on_action,
            switch_focus,
        ))
}

pub(super) fn render_profiles(section: &ProfilesSection<'_>, cx: &mut App) -> impl IntoElement {
    let switch_focus = SettingsNavigationState::profile_switch_focus(cx);
    let has_switch_target = section
        .profiles
        .iter()
        .any(|profile| profile.slug != section.current_slug);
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

    let mut focus_assigned = false;
    for profile in section.profiles {
        let row_focus = if !focus_assigned && profile.slug != section.current_slug {
            focus_assigned = true;
            switch_focus.as_ref()
        } else {
            None
        };
        body = body.child(profile_row(
            profile,
            section.current_slug,
            &section.on_action,
            row_focus,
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
    if !has_switch_target && let Some(focus) = switch_focus.as_ref() {
        return v_flex()
            .gap_3()
            .id("profiles-tab-content")
            .track_focus(focus)
            .role(gpui_kit::Role::Group)
            .aria_label("Profiles")
            .child(body)
            .into_any_element();
    }
    body.into_any_element()
}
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
