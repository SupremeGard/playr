use std::rc::Rc;

use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div};

use crate::services::profile_service::{PinStatus, Profile};

use super::SettingsHandler;
use super::confirmations;
use super::profiles::{ProfileAction, ProfilesSection};

pub(crate) type PinGateSwitchHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

#[must_use]
pub(crate) const fn pin_status_label(status: PinStatus) -> &'static str {
    match status {
        PinStatus::Unprotected => "No PIN",
        PinStatus::Protected => "PIN protected",
        PinStatus::Corrupt => "PIN damaged",
    }
}

fn pin_gate_switch_id(slug: &str) -> String {
    if slug.is_empty() {
        "pin-gate-switch-default".to_string()
    } else {
        format!("pin-gate-switch-{slug}")
    }
}

fn pin_gate_switch_label(profile: &Profile) -> String {
    if profile.is_default() {
        "Switch to Default".to_string()
    } else {
        format!("Switch to {}", profile.label())
    }
}

const fn corrupt_gate_copy(has_switch_targets: bool) -> &'static str {
    if has_switch_targets {
        "This profile's stored PIN data is damaged, so nothing can unlock it. Switch to another profile below, then reset this damaged PIN from Settings → Profiles, or fix the pin_phc entry in this profile's profile.json."
    } else {
        "This profile's stored PIN data is damaged, so nothing can unlock it. Fix the pin_phc entry in this profile's profile.json."
    }
}
pub(super) fn profile_pin_panel(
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
    let mut panel = confirmations::profile_panel_shell(format!("PIN for {label}"), cx).child(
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
    let reset_armed = status == PinStatus::Corrupt && section.pin_reset_armed;
    if reset_armed {
        panel = panel.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Reset damaged PIN? This replaces the damaged PIN data with a new PIN and unlocks the profile with it."),
        );
    }
    let buttons = if reset_armed {
        h_flex()
            .gap_2()
            .child(confirmations::action_button(
                "profile-pin-reset-confirm",
                "Confirm reset",
                confirmations::ActionButtonKind::Primary,
                ProfileAction::ConfirmPinReset,
                &section.on_action,
            ))
            .child(confirmations::action_button(
                "profile-pin-reset-cancel",
                "Cancel",
                confirmations::ActionButtonKind::Ghost,
                ProfileAction::CancelPinReset,
                &section.on_action,
            ))
    } else {
        let apply_label = match status {
            PinStatus::Protected => "Change PIN",
            PinStatus::Corrupt => "Reset PIN",
            PinStatus::Unprotected => "Set PIN",
        };
        let mut buttons = h_flex().gap_2().child(confirmations::action_button(
            "profile-pin-apply",
            apply_label,
            confirmations::ActionButtonKind::Primary,
            ProfileAction::ApplyPin,
            &section.on_action,
        ));
        if status.is_protected() {
            buttons = buttons.child(confirmations::action_button(
                "profile-pin-remove",
                "Remove PIN",
                confirmations::ActionButtonKind::Ghost,
                ProfileAction::RemovePin,
                &section.on_action,
            ));
        }
        buttons.child(confirmations::action_button(
            "profile-pin-cancel",
            "Cancel",
            confirmations::ActionButtonKind::Ghost,
            ProfileAction::CancelPin,
            &section.on_action,
        ))
    };
    panel.child(buttons)
}
pub(crate) struct PinGateInputs<'a> {
    pub(crate) label: &'a str,
    pub(crate) message: Option<&'a str>,
    pub(crate) corrupt: bool,
    pub(crate) verifying: bool,
    pub(crate) input: &'a Entity<InputState>,
    pub(crate) gated_slug: &'a str,
    pub(crate) profiles: &'a [Profile],
    pub(crate) on_unlock: SettingsHandler,
    pub(crate) on_switch: PinGateSwitchHandler,
}

pub(crate) fn render_pin_gate(inputs: &PinGateInputs<'_>, cx: &mut App) -> impl IntoElement {
    let label = inputs.label;
    let message = inputs.message;
    let corrupt = inputs.corrupt;
    let verifying = inputs.verifying;
    let input = inputs.input;
    let on_unlock = inputs.on_unlock.clone();
    let switch_targets: Vec<&Profile> = if corrupt {
        inputs
            .profiles
            .iter()
            .filter(|profile| profile.slug != inputs.gated_slug)
            .collect()
    } else {
        Vec::new()
    };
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
                .child(if corrupt {
                    format!("{label} is locked because its stored PIN data is damaged.")
                } else {
                    format!("{label} needs its PIN before its history and settings load.")
                }),
        );
    if corrupt {
        card = card.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(corrupt_gate_copy(!switch_targets.is_empty())),
        );
        if !switch_targets.is_empty() {
            let mut switches = v_flex().gap_2().child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("Switch to another profile"),
            );
            for profile in switch_targets {
                let on_switch = inputs.on_switch.clone();
                let slug = profile.slug.clone();
                switches = switches.child(
                    Button::new(pin_gate_switch_id(&profile.slug))
                        .small()
                        .label(pin_gate_switch_label(profile))
                        .on_click(move |_, window, cx| on_switch(&slug, window, cx)),
                );
            }
            card = card.child(switches);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_status_labels_cover_every_state() {
        assert_eq!(pin_status_label(PinStatus::Unprotected), "No PIN");
        assert_eq!(pin_status_label(PinStatus::Protected), "PIN protected");
        assert_eq!(pin_status_label(PinStatus::Corrupt), "PIN damaged");
    }
}
