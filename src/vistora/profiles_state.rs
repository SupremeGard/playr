//! Profiles/PIN state (issue #84 slices 10/18/26/31: extracted from
//! `VistoraView`; verify/spawn/unlock sequencing stays in app.rs).

use std::time::Instant;

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::services::ProfileContext;
use super::services::collections_service::{self, Collection};
use super::services::command_palette;
use super::services::error::Result;
use super::services::profile_service::{
    self, Avatar, PinStatus, PinThrottle, PinVerify, Profile, ProfileList,
};
use super::services::ratings_service::{self, RatingItem};
use super::services::search_recents;
use super::services::settings_service::{self, UserSettings};
use super::services::visibility_service;
use super::services::watchlist_service::{self, WatchlistItem};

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

    /// Gate one PIN submit (#84: the busy/throttle preamble moved
    /// from the shell's `submit_pin_gate`). `Ready` marks the
    /// verification in flight (clearing any stale message) exactly
    /// as the shell did after reading the guess; `Throttled`
    /// states the wait via [`Self::throttled_message`].
    pub(crate) fn begin_submit(&mut self, now: Instant) -> PinSubmitGate {
        if self.corrupt || self.verifying {
            return PinSubmitGate::Busy;
        }
        if self.throttled_message(now).is_some() {
            return PinSubmitGate::Throttled;
        }
        self.begin_verifying();
        PinSubmitGate::Ready(self.slug.clone())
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
    pub(crate) fn apply_failure_outcome(&mut self, result: &Result<PinVerify>) {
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

/// Window-free result of the fail-closed boot formerly inline in
/// `VistoraView::new` (issue #84): it carries no `Window`, app
/// context, or GPUI entity — only the resolved settings, boot error,
/// profile context, PIN gate, current profile, profile list, and
/// the five gated initial loads. The shell destructures it into
/// locals so the entity wiring and kickoff tail stay unchanged.
pub(crate) struct BootPlan {
    /// Resolved settings (blanked to defaults carrying only the
    /// slug while PIN-locked; see [`ProfilesState::boot_plan_with`]).
    pub(crate) settings: UserSettings,
    /// `Some(message)` on a fail-closed boot error (issue #51).
    pub(crate) profile_boot_error: Option<String>,
    /// Boot-resolved explicit profile (issue #85): `None` while
    /// boot-blocked; `None` slug inside = default profile.
    pub(crate) profile_ctx: Option<ProfileContext>,
    /// State root captured once at boot (issue #85), carried even
    /// while boot-blocked (when `profile_ctx` is `None`) so the
    /// backup-path prefill and profile listings keep resolving
    /// against the boot root without env reads. `None` = unresolved
    /// (relative `playr` fallback).
    pub(crate) state_root: Option<std::path::PathBuf>,
    /// Tolerant profile slug for the boot-error backup prefill
    /// only (issue #85): the strict boot slug on success; on a
    /// fail-closed boot error the *tolerant* env selection captured
    /// by [`ProfilesState::boot_plan`] (invalid env folds to the
    /// default profile, exactly as the pre-existing prefill did).
    /// Never used to load or write profile state.
    pub(crate) fallback_slug: Option<String>,
    /// Issue #58 PIN gate: `Some` while the boot-selected profile
    /// is PIN-protected (or corrupt) and unverified.
    pub(crate) pin_gate: Option<PinGateState>,
    /// Active profile metadata for the topbar chip.
    pub(crate) current_profile: Profile,
    /// Listed profiles and the ignored-entry count.
    pub(crate) profile_list: ProfileList,
    /// Recent search queries, loaded only when the boot is ready.
    pub(crate) initial_recents: Vec<String>,
    /// Recent command ids, loaded only when the boot is ready.
    pub(crate) initial_recent_commands: Vec<String>,
    /// Visible watchlist rows, loaded only when the boot is ready.
    pub(crate) initial_watchlist: Vec<WatchlistItem>,
    /// Visible collections, loaded only when the boot is ready.
    pub(crate) initial_collections: Vec<Collection>,
    /// Visible rating rows, loaded only when the boot is ready.
    pub(crate) initial_ratings: Vec<RatingItem>,
}

/// Classification of a [`BootPlan`] (issue #84): a boot error takes
/// precedence over the PIN gate, which takes precedence over ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BootPhase {
    /// Fail-closed boot error (issue #51): nothing loaded.
    BootError,
    /// PIN-locked (issue #58): nothing loaded until unlock.
    Locked,
    /// Ready: gated loads ran from the boot-resolved context.
    Ready,
}

impl BootPlan {
    /// The boot phase: boot error first, then PIN lock, else ready.
    #[must_use]
    #[allow(
        dead_code,
        reason = "pure boot classification for tests and later shell slices; VistoraView::new destructures BootPlan into locals directly"
    )]
    pub(crate) const fn phase(&self) -> BootPhase {
        if self.profile_boot_error.is_some() {
            BootPhase::BootError
        } else if self.pin_gate.is_some() {
            BootPhase::Locked
        } else {
            BootPhase::Ready
        }
    }

    /// Whether the PIN gate is set (issue #58).
    #[must_use]
    #[allow(
        dead_code,
        reason = "pure boot classification for tests and later shell slices; VistoraView::new destructures BootPlan into locals directly"
    )]
    pub(crate) const fn pin_locked(&self) -> bool {
        self.pin_gate.is_some()
    }

    /// The backup-path prefill directory (issue #85): the
    /// boot-resolved profile's dir, or — only on boot error, when
    /// there is no ctx — the boot-captured tolerant fallback dir at
    /// the boot-captured root, preserving the prefill exactly (an
    /// invalid env folds to the default profile; a valid env slug
    /// whose boot failed for containment/canonical-file reasons
    /// still prefills that profile's dir). Storage actions
    /// themselves stay refused by the boot-error guard.
    #[must_use]
    pub(crate) fn backup_dir(&self) -> std::path::PathBuf {
        self.profile_ctx.as_ref().map_or_else(
            || {
                super::services::state_dir_at(
                    self.state_root.as_deref(),
                    self.fallback_slug.as_deref(),
                )
            },
            super::services::dto::ProfileContext::state_dir,
        )
    }

    /// Whether loads are gated: boot-blocked or PIN-locked.
    #[must_use]
    #[allow(
        dead_code,
        reason = "pure boot classification for tests and later shell slices; VistoraView::new destructures BootPlan into locals directly"
    )]
    pub(crate) const fn gated(&self) -> bool {
        self.profile_boot_error.is_some() || self.pin_locked()
    }
}

