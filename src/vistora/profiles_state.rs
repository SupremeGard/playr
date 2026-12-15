//! Profiles/PIN state (issue #84 slices 10/18/26/31: extracted from
//! `VistoraView`; verify/spawn/unlock sequencing stays in app.rs).

use std::time::Instant;

use gpui_kit::component::input::InputState;
use gpui_kit::Entity;

use super::services::profile_service::{self, Avatar, PinThrottle, PinVerify, Profile};

/// Boot PIN-gate state (issue #58): which profile is locked, the in-memory
/// attempt throttle, and the generic surface message. Holds no credential
/// material — verification re-reads the stored Argon2id PHC via
/// `profile_service::verify_pin`.
pub(crate) struct PinGateState {
    pub(crate) slug: String,
    pub(crate) label: String,
    pub(crate) corrupt: bool,
    pub(crate) throttle: PinThrottle,
    pub(crate) message: Option<String>,
    /// A background verification is in flight (issue #58 follow-up):
    /// repeat submits are ignored until it completes, so the Argon2id
    /// hash never runs on the UI thread.
    pub(crate) verifying: bool,
}

impl PinGateState {
    /// State the throttle refusal at `now` (issue #58): when the
    /// backoff is still running, set the generic wait message and
    /// return the whole seconds remaining (rounded up); otherwise
    /// return `None` and leave the message untouched.
    pub(crate) fn throttled_message(&mut self, now: std::time::Instant) -> Option<u64> {
        let retry_after = self.throttle.retry_after(now);
        if retry_after.is_zero() {
            return None;
        }
        let secs = retry_after.as_secs() + u64::from(retry_after.subsec_millis() > 0);
        self.message = Some(format!(
            "Too many incorrect attempts. Try again in {secs}s."
        ));
        Some(secs)
    }

    /// Mark a background verification in flight and clear any stale
    /// gate message (issue #58).
    pub(crate) fn begin_verifying(&mut self) {
        self.verifying = true;
        self.message = None;
    }

    /// Apply a finished verification outcome to the gate (issue #58).
    ///
    /// The shell handles the unlock arms (`Correct`/`Unprotected`)
    /// before delegating here, so those arms change nothing. An
    /// incorrect PIN records a throttle failure; a corrupt credential
    /// block locks the gate permanently. Errors (containment/IO
    /// trouble verifying) stay behind the same generic message with no
    /// throttle escalation, so service detail — which could carry
    /// credential material — never reaches the surface.
    pub(crate) fn apply_failure_outcome(
        &mut self,
        result: &super::services::error::Result<PinVerify>,
    ) {
        match result {
            Ok(PinVerify::Incorrect) => {
                self.verifying = false;
                self.throttle.record_failure(Instant::now());
                self.message = Some(profile_service::PIN_INCORRECT_MESSAGE.to_string());
            }
            Ok(PinVerify::Corrupt) => {
                self.verifying = false;
                self.corrupt = true;
                self.message =
                    Some("This profile's PIN data is damaged and it stays locked.".to_string());
            }
            Err(_) => {
                self.verifying = false;
                self.message = Some(profile_service::PIN_INCORRECT_MESSAGE.to_string());
            }
            Ok(PinVerify::Correct | PinVerify::Unprotected) => {}
        }
    }
}

/// Profiles/PIN-cluster state (issue #84 slice 10: extracted
/// verbatim from VistoraView; GPUI-spawning profile/PIN
/// methods stay on the shell for now).
pub(crate) struct ProfilesState {
    /// Active profile metadata (issue #57) for the topbar chip: display
    /// name/avatar loaded from the profile selected at boot.
    pub(crate) current_profile: Profile,
    /// Listed profiles (default first) and the count of non-conforming
    /// entries in `profiles/`, refreshed after every profile operation.
    pub(crate) profiles: Vec<Profile>,
    pub(crate) profiles_ignored: usize,
    /// Avatar choice applied to the next created profile.
    pub(crate) profile_new_avatar: Avatar,
    /// Retained profile form fields.
    pub(crate) profile_new_slug: Entity<InputState>,
    pub(crate) profile_new_name: Entity<InputState>,
    pub(crate) profile_rename_input: Entity<InputState>,
    pub(crate) profile_delete_input: Entity<InputState>,
    /// Pending rename/delete-confirmation targets (slug).
    pub(crate) profile_rename_target: Option<String>,
    pub(crate) profile_delete_target: Option<String>,
    /// Last profile-operation outcome (validation errors included).
    pub(crate) profile_message: Option<String>,
    /// Issue #51 fail-closed boot: `Some(message)` when the explicit
    /// profile (env or canonical settings) was invalid or its dir
    /// failed symlink containment. While set, no profile state is
    /// loaded or written this boot (history/watchlist/recents/settings
    /// saves are refused); the message is shown via `status`.
    pub(crate) profile_boot_error: Option<String>,
    /// Boot-resolved explicit profile (issue #85): `None` while
    /// boot-blocked; threaded into service calls from slice S1 on;
    /// `None` slug inside = default profile.
    pub(crate) profile_ctx: Option<crate::vistora::services::ProfileContext>,
    /// Issue #58 PIN gate: `Some` while the boot-selected profile is
    /// PIN-protected (or its credential block is corrupt) and unverified.
    /// While set, the gate surface replaces the shell and no profile
    /// history/settings/recents/watchlist load and no save runs — the
    /// same fail-closed shape as `profile_boot_error`, with an unlock
    /// path. Cleared only by a correct PIN (see `submit_pin_gate`).
    pub(crate) pin_gate: Option<PinGateState>,
    /// Retained masked PIN field for the boot gate.
    pub(crate) pin_gate_input: Entity<InputState>,
    /// Retained masked PIN-panel fields (Settings → Profiles, #58).
    pub(crate) profile_pin_current: Entity<InputState>,
    pub(crate) profile_pin_new: Entity<InputState>,
    pub(crate) profile_pin_confirm: Entity<InputState>,
    /// Pending PIN-panel target slug.
    pub(crate) profile_pin_target: Option<String>,
}

