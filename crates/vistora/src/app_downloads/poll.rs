use std::path::PathBuf;

use gpui_kit::Context;

use crate::services::downloads_service::{
    self, DownloadProgress, EngineDownloadState, ShareProgress, ShareState,
};
use crate::state::downloads_state::{ActiveDownload, DownloadKind, DownloadStatus};

use super::{DOWNLOAD_POLL_INTERVAL, VistoraView};

#[derive(Default)]
struct PollUpdate {
    changed: bool,
    persist: bool,
    completed_title: Option<String>,
    cancelled_folders: Vec<PathBuf>,
    completed_ids: Vec<String>,
}

impl PollUpdate {
    const fn record_change_and_persist(&mut self) {
        self.changed = true;
        self.persist = true;
    }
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
        if !self.downloads_ctl.has_active_work() {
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

    fn poll_downloads_once(&mut self, cx: &mut Context<Self>) -> bool {
        let mut poll = PollUpdate::default();
        self.store_polled_torrents(&mut poll);
        self.poll_active_downloads(&mut poll);
        self.poll_completed_torrent_seeding(&mut poll, cx);
        self.poll_active_seeds(&mut poll);
        self.poll_share_progress(&mut poll);
        self.finish_poll(poll, cx);
        self.downloads_ctl.has_active_work()
    }

    fn store_polled_torrents(&mut self, poll: &mut PollUpdate) {
        let store_ids: Vec<String> = self
            .downloads_ctl
            .active
            .keys()
            .filter(|id| {
                self.downloads_ctl.entry(id).is_some_and(|entry| {
                    entry.kind == DownloadKind::Torrent && entry.session.torrent_path.is_none()
                })
            })
            .cloned()
            .collect();
        for id in store_ids {
            let bytes = self
                .downloads_ctl
                .active
                .get(&id)
                .and_then(ActiveDownload::torrent_bytes);
            if let Some(bytes) = bytes
                && self.store_entry_torrent(&id, bytes)
            {
                poll.record_change_and_persist();
            }
        }
    }

    fn poll_active_downloads(&mut self, poll: &mut PollUpdate) {
        let snapshots: Vec<(String, DownloadProgress)> = self
            .downloads_ctl
            .active
            .iter()
            .map(|(id, active)| (id.clone(), active.progress()))
            .collect();
        for (id, progress) in snapshots {
            self.poll_active_download(id, progress, poll);
        }
    }

    fn poll_active_download(
        &mut self,
        id: String,
        progress: DownloadProgress,
        poll: &mut PollUpdate,
    ) {
        if progress.state == EngineDownloadState::Cancelled {
            self.handle_cancelled_active_download(&id, poll);
            return;
        }
        if progress.state == EngineDownloadState::Stopped {
            self.handle_stopped_active_download(&id, &progress, poll);
            return;
        }
        self.apply_active_download_progress(&id, &progress, poll);
    }

    fn handle_cancelled_active_download(&mut self, id: &str, poll: &mut PollUpdate) {
        self.downloads_ctl.active.remove(id);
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
        self.downloads_ctl.active.remove(id);
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Paused {
                progress_bytes: progress.progress_bytes,
                total_bytes: progress.total_bytes,
            };
        }
        poll.record_change_and_persist();
    }

