use std::path::Path;

#[cfg(not(all(test, feature = "vistora-tests")))]
use gpui_kit::AppContext as _;
use gpui_kit::{Context, Window};

use crate::pages::downloads::DownloadAction;
use crate::services::downloads_service::{
    self, ActiveHandle, EntryCleanup, LinkStartRequest, SeedingDecision, TorrentStartRequest,
    verified_completion_status,
};
use crate::services::settings_service;
use crate::services::{ExternalIds, MediaKind, MediaRef};
use crate::state::downloads_state::{
    DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus, ExportTarget, RemoveConfirm,
    can_cancel_entry, can_pause_status, can_remove_status, can_resume_status, can_retry_status,
};

use super::VistoraView;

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

    pub(super) fn start_download_engine(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if self.downloads_runtime.has_active(id) {
            return true;
        }
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return false;
        };
        let quality_cap = self.settings_ctl.settings.quality_cap;
        let ytdlp_bin = self.settings_ctl.settings.ytdlp_bin.clone();
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let discovery = settings_service::effective_torrent_discovery_config(
            self.profile_ctx(),
            self.settings_ctl.settings.torrent_discovery,
        );
        let (download_limit_bps, upload_limit_bps) = self.limit_options();
        let seed_after_complete =
            self.settings_ctl.settings.seeding_policy.decision() == SeedingDecision::Seed;
        let started = match (&entry.origin, entry.kind) {
            (DownloadOrigin::Magnet { magnet }, _) => {
                downloads_service::start_torrent(&TorrentStartRequest {
                    magnet,
                    output_dir: &entry.folder,
                    season: entry.season,
                    episode: entry.episode,
                    file_hint: None,
                    vpn_iface: vpn_iface.as_deref(),
                    discovery,
                    download_limit_bps: downloads_service::limit_option(download_limit_bps),
                    upload_limit_bps: downloads_service::limit_option(upload_limit_bps),
                    seed_after_complete,
                })
                .map(|handle| (ActiveHandle::Torrent(handle), DownloadKind::Torrent))
            }
            (DownloadOrigin::Link { url }, _) => downloads_service::start_link(&LinkStartRequest {
                url,
                output_dir: &entry.folder,
                quality_cap,
                audio_only: false,
                ytdlp_bin: ytdlp_bin.as_deref(),
            })
            .map(|handle| (ActiveHandle::Link(handle), DownloadKind::Link)),
            (DownloadOrigin::Title { .. }, _) => Err("No download source resolved yet".to_string()),
        };
        match started {
            Ok((handle, kind)) => {
                if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                    entry.status = DownloadStatus::Resolving;
                    entry.kind = kind;
                }
                if !self.downloads_runtime.insert_active(id.to_string(), handle) {
                    return false;
                }
                self.ensure_download_poll(cx);
                true
            }
            Err(message) => self.fail_download_entry(id, message),
        }
    }

    fn fail_download_entry(&mut self, id: &str, message: String) -> bool {
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Failed { message };
        }
        false
    }

    pub(super) fn restart_download(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(is_title) = self
            .downloads_ctl
            .entry(id)
            .map(|entry| matches!(entry.origin, DownloadOrigin::Title { .. }))
        else {
            return false;
        };
        if is_title {
            self.start_title_resolution(id, cx)
        } else {
            if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                entry.status = DownloadStatus::Resolving;
            }
            self.start_download_engine(id, cx)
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
            if self.start_stored_seed(id, cx) {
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
        let task = cx.spawn(async move |this, cx| {
            #[cfg(all(test, feature = "vistora-tests"))]
            let _ = done.await;
            #[cfg(not(all(test, feature = "vistora-tests")))]
            {
                cx.background_spawn(async move {
                    let _ = done.wait_blocking();
                })
                .await;
            }
            let _ = this.update(cx, |view, cx| {
                view.finish_cancel_download(&id_owned, cx);
            });
        });
        task.detach();
        cx.notify();
    }

    fn finish_cancel_download(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.downloads_ctl.remove_entry(id).is_some() {
            self.persist_downloads(cx);
            cx.notify();
        }
    }

    pub(super) fn cleanup_entry_torrent_state(&self, entry: &DownloadEntry) {
        if let Some(profile_ctx) = self.profile_ctx() {
            downloads_service::cleanup_entry_torrent_state(profile_ctx, entry);
        }
    }

    fn request_remove_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        if !can_remove_status(&entry.status) {
            return;
        }
        let paths = downloads_service::deletion_candidates(&entry);
        let protected = self.downloads_ctl.share_sources();
        let error = if paths.is_empty() {
            None
        } else {
            downloads_service::plan_entry_deletion(
                &self.downloads_ctl.download_root,
                &entry,
                &protected,
            )
            .err()
            .map(|error| error.to_string())
        };
        self.downloads_ctl.remove_confirm = Some(RemoveConfirm {
            entry_id: entry.id,
            title: entry.title,
            paths,
            error,
        });
        cx.notify();
    }

    fn confirm_remove_keep(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(removed) = self.downloads_ctl.remove_entry(id) else {
            return;
        };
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
        let plan = match downloads_service::plan_listed_deletion(
            &root,
            &entry.folder,
            &confirm.paths,
            &protected,
        ) {
            Ok(plan) => plan,
            Err(error) => {
                self.set_remove_confirm_error(error.to_string(), cx);
                return;
            }
        };
        self.downloads_runtime.cancel_pending_title(id);
        if !self.downloads_runtime.has_entry_handles(id) {
            let result =
                downloads_service::execute_entry_deletion(&plan).map_err(|error| error.to_string());
            self.finish_remove_delete_sync(id, &entry.title, result, cx);
            return;
        }
        let profile_ctx = self.profile_ctx().cloned();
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
        let done = self.downloads_runtime.stop_entry_handles_then(id, cleanup);
        self.downloads_ctl.remove_in_progress = Some(id.to_string());
        let id_owned = id.to_string();
        let title = entry.title.clone();
        let task = cx.spawn(async move |this, cx| {
            #[cfg(all(test, feature = "vistora-tests"))]
            let result = done
                .await
                .unwrap_or_else(|()| Err("Download cleanup worker stopped".to_string()));
            #[cfg(not(all(test, feature = "vistora-tests")))]
            let result = cx
                .background_spawn(async move { done.wait_blocking() })
                .await
                .unwrap_or_else(|()| Err("Download cleanup worker stopped".to_string()));
            let _ = this.update(cx, |view, cx| {
                view.finish_remove_delete(&id_owned, &title, result, cx);
            });
        });
        task.detach();
        cx.notify();
    }

    fn finish_remove_delete_sync(
        &mut self,
        id: &str,
        title: &str,
        result: std::result::Result<usize, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(count) => {
                if let Some(removed) = self.downloads_ctl.remove_entry(id) {
                    self.cleanup_entry_torrent_state(&removed);
                }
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

    fn finish_remove_delete(
        &mut self,
        id: &str,
        title: &str,
        result: std::result::Result<usize, String>,
        cx: &mut Context<Self>,
    ) {
        if self.downloads_ctl.remove_in_progress.as_deref() == Some(id) {
            self.downloads_ctl.remove_in_progress = None;
        }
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

    fn play_download(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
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
        let verified = verified_completion_status(&path, entry.session.file_len);
        if !matches!(verified, DownloadStatus::Completed { .. }) {
            if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                entry.status = verified;
            }
            self.persist_downloads(cx);
            cx.notify();
            return;
        }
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
        let media = MediaRef {
            id: format!("download:{id}"),
            title: entry.title,
            kind,
            source_label: "Download".to_string(),
            episode_label: entry.episode_label,
            play_target: Some(path.to_string_lossy().into_owned()),
            poster_path: entry.poster_path,
            external_ids,
            torrent_file_index,
            available: true,
            ..MediaRef::default()
        };
        self.play_media(&media, window, cx);
    }
}
