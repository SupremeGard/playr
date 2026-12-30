use std::path::{Path, PathBuf};

use gpui_kit::{Context, Window};

use crate::pages::downloads::DownloadAction;
use crate::services::downloads_service::{
    self, ActiveHandle, ActiveStartOutcome, ActiveStartSubmission, DeletionPlan, DownloadKind,
    EntryCleanup, LinkStartRequest, SeedingDecision, TorrentStartRequest, VpnProtection,
};
use crate::services::settings_service::{self, TorrentStartIntent};
use crate::services::{ExternalIds, MediaKind, MediaRef, ProfileContext};
use crate::state::downloads_state::{
    DownloadEntry, DownloadOrigin, DownloadStatus, ExportTarget, RemoveConfirm, can_cancel_entry,
    can_pause_status, can_remove_status, can_resume_status, can_retry_status,
};
use crate::state::ui_copy::STOPPED_TORRENTS_WITHOUT_VPN;

use super::seeding::SeedStartIntent;
use super::{AddNotice, VistoraView};

type EngineStartJob = Box<dyn FnOnce() -> Result<ActiveHandle, String> + Send>;

struct EngineStartContext {
    id: String,
    kind: DownloadKind,
    notice: Option<AddNotice>,
    expected_ctx: Option<ProfileContext>,
}

struct RemovePlanContext {
    id: String,
    title: String,
    expected_status: DownloadStatus,
    expected_ctx: Option<ProfileContext>,
    generation: u64,
}

struct DeletePlanContext {
    id: String,
    title: String,
    expected_ctx: Option<ProfileContext>,
}

struct PlayTarget {
    id: String,
    entry: DownloadEntry,
    path: PathBuf,
    expected_ctx: Option<ProfileContext>,
}

impl VistoraView {
    pub(crate) fn handle_download_action(
        &mut self,
        action: DownloadAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        match action {
            DownloadAction::Submit => {
                self.run_download_write(|view| view.submit_download_input(window, cx));
            }
            DownloadAction::Play(id) => self.play_download(&id, window, cx),
            DownloadAction::Pause(id) => {
                self.run_download_write(|view| view.pause_download(&id, cx));
            }
            DownloadAction::Resume(id) => {
                self.run_download_write(|view| view.resume_download(&id, cx));
            }
            DownloadAction::Cancel(id) => {
                self.run_download_write(|view| view.cancel_download(&id, cx));
            }
            DownloadAction::Retry(id) => {
                self.run_download_write(|view| view.retry_download(&id, cx));
            }
            DownloadAction::RequestRemove(id) => {
                self.run_download_write(|view| view.request_remove_download(&id, cx));
            }
            DownloadAction::RemoveKeep(id) => {
                self.run_download_write(|view| view.confirm_remove_keep(&id, cx));
            }
            DownloadAction::RemoveDelete(id) => {
                self.run_download_write(|view| view.confirm_remove_delete(&id, cx));
            }
            DownloadAction::CancelRemoveConfirm => {
                self.invalidate_remove_plan();
                self.downloads_ctl.remove_confirm = None;
                cx.notify();
            }
            DownloadAction::OpenShare => {
                self.downloads_ctl.share_dialog_open = true;
                self.downloads_ctl.share_error = None;
                cx.notify();
            }
            DownloadAction::CloseShare => {
                self.downloads_ctl.share_dialog_open = false;
                self.downloads_ctl.share_error = None;
                cx.notify();
            }
            DownloadAction::SubmitShare => {
                self.run_download_write(|view| view.submit_share(window, cx));
            }
            DownloadAction::CopyShareMagnet(id) => self.copy_share_magnet(&id, cx),
            DownloadAction::PauseShare(id) => self.pause_share(&id, cx),
            DownloadAction::ResumeShare(id) => self.resume_share(&id, cx),
            DownloadAction::StopShare(id) => self.stop_share(&id, cx),
            DownloadAction::ExportTorrent(id) => {
                self.open_export_dialog(window, cx, ExportTarget::Entry(id), None);
            }
            DownloadAction::ExportShare(id) => {
                self.open_export_dialog(window, cx, ExportTarget::Share(id), None);
            }
            DownloadAction::ConfirmExport => self.confirm_torrent_export(cx),
            DownloadAction::CancelExport => self.cancel_torrent_export(cx),
            DownloadAction::SeedPromptAccept(id) => {
                self.run_download_write(|view| view.accept_seeding_prompt(&id, cx));
            }
            DownloadAction::SeedPromptDecline(id) => {
                self.run_download_write(|view| view.decline_seeding_prompt(&id, cx));
            }
            DownloadAction::PauseAll => {
                self.run_download_write(|view| view.pause_all_downloads(cx));
            }
            DownloadAction::ResumeAll => {
                self.run_download_write(|view| view.resume_all_downloads(cx));
            }
            DownloadAction::CycleSeedingPolicy => {
                self.run_download_write(|view| view.cycle_seeding_policy(cx));
            }
            DownloadAction::AdjustDownloadLimit(increase) => {
                self.run_download_write(|view| view.adjust_rate_limit(cx, increase, true));
            }
            DownloadAction::AdjustUploadLimit(increase) => {
                self.run_download_write(|view| view.adjust_rate_limit(cx, increase, false));
            }
        }
    }