/// Run `load` for `ctx` unless `blocked` or `ctx` is absent, in
/// which case return the default — the fail-closed boot gate for
/// the five initial loads (issues #51/#58).
fn gated<T: Default>(
    blocked: bool,
    ctx: Option<&ProfileContext>,
    load: impl FnOnce(&ProfileContext) -> T,
) -> T {
    if blocked {
        T::default()
    } else {
        ctx.map_or_else(T::default, load)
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
    pub(crate) profile_ctx: Option<ProfileContext>,
    /// State root captured once at boot (issue #85), retained even
    /// while boot-blocked so profile operations and tolerant
    /// fallbacks resolve against the boot root, never the env.
    pub(crate) state_root: Option<std::path::PathBuf>,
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
    /// Display-moderation policy captured once at boot (issue #83;
    /// #84: moved from a standalone `VistoraView` field — every
    /// load/filter path already threads profile state).
    pub(crate) visibility: visibility_service::VisibilityPolicy,
}

/// Outcome of [`PinGateState::begin_submit`] (#84).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PinSubmitGate {
    /// Corrupt gate or a verification already in flight: silent.
    Busy,
    /// Throttle backoff running (message stated): the shell clears
    /// the refused guess and notifies.
    Throttled,
    /// Submit approved: verifying is marked and the slug is the
    /// gated profile to verify against.
    Ready(String),
}

/// Which service operation the Settings PIN panel needs (#84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PinPanelOp {
    /// Set (unprotected) or reset (corrupt): both are `set_pin`.
    Set,
    /// Change for a protected profile (current PIN required).
    Change,
}

impl ProfilesState {
    /// Resolve the fail-closed boot plan from the real environment
    /// (issues #84/#83): capture the state root once (issue #85),
    /// load the boot settings, the boot profile (with the
    /// metadata-less fallback), and the profile list against it,
    /// then defer every decision to [`Self::boot_plan_with`], which
    /// derives the `ProfileContext` from the captured root exactly
    /// once. The display-moderation policy is the shell's captured
    /// copy, so boot never re-reads the environment (issue #83).
    pub(crate) fn boot_plan(visibility: visibility_service::VisibilityPolicy) -> BootPlan {
        // Boot boundary (issue #85): capture the state root from the
        // environment exactly once here, then thread it through the
        // boot settings load, the boot profile/list reads, and the
        // derived `ProfileContext`. No service re-reads env afterwards.
        let state_root = ProfileContext::capture_state_root_from_env();
        let boot = settings_service::load_for_boot(state_root.as_deref());
        let slug = boot
            .as_ref()
            .ok()
            .map_or_else(String::new, |settings| settings.profile.clone());
        let boot_profile = profile_service::load(state_root.as_deref(), &slug)
            .unwrap_or_else(|_| Profile::new(&slug));
        let profile_list = profile_service::list(state_root.as_deref());
        let mut plan = Self::boot_plan_with(
            boot,
            boot_profile,
            profile_list,
            visibility,
            state_root.clone(),
        );
        if plan.profile_boot_error.is_some() {
            // Boot-error prefill only (issue #85): capture the
            // tolerant env selection once, at this same boot
            // boundary, so the shell never calls `env_profile`
            // itself. Strict fail-closed state handling is unchanged:
            // the tolerant slug only prefills the backup path field.
            plan.fallback_slug = crate::history::env_profile();
        }
        plan
    }