impl ProfilesState {
    /// Apply a freshly listed profile set (issue #84): replace the
    /// listed profiles and the ignored-entry count.
    pub(crate) fn apply_profile_list(&mut self, list: profile_service::ProfileList) {
        self.profiles = list.profiles;
        self.profiles_ignored = list.ignored_entries;
    }

    /// Advance the avatar choice for the next created profile (issue #84).
    pub(crate) const fn cycle_new_avatar(&mut self) {
        self.profile_new_avatar = self.profile_new_avatar.next();
    }

    /// Begin renaming `slug`, clearing any stale outcome message.
    pub(crate) fn begin_rename(&mut self, slug: String) {
        self.profile_rename_target = Some(slug);
        self.profile_message = None;
    }

    /// Begin deleting `slug`, clearing any stale outcome message.
    pub(crate) fn begin_delete(&mut self, slug: String) {
        self.profile_delete_target = Some(slug);
        self.profile_message = None;
    }

    /// Begin the PIN panel for `slug`, clearing any stale outcome message.
    pub(crate) fn begin_pin(&mut self, slug: String) {
        self.profile_pin_target = Some(slug);
        self.profile_message = None;
    }

    /// Cancel a pending rename, leaving the outcome message untouched.
    pub(crate) fn cancel_rename(&mut self) {
        self.profile_rename_target = None;
    }

    /// Cancel a pending delete, leaving the outcome message untouched.
    pub(crate) fn cancel_delete(&mut self) {
        self.profile_delete_target = None;
    }

    /// Cancel the pending PIN panel, leaving the outcome message untouched.
    pub(crate) fn cancel_pin_target(&mut self) {
        self.profile_pin_target = None;
    }

    /// Complete a rename of `slug`: close the panel and report it.
    pub(crate) fn complete_rename(&mut self, slug: &str) {
        self.profile_rename_target = None;
        self.profile_message = Some(format!("Renamed {slug}"));
    }

    /// Refuse a delete whose typed slug does not match the target.
    pub(crate) fn refuse_delete_mismatch(&mut self, slug: &str) {
        self.profile_message = Some(format!("Type {slug} exactly to delete it"));
    }

    /// Complete a delete of `slug`: close the panel and report it.
    pub(crate) fn complete_delete(&mut self, slug: &str) {
        self.profile_delete_target = None;
        self.profile_message = Some(format!("Deleted profile {slug}"));
    }

    /// Apply a successful PIN-panel operation: refresh the current
    /// profile when the panel targeted it, close the panel, and
    /// report `success` with the profile label.
    pub(crate) fn apply_pin_success(&mut self, profile: &Profile, success: &str) {
        if profile.slug == self.current_profile.slug {
            self.current_profile = profile.clone();
        }
        self.profile_pin_target = None;
        self.profile_message = Some(format!("{success} {}", profile.label()));
    }

    /// Take the pending PIN gate (issue #84): a correct PIN clears it
    /// for the unlock reload; a second take yields `None`.
    pub(crate) const fn take_pin_gate(&mut self) -> Option<PinGateState> {
        self.pin_gate.take()
    }

    /// Fail the boot closed (issue #84): record `message` as the boot
    /// error, clear the boot-resolved profile context (issue #85), and
    /// return it for the status surface.
    pub(crate) fn fail_boot(&mut self, message: String) -> String {
        self.profile_ctx = None;
        self.profile_boot_error = Some(message.clone());
        message
    }
}
