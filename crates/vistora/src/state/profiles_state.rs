use std::time::Instant;

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::super::services::ProfileContext;
use super::super::services::collections_service::Collection;
use super::super::services::error::{Result, ServiceError};
use super::super::services::profile_service::{
    self, Avatar, PinStatus, PinThrottle, PinVerify, Profile, ProfileList,
};
use super::super::services::profile_snapshot::{self, ProfileSnapshot};
use super::super::services::ratings_service::RatingItem;
use super::super::services::settings_service::{self, UserSettings};
use super::super::services::state_lock::{StateLockError, StateLockGuard};
use super::super::services::visibility_service;
use super::super::services::watchlist_service::WatchlistItem;

mod boot;
mod pin;

pub(crate) struct PinGateState {
    pub(crate) slug: String,
    pub(crate) label: String,
    pub(crate) corrupt: bool,
    pub(crate) throttle: PinThrottle,
    pub(crate) message: Option<String>,
    pub(crate) verifying: bool,
}

pub(crate) struct BootPlan {
    pub(crate) settings: UserSettings,
    pub(crate) profile_boot_error: Option<String>,
    pub(crate) profile_ctx: Option<ProfileContext>,
    pub(crate) state_root: Option<std::path::PathBuf>,
    pub(crate) fallback_slug: Option<String>,
    pub(crate) pin_gate: Option<PinGateState>,
    pub(crate) current_profile: Profile,
    pub(crate) profile_list: ProfileList,
    pub(crate) initial_recents: Vec<String>,
    pub(crate) initial_recent_commands: Vec<String>,
    pub(crate) initial_watchlist: Vec<WatchlistItem>,
    pub(crate) initial_collections: Vec<Collection>,
    pub(crate) initial_ratings: Vec<RatingItem>,
    pub(crate) state_lock: Option<StateLockGuard>,
}

#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BootPhase {
    BootError,
    Locked,
    Ready,
}

impl BootPlan {
    #[must_use]
    #[cfg(test)]
    pub(crate) const fn phase(&self) -> BootPhase {
        if self.profile_boot_error.is_some() {
            BootPhase::BootError
        } else if self.pin_gate.is_some() {
            BootPhase::Locked
        } else {
            BootPhase::Ready
        }
    }

    #[must_use]
    #[cfg(test)]
    pub(crate) const fn pin_locked(&self) -> bool {
        self.pin_gate.is_some()
    }

    #[must_use]
    pub(crate) fn backup_dir(&self) -> std::path::PathBuf {
        self.profile_ctx.as_ref().map_or_else(
            || {
                super::super::services::state_dir_at(
                    self.state_root.as_deref(),
                    self.fallback_slug.as_deref(),
                )
            },
            super::super::services::dto::ProfileContext::state_dir,
        )
    }

    #[must_use]
    #[cfg(test)]
    pub(crate) const fn gated(&self) -> bool {
        self.profile_boot_error.is_some() || self.pin_locked()
    }
}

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