    /// Pure boot core (issue #84): the fail-closed middle formerly
    /// inline in `VistoraView::new`, over injected boot inputs so
    /// tests need no environment.
    ///
    /// Sequencing (issues #32/#51, moved verbatim): the boot result
    /// resolves the `ProfileContext` from `settings.profile` and the
    /// boot-captured `state_root` exactly once (issue #85: no env
    /// write, no env read) threaded into every service below, so all
    /// resolutions agree without reading the process env mid-session. An explicitly invalid profile (env
    /// or canonical settings) or a symlinked `profiles/<slug>`
    /// fails closed: `profile_boot_error` carries the message
    /// (surfaced via the shell's `status`), no profile state loads,
    /// and every profile save path refuses for the rest of the boot
    /// — history is never silently recorded into the default
    /// profile. The legitimate profile-less default (nothing
    /// explicit set) boots normally.
    ///
    /// PIN gate (issue #58, layered on the fail-closed boot,
    /// guarded first by the absence of a boot error): when the
    /// boot-selected profile requires a PIN (protected, or a
    /// corrupt credential block — both fail closed), the gate
    /// replaces the shell and *nothing* of that profile loads: the
    /// settings just loaded are discarded for a blank default
    /// carrying only the slug (the real settings reload on unlock
    /// in `VistoraView::finish_pin_unlock`), recents/watchlist stay
    /// empty, and the history/library/diagnostics/trending loads
    /// stay deferred until a correct PIN. A boot error takes
    /// precedence and never shows a gate. Switching to a protected
    /// profile persists the selection and restarts, so it lands
    /// here too.
    ///
    /// The five initial loads are gated the same way (boot-blocked
    /// or PIN-locked loads nothing, and a missing context loads
    /// nothing): search recents, recent commands, the visible
    /// watchlist, and — following the watchlist's boot rules
    /// (issues #59/#65) — visible collections and ratings, whose
    /// real loads happen on PIN unlock instead.
    pub(crate) fn boot_plan_with(
        boot: Result<UserSettings>,
        boot_profile: Profile,
        profile_list: ProfileList,
        visibility: visibility_service::VisibilityPolicy,
        state_root: Option<std::path::PathBuf>,
    ) -> BootPlan {
        let (settings, profile_boot_error, profile_ctx, fallback_slug) = match boot {
            Ok(settings) => {
                let slug = crate::history::parse_profile_value(Some(&settings.profile));
                let ctx = ProfileContext::with_state_root(slug.clone(), state_root.clone());
                (settings, None, Some(ctx), slug)
            }
            Err(error) => (UserSettings::default(), Some(error.to_string()), None, None),
        };
        let pin_gate = if profile_boot_error.is_none() && boot_profile.pin_status.requires_unlock()
        {
            let corrupt = boot_profile.pin_status == PinStatus::Corrupt;
            Some(PinGateState {
                slug: settings.profile.clone(),
                label: boot_profile.label().to_string(),
                corrupt,
                throttle: PinThrottle::new(),
                verifying: false,
                message: corrupt
                    .then(|| "This profile's PIN data is damaged and it stays locked.".to_string()),
            })
        } else {
            None
        };
        let pin_locked = pin_gate.is_some();
        let settings = if pin_locked {
            UserSettings {
                profile: settings.profile.clone(),
                ..UserSettings::default()
            }
        } else {
            settings
        };
        let blocked = profile_boot_error.is_some() || pin_locked;
        let initial_recents = gated(blocked, profile_ctx.as_ref(), search_recents::list);
        let initial_recent_commands = gated(blocked, profile_ctx.as_ref(), command_palette::list);
        let initial_watchlist = gated(blocked, profile_ctx.as_ref(), |ctx| {
            visibility_service::visible_watchlist_items(watchlist_service::list(ctx), visibility)
        });
        // Issue #59: collections follow the watchlist's boot rules —
        // nothing loads while boot-blocked or PIN-locked; the real
        // load happens in `finish_pin_unlock` (issue #58).
        let initial_collections = gated(blocked, profile_ctx.as_ref(), |ctx| {
            visibility_service::visible_collections(collections_service::list(ctx), visibility)
        });
        // Issue #65: ratings follow the watchlist's boot rules —
        // nothing loads while boot-blocked or PIN-locked (never while
        // pin_gate.is_some()); the real load happens in
        // `finish_pin_unlock` (issue #58).
        let initial_ratings = gated(blocked, profile_ctx.as_ref(), |ctx| {
            visibility_service::visible_rating_items(ratings_service::list(ctx), visibility)
        });
        BootPlan {
            settings,
            profile_boot_error,
            profile_ctx,
            state_root,
            fallback_slug,
            pin_gate,
            current_profile: boot_profile,
            profile_list,
            initial_recents,
            initial_recent_commands,
            initial_watchlist,
            initial_collections,
            initial_ratings,
        }
    }

