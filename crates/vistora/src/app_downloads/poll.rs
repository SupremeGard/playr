use std::path::PathBuf;

use gpui_kit::Context;

use crate::services::ProfileContext;
use crate::services::downloads_service::{
    self, DownloadProgress, EngineDownloadState, ShareProgress, ShareState,
};
use crate::state::downloads_state::{DownloadKind, DownloadStatus};

use super::{DOWNLOAD_POLL_INTERVAL, VistoraView};

#[derive(Default)]
struct PollUpdate {
    changed: bool,
    persist: bool,
    cancelled_folders: Vec<PathBuf>,
}

impl PollUpdate {
    const fn record_change_and_persist(&mut self) {
        self.changed = true;
        self.persist = true;
    }
}

struct CompletionContext {
    id: String,
    progress: DownloadProgress,
    expected_ctx: Option<ProfileContext>,
}

impl VistoraView {
    pub(super) fn ensure_download_poll(&mut self, cx: &mut Context<Self>) {
        if self
            .downloads_ctl
            .poll_task
            .as_ref()
            .is_some_and(|task| !task.is_ready())
        {
            return;
        }
        if !self.has_download_work() {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(DOWNLOAD_POLL_INTERVAL).await;
                let keep = this
                    .update(cx, VistoraView::poll_downloads_once)
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        });
        self.downloads_ctl.poll_task = Some(task);
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) fn test_poll_downloads_once(&mut self, cx: &mut Context<Self>) -> bool {
        self.poll_downloads_once(cx)
    }

    fn poll_downloads_once(&mut self, cx: &mut Context<Self>) -> bool {
        let mut poll = PollUpdate::default();
        self.store_polled_torrents(&mut poll, cx);
        self.poll_active_downloads(&mut poll, cx);
        self.poll_active_seeds(&mut poll);
        self.poll_share_progress(&mut poll);
        self.finish_poll(poll, cx);
        self.has_download_work()
    }

    fn store_polled_torrents(&mut self, _poll: &mut PollUpdate, cx: &mut Context<Self>) {
        let store_ids: Vec<String> = self
            .downloads_runtime
            .active_ids()
            .into_iter()
            .filter(|id| {
                self.downloads_ctl.entry(id).is_some_and(|entry| {
                    entry.kind == DownloadKind::Torrent && entry.session.torrent_path.is_none()
                }) && !self.downloads_ctl.pending_torrent_stores.contains(id)
            })
            .collect();
        for id in store_ids {
            let Some(bytes) = self.downloads_runtime.active_torrent_bytes(&id) else {
                continue;
            };
            let Some(profile_ctx) = self.profile_ctx().cloned() else {
                continue;
            };
            self.downloads_ctl.pending_torrent_stores.insert(id.clone());
            let expected_ctx = profile_ctx.clone();
            let job_id = id.clone();
            let callback_id = id.clone();
            let job = move || downloads_service::store_torrent_bytes(&profile_ctx, &job_id, &bytes);
            let scheduled = super::ops::spawn_download_job(
                &self.downloads_runtime,
                cx,
                job,
                move |view, result, cx| {
                    view.finish_store_torrent(&callback_id, Some(&expected_ctx), result, cx);
                },
            );
            if !scheduled {
                self.downloads_ctl.pending_torrent_stores.remove(&id);
            }
        }
    }

    fn finish_store_torrent(
        &mut self,
        id: &str,
        expected_ctx: Option<&ProfileContext>,
        result: std::result::Result<PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        self.downloads_ctl.pending_torrent_stores.remove(id);
        if self.profile_ctx() != expected_ctx {
            if result.is_ok()
                && let Some(ctx) = expected_ctx.cloned()
            {
                let _ = self
                    .downloads_runtime
                    .remove_stored_torrent_for_id(ctx, id.to_string());
            }
            return;
        }
        match result {
            Ok(path) => {
                let Some(entry) = self.downloads_ctl.entry_mut(id) else {
                    if let Some(ctx) = self.profile_ctx().cloned() {
                        let _ = self
                            .downloads_runtime
                            .remove_stored_torrent_for_id(ctx, id.to_string());
                    }
                    return;
                };
                if entry.session.torrent_path.is_some() {
                    return;
                }
                entry.session.torrent_path = Some(path);
                self.persist_downloads(cx);
                cx.notify();
            }
            Err(error) => {
                tracing::debug!(%error, download = id, "downloads: could not store .torrent");
            }
        }
    }

    fn poll_active_downloads(&mut self, poll: &mut PollUpdate, cx: &mut Context<Self>) {
        let snapshots = self.downloads_runtime.active_snapshots();
        for (id, progress) in snapshots {
            self.poll_active_download(id, progress, poll, cx);
        }
    }

    fn poll_active_download(
        &mut self,
        id: String,
        progress: DownloadProgress,
        poll: &mut PollUpdate,
        cx: &mut Context<Self>,
    ) {
        if progress.state == EngineDownloadState::Cancelled {
            self.handle_cancelled_active_download(&id, poll);
            return;
        }
        if progress.state == EngineDownloadState::Stopped {
            self.handle_stopped_active_download(&id, &progress, poll);
            return;
        }
        if self.downloads_ctl.pending_completion_checks.contains(&id) {
            return;
        }
        if progress.state == EngineDownloadState::Completed {
            self.handle_completed_active_download(id, progress, cx);
            return;
        }
        self.apply_active_download_progress(&id, &progress, poll);
    }

    fn handle_completed_active_download(
        &mut self,
        id: String,
        progress: DownloadProgress,
        cx: &mut Context<Self>,
    ) {
        let Some(entry_snapshot) = self.downloads_ctl.entry(&id).cloned() else {
            self.downloads_runtime.release_active(&id);
            return;
        };
        let Some(path) = progress.file_path.clone() else {
            let status = DownloadStatus::Failed {
                message: "Download completed without an output file".to_string(),
            };
            self.apply_verified_download_status(&id, progress, status, cx);
            return;
        };
        let expected_len = progress.file_len.or(entry_snapshot.session.file_len);
        self.downloads_ctl
            .pending_completion_checks
            .insert(id.clone());
        let context = CompletionContext {
            id: id.clone(),
            progress,
            expected_ctx: self.profile_ctx().cloned(),
        };
        let job = move || downloads_service::verified_completion_status(&path, expected_len);
        let scheduled = super::ops::spawn_download_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, verified, cx| {
                view.finish_completed_active_download(context, verified, cx);
            },
        );
        if !scheduled {
            self.downloads_ctl.pending_completion_checks.remove(&id);
        }
    }

    fn finish_completed_active_download(
        &mut self,
        context: CompletionContext,
        verified: DownloadStatus,
        cx: &mut Context<Self>,
    ) {
        self.downloads_ctl
            .pending_completion_checks
            .remove(&context.id);
        if self.profile_ctx() != context.expected_ctx.as_ref() {
            return;
        }
        let Some(entry) = self.downloads_ctl.entry(&context.id) else {
            self.downloads_runtime.release_active(&context.id);
            return;
        };
        if matches!(entry.status, DownloadStatus::Cancelling) {
            return;
        }
        self.apply_verified_download_status(&context.id, context.progress, verified, cx);
    }

    fn apply_verified_download_status(
        &mut self,
        id: &str,
        progress: DownloadProgress,
        new_status: DownloadStatus,
        cx: &mut Context<Self>,
    ) {
        let Some(entry_snapshot) = self.downloads_ctl.entry(id).cloned() else {
            self.downloads_runtime.release_active(id);
            return;
        };
        let old_badge = entry_snapshot.status.badge_label();
        let old_was_completed = matches!(
            entry_snapshot.status,
            DownloadStatus::Completed { .. } | DownloadStatus::Seeding { .. }
        );
        let old_was_completed_only =
            matches!(entry_snapshot.status, DownloadStatus::Completed { .. });
        let mut session_changed = false;
        let mut status_changed = false;
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            let old_session = entry.session.clone();
            entry.session.apply_progress(&progress);
            match &new_status {
                DownloadStatus::Completed { path } | DownloadStatus::Seeding { path, .. } => {
                    entry.session.completed_path = Some(path.clone());
                }
                _ => {}
            }
            session_changed = entry.session != old_session;
            if entry.status != new_status {
                entry.status = new_status.clone();
                status_changed = true;
            }
        }
        let terminal = new_status.is_terminal();
        let session_or_status_changed = session_changed || status_changed;
        let persist =
            session_or_status_changed || old_badge != new_status.badge_label() || terminal;
        if terminal {
            self.downloads_runtime.release_active(id);
            self.downloads_ctl.set_entry_unprotected(id, false);
        }
        let should_check_seeding = matches!(new_status, DownloadStatus::Completed { .. })
            && !old_was_completed_only
            && entry_snapshot.kind == DownloadKind::Torrent;
        let newly_completed =
            matches!(new_status, DownloadStatus::Completed { .. }) && !old_was_completed;
        if persist {
            self.persist_downloads(cx);
        }
        if newly_completed {
            self.set_status(format!("Download complete · {}", entry_snapshot.title), cx);
            self.load_library(cx);
        }
        if should_check_seeding {
            let _ = self.handle_completed_torrent_seeding(id, cx);
        }
        if session_or_status_changed || old_badge != new_status.badge_label() {
            cx.notify();
        }
    }

    fn apply_active_download_progress(
        &mut self,
        id: &str,
        progress: &DownloadProgress,
        poll: &mut PollUpdate,
    ) {
        let Some(entry_snapshot) = self.downloads_ctl.entry(id).cloned() else {
            self.downloads_runtime.release_active(id);
            return;
        };
        let expected_len = progress.file_len.or(entry_snapshot.session.file_len);
        let Some(new_status) = DownloadStatus::from_progress_with_expected(progress, expected_len)
        else {
            return;
        };
        let terminal = new_status.is_terminal();
        let old_badge = entry_snapshot.status.badge_label();
        let mut session_changed = false;
        let mut status_changed = false;
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            let old_session = entry.session.clone();
            entry.session.apply_progress(progress);
            if let DownloadStatus::Seeding { path, .. } = &new_status {
                entry.session.completed_path = Some(path.clone());
            }
            session_changed = entry.session != old_session;
            if entry.status != new_status {
                entry.status = new_status.clone();
                status_changed = true;
            }
        }
        if session_changed || status_changed {
            poll.changed = true;
        }
        if session_changed || old_badge != new_status.badge_label() {
            poll.persist = true;
        }
        if terminal {
            self.downloads_runtime.release_active(id);
            self.downloads_ctl.set_entry_unprotected(id, false);
            poll.persist = true;
        }
    }

    fn handle_cancelled_active_download(&mut self, id: &str, poll: &mut PollUpdate) {
        self.downloads_runtime.release_active(id);
        self.downloads_ctl.set_entry_unprotected(id, false);
        if let Some(removed) = self.downloads_ctl.remove_entry(id) {
            self.cleanup_entry_torrent_state(&removed);
            poll.cancelled_folders.push(removed.folder);
        }
        poll.record_change_and_persist();
    }

    fn handle_stopped_active_download(
        &mut self,
        id: &str,
        progress: &DownloadProgress,
        poll: &mut PollUpdate,
    ) {
        self.downloads_runtime.release_active(id);
        self.downloads_ctl.set_entry_unprotected(id, false);
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Paused {
                progress_bytes: progress.progress_bytes,
                total_bytes: progress.total_bytes,
            };
        }
        poll.record_change_and_persist();
    }

    fn poll_active_seeds(&mut self, poll: &mut PollUpdate) {
        let seed_snapshots = self.downloads_runtime.seed_snapshots();
        for (id, share_progress) in seed_snapshots {
            self.poll_active_seed(&id, share_progress, poll);
        }
    }

    fn stop_active_seed(&mut self, id: &str) {
        self.downloads_runtime.stop_seed(id);
    }

    fn poll_active_seed(&mut self, id: &str, share_progress: ShareProgress, poll: &mut PollUpdate) {
        let Some(entry_snapshot) = self.downloads_ctl.entry(id).cloned() else {
            self.stop_active_seed(id);
            self.downloads_ctl.set_entry_unprotected(id, false);
            return;
        };
        let Some(path) = entry_snapshot.session.completed_path.clone() else {
            self.stop_active_seed(id);
            self.downloads_ctl.set_entry_unprotected(id, false);
            return;
        };
        let new_status = DownloadStatus::from_share_progress(&share_progress, &path);
        let old_badge = entry_snapshot.status.badge_label();
        let terminal_seed = matches!(
            share_progress.state,
            ShareState::Failed | ShareState::Stopped
        );
        if let Some(entry) = self.downloads_ctl.entry_mut(id)
            && entry.status != new_status
        {
            entry.status = new_status.clone();
            poll.changed = true;
        }
        if old_badge != new_status.badge_label() {
            poll.persist = true;
        }
        if terminal_seed {
            self.downloads_runtime.release_seed(id);
            self.downloads_ctl.set_entry_unprotected(id, false);
            poll.persist = true;
            if share_progress.state == ShareState::Failed
                && let Some(error) = share_progress.error
            {
                tracing::debug!(%error, "downloads: stored-torrent seeding failed");
            }
        }
    }

    fn poll_share_progress(&mut self, poll: &mut PollUpdate) {
        let mut updates = Vec::new();
        let mut terminal_ids = Vec::new();
        for share in &self.downloads_ctl.shares {
            let Some(progress) = self.downloads_runtime.share_progress(&share.id) else {
                continue;
            };
            if !matches!(
                progress.state,
                ShareState::Checking | ShareState::Seeding | ShareState::Paused
            ) {
                terminal_ids.push(share.id.clone());
            }
            if progress != share.progress {
                updates.push((share.id.clone(), progress));
            }
        }
        for (id, progress) in updates {
            if let Some(share) = self.downloads_ctl.share_mut(&id) {
                share.progress = progress;
                poll.changed = true;
            }
        }
        for id in terminal_ids {
            self.downloads_ctl.set_share_unprotected(&id, false);
        }
    }

    fn finish_poll(&mut self, poll: PollUpdate, cx: &mut Context<Self>) {
        let PollUpdate {
            changed,
            persist,
            cancelled_folders,
        } = poll;
        for folder in cancelled_folders {
            self.downloads_runtime
                .remove_folder(self.downloads_ctl.download_root.clone(), folder);
        }
        if persist {
            self.persist_downloads(cx);
        }
        if changed {
            cx.notify();
        }
    }
}