    fn run_download_write<F>(&mut self, write: F)
    where
        F: FnOnce(&mut Self),
    {
        if !self.profiles_ctl.writes_blocked() {
            write(self);
        }
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(super) fn start_download_engine(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        self.start_download_engine_with_notice(id, None, TorrentStartIntent::Manual, cx)
    }

    pub(super) fn start_download_engine_with_intent(
        &mut self,
        id: &str,
        intent: TorrentStartIntent,
        cx: &mut Context<Self>,
    ) -> bool {
        self.start_download_engine_with_notice(id, None, intent, cx)
    }

    pub(super) fn start_download_engine_with_notice(
        &mut self,
        id: &str,
        notice: Option<AddNotice>,
        intent: TorrentStartIntent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.downloads_runtime.has_active(id) {
            return true;
        }
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return false;
        };
        let Some((kind, job)) = self.build_engine_start_job(&entry, intent) else {
            self.fail_download_entry(id, "No download source resolved yet".to_string());
            self.report_failed_start_immediate(id, notice, cx);
            return false;
        };
        let context = EngineStartContext {
            id: id.to_string(),
            kind,
            notice,
            expected_ctx: self.profile_ctx().cloned(),
        };
        let runtime = self.downloads_runtime.clone();
        match runtime.spawn_active_start(id.to_string(), job) {
            ActiveStartSubmission::AlreadyRunning | ActiveStartSubmission::AlreadyStarting => true,
            ActiveStartSubmission::Unavailable => {
                self.fail_download_entry(id, "Download could not start".to_string());
                self.report_failed_start_immediate(id, notice, cx);
                false
            }
            ActiveStartSubmission::Submitted(done) => {
                if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                    entry.status = DownloadStatus::Resolving;
                }
                super::ops::spawn_completion(cx, done, move |view, outcome, cx| {
                    view.finish_download_engine(context, outcome, cx);
                });
                true
            }
        }
    }

    pub(super) fn build_engine_start_job(
        &self,
        entry: &DownloadEntry,
        intent: TorrentStartIntent,
    ) -> Option<(DownloadKind, EngineStartJob)> {
        let quality_cap = self.settings_ctl.settings.quality_cap;
        let ytdlp_bin = self.settings_ctl.settings.ytdlp_bin.clone();
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let vpn_policy = self.torrent_vpn_policy(intent);
        let allow_adult = self.profiles_ctl.visibility.allow_adult();
        let discovery = settings_service::effective_torrent_discovery_config(
            self.profile_ctx(),
            self.settings_ctl.settings.torrent_discovery,
        );
        let (download_limit_bps, upload_limit_bps) = self.limit_options();
        let seed_after_complete =
            self.settings_ctl.settings.seeding_policy.decision() == SeedingDecision::Seed;
        match &entry.origin {
            DownloadOrigin::Magnet { magnet } => {
                let magnet = magnet.clone();
                let folder = entry.folder.clone();
                let season = entry.season;
                let episode = entry.episode;
                let job = move || {
                    let request = TorrentStartRequest {
                        magnet: &magnet,
                        output_dir: &folder,
                        season,
                        episode,
                        file_hint: None,
                        vpn_iface: vpn_iface.as_deref(),
                        vpn_policy,
                        discovery,
                        download_limit_bps: downloads_service::limit_option(download_limit_bps),
                        upload_limit_bps: downloads_service::limit_option(upload_limit_bps),
                        seed_after_complete,
                    };
                    downloads_service::start_torrent(&request).map(ActiveHandle::Torrent)
                };
                Some((DownloadKind::Torrent, Box::new(job)))
            }
            DownloadOrigin::Link { url } => {
                let url = url.clone();
                let folder = entry.folder.clone();
                let job = move || {
                    let request = LinkStartRequest {
                        url: &url,
                        output_dir: &folder,
                        quality_cap,
                        audio_only: false,
                        ytdlp_bin: ytdlp_bin.as_deref(),
                        allow_adult,
                    };
                    downloads_service::start_link(&request).map(ActiveHandle::Link)
                };
                Some((DownloadKind::Link, Box::new(job)))
            }
            DownloadOrigin::Title { .. } => None,
        }
    }

    fn finish_download_engine(
        &mut self,
        context: EngineStartContext,
        outcome: ActiveStartOutcome,
        cx: &mut Context<Self>,
    ) {
        if self.profile_ctx() != context.expected_ctx.as_ref() {
            if matches!(outcome, ActiveStartOutcome::Started) {
                self.downloads_runtime.stop_active_preserving(&context.id);
            }
            return;
        }
        match outcome {
            ActiveStartOutcome::Started => self.finish_engine_started_checked(context, cx),
            ActiveStartOutcome::Failed(message) => {
                self.finish_engine_failed(context, message, cx);
            }
            ActiveStartOutcome::Discarded => {}
        }
    }

    fn finish_engine_started_checked(
        &mut self,
        context: EngineStartContext,
        cx: &mut Context<Self>,
    ) {
        let id = context.id.clone();
        let protection = self.downloads_runtime.active_vpn_protection(&id);
        let unprotected = matches!(protection, Some(VpnProtection::Unprotected));
        if super::policy::must_stop_unprotected(
            protection.as_ref(),
            self.settings_ctl.settings.allow_torrents_without_vpn,
        ) {
            self.downloads_runtime.stop_active_preserving(&id);
            self.downloads_ctl.unprotected_entries.remove(&id);
            if let Some(entry) = self.downloads_ctl.entry_mut(&id) {
                entry.status = DownloadStatus::Failed {
                    message: STOPPED_TORRENTS_WITHOUT_VPN.to_string(),
                };
            }
            self.persist_downloads(cx);
            cx.notify();
            return;
        }
        self.finish_engine_started(context, cx);
        if self.downloads_runtime.has_active(&id) && unprotected {
            self.downloads_ctl.unprotected_entries.insert(id);
        } else {
            self.downloads_ctl.unprotected_entries.remove(&id);
        }
    }

    fn finish_engine_started(&mut self, context: EngineStartContext, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(&context.id) else {
            self.downloads_runtime.stop_active_preserving(&context.id);
            return;
        };
        if !matches!(entry.status, DownloadStatus::Resolving) {
            self.downloads_runtime.stop_active_preserving(&context.id);
            return;
        }
        let title = entry.title.clone();
        if let Some(entry) = self.downloads_ctl.entry_mut(&context.id) {
            entry.kind = context.kind;
        }
        self.ensure_download_poll(cx);
        if let Some(notice) = context.notice {
            self.report_add_started(notice, &title, cx);
        }
        cx.notify();
    }

    fn finish_engine_failed(
        &mut self,
        context: EngineStartContext,
        message: String,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.downloads_ctl.entry(&context.id) else {
            return;
        };
        if !matches!(entry.status, DownloadStatus::Resolving) {
            return;
        }
        let title = entry.title.clone();
        if let Some(entry) = self.downloads_ctl.entry_mut(&context.id) {
            entry.status = DownloadStatus::Failed {
                message: message.clone(),
            };
        }
        self.persist_downloads(cx);
        if let Some(notice) = context.notice {
            self.report_add_failed(notice, &title, &message, cx);
        }
        cx.notify();
    }

    fn report_failed_start_immediate(
        &mut self,
        id: &str,
        notice: Option<AddNotice>,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self.downloads_ctl.entry(id) else {
            return;
        };
        let title = entry.title.clone();
        let message = match &entry.status {
            DownloadStatus::Failed { message } => message.clone(),
            _ => "Download could not start".to_string(),
        };
        self.persist_downloads(cx);
        if let Some(notice) = notice {
            self.report_add_failed(notice, &title, &message, cx);
        }
        cx.notify();
    }

    fn fail_download_entry(&mut self, id: &str, message: String) -> bool {
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Failed { message };
        }
        false
    }

    pub(super) fn restart_download(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        self.restart_download_with_intent(id, TorrentStartIntent::Manual, cx)
    }

    pub(super) fn restart_download_with_intent(
        &mut self,
        id: &str,
        intent: TorrentStartIntent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(is_title) = self
            .downloads_ctl
            .entry(id)
            .map(|entry| matches!(entry.origin, DownloadOrigin::Title { .. }))
        else {
            return false;
        };
        if is_title {
            self.start_title_resolution(id, intent, cx)
        } else {
            if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                entry.status = DownloadStatus::Resolving;
            }
            self.start_download_engine_with_intent(id, intent, cx)
        }
    }

    fn pause_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        if !can_pause_status(&entry.status) {
            return;
        }
        let completed_path = entry.completed_file().map(Path::to_path_buf);
        if let Some(progress) = self.downloads_runtime.pause_active(id) {
            if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                entry.session.apply_progress(&progress);
                if let Some(path) = completed_path {
                    entry.session.completed_path = Some(path);
                }
                entry.status = DownloadStatus::Paused {
                    progress_bytes: progress.progress_bytes,
                    total_bytes: progress.total_bytes,
                };
            }
            self.persist_downloads(cx);
            self.ensure_download_poll(cx);
            cx.notify();
            return;
        }
        if let Some(progress) = self.downloads_runtime.pause_seed(id) {
            if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                if let Some(path) = completed_path {
                    entry.session.completed_path = Some(path);
                }
                entry.status = DownloadStatus::Paused {
                    progress_bytes: progress.verified_bytes,
                    total_bytes: progress.total_bytes,
                };
            }
            self.persist_downloads(cx);
            self.ensure_download_poll(cx);
            cx.notify();
        }
    }

    pub(super) fn resume_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        if !can_resume_status(&entry.status) {
            return;
        }
        if matches!(entry.status, DownloadStatus::Paused { .. }) {
            if self.downloads_runtime.resume_seed(id).is_some() {
                self.ensure_download_poll(cx);
                cx.notify();
                return;
            }
            if self.downloads_runtime.resume_active(id).is_some() {
                self.ensure_download_poll(cx);
                cx.notify();
                return;
            }
            if self.start_stored_seed_with_intent(id, SeedStartIntent::ResumePaused, cx) {
                self.ensure_download_poll(cx);
                self.persist_downloads(cx);
                cx.notify();
                return;
            }
        }
        self.restart_download(id, cx);
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
        cx.notify();
    }

    fn retry_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(status) = self
            .downloads_ctl
            .entry(id)
            .map(|entry| entry.status.clone())
        else {
            return;
        };
        if !can_retry_status(&status) {
            return;
        }
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.session.completed_path = None;
            entry.seeding_prompt = false;
        }
        self.restart_download(id, cx);
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
        cx.notify();
    }

    fn cancel_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        if !can_cancel_entry(&entry) {
            return;
        }
        if self.downloads_runtime.cancel_pending_title(id) {
            self.discard_cancelled_entry(id);
            self.persist_downloads(cx);
            cx.notify();
            return;
        }
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Cancelling;
        }
        let root = self.downloads_ctl.download_root.clone();
        let cleanup = EntryCleanup {
            root,
            folder: entry.folder.clone(),
            profile_ctx: self.profile_ctx().cloned(),
            entry,
        };
        let done = self.downloads_runtime.cancel_active(id, cleanup);
        let id_owned = id.to_string();
        super::ops::spawn_completion(cx, done, move |view, (), cx| {
            view.finish_cancel_download(&id_owned, cx);
        });
        cx.notify();
    }

    fn finish_cancel_download(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.downloads_ctl.remove_entry(id).is_some() {
            self.persist_downloads(cx);
            cx.notify();
        }
    }

    pub(super) fn cleanup_entry_torrent_state(&self, entry: &DownloadEntry) {
        if let Some(profile_ctx) = self.profile_ctx().cloned() {
            let _ = self
                .downloads_runtime
                .cleanup_entry_torrent_state(profile_ctx, entry.clone());
        }
    }

    const fn invalidate_remove_plan(&mut self) {
        self.downloads_ctl.remove_plan_generation =
            self.downloads_ctl.remove_plan_generation.wrapping_add(1);
    }

    fn request_remove_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        if !can_remove_status(&entry.status) {
            return;
        }
        self.invalidate_remove_plan();
        let generation = self.downloads_ctl.remove_plan_generation;
        let expected_ctx = self.profile_ctx().cloned();
        let root = self.downloads_ctl.download_root.clone();
        let protected = self.downloads_ctl.share_sources();
        let context = RemovePlanContext {
            id: entry.id.clone(),
            title: entry.title.clone(),
            expected_status: entry.status.clone(),
            expected_ctx,
            generation,
        };
        let job = move || {
            let paths = downloads_service::deletion_candidates(&entry);
            let error = if paths.is_empty() {
                None
            } else {
                downloads_service::plan_entry_deletion(&root, &entry, &protected)
                    .err()
                    .map(|error| error.to_string())
            };
            (paths, error)
        };
        let _ = super::ops::spawn_download_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, result, cx| {
                view.finish_request_remove_plan(context, result, cx);
            },
        );
    }

    fn finish_request_remove_plan(
        &mut self,
        context: RemovePlanContext,
        result: (Vec<PathBuf>, Option<String>),
        cx: &mut Context<Self>,
    ) {
        if self.downloads_ctl.remove_plan_generation != context.generation
            || self.profile_ctx() != context.expected_ctx.as_ref()
        {
            return;
        }
        let Some(entry) = self.downloads_ctl.entry(&context.id) else {
            return;
        };
        if entry.status != context.expected_status || !can_remove_status(&entry.status) {
            return;
        }
        let (paths, error) = result;
        self.downloads_ctl.remove_confirm = Some(RemoveConfirm {
            entry_id: context.id,
            title: context.title,
            paths,
            error,
        });
        cx.notify();
    }

    fn confirm_remove_keep(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(removed) = self.downloads_ctl.remove_entry(id) else {
            return;
        };
        self.invalidate_remove_plan();
        self.cleanup_entry_torrent_state(&removed);
        self.downloads_ctl.remove_confirm = None;
        self.downloads_runtime.cancel_pending_title(id);
        self.downloads_runtime.stop_active_preserving(id);
        self.downloads_runtime.stop_seed(id);
        self.close_export_dialog_for(ExportTarget::Entry(id.to_string()));
        self.persist_downloads(cx);
        self.set_status(format!("Removed {} from the list", removed.title), cx);
        cx.notify();
    }

    fn confirm_remove_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(confirm) = self.downloads_ctl.remove_confirm.clone() else {
            return;
        };
        if confirm.entry_id != id || self.downloads_ctl.remove_in_progress.as_deref() == Some(id) {
            return;
        }
        if let Some(error) = confirm.error {
            self.set_remove_confirm_error(error, cx);
            return;
        }
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            self.downloads_ctl.remove_confirm = None;
            cx.notify();
            return;
        };
        let protected = self.downloads_ctl.share_sources();
        let root = self.downloads_ctl.download_root.clone();
        let context = DeletePlanContext {
            id: entry.id.clone(),
            title: entry.title.clone(),
            expected_ctx: self.profile_ctx().cloned(),
        };
        let paths = confirm.paths;
        let folder = entry.folder.clone();
        let job = move || {
            downloads_service::plan_listed_deletion(&root, &folder, &paths, &protected)
                .map_err(|error| error.to_string())
        };
        self.downloads_ctl.remove_in_progress = Some(id.to_string());
        let scheduled = super::ops::spawn_download_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, plan, cx| {
                view.finish_remove_delete_plan(context, entry, plan, cx);
            },
        );
        if !scheduled {
            self.clear_remove_progress(id);
        }
        cx.notify();
    }

    fn finish_remove_delete_plan(
        &mut self,
        context: DeletePlanContext,
        entry: DownloadEntry,
        plan: Result<DeletionPlan, String>,
        cx: &mut Context<Self>,
    ) {
        let plan = match plan {
            Ok(plan) => plan,
            Err(error) => {
                self.clear_remove_progress(&context.id);
                self.set_remove_confirm_error(error, cx);
                return;
            }
        };
        if self.profile_ctx() != context.expected_ctx.as_ref()
            || self.downloads_ctl.entry(&context.id).is_none()
        {
            self.clear_remove_progress(&context.id);
            return;
        }
        self.downloads_runtime.cancel_pending_title(&context.id);
        let profile_ctx = context.expected_ctx;
        let entry_for_job = entry.clone();
        let cleanup = move || {
            let result = downloads_service::execute_entry_deletion(&plan);
            if result.is_ok()
                && let Some(ctx) = profile_ctx.as_ref()
            {
                downloads_service::cleanup_entry_torrent_state(ctx, &entry_for_job);
            }
            result.map_err(|error| error.to_string())
        };
        let done = self
            .downloads_runtime
            .stop_entry_handles_then(&context.id, cleanup);
        let id_owned = context.id;
        let title = context.title;
        super::ops::spawn_completion(cx, done, move |view, result, cx| {
            view.finish_remove_delete(&id_owned, &title, result, cx);
        });
    }

    fn clear_remove_progress(&mut self, id: &str) {
        if self.downloads_ctl.remove_in_progress.as_deref() == Some(id) {
            self.downloads_ctl.remove_in_progress = None;
        }
    }

    fn finish_remove_delete(
        &mut self,
        id: &str,
        title: &str,
        result: std::result::Result<usize, String>,
        cx: &mut Context<Self>,
    ) {
        self.clear_remove_progress(id);
        match result {
            Ok(count) => {
                self.downloads_ctl.remove_entry(id);
                self.downloads_ctl.remove_confirm = None;
                self.close_export_dialog_for(ExportTarget::Entry(id.to_string()));
                self.persist_downloads(cx);
                self.set_status(format!("Deleted {count} file(s) from {title}"), cx);
                cx.notify();
            }
            Err(error) => {
                self.set_remove_confirm_error(error, cx);
            }
        }
    }

    fn set_remove_confirm_error(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(current) = self.downloads_ctl.remove_confirm.as_mut() {
            current.error = Some(message);
        }
        cx.notify();
    }

    fn play_download(&mut self, id: &str, _window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        let path = match &entry.status {
            DownloadStatus::Completed { path } | DownloadStatus::Seeding { path, .. } => {
                path.clone()
            }
            _ => return,
        };
        let target = PlayTarget {
            id: id.to_string(),
            path: path.clone(),
            entry: entry.clone(),
            expected_ctx: self.profile_ctx().cloned(),
        };
        let expected_len = entry.session.file_len;
        let job = move || downloads_service::verified_completion_status(&path, expected_len);
        let _ = super::ops::spawn_download_window_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, verified, window, cx| {
                view.finish_play_download(target, verified, window, cx);
            },
        );
    }

    fn finish_play_download(
        &mut self,
        target: PlayTarget,
        verified: DownloadStatus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profile_ctx() != target.expected_ctx.as_ref() {
            return;
        }
        let Some(entry) = self.downloads_ctl.entry(&target.id) else {
            return;
        };
        let still_playable = match &entry.status {
            DownloadStatus::Completed { path } | DownloadStatus::Seeding { path, .. } => {
                path == &target.path
            }
            _ => false,
        };
        if !still_playable {
            return;
        }
        if !matches!(verified, DownloadStatus::Completed { .. }) {
            if let Some(entry) = self.downloads_ctl.entry_mut(&target.id) {
                entry.status = verified;
            }
            self.persist_downloads(cx);
            cx.notify();
            return;
        }
        let media = download_media(&target.entry, &target.id, &target.path);
        self.play_media(&media, window, cx);
    }
}

fn download_media(entry: &DownloadEntry, id: &str, path: &Path) -> MediaRef {
    let kind = if entry.episode_label.is_some() {
        MediaKind::Episode
    } else {
        MediaKind::Movie
    };
    let mut external_ids = ExternalIds::default();
    let mut torrent_file_index = None;
    if let Some((infohash, file_index)) = entry.session.resume_identity() {
        external_ids.infohash = Some(infohash.to_string());
        torrent_file_index = Some(file_index);
    }
    MediaRef {
        id: format!("download:{id}"),
        title: entry.title.clone(),
        kind,
        source_label: "Download".to_string(),
        episode_label: entry.episode_label.clone(),
        play_target: Some(path.to_string_lossy().into_owned()),
        poster_path: entry.poster_path.clone(),
        external_ids,
        torrent_file_index,
        available: true,
        ..MediaRef::default()
    }
}