    /// Apply a freshly listed profile set (issue #84): replace the
    /// listed profiles and the ignored-entry count.
    /// Whether the boot PIN gate is up (#84: the repeated
    /// `pin_gate.is_some()` guard, named once).
    pub(crate) const fn pin_locked(&self) -> bool {
        self.pin_gate.is_some()
    }

    /// Whether boot failed closed (#84).
    pub(crate) const fn boot_blocked(&self) -> bool {
        self.profile_boot_error.is_some()
    }

    /// Whether profile state may neither load nor persist: PIN
    /// locked or boot-blocked (#84: the repeated combined guard).
    pub(crate) const fn writes_blocked(&self) -> bool {
        self.pin_locked() || self.boot_blocked()
    }

    /// Which PIN-panel operation `slug` needs (#84: the status
    /// lookup moved from the shell's `apply_profile_pin`).
    /// Protected profiles change (current PIN required); every
    /// other status — unprotected, corrupt, or a stale/unknown
    /// slug — sets/resets, guarded again inside the service.
    pub(crate) fn pin_panel_op(&self, slug: &str) -> PinPanelOp {
        match self
            .profiles
            .iter()
            .find(|profile| profile.slug == slug)
            .map(|profile| profile.pin_status)
        {
            Some(PinStatus::Protected) => PinPanelOp::Change,
            _ => PinPanelOp::Set,
        }
    }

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

    /// The boot-resolved profile context, or the tolerant
    /// default-profile fallback at the boot root while
    /// boot-blocked (issue #85).
    #[must_use]
    pub(crate) fn profile_ctx_or_fallback(&self) -> ProfileContext {
        self.profile_ctx
            .clone()
            .unwrap_or_else(|| self.fallback_ctx())
    }

