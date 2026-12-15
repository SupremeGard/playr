//! Profiles/PIN state (issue #84 slices 10/18/26/31: extracted from
//! `VistoraView`; verify/spawn/unlock sequencing stays in app.rs).

use std::time::Instant;

use gpui_kit::component::input::InputState;
use gpui_kit::Entity;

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
use super::services::ProfileContext;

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
    /// Resolve the fail-closed boot plan from the real environment
    /// (issue #84): load the boot settings, the boot profile (with
    /// the metadata-less fallback), and the profile list, then defer
    /// every decision to [`Self::boot_plan_with`]. This wrapper
    /// derives no `ProfileContext` itself — that happens exactly
    /// once inside `boot_plan_with`.
    pub(crate) fn boot_plan() -> BootPlan {
        let boot = settings_service::load_for_boot();
        let slug = boot
            .as_ref()
            .ok()
            .map_or_else(String::new, |settings| settings.profile.clone());
        let boot_profile = profile_service::load(&slug).unwrap_or_else(|_| Profile::new(&slug));
        let profile_list = profile_service::list();
        let allow_override = crate::moderation::admin_override();
        Self::boot_plan_with(boot, boot_profile, profile_list, allow_override)
    }

    /// Pure boot core (issue #84): the fail-closed middle formerly
    /// inline in `VistoraView::new`, over injected boot inputs so
    /// tests need no environment.
    ///
    /// Sequencing (issues #32/#51, moved verbatim): the boot result
    /// resolves the `ProfileContext` from `settings.profile`
    /// exactly once (issue #85: no env write) threaded into every
    /// service below, so all resolutions agree without reading the
    /// process env mid-session. An explicitly invalid profile (env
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
        allow_override: bool,
    ) -> BootPlan {
        let (settings, profile_boot_error, profile_ctx) = match boot {
            Ok(settings) => {
                let ctx = ProfileContext::from_validated_slug(crate::history::parse_profile_value(
                    Some(&settings.profile),
                ));
                (settings, None, Some(ctx))
            }
            Err(error) => (UserSettings::default(), Some(error.to_string()), None),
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
            visibility_service::visible_watchlist_items(
                watchlist_service::list(ctx),
                allow_override,
            )
        });
        // Issue #59: collections follow the watchlist's boot rules —
        // nothing loads while boot-blocked or PIN-locked; the real
        // load happens in `finish_pin_unlock` (issue #58).
        let initial_collections = gated(blocked, profile_ctx.as_ref(), |ctx| {
            visibility_service::visible_collections(collections_service::list(ctx), allow_override)
        });
        // Issue #65: ratings follow the watchlist's boot rules —
        // nothing loads while boot-blocked or PIN-locked (never while
        // pin_gate.is_some()); the real load happens in
        // `finish_pin_unlock` (issue #58).
        let initial_ratings = gated(blocked, profile_ctx.as_ref(), |ctx| {
            visibility_service::visible_rating_items(ratings_service::list(ctx), allow_override)
        });
        BootPlan {
            settings,
            profile_boot_error,
            profile_ctx,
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::super::services::error::ServiceError;
    use super::super::services::StateHomeGuard;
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
            Err(ServiceError::Message("boot failed sentinel".to_string())),
            boot_profile.clone(),
            profile_list.clone(),
            false,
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
            false,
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
            Some(ProfileContext::from_validated_slug(Some(
                "alice".to_string()
            ))),
            "ctx derives from the validated slug exactly once"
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
            false,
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
            false,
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
            false,
        );

        assert_eq!(plan.phase(), BootPhase::Ready);
        assert_eq!(
            plan.profile_ctx,
            Some(ProfileContext::from_validated_slug(None)),
            "default profile ctx is the validated None slug"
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
}
