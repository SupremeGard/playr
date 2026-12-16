//! PIN surfaces for the Settings page (issue #58): the profile-row
//! PIN status label, the per-profile PIN panel, and the boot PIN
//! gate shown instead of the shell until a PIN verifies.

use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{App, Entity, IntoElement, ParentElement as _, Styled as _, div};

use crate::vistora::services::profile_service::PinStatus;

use super::SettingsHandler;
use super::confirmations;
use super::profiles::{ProfileAction, ProfilesSection};

/// Human-readable PIN status for a profile row (issue #58).
#[must_use]
pub(crate) const fn pin_status_label(status: PinStatus) -> &'static str {
    match status {
        PinStatus::Unprotected => "No PIN",
        PinStatus::Protected => "PIN protected",
        PinStatus::Corrupt => "PIN damaged",
    }
}
/// PIN panel for the pending target (issue #58): the fields offered follow
/// the profile's stored status — set (unprotected), change/remove with the
/// current PIN (protected), or reset (corrupt block). The shell reads the
/// masked inputs and calls `profile_service`; PINs are never displayed or
/// echoed back here.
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
    buttons = buttons.child(confirmations::action_button(
        "profile-pin-cancel",
        "Cancel",
        confirmations::ActionButtonKind::Ghost,
        ProfileAction::CancelPin,
        &section.on_action,
    ));
    panel.child(buttons)
}
/// Inputs for [`render_pin_gate`], bundled so the lock-screen entry
/// point stays within the argument budget: the locked profile label,
/// optional status message, corrupt/verifying state, retained PIN
/// field, and the shell-owned unlock handler.
pub(crate) struct PinGateInputs<'a> {
    /// Label of the profile whose PIN gate is showing.
    pub(crate) label: &'a str,
    /// Optional status/error message under the card.
    pub(crate) message: Option<&'a str>,
    /// Whether the stored PIN data is damaged (fail-closed, no input).
    pub(crate) corrupt: bool,
    /// Whether a PIN check is in flight.
    pub(crate) verifying: bool,
    /// Retained PIN input field.
    pub(crate) input: &'a Entity<InputState>,
    /// Unlock-attempt handler.
    pub(crate) on_unlock: SettingsHandler,
}

/// Boot PIN gate (issue #58): a full-surface lock screen shown instead of
/// the shell until the active profile's PIN verifies. Presentational only
/// — the shell owns the input, the throttle, and every load deferred
/// behind this gate. A corrupt credential shows no input at all (nothing
/// can verify against it; it fails closed).
pub(crate) fn render_pin_gate(inputs: &PinGateInputs<'_>, cx: &mut App) -> impl IntoElement {
    let label = inputs.label;
    let message = inputs.message;
    let corrupt = inputs.corrupt;
    let verifying = inputs.verifying;
    let input = inputs.input;
    let on_unlock = inputs.on_unlock.clone();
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