    /// The tolerant default-profile fallback context at the
    /// boot-captured root (issue #85): used only while boot-blocked
    /// (no ctx), for loads that mirror the tolerant core resolution
    /// (TMDB key read, diagnostics paths, library load).
    #[must_use]
    pub(crate) fn fallback_ctx(&self) -> ProfileContext {
        ProfileContext::with_state_root(None, self.state_root.clone())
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::super::services::StateHomeGuard;
    use super::super::services::error::ServiceError;
    use super::*;

    fn profile_with_status(slug: &str, pin_status: PinStatus) -> Profile {
        let mut profile = Profile::new(slug);
        profile.pin_status = pin_status;
        profile
    }

    fn profile_list_fixture() -> ProfileList {
        ProfileList {
            profiles: vec![Profile::new("alice"), Profile::new("")],
            ignored_entries: 2,
        }
    }

    fn alice_settings() -> UserSettings {
        UserSettings {
            profile: "alice".to_string(),
            player: "alice-player-sentinel".to_string(),
            ..UserSettings::default()
        }
    }

    #[test]
    fn boot_plan_boot_error_precedes_pin_gate_and_loads_nothing() {
        let boot_profile = profile_with_status("alice", PinStatus::Protected);
        let profile_list = profile_list_fixture();

        let plan = ProfilesState::boot_plan_with(
            Err(ServiceError::External("boot failed sentinel".to_string())),
            boot_profile.clone(),
            profile_list.clone(),
            visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
            None,
        );

        assert_eq!(plan.phase(), BootPhase::BootError, "boot error wins");
        assert!(plan.pin_gate.is_none(), "no PIN gate behind a boot error");
        assert!(plan.profile_ctx.is_none(), "boot error yields no ctx");
        assert_eq!(
            plan.settings,
            UserSettings::default(),
            "boot error yields default settings"
        );
        assert_eq!(
            plan.profile_boot_error.as_deref(),
            Some("boot failed sentinel")
        );
        assert!(plan.initial_recents.is_empty(), "recents stay empty");
        assert!(
            plan.initial_recent_commands.is_empty(),
            "recent commands stay empty"
        );
        assert!(plan.initial_watchlist.is_empty(), "watchlist stays empty");
        assert!(
            plan.initial_collections.is_empty(),
            "collections stay empty"
        );
        assert!(plan.initial_ratings.is_empty(), "ratings stay empty");
        assert_eq!(plan.current_profile, boot_profile, "profile passes through");
        assert_eq!(plan.profile_list, profile_list, "list passes through");
        assert!(!plan.pin_locked(), "boot error is not a PIN lock");
        assert!(plan.gated(), "boot error gates loads");
    }

    #[test]
    fn boot_plan_locked_protected_blanks_settings_and_loads_nothing() {
        let plan = ProfilesState::boot_plan_with(
            Ok(alice_settings()),
            profile_with_status("alice", PinStatus::Protected),
            profile_list_fixture(),
            visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
            None,
        );

        assert_eq!(plan.phase(), BootPhase::Locked);
        let gate = plan.pin_gate.as_ref().expect("protected profile gates");
        assert_eq!(gate.slug, "alice");
        assert_eq!(gate.label, "alice");
        assert!(!gate.corrupt, "protected is not corrupt");
        assert!(gate.message.is_none(), "fresh gate has no message");
        assert!(!gate.verifying, "fresh gate is not verifying");
        assert_eq!(
            plan.profile_ctx,
            Some(ProfileContext::with_state_root(
                Some("alice".to_string()),
                None
            )),
            "ctx derives from the validated slug and explicit root exactly once"
        );
        assert_eq!(plan.settings.profile, "alice", "slug survives blanking");
        assert_eq!(
            plan.settings,
            UserSettings {
                profile: "alice".to_string(),
                ..UserSettings::default()
            },
            "everything else is blanked while locked"
        );
        assert!(plan.initial_recents.is_empty(), "recents stay empty");
        assert!(
            plan.initial_recent_commands.is_empty(),
            "recent commands stay empty"
        );
        assert!(plan.initial_watchlist.is_empty(), "watchlist stays empty");
        assert!(
            plan.initial_collections.is_empty(),
            "collections stay empty"
        );
        assert!(plan.initial_ratings.is_empty(), "ratings stay empty");
        assert!(plan.pin_locked(), "gate set means PIN-locked");
        assert!(plan.gated(), "PIN lock gates loads");
    }

    #[test]
    fn boot_plan_corrupt_pin_fails_closed_with_damaged_message() {
        let plan = ProfilesState::boot_plan_with(
            Ok(alice_settings()),
            profile_with_status("alice", PinStatus::Corrupt),
            profile_list_fixture(),
            visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
            None,
        );

        assert_eq!(plan.phase(), BootPhase::Locked);
        let gate = plan.pin_gate.as_ref().expect("corrupt profile gates");
        assert!(gate.corrupt, "corrupt credential block fails closed");
        assert_eq!(
            gate.message.as_deref(),
            Some("This profile's PIN data is damaged and it stays locked.")
        );
    }

    #[test]
    fn boot_plan_unlocked_derives_ctx_once_and_loads_from_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let alice_ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let default_ctx = ProfileContext::from_validated_slug(None);
        search_recents::save(&alice_ctx, &["alice-only".to_string()]).expect("save alice recents");
        search_recents::save(&default_ctx, &["default-only".to_string()])
            .expect("save default recents");

        let plan = ProfilesState::boot_plan_with(
            Ok(alice_settings()),
            Profile::new("alice"),
            profile_list_fixture(),
            visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
            Some(dir.path().to_path_buf()),
        );

        assert_eq!(plan.phase(), BootPhase::Ready);
        assert_eq!(plan.profile_ctx.as_ref(), Some(&alice_ctx));
        assert_eq!(
            plan.profile_ctx.as_ref().map(|ctx| ctx.slug()),
            Some(Some("alice")),
            "ctx slug is alice"
        );
        assert_eq!(
            plan.settings.player, "alice-player-sentinel",
            "unlocked settings are not blanked"
        );
        assert_eq!(plan.settings.profile, "alice");
        assert_eq!(
            plan.initial_recents,
            vec!["alice-only".to_string()],
            "recents load from alice's ctx, not the default profile"
        );
        assert!(!plan.pin_locked(), "unprotected profile is not locked");
        assert!(!plan.gated(), "ready boot does not gate loads");
    }

