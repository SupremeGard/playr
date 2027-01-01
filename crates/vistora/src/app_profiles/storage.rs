use gpui_kit::{AppContext as _, Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::storage_clear_message;
use super::super::pages::settings::StorageAction;
use super::super::persistence::FlushMode;
use super::super::services::error::ServiceError;
use super::super::services::profile_snapshot::{self, ProfileSnapshot};
use super::super::services::settings_service::{self, UserSettings};
use super::super::services::storage_service;
use super::super::services::{
    ProfileContext, collections_service, metadata_service, profile_service, ratings_service,
    visibility_service, watchlist_service,
};
use super::super::state::settings_form_state::StorageConfirm;

struct ImportedState {
    settings: Option<UserSettings>,
    recents: Option<Vec<String>>,
    recent_commands: Option<Vec<String>>,
    watchlist: Option<Vec<watchlist_service::WatchlistItem>>,
    collections: Option<Vec<collections_service::Collection>>,
    ratings: Option<Vec<ratings_service::RatingItem>>,
    current_profile: Option<profile_service::Profile>,
    profile_list: Option<profile_service::ProfileList>,
}

struct StorageOutcome {
    message: String,
    settings_restored: bool,
}

impl From<String> for StorageOutcome {
    fn from(message: String) -> Self {
        Self {
            message,
            settings_restored: false,
        }
    }
}

impl From<storage_service::ImportOutcome> for StorageOutcome {
    fn from(outcome: storage_service::ImportOutcome) -> Self {
        Self {
            message: outcome.message,
            settings_restored: outcome.settings_restored,
        }
    }
}

struct ImportReload {
    enabled: bool,
    ctx: Option<ProfileContext>,
    active_slug: String,
    visibility: visibility_service::VisibilityPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StorageOp {
    Immediate,
    ExportBackup,
    ImportBackup,
}

impl StorageOp {
    const fn flushes_pending(self) -> bool {
        matches!(self, Self::ExportBackup | Self::ImportBackup)
    }

    const fn reloads_state(self) -> bool {
        matches!(self, Self::ImportBackup)
    }

    const fn flush_error(self) -> &'static str {
        match self {
            Self::ExportBackup => "Could not save pending changes before exporting this backup",
            Self::ImportBackup => "Could not save pending changes before restoring this backup",
            Self::Immediate => "Could not save pending changes",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StorageConfirmAction {
    Begin(StorageConfirm),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StorageTask {
    ClearArtwork,
    ClearTvmaze,
    CleanTemps,
    ExportBackup,
    ImportBackup,
}

const fn storage_confirm_action(action: StorageAction) -> Option<StorageConfirmAction> {
    match action {
        StorageAction::BeginClearArtwork => {
            Some(StorageConfirmAction::Begin(StorageConfirm::ClearArtwork))
        }
        StorageAction::BeginClearTvmaze => {
            Some(StorageConfirmAction::Begin(StorageConfirm::ClearTvmaze))
        }
        StorageAction::BeginCleanTemps => {
            Some(StorageConfirmAction::Begin(StorageConfirm::CleanTemps))
        }
        StorageAction::BeginImport => {
            Some(StorageConfirmAction::Begin(StorageConfirm::ImportBackup))
        }
        StorageAction::CancelConfirm => Some(StorageConfirmAction::Cancel),
        StorageAction::ConfirmClearArtwork
        | StorageAction::ConfirmClearTvmaze
        | StorageAction::ConfirmCleanTemps
        | StorageAction::ExportBackup
        | StorageAction::ConfirmImport => None,
    }
}

const fn storage_task(action: StorageAction) -> Option<StorageTask> {
    match action {
        StorageAction::ConfirmClearArtwork => Some(StorageTask::ClearArtwork),
        StorageAction::ConfirmClearTvmaze => Some(StorageTask::ClearTvmaze),
        StorageAction::ConfirmCleanTemps => Some(StorageTask::CleanTemps),
        StorageAction::ExportBackup => Some(StorageTask::ExportBackup),
        StorageAction::ConfirmImport => Some(StorageTask::ImportBackup),
        StorageAction::BeginClearArtwork
        | StorageAction::BeginClearTvmaze
        | StorageAction::BeginCleanTemps
        | StorageAction::BeginImport
        | StorageAction::CancelConfirm => None,
    }
}

fn load_imported_settings(
    reload: &ImportReload,
) -> super::super::services::error::Result<UserSettings> {
    let mut loaded = reload
        .ctx
        .as_ref()
        .map_or_else(UserSettings::default, settings_service::load);
    loaded.profile.clone_from(&reload.active_slug);
    if let Some(ctx) = reload.ctx.as_ref() {
        settings_service::save(ctx, &loaded).map_err(|error| {
            ServiceError::External(format!(
                "Imported backup, but could not save normalized settings: {error}"
            ))
        })?;
    }
    Ok(loaded)
}

fn collect_imported_state(
    reload: &ImportReload,
    import_result: &super::super::services::error::Result<StorageOutcome>,
) -> super::super::services::error::Result<Option<ImportedState>> {
    if !reload.enabled {
        return Ok(None);
    }
    let Ok(outcome) = import_result else {
        return Ok(None);
    };
    metadata_service::invalidate_api_key_cache();
    let settings = if outcome.settings_restored {
        Some(load_imported_settings(reload)?)
    } else {
        None
    };
    let mut state = ImportedState {
        settings,
        recents: None,
        recent_commands: None,
        watchlist: None,
        collections: None,
        ratings: None,
        current_profile: None,
        profile_list: None,
    };
    if let Some(ctx) = reload.ctx.as_ref() {
        let root = ctx.state_root();
        let ProfileSnapshot {
            recents,
            recent_commands,
            watchlist,
            collections,
            ratings,
        } = profile_snapshot::load(ctx, reload.visibility);
        state.recents = Some(recents);
        state.recent_commands = Some(recent_commands);
        state.watchlist = Some(watchlist);
        state.collections = Some(collections);
        state.ratings = Some(ratings);
        state.current_profile = Some(
            profile_service::load(root, &reload.active_slug)
                .unwrap_or_else(|_| profile_service::Profile::new(&reload.active_slug)),
        );
        state.profile_list = Some(profile_service::list(root));
    }
    Ok(Some(state))
}

impl VistoraView {
    fn storage_action_blocked_message(&self) -> Option<String> {
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            return Some(error);
        }
        if self.profiles_ctl.pin_locked() {
            return Some("Unlock the profile PIN first".to_string());
        }
        if self.profiles_ctl.pin_panel_busy {
            return Some("Finish the current operation first".to_string());
        }
        None
    }

    pub(crate) fn handle_storage_action(
        &mut self,
        action: StorageAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(message) = self.storage_action_blocked_message() {
            self.settings_ctl.storage_message = Some(message);
            cx.notify();
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        if let Some(confirm_action) = storage_confirm_action(action) {
            match confirm_action {
                StorageConfirmAction::Begin(confirm) => {
                    self.settings_ctl.begin_confirm(confirm);
                }
                StorageConfirmAction::Cancel => self.settings_ctl.cancel_confirm(),
            }
        }
        if let Some(task) = storage_task(action) {
            self.spawn_storage_operation(task, &ctx, cx);
        }
        cx.notify();
    }

    fn spawn_storage_operation(
        &mut self,
        task: StorageTask,
        ctx: &ProfileContext,
        cx: &mut Context<Self>,
    ) {
        match task {
            StorageTask::ClearArtwork => {
                self.spawn_storage_op(cx, StorageOp::Immediate, move || {
                    storage_service::clear_artwork_cache().map(|report| {
                        StorageOutcome::from(storage_clear_message(
                            "Artwork cache cleared",
                            &report,
                        ))
                    })
                });
            }
            StorageTask::ClearTvmaze => {
                self.spawn_storage_op(cx, StorageOp::Immediate, move || {
                    storage_service::clear_tvmaze_cache().map(|report| {
                        StorageOutcome::from(storage_clear_message("TVMaze cache cleared", &report))
                    })
                });
            }
            StorageTask::CleanTemps => {
                self.spawn_storage_op(cx, StorageOp::Immediate, move || {
                    let report = storage_service::sweep_expired_temps();
                    let refused = if report.refused_roots > 0 {
                        format!(" ({} symlinked roots refused)", report.refused_roots)
                    } else {
                        String::new()
                    };
                    Ok(StorageOutcome::from(format!(
                        "Expired temps cleaned: removed {} entries{refused}",
                        report.removed_entries
                    )))
                });
            }
            StorageTask::ExportBackup => {
                let state_dir = ctx.state_dir();
                let destination = self.backup_path_from_input(ctx, cx);
                self.spawn_storage_op(cx, StorageOp::ExportBackup, move || {
                    storage_service::export_to(&state_dir, &destination).map(StorageOutcome::from)
                });
            }
            StorageTask::ImportBackup => {
                let state_dir = ctx.state_dir();
                let source = self.backup_path_from_input(ctx, cx);
                self.spawn_storage_op(cx, StorageOp::ImportBackup, move || {
                    storage_service::import_overwrite(&state_dir, &source).map(StorageOutcome::from)
                });
            }
        }
    }

    fn backup_path_from_input(
        &self,
        ctx: &ProfileContext,
        cx: &mut Context<Self>,
    ) -> std::path::PathBuf {
        let input = Self::input_value(&self.settings_ctl.settings_backup_path.clone(), cx);
        storage_service::resolve_backup_path(&input, &ctx.state_dir())
    }

    fn spawn_storage_op(
        &mut self,
        cx: &mut Context<Self>,
        mode: StorageOp,
        work: impl FnOnce() -> super::super::services::error::Result<StorageOutcome> + Send + 'static,
    ) {
        if !self.profiles_ctl.begin_storage_operation() {
            self.settings_ctl.storage_message =
                Some("Finish the current operation first".to_string());
            cx.notify();
            return;
        }
        self.settings_ctl.begin_storage_op();
        let persistence = mode.flushes_pending().then(|| self.persistence.clone());
        let reload = ImportReload {
            enabled: mode.reloads_state(),
            ctx: if mode.reloads_state() {
                self.profile_ctx().cloned()
            } else {
                None
            },
            active_slug: self.settings_ctl.settings.profile.clone(),
            visibility: self.profiles_ctl.visibility,
        };
        let flush_error = mode.flush_error();
        let task = cx.spawn(async move |this, cx| {
            let (result, reloaded) = cx
                .background_spawn(async move {
                    if let Some(queue) = persistence
                        && let Some((report, message)) = queue.flush_pending(FlushMode::Write)
                    {
                        tracing::warn!(
                            ?report,
                            "storage operation aborted: pending save failed: {message}"
                        );
                        return (
                            Err(ServiceError::External(format!("{flush_error}: {message}"))),
                            None,
                        );
                    }
                    let result = work();
                    match collect_imported_state(&reload, &result) {
                        Ok(reloaded) => (result, reloaded),
                        Err(error) => (Err(error), None),
                    }
                })
                .await;
            let updated = this.update_in(cx, move |view, window, cx| {
                view.profiles_ctl.finish_storage_operation();
                let message_result = match result {
                    Ok(outcome) => Ok(outcome.message),
                    Err(error) => Err(error),
                };
                let succeeded = view.settings_ctl.apply_storage_result(&message_result);
                if succeeded && let Some(state) = reloaded {
                    view.apply_imported_state(state, window, cx);
                }
                view.load_diagnostics(cx);
                cx.notify();
            });
            if updated.is_err() {
                tracing::debug!("storage operation result ignored: view closed");
            }
        });
        task.detach();
    }

    fn apply_imported_state(
        &mut self,
        state: ImportedState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ImportedState {
            settings,
            recents,
            recent_commands,
            watchlist,
            collections,
            ratings,
            current_profile,
            profile_list,
        } = state;
        let settings_restored = if let Some(settings) = settings {
            self.settings_ctl.settings = settings;
            self.seed_settings_inputs(window, cx);
            self.explore_ctl.catalog_filters = self.settings_ctl.settings.catalog_filters.clone();
            let query = self.explore_ctl.catalog_filters.query.clone();
            self.explore_ctl
                .explore_query
                .update(cx, |state, cx| state.set_value(query, window, cx));
            true
        } else {
            false
        };
        if let Some(recents) = recents {
            self.search_ctl.set_recents(recents);
        }
        if let Some(commands) = recent_commands {
            self.palette_ctl.set_recent_commands(commands);
        }
        if let Some(watchlist) = watchlist {
            self.watchlist_ctl.replace_watchlist(watchlist);
        }
        if let Some(collections) = collections {
            self.collections_ctl.replace_collections(collections);
        }
        if let Some(ratings) = ratings {
            self.collections_ctl.apply_ratings(ratings);
        }
        if let Some(current_profile) = current_profile {
            self.profiles_ctl.current_profile = current_profile;
        }
        if let Some(profile_list) = profile_list {
            self.profiles_ctl.apply_profile_list(profile_list);
        }
        self.load_history(cx);
        if settings_restored {
            self.load_library(cx);
            self.load_trending(cx);
            if self.explore_ctl.explore_source.is_remote() {
                self.start_explore_fetch(1, false, cx);
            }
        }
    }
}

#[cfg(test)]
mod storage_action_routing_tests {
    use super::{StorageConfirmAction, StorageTask, storage_confirm_action, storage_task};
    use crate::pages::settings::StorageAction;
    use crate::state::settings_form_state::StorageConfirm;

    #[test]
    fn storage_action_routing_separates_confirmation_and_tasks() {
        for (action, expected) in [
            (
                StorageAction::BeginClearArtwork,
                StorageConfirmAction::Begin(StorageConfirm::ClearArtwork),
            ),
            (
                StorageAction::BeginClearTvmaze,
                StorageConfirmAction::Begin(StorageConfirm::ClearTvmaze),
            ),
            (
                StorageAction::BeginCleanTemps,
                StorageConfirmAction::Begin(StorageConfirm::CleanTemps),
            ),
            (
                StorageAction::BeginImport,
                StorageConfirmAction::Begin(StorageConfirm::ImportBackup),
            ),
            (StorageAction::CancelConfirm, StorageConfirmAction::Cancel),
        ] {
            assert_eq!(storage_confirm_action(action), Some(expected));
            assert_eq!(storage_task(action), None);
        }
        for (action, expected) in [
            (
                StorageAction::ConfirmClearArtwork,
                StorageTask::ClearArtwork,
            ),
            (StorageAction::ConfirmClearTvmaze, StorageTask::ClearTvmaze),
            (StorageAction::ConfirmCleanTemps, StorageTask::CleanTemps),
            (StorageAction::ExportBackup, StorageTask::ExportBackup),
            (StorageAction::ConfirmImport, StorageTask::ImportBackup),
        ] {
            assert_eq!(storage_task(action), Some(expected));
            assert_eq!(storage_confirm_action(action), None);
        }
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests;