    fn apply_active_download_progress(
        &mut self,
        id: &str,
        progress: &DownloadProgress,
        poll: &mut PollUpdate,
    ) {
        let Some(entry_snapshot) = self.downloads_ctl.entry(id).cloned() else {
            self.downloads_ctl.active.remove(id);
            return;
        };
        let expected_len = progress.file_len.or(entry_snapshot.session.file_len);
        let Some(new_status) = DownloadStatus::from_progress_with_expected(progress, expected_len)
        else {
            return;
        };
        let terminal = new_status.is_terminal();
        let old_badge = entry_snapshot.status.badge_label();
        let old_was_completed = matches!(
            entry_snapshot.status,
            DownloadStatus::Completed { .. } | DownloadStatus::Seeding { .. }
        );
        let old_was_completed_only =
            matches!(entry_snapshot.status, DownloadStatus::Completed { .. });
        let mut session_changed = false;
        let mut status_changed = false;
        let mut newly_completed = None;
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            let old_session = entry.session.clone();
            entry.session.apply_progress(progress);
            match &new_status {
                DownloadStatus::Completed { path } | DownloadStatus::Seeding { path, .. } => {
                    entry.session.completed_path = Some(path.clone());
                }
                _ => {}
            }
            session_changed = entry.session != old_session;
            if entry.status != new_status {
                if matches!(new_status, DownloadStatus::Completed { .. })
                    && !old_was_completed_only
                    && entry_snapshot.kind == DownloadKind::Torrent
                {
                    poll.completed_ids.push(id.to_string());
                }
                entry.status = new_status.clone();
                status_changed = true;
                if matches!(new_status, DownloadStatus::Completed { .. }) && !old_was_completed {
                    newly_completed = Some(entry.title.clone());
                }
            }
        }
        if session_changed || status_changed {
            poll.changed = true;
        }
        if session_changed || old_badge != new_status.badge_label() {
            poll.persist = true;
        }
        if terminal {
            self.downloads_ctl.active.remove(id);
            poll.persist = true;
            if let Some(title) = newly_completed {
                poll.completed_title = Some(title);
            }
        }
    }

    fn poll_completed_torrent_seeding(&mut self, poll: &mut PollUpdate, cx: &mut Context<Self>) {
        let completed_ids = std::mem::take(&mut poll.completed_ids);
        for id in completed_ids {
            if self.handle_completed_torrent_seeding(&id, cx) {
                poll.record_change_and_persist();
            }
        }
    }

    fn poll_active_seeds(&mut self, poll: &mut PollUpdate) {
        let seed_snapshots: Vec<(String, ShareProgress)> = self
            .downloads_ctl
            .active_seeds
            .iter()
            .map(|(id, handle)| (id.clone(), handle.progress()))
            .collect();
        for (id, share_progress) in seed_snapshots {
            self.poll_active_seed(&id, share_progress, poll);
        }
    }

    fn stop_active_seed(&mut self, id: &str) {
        if let Some(handle) = self.downloads_ctl.take_active_seed(id) {
            handle.stop();
        }
    }

    fn poll_active_seed(&mut self, id: &str, share_progress: ShareProgress, poll: &mut PollUpdate) {
        let Some(entry_snapshot) = self.downloads_ctl.entry(id).cloned() else {
            self.stop_active_seed(id);
            return;
        };
        let Some(path) = entry_snapshot.session.completed_path.clone() else {
            self.stop_active_seed(id);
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
            self.downloads_ctl.active_seeds.remove(id);
            poll.persist = true;
            if share_progress.state == ShareState::Failed
                && let Some(error) = share_progress.error
            {
                tracing::debug!(%error, "downloads: stored-torrent seeding failed");
            }
        }
    }

    fn poll_share_progress(&mut self, poll: &mut PollUpdate) {
        for share in &mut self.downloads_ctl.shares {
            let progress = share.handle.progress();
            if progress != share.progress {
                share.progress = progress;
                poll.changed = true;
            }
        }
    }

    fn finish_poll(&mut self, poll: PollUpdate, cx: &mut Context<Self>) {
        let PollUpdate {
            changed,
            persist,
            completed_title,
            cancelled_folders,
            completed_ids: _,
        } = poll;
        for folder in cancelled_folders {
            Self::spawn_delete_download_folder(
                self.downloads_ctl.download_root.clone(),
                folder,
                cx,
            );
        }
        if persist {
            self.persist_downloads(cx);
        }
        if let Some(title) = completed_title {
            self.set_status(format!("Download complete · {title}"), cx);
            self.load_library(cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn store_entry_torrent(&mut self, id: &str, bytes: Vec<u8>) -> bool {
        let Some(profile_ctx) = self.profile_ctx().cloned() else {
            return false;
        };
        match downloads_service::store_torrent_bytes(&profile_ctx, id, &bytes) {
            Ok(path) => {
                if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                    entry.session.torrent_path = Some(path);
                    return true;
                }
                false
            }
            Err(error) => {
                tracing::debug!(%error, download = id, "downloads: could not store .torrent");
                false
            }
        }
    }
}