    #[test]
    fn boot_plan_default_profile_boots_ready() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());

        let plan = ProfilesState::boot_plan_with(
            Ok(UserSettings::default()),
            Profile::new(""),
            profile_list_fixture(),
            visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
            Some(dir.path().to_path_buf()),
        );

        assert_eq!(plan.phase(), BootPhase::Ready);
        assert_eq!(
            plan.profile_ctx,
            Some(ProfileContext::with_state_root(
                None,
                Some(dir.path().to_path_buf())
            )),
            "default profile ctx is the validated None slug at the explicit root"
        );
        assert!(plan.pin_gate.is_none(), "default profile has no gate");
        assert_eq!(plan.settings, UserSettings::default());
        assert!(
            plan.initial_recents.is_empty(),
            "empty state home loads empty"
        );
    }

    #[test]
    fn boot_plan_gated_never_calls_loader_when_blocked_or_ctxless() {
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let calls = Cell::new(0);

        let blocked: Vec<String> = gated(true, Some(&ctx), |_ctx| {
            calls.set(calls.get() + 1);
            vec!["loaded".to_string()]
        });
        assert!(blocked.is_empty(), "blocked yields the default");
        assert_eq!(calls.get(), 0, "blocked never calls the loader");

        let ctxless: Vec<String> = gated(false, None, |_ctx| {
            calls.set(calls.get() + 1);
            vec!["loaded".to_string()]
        });
        assert!(ctxless.is_empty(), "ctx-less yields the default");
        assert_eq!(calls.get(), 0, "ctx-less never calls the loader");

        let loaded: Vec<String> = gated(false, Some(&ctx), |loaded_ctx| {
            calls.set(calls.get() + 1);
            assert_eq!(loaded_ctx.slug(), Some("alice"));
            vec!["loaded".to_string()]
        });
        assert_eq!(loaded, vec!["loaded".to_string()]);
        assert_eq!(calls.get(), 1, "unblocked with ctx calls the loader once");
    }

    fn pin_gate_fixture() -> PinGateState {
        PinGateState {
            slug: "alice".to_string(),
            label: "Alice".to_string(),
            corrupt: false,
            throttle: PinThrottle::new(),
            message: None,
            verifying: false,
        }
    }

    #[test]
    fn pin_gate_throttled_message_none_when_fresh_and_sets_message_when_throttled() {
        let mut gate = pin_gate_fixture();
        gate.message = Some("keep".to_string());
        let now = Instant::now();
        assert_eq!(
            gate.throttled_message(now),
            None,
            "a fresh gate is not throttled"
        );
        assert_eq!(
            gate.message.as_deref(),
            Some("keep"),
            "an unthrottled check leaves the message untouched"
        );

        gate.throttle.record_failure(now);
        let retry_after = gate.throttle.retry_after(now);
        let expected_secs = retry_after.as_secs() + u64::from(retry_after.subsec_millis() > 0);
        assert_eq!(
            gate.throttled_message(now),
            Some(expected_secs),
            "a throttled gate returns the seconds remaining"
        );
        assert!(
            expected_secs >= 1,
            "the throttled wait is at least one second: {expected_secs}"
        );
        let expected_message =
            format!("Too many incorrect attempts. Try again in {expected_secs}s.");
        assert_eq!(
            gate.message.as_deref(),
            Some(expected_message.as_str()),
            "a throttled gate states the generic wait"
        );
    }

    #[test]
    fn pin_gate_begin_submit_busy_throttled_then_ready() {
        let now = Instant::now();
        // Corrupt and verifying gates refuse silently (no message).
        let mut gate = pin_gate_fixture();
        gate.corrupt = true;
        assert_eq!(gate.begin_submit(now), PinSubmitGate::Busy);
        let mut gate = pin_gate_fixture();
        gate.verifying = true;
        assert_eq!(gate.begin_submit(now), PinSubmitGate::Busy);

        // Throttled: refused with the wait stated, not verifying.
        let mut gate = pin_gate_fixture();
        gate.throttle.record_failure(now);
        assert_eq!(gate.begin_submit(now), PinSubmitGate::Throttled);
        assert!(!gate.verifying, "a throttled submit never verifies");
        assert!(gate.message.is_some(), "the wait is stated");

        // Ready: verifying marked, stale message cleared, slug out.
        let mut gate = pin_gate_fixture();
        gate.message = Some("stale".to_string());
        assert_eq!(
            gate.begin_submit(now),
            PinSubmitGate::Ready("alice".to_string()),
            "a ready submit hands back the gated slug"
        );
        assert!(gate.verifying, "a ready submit marks verifying");
        assert_eq!(gate.message, None, "a ready submit clears stale messages");
        assert_eq!(
            gate.begin_submit(now),
            PinSubmitGate::Busy,
            "a second submit while verifying is busy"
        );
    }

    #[test]
    fn pin_gate_begin_verifying_sets_flag_and_clears_message() {
        let mut gate = pin_gate_fixture();
        gate.message = Some("stale".to_string());

        gate.begin_verifying();

        assert!(
            gate.verifying,
            "begin_verifying marks verification in flight"
        );
        assert!(
            gate.message.is_none(),
            "begin_verifying clears the stale message"
        );
    }

    #[test]
    fn pin_gate_apply_failure_incorrect_records_throttle_and_generic_message() {
        let mut gate = pin_gate_fixture();
        gate.verifying = true;

        gate.apply_failure_outcome(&Ok(super::PinVerify::Incorrect));

        assert!(!gate.verifying, "an incorrect PIN ends verification");
        assert_eq!(
            gate.throttle.failures(),
            1,
            "an incorrect PIN escalates the throttle once"
        );
        assert_eq!(
            gate.message.as_deref(),
            Some(super::profile_service::PIN_INCORRECT_MESSAGE),
            "an incorrect PIN shows the generic message"
        );
    }

    #[test]
    fn pin_gate_apply_failure_corrupt_marks_corrupt_without_throttle() {
        let mut gate = pin_gate_fixture();
        gate.verifying = true;

        gate.apply_failure_outcome(&Ok(super::PinVerify::Corrupt));

        assert!(!gate.verifying, "a corrupt credential ends verification");
        assert!(gate.corrupt, "a corrupt credential locks the gate");
        assert_eq!(
            gate.message.as_deref(),
            Some("This profile's PIN data is damaged and it stays locked."),
            "a corrupt credential states the damaged message"
        );
        assert_eq!(
            gate.throttle.failures(),
            0,
            "a corrupt credential does not escalate the throttle"
        );
    }

    #[test]
    fn pin_gate_apply_failure_err_stays_generic_without_throttle() {
        let mut gate = pin_gate_fixture();
        gate.verifying = true;

        gate.apply_failure_outcome(&Err(
            crate::vistora::services::error::ServiceError::External("boom".to_string()),
        ));

        assert!(!gate.verifying, "an error ends verification");
        assert_eq!(
            gate.message.as_deref(),
            Some(super::profile_service::PIN_INCORRECT_MESSAGE),
            "an error stays behind the generic message"
        );
        assert_eq!(
            gate.throttle.failures(),
            0,
            "an error does not escalate the throttle"
        );
    }

    /// Build a `ProfilesState` with dummy input entities in a
    /// headless GPUI window (the eight `Entity<InputState>` fields
    /// cannot be constructed without a context; same harness shape
    /// as `explore_state_fixture`). Gated on `vistora-tests`, which
    /// enables gpui-kit's `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn profiles_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::ProfilesState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some((
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                ));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (
            profile_new_slug,
            profile_new_name,
            profile_rename_input,
            profile_delete_input,
            pin_gate_input,
            profile_pin_current,
            profile_pin_new,
            profile_pin_confirm,
        ) = created.expect("window builder ran");
        super::ProfilesState {
            current_profile: super::Profile::new("alice"),
            profiles: vec![super::Profile::new("stale")],
            profiles_ignored: 99,
            profile_new_avatar: super::Avatar::default(),
            profile_new_slug,
            profile_new_name,
            profile_rename_input,
            profile_delete_input,
            profile_rename_target: None,
            profile_delete_target: None,
            profile_message: None,
            profile_boot_error: None,
            profile_ctx: None,
            state_root: None,
            pin_gate: None,
            pin_gate_input,
            profile_pin_current,
            profile_pin_new,
            profile_pin_confirm,
            profile_pin_target: None,
            visibility: super::visibility_service::VisibilityPolicy::new(
                super::visibility_service::Visibility::Enforce,
            ),
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_guards_and_pin_panel_op(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        assert!(!state.pin_locked(), "no gate: not locked");
        assert!(!state.boot_blocked(), "no boot error: not blocked");
        assert!(!state.writes_blocked(), "ready state writes freely");

        state.pin_gate = Some(pin_gate_fixture());
        assert!(state.pin_locked(), "a gate up means locked");
        assert!(state.writes_blocked(), "locked blocks writes");

        state.pin_gate = None;
        state.profile_boot_error = Some("blocked".to_string());
        assert!(!state.pin_locked(), "boot error alone is not a lock");
        assert!(state.boot_blocked(), "boot error means blocked");
        assert!(state.writes_blocked(), "boot-blocked blocks writes");

        // PIN panel op: protected changes; everything else sets.
        let mut protected = super::Profile::new("alice");
        protected.pin_status = super::PinStatus::Protected;
        state.profiles = vec![protected, super::Profile::new("bob")];
        assert_eq!(
            state.pin_panel_op("alice"),
            super::PinPanelOp::Change,
            "a protected profile needs a change (current PIN)"
        );
        assert_eq!(
            state.pin_panel_op("bob"),
            super::PinPanelOp::Set,
            "an unprotected profile sets"
        );
        assert_eq!(
            state.pin_panel_op("ghost"),
            super::PinPanelOp::Set,
            "an unknown slug sets (the service re-guards)"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_apply_profile_list_replaces_profiles_and_ignored(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = profiles_state_fixture(cx);

        state.apply_profile_list(super::profile_service::ProfileList {
            profiles: vec![super::Profile::new("alice"), super::Profile::new("")],
            ignored_entries: 2,
        });

        let slugs: Vec<&str> = state
            .profiles
            .iter()
            .map(|profile| profile.slug.as_str())
            .collect();
        assert_eq!(
            slugs,
            vec!["alice", ""],
            "apply_profile_list replaces the listed profiles"
        );
        assert_eq!(
            state.profiles_ignored, 2,
            "apply_profile_list replaces the ignored-entry count"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_begin_and_cancel_rename_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_message = Some("stale".to_string());

        state.begin_rename("alice".to_string());

        assert_eq!(
            state.profile_rename_target.as_deref(),
            Some("alice"),
            "begin_rename sets the rename target"
        );
        assert_eq!(
            state.profile_message, None,
            "begin_rename clears the message"
        );

        state.profile_message = Some("keep".to_string());
        state.cancel_rename();

        assert_eq!(
            state.profile_rename_target, None,
            "cancel_rename clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("keep"),
            "cancel_rename preserves the message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_begin_and_cancel_delete_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_message = Some("stale".to_string());

        state.begin_delete("alice".to_string());

        assert_eq!(
            state.profile_delete_target.as_deref(),
            Some("alice"),
            "begin_delete sets the delete target"
        );
        assert_eq!(
            state.profile_message, None,
            "begin_delete clears the message"
        );

        state.profile_message = Some("keep".to_string());
        state.cancel_delete();

        assert_eq!(
            state.profile_delete_target, None,
            "cancel_delete clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("keep"),
            "cancel_delete preserves the message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_begin_and_cancel_pin_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_message = Some("stale".to_string());

        state.begin_pin("alice".to_string());

        assert_eq!(
            state.profile_pin_target.as_deref(),
            Some("alice"),
            "begin_pin sets the PIN target"
        );
        assert_eq!(state.profile_message, None, "begin_pin clears the message");

        state.profile_message = Some("keep".to_string());
        state.cancel_pin_target();

        assert_eq!(
            state.profile_pin_target, None,
            "cancel_pin_target clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("keep"),
            "cancel_pin_target preserves the message"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_cycle_new_avatar_advances(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        let before = state.profile_new_avatar;

        state.cycle_new_avatar();

        assert_ne!(
            state.profile_new_avatar, before,
            "cycle_new_avatar advances the avatar"
        );
        assert_eq!(
            state.profile_new_avatar,
            before.next(),
            "cycle_new_avatar moves to the next avatar"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_complete_rename_clears_target_and_reports(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_rename_target = Some("alice".to_string());

        state.complete_rename("alice");

        assert_eq!(
            state.profile_rename_target, None,
            "complete_rename clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("Renamed alice"),
            "complete_rename reports the rename"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_complete_and_refuse_delete_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_delete_target = Some("alice".to_string());

        state.refuse_delete_mismatch("alice");

        assert_eq!(
            state.profile_message.as_deref(),
            Some("Type alice exactly to delete it"),
            "refuse_delete_mismatch reports the exact typed slug required"
        );
        assert_eq!(
            state.profile_delete_target.as_deref(),
            Some("alice"),
            "refuse_delete_mismatch leaves the delete target pending"
        );

        state.complete_delete("alice");

        assert_eq!(
            state.profile_delete_target, None,
            "complete_delete clears the target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("Deleted profile alice"),
            "complete_delete reports the deletion"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_apply_pin_success_matching_slug_replaces_current(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = profiles_state_fixture(cx);
        state.profile_pin_target = Some("alice".to_string());
        let mut updated = super::Profile::new("alice");
        updated.display_name = "Alice A.".to_string();
        updated.avatar = super::profile_service::Avatar::Ember;

        state.apply_pin_success(&updated, "PIN updated for");

        assert_eq!(
            state.current_profile, updated,
            "apply_pin_success replaces the current profile on a matching slug"
        );
        assert_eq!(
            state.profile_pin_target, None,
            "apply_pin_success clears the PIN target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("PIN updated for Alice A."),
            "apply_pin_success reports success with the profile label"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_apply_pin_success_non_matching_slug_keeps_current(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let mut state = profiles_state_fixture(cx);
        let before = state.current_profile.clone();
        state.profile_pin_target = Some("bob".to_string());
        let mut other = super::Profile::new("bob");
        other.display_name = "Bob".to_string();

        state.apply_pin_success(&other, "PIN updated for");

        assert_eq!(
            state.current_profile, before,
            "apply_pin_success keeps the current profile on a non-matching slug"
        );
        assert_eq!(
            state.profile_pin_target, None,
            "apply_pin_success clears the PIN target"
        );
        assert_eq!(
            state.profile_message.as_deref(),
            Some("PIN updated for Bob"),
            "apply_pin_success reports success with the profile label"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_take_pin_gate_takes_once_then_none(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        assert!(
            state.take_pin_gate().is_none(),
            "take_pin_gate on an absent gate returns None"
        );

        state.pin_gate = Some(pin_gate_fixture());
        let gate = state
            .take_pin_gate()
            .expect("take_pin_gate hands back the pending gate");
        assert_eq!(gate.slug, "alice", "the taken gate is the pending gate");
        assert!(
            state.pin_gate.is_none(),
            "take_pin_gate clears the pending gate"
        );
        assert!(
            state.take_pin_gate().is_none(),
            "a second take_pin_gate returns None"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn profiles_fail_boot_sets_and_returns_message(cx: &mut gpui_kit::TestAppContext) {
        let mut state = profiles_state_fixture(cx);
        state.profile_boot_error = Some("stale".to_string());

        let returned = state.fail_boot("boom".to_string());

        assert_eq!(
            returned, "boom",
            "fail_boot returns the message it recorded"
        );
        assert_eq!(
            state.profile_boot_error.as_deref(),
            Some("boom"),
            "fail_boot records the message as the boot error"
        );
    }
}
