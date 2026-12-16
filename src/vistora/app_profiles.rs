//! Profiles, PIN gate/panel, settings-form seeding and storage actions
//! extracted from `app.rs` (issue #126). Inherent impl placement in a
//! sibling module changes no behaviour; state ownership stays in the
//! `*_ctl` cluster states.

use std::time::Instant;

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::app::VistoraView;
use super::app_helpers::storage_clear_message;
use super::pages;
use super::persistence::FlushMode;
use super::services::command_palette as palette_service;
use super::services::profile_service::{self, PinVerify, Profile};
use super::services::settings_service::{self, UserSettings};
use super::services::storage_service;
use super::services::{
    ProfileContext, collections_service, ratings_service, search_recents, visibility_service,
    watchlist_service,
};
use super::state::profiles_state::{PinPanelOp, PinSubmitGate};

impl VistoraView {
    /// Refresh the profile list from disk after a mutation (#57).
    fn refresh_profiles(&mut self) {
        let list = profile_service::list(self.profiles_ctl.state_root.as_deref());
        self.profiles_ctl.apply_profile_list(list);
    }

    /// Raw (untrimmed) retained-input value: PINs are compared verbatim,
    /// unlike the trimmed form fields (`input_value`).
    pub(crate) fn raw_input_value(input: &Entity<InputState>, cx: &mut Context<Self>) -> String {
        input.read(cx).value().to_string()
    }