pub(crate) struct ProfilesState {
    pub(crate) current_profile: Profile,
    pub(crate) profiles: Vec<Profile>,
    pub(crate) profiles_ignored: usize,
    pub(crate) profile_new_avatar: Avatar,
    pub(crate) profile_new_slug: Entity<InputState>,
    pub(crate) profile_new_name: Entity<InputState>,
    pub(crate) profile_rename_input: Entity<InputState>,
    pub(crate) profile_delete_input: Entity<InputState>,
    pub(crate) profile_rename_target: Option<String>,
    pub(crate) profile_delete_target: Option<String>,
    pub(crate) profile_message: Option<String>,
    pub(crate) profile_boot_error: Option<String>,
    pub(crate) profile_ctx: Option<ProfileContext>,
    pub(crate) state_root: Option<std::path::PathBuf>,
    pub(crate) _state_lock: Option<StateLockGuard>,
    pub(crate) pin_gate: Option<PinGateState>,
    pub(crate) pin_gate_input: Entity<InputState>,
    pub(crate) profile_pin_current: Entity<InputState>,
    pub(crate) profile_pin_new: Entity<InputState>,
    pub(crate) profile_pin_confirm: Entity<InputState>,
    pub(crate) profile_pin_target: Option<String>,
    pub(crate) pin_reset_armed: bool,
    pub(crate) pin_panel_busy: bool,
    pub(crate) storage_operation_in_progress: bool,
    pub(crate) visibility: visibility_service::VisibilityPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PinSubmitGate {
    Busy,
    Throttled,
    Ready(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PinPanelOp {
    Set,
    Change,
}

impl ProfilesState {
    pub(crate) const fn pin_locked(&self) -> bool {
        self.pin_gate.is_some()
    }

    pub(crate) const fn boot_blocked(&self) -> bool {
        self.profile_boot_error.is_some()
    }

    pub(crate) const fn writes_blocked(&self) -> bool {
        self.pin_locked() || self.boot_blocked() || self.storage_operation_in_progress
    }

    pub(crate) fn pin_status_for(&self, slug: &str) -> Option<PinStatus> {
        self.profiles
            .iter()
            .find(|profile| profile.slug == slug)
            .map(|profile| profile.pin_status)
    }

    pub(crate) fn pin_panel_op(&self, slug: &str) -> PinPanelOp {
        match self.pin_status_for(slug) {
            Some(PinStatus::Protected) => PinPanelOp::Change,
            _ => PinPanelOp::Set,
        }
    }

    pub(crate) fn apply_profile_list(&mut self, list: profile_service::ProfileList) {
        self.profiles = list.profiles;
        self.profiles_ignored = list.ignored_entries;
        self.pin_reset_armed = false;
    }

    pub(crate) const fn cycle_new_avatar(&mut self) {
        self.profile_new_avatar = self.profile_new_avatar.next();
    }

    pub(crate) fn begin_rename(&mut self, slug: String) {
        self.profile_rename_target = Some(slug);
        self.profile_message = None;
    }

    pub(crate) fn begin_delete(&mut self, slug: String) {
        self.profile_delete_target = Some(slug);
        self.profile_message = None;
    }

    pub(crate) fn begin_pin(&mut self, slug: String) {
        self.profile_pin_target = Some(slug);
        self.pin_reset_armed = false;
        self.profile_message = None;
    }

    pub(crate) fn cancel_rename(&mut self) {
        self.profile_rename_target = None;
    }

    pub(crate) fn cancel_delete(&mut self) {
        self.profile_delete_target = None;
    }

    pub(crate) fn cancel_pin_target(&mut self) {
        self.profile_pin_target = None;
        self.pin_reset_armed = false;
    }

    pub(crate) const fn begin_profile_mutation(&mut self) -> bool {
        self.begin_pin_panel_op()
    }

    pub(crate) const fn finish_profile_mutation(&mut self) {
        self.finish_pin_panel_op();
    }

    pub(crate) const fn begin_storage_operation(&mut self) -> bool {
        if !self.begin_pin_panel_op() {
            return false;
        }
        self.storage_operation_in_progress = true;
        true
    }

    pub(crate) const fn finish_storage_operation(&mut self) {
        self.storage_operation_in_progress = false;
        self.finish_pin_panel_op();
    }

    pub(crate) const fn begin_pin_panel_op(&mut self) -> bool {
        if self.pin_panel_busy {
            return false;
        }
        self.pin_panel_busy = true;
        true
    }

    pub(crate) const fn finish_pin_panel_op(&mut self) {
        self.pin_panel_busy = false;
    }

    pub(crate) fn complete_rename(&mut self, slug: &str) {
        self.profile_rename_target = None;
        self.profile_message = Some(format!("Renamed {slug}"));
    }

    pub(crate) fn refuse_delete_mismatch(&mut self, slug: &str) {
        self.profile_message = Some(format!("Type {slug} exactly to delete it"));
    }

    pub(crate) fn complete_delete(&mut self, slug: &str) {
        self.profile_delete_target = None;
        self.profile_message = Some(format!("Deleted profile {slug}"));
    }

    pub(crate) fn apply_pin_success(&mut self, profile: &Profile, success: &str) {
        if profile.slug == self.current_profile.slug {
            self.current_profile = profile.clone();
        }
        self.profile_pin_target = None;
        self.pin_reset_armed = false;
        self.profile_message = Some(format!("{success} {}", profile.label()));
    }

    pub(crate) const fn take_pin_gate(&mut self) -> Option<PinGateState> {
        self.pin_gate.take()
    }

    #[must_use]
    pub(crate) fn profile_ctx_or_fallback(&self) -> ProfileContext {
        self.profile_ctx
            .clone()
            .unwrap_or_else(|| self.fallback_ctx())
    }

    #[must_use]
    pub(crate) fn fallback_ctx(&self) -> ProfileContext {
        ProfileContext::with_state_root(None, self.state_root.clone())
    }

    pub(crate) fn fail_boot(&mut self, message: String) -> String {
        self.profile_ctx = None;
        self.profile_boot_error = Some(message.clone());
        message
    }
}

#[cfg(test)]
mod tests;