    /// Submit the boot PIN gate (issue #58): enforce the in-memory
    /// exponential-backoff throttle first (refused attempts during the
    /// wait neither hash nor escalate it), then verify via
    /// `profile_service`. The typed PIN is cleared from the field
    /// immediately and never logged. Wrong PINs get the generic
    /// `PIN_INCORRECT_MESSAGE`; a correct PIN (or a profile whose PIN
    /// was removed externally mid-boot) unlocks via `finish_pin_unlock`.
    /// Like every other profile mutation in this shell, verification
    /// runs synchronously on this explicit user action — the throttle
    /// above is what keeps repeated hashing off the UI thread.
    pub(crate) fn submit_pin_gate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Busy/throttle/ready gating lives on the PIN gate (#84);
        // the shell owns reading + clearing the guess field.
        let slug = {
            let Some(gate) = &mut self.profiles_ctl.pin_gate else {
                return;
            };
            match gate.begin_submit(Instant::now()) {
                PinSubmitGate::Busy => return,
                PinSubmitGate::Throttled => {
                    // Never leave a refused guess sitting in the field.
                    Self::clear_input(&self.profiles_ctl.pin_gate_input.clone(), window, cx);
                    cx.notify();
                    return;
                }
                PinSubmitGate::Ready(slug) => slug,
            }
        };
        let pin = Self::raw_input_value(&self.profiles_ctl.pin_gate_input.clone(), cx);
        Self::clear_input(&self.profiles_ctl.pin_gate_input.clone(), window, cx);
        cx.notify();
        // Verify off the UI thread (issue #58 follow-up): Argon2id
        // costs ~10^2 ms by design and must not hitch the GPUI thread.
        // The throttle was already consulted above, so refused
        // attempts never reach the hasher; completion records the
        // outcome (failure backoff starts at completion time).
        let state_root = self.profiles_ctl.state_root.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    profile_service::verify_pin(state_root.as_deref(), &slug, &pin)
                })
                .await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.complete_pin_gate(result, window, cx);
            });
        });
        self.tasks.push(task);
    }

    /// Apply a finished background PIN verification (issue #58).
    fn complete_pin_gate(
        &mut self,
        result: super::services::error::Result<PinVerify>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(PinVerify::Correct | PinVerify::Unprotected) => {
                self.finish_pin_unlock(window, cx);
                return;
            }
            rest => {
                if let Some(gate) = &mut self.profiles_ctl.pin_gate {
                    gate.apply_failure_outcome(&rest);
                }
            }
        }
        cx.notify();
    }

    /// Complete a correct-PIN unlock (issue #58): drop the gate, load the
    /// real boot settings (replacing the blank locked placeholder), seed
    /// the settings form from them, populate the deferred recents and
    /// watchlist, and only now run the deferred background loads. If the
    /// boot settings unexpectedly fail closed now (the profile changed
    /// under us), degrade to the #51 boot-error surface instead of
    /// loading anything.
    fn finish_pin_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(gate) = self.profiles_ctl.take_pin_gate() else {
            return;
        };
        match settings_service::load_for_boot(self.profiles_ctl.state_root.as_deref()) {
            Ok(loaded) => {
                self.settings_ctl.settings = loaded;
                let slug =
                    crate::history::parse_profile_value(Some(&self.settings_ctl.settings.profile));
                let root = self.profiles_ctl.state_root.clone();
                self.profiles_ctl.profile_ctx = Some(ProfileContext::with_state_root(slug, root));
                self.seed_settings_inputs(window, cx);
                // Issue #61: only now (gate cleared) does the persisted
                // filter set load into the view; re-seed the
                // search-within field from its restored query.
                self.explore_ctl.catalog_filters =
                    self.settings_ctl.settings.catalog_filters.clone();
                let query = self.explore_ctl.catalog_filters.query.clone();
                let explore_query = self.explore_ctl.explore_query.clone();
                explore_query.update(cx, |state, cx| {
                    state.set_value(query, window, cx);
                });
            }
            Err(error) => {
                let message = self.profiles_ctl.fail_boot(error.to_string());
                self.settings_ctl.settings = UserSettings {
                    profile: gate.slug.clone(),
                    ..UserSettings::default()
                };
                self.set_status_error(message);
                cx.notify();
                return;
            }
        }
        if let Some(ctx) = self.profile_ctx().cloned() {
            self.search_ctl.set_recents(search_recents::list(&ctx));
            self.palette_ctl
                .set_recent_commands(palette_service::list(&ctx));
            self.watchlist_ctl
                .replace_watchlist(visibility_service::visible_watchlist_items(
                    watchlist_service::list(&ctx),
                    self.profiles_ctl.visibility,
                ));
            // Issue #65: ratings load only now that the PIN gate is
            // cleared (the gate was taken above), like the watchlist.
            self.collections_ctl
                .apply_ratings(visibility_service::visible_rating_items(
                    ratings_service::list(&ctx),
                    self.profiles_ctl.visibility,
                ));
            // Issue #59: collections load only now that the PIN gate is
            // cleared (the gate was taken above), like the watchlist.
            self.collections_ctl
                .replace_collections(visibility_service::visible_collections(
                    collections_service::list(&ctx),
                    self.profiles_ctl.visibility,
                ));
        }
        self.load_history(cx);
        self.load_library(cx);
        self.load_diagnostics(cx);
        self.load_trending(cx);
    }

    /// Re-seed the retained settings form fields from `self.settings_ctl.settings`
    /// (used when the PIN gate unlocks: the form was built from the
    /// blank locked placeholder). `set_value` emits no `Change` event,
    /// so no debounce/search side effects fire.
    fn seed_settings_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (input, value) in self.settings_ctl.seed_pairs() {
            input.update(cx, |state, cx| {
                state.set_value(value, window, cx);
            });
        }
    }

    /// Clear the three masked PIN-panel fields.
    fn clear_pin_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        Self::clear_input(&self.profiles_ctl.profile_pin_current.clone(), window, cx);
        Self::clear_input(&self.profiles_ctl.profile_pin_new.clone(), window, cx);
        Self::clear_input(&self.profiles_ctl.profile_pin_confirm.clone(), window, cx);
    }

    /// Shared Settings PIN-panel completion: on success refresh the
    /// profile list (and the current-profile chip when the panel targeted
    /// it) and close the panel; the caller clears the masked fields.
    fn finish_pin_panel_op(
        &mut self,
        result: super::services::error::Result<Profile>,
        success: &str,
    ) {
        match result {
            Ok(profile) => {
                self.profiles_ctl.apply_pin_success(&profile, success);
                self.refresh_profiles();
            }
            Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
        }
    }

    /// Apply the PIN panel (issue #58): set for an unprotected profile,
    /// reset for a corrupt one, change (current PIN required) for a
    /// protected one. New/confirm mismatch is refused before any hashing.
    fn apply_profile_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_pin_target.clone() else {
            return;
        };
        let new_pin = Self::raw_input_value(&self.profiles_ctl.profile_pin_new.clone(), cx);
        let confirm = Self::raw_input_value(&self.profiles_ctl.profile_pin_confirm.clone(), cx);
        if new_pin != confirm {
            self.profiles_ctl.profile_message = Some("PINs do not match".to_string());
            cx.notify();
            return;
        }
        // Set/change selection lives on the controller (#84);
        // unprotected sets, corrupt resets — both `set_pin`, still
        // guarded inside the service.
        let root = self.profiles_ctl.state_root.as_deref();
        let result = match self.profiles_ctl.pin_panel_op(&slug) {
            PinPanelOp::Change => {
                let current =
                    Self::raw_input_value(&self.profiles_ctl.profile_pin_current.clone(), cx);
                profile_service::change_pin(root, &slug, &current, &new_pin)
            }
            PinPanelOp::Set => profile_service::set_pin(root, &slug, &new_pin),
        };
        let cleared = result.is_ok();
        self.finish_pin_panel_op(result, "PIN updated for");
        if cleared {
            self.clear_pin_inputs(window, cx);
        }
    }

    /// Remove the pending target's PIN (issue #58; current PIN required).
    fn remove_profile_pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_pin_target.clone() else {
            return;
        };
        let current = Self::raw_input_value(&self.profiles_ctl.profile_pin_current.clone(), cx);
        let result =
            profile_service::remove_pin(self.profiles_ctl.state_root.as_deref(), &slug, &current);
        let cleared = result.is_ok();
        self.finish_pin_panel_op(result, "PIN removed for");
        if cleared {
            self.clear_pin_inputs(window, cx);
        }
    }

    /// Handle a Profiles-section action (#57). CRUD goes through
    /// `profile_service`; switching persists the boot selection and
    /// restarts the process (a live swap of the load-once view state is
    /// unsafe — the boot-resolved `ProfileContext` is fixed for the
    /// session and re-resolved via `load_for_boot` on restart).
    pub(crate) fn handle_profile_action(
        &mut self,
        action: pages::settings::ProfileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use pages::settings::ProfileAction;
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
            return;
        }
        if self.profiles_ctl.pin_locked() {
            // Issue #58: the gate surface replaces the shell while
            // locked, so profile actions are unreachable — defense in
            // depth, mirroring the boot-error refusal above.
            self.profiles_ctl.profile_message = Some("Unlock the profile PIN first".to_string());
            cx.notify();
            return;
        }
        match action {
            ProfileAction::Create => self.create_profile_from_inputs(window, cx),
            ProfileAction::NextAvatar => self.profiles_ctl.cycle_new_avatar(),
            ProfileAction::BeginRename(slug) => self.profiles_ctl.begin_rename(slug),
            ProfileAction::ApplyRename => self.apply_profile_rename(window, cx),
            ProfileAction::CancelRename => self.profiles_ctl.cancel_rename(),
            ProfileAction::BeginDelete(slug) => self.profiles_ctl.begin_delete(slug),
            ProfileAction::ConfirmDelete => self.confirm_profile_delete(window, cx),
            ProfileAction::CancelDelete => self.profiles_ctl.cancel_delete(),
            ProfileAction::CycleAvatar(slug) => self.cycle_profile_avatar(&slug),
            ProfileAction::BeginPin(slug) => self.profiles_ctl.begin_pin(slug),
            ProfileAction::CancelPin => {
                self.profiles_ctl.cancel_pin_target();
                self.clear_pin_inputs(window, cx);
            }
            ProfileAction::ApplyPin => self.apply_profile_pin(window, cx),
            ProfileAction::RemovePin => self.remove_profile_pin(window, cx),
            ProfileAction::Switch(slug) => {
                self.switch_profile_flushing_pending(&slug, cx);
                return;
            }
        }
        cx.notify();
    }

    /// Handle a Storage-section action (issue #68): two-step
    /// confirmations for the destructive ops, background execution
    /// (never the UI thread), count-reporting result messages, and
    /// the same PIN/boot guards as every other mutation. Clears and
    /// the sweep refresh the diagnostics snapshot so sizes update;
    /// a successful import reloads the restored state files.
    pub(crate) fn handle_storage_action(
        &mut self,
        action: pages::settings::StorageAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use pages::settings::{StorageAction, StorageConfirm};
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.settings_ctl.storage_message = Some(error);
            cx.notify();
            return;
        }
        if self.profiles_ctl.pin_locked() {
            self.settings_ctl.storage_message = Some("Unlock the profile PIN first".to_string());
            cx.notify();
            return;
        }
        // Issue #85 S7: resolve the backup state dir through the
        // boot-resolved ctx, never the env mirror. Unreachable-defensive
        // (like the S3 pattern): the boot-error guard above returns
        // whenever there is no ctx (`fail_boot` clears both together),
        // and the PIN gate is Some only with a ctx present.
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        match action {
            StorageAction::BeginClearArtwork => {
                self.settings_ctl
                    .begin_confirm(StorageConfirm::ClearArtwork);
            }
            StorageAction::BeginClearTvmaze => {
                self.settings_ctl.begin_confirm(StorageConfirm::ClearTvmaze);
            }
            StorageAction::BeginCleanTemps => {
                self.settings_ctl.begin_confirm(StorageConfirm::CleanTemps);
            }
            StorageAction::BeginImport => {
                self.settings_ctl
                    .begin_confirm(StorageConfirm::ImportBackup);
            }
            StorageAction::CancelConfirm => self.settings_ctl.cancel_confirm(),
            StorageAction::ConfirmClearArtwork => {
                self.spawn_storage_op(cx, false, move || {
                    storage_service::clear_artwork_cache()
                        .map(|report| storage_clear_message("Artwork cache cleared", &report))
                });
            }
            StorageAction::ConfirmClearTvmaze => {
                self.spawn_storage_op(cx, false, move || {
                    storage_service::clear_tvmaze_cache()
                        .map(|report| storage_clear_message("TVMaze cache cleared", &report))
                });
            }
            StorageAction::ConfirmCleanTemps => {
                self.spawn_storage_op(cx, false, move || {
                    let report = storage_service::sweep_expired_temps();
                    let refused = if report.refused_roots > 0 {
                        format!(" ({} symlinked roots refused)", report.refused_roots)
                    } else {
                        String::new()
                    };
                    Ok(format!(
                        "Expired temps cleaned: removed {} entries{refused}",
                        report.removed_entries
                    ))
                });
            }
            StorageAction::ExportBackup => {
                let state_dir = ctx.state_dir();
                let destination = self.backup_path_from_input(&ctx, cx);
                self.spawn_storage_op(cx, false, move || {
                    storage_service::export_to(&state_dir, &destination)
                });
            }
            StorageAction::ConfirmImport => {
                let state_dir = ctx.state_dir();
                let source = self.backup_path_from_input(&ctx, cx);
                self.spawn_storage_op(cx, true, move || {
                    storage_service::import_from(
                        &state_dir,
                        &source,
                        crate::backup::ImportMode::Overwrite,
                    )
                });
            }
        }
        cx.notify();
    }

    /// The backup path field resolved against `ctx`'s state dir
    /// (blank means the default beside the state files).
    fn backup_path_from_input(
        &self,
        ctx: &ProfileContext,
        cx: &mut Context<Self>,
    ) -> std::path::PathBuf {
        let input = Self::input_value(&self.settings_ctl.settings_backup_path.clone(), cx);
        storage_service::resolve_backup_path(&input, &ctx.state_dir())
    }

    /// Run one confirmed storage operation on the background
    /// executor; completion clears the pending confirmation, posts
    /// the result message, refreshes diagnostics (sizes changed),
    /// and — after a successful import (`reload_state`) — reloads
    /// the restored settings/history/watchlist/recents so no stale
    /// in-memory copy can overwrite the import on the next save.
    fn spawn_storage_op(
        &mut self,
        cx: &mut Context<Self>,
        reload_state: bool,
        work: impl FnOnce() -> super::services::error::Result<String> + Send + 'static,
    ) {
        self.settings_ctl.begin_storage_op();
        let persistence = reload_state.then(|| self.persistence.clone());
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if let Some(queue) = persistence {
                        let _ = queue.flush_pending(FlushMode::Write);
                    }
                    work()
                })
                .await;
            let _ = this.update_in(cx, move |view, window, cx| {
                let succeeded = view.settings_ctl.apply_storage_result(&result);
                if reload_state && succeeded {
                    // The active boot profile stays authoritative
                    // this process even if the imported settings
                    // file names another profile (backups are
                    // active-profile state; see storage docs).
                    let active_slug = view.settings_ctl.settings.profile.clone();
                    // No ctx (boot-blocked) loads defaults, matching
                    // the recents/watchlist reload below staying empty.
                    let mut loaded = view
                        .profile_ctx()
                        .map_or_else(UserSettings::default, settings_service::load);
                    loaded.profile = active_slug;
                    view.settings_ctl.settings = loaded;
                    view.seed_settings_inputs(window, cx);
                    view.explore_ctl.catalog_filters =
                        view.settings_ctl.settings.catalog_filters.clone();
                    if let Some(ctx) = view.profile_ctx().cloned() {
                        view.search_ctl.set_recents(search_recents::list(&ctx));
                        view.watchlist_ctl.replace_watchlist(
                            visibility_service::visible_watchlist_items(
                                watchlist_service::list(&ctx),
                                view.profiles_ctl.visibility,
                            ),
                        );
                    }
                    view.load_history(cx);
                }
                view.load_diagnostics(cx);
                cx.notify();
            });
        });
        self.tasks.push(task);
    }

    pub(crate) fn input_value(input: &Entity<InputState>, cx: &mut Context<Self>) -> String {
        input.read(cx).value().trim().to_string()
    }

    pub(crate) fn clear_input(
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
    }

    fn create_profile_from_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slug = Self::input_value(&self.profiles_ctl.profile_new_slug.clone(), cx);
        let name = Self::input_value(&self.profiles_ctl.profile_new_name.clone(), cx);
        let root = self.profiles_ctl.state_root.as_deref();
        match profile_service::create(root, &slug, &name, self.profiles_ctl.profile_new_avatar) {
            Ok(profile) => {
                Self::clear_input(&self.profiles_ctl.profile_new_slug.clone(), window, cx);
                Self::clear_input(&self.profiles_ctl.profile_new_name.clone(), window, cx);
                self.refresh_profiles();
                self.profiles_ctl.profile_message =
                    Some(format!("Created profile {}", profile.label()));
            }
            Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
        }
    }

    fn apply_profile_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_rename_target.clone() else {
            return;
        };
        let name = Self::input_value(&self.profiles_ctl.profile_rename_input.clone(), cx);
        match profile_service::rename_display(self.profiles_ctl.state_root.as_deref(), &slug, &name)
        {
            Ok(_profile) => {
                self.profiles_ctl.complete_rename(&slug);
                Self::clear_input(&self.profiles_ctl.profile_rename_input.clone(), window, cx);
                self.refresh_profiles();
            }
            Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
        }
    }

    fn confirm_profile_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(slug) = self.profiles_ctl.profile_delete_target.clone() else {
            return;
        };
        let typed = Self::input_value(&self.profiles_ctl.profile_delete_input.clone(), cx);
        if typed != slug {
            self.profiles_ctl.refuse_delete_mismatch(&slug);
            return;
        }
        match profile_service::delete(self.profiles_ctl.state_root.as_deref(), &slug) {
            Ok(()) => {
                self.profiles_ctl.complete_delete(&slug);
                Self::clear_input(&self.profiles_ctl.profile_delete_input.clone(), window, cx);
                self.refresh_profiles();
            }
            Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
        }
    }

    fn cycle_profile_avatar(&mut self, slug: &str) {
        let current = self
            .profiles_ctl
            .profiles
            .iter()
            .find(|profile| profile.slug == slug)
            .map(|profile| profile.avatar);
        if let Some(current) = current {
            match profile_service::set_avatar(
                self.profiles_ctl.state_root.as_deref(),
                slug,
                current.next(),
            ) {
                Ok(_) => {
                    self.refresh_profiles();
                    self.profiles_ctl.profile_message = None;
                }
                Err(error) => self.profiles_ctl.profile_message = Some(error.to_string()),
            }
        }
    }
}
