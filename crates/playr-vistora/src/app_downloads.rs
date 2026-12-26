use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::{AppContext as _, Context, Window};

use super::app::VistoraView;
use super::pages::downloads::DownloadAction;
use super::services::downloads_service::{
    self, ClassifiedDownload, DownloadInputKind, EngineDownloadState, LinkStartRequest,
    MediaDownloadSource, TorrentSessionMeta, TorrentStartRequest, verified_completion_status,
};
use super::services::playback_service;
use super::services::settings_service;
use super::services::{ExternalIds, MediaKind, MediaRef};
use super::state::downloads_state::{
    ActiveDownload, DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus, can_cancel_status,
    can_pause_status, can_remove_status, can_resume_status, can_retry_status,
};

const DOWNLOAD_POLL_INTERVAL: Duration = Duration::from_millis(200);
const LOCAL_REJECTION: &str =
    "Local files are already in your library. Paste a magnet, video URL, or title instead.";
const EMPTY_INPUT_ERROR: &str = "Paste a magnet, video URL, or title first.";

struct NewDownload {
    title: String,
    origin: DownloadOrigin,
    kind: DownloadKind,
    season: Option<u32>,
    episode: Option<u32>,
    episode_label: Option<String>,
    poster_path: Option<PathBuf>,
}

enum DownloadAddOutcome {
    Started { title: String },
    Failed { title: String, message: String },
}

impl VistoraView {
    pub(crate) fn load_downloads(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let expected_ctx = ctx.clone();
        let task = cx.spawn(async move |this, cx| {
            let (root, label, entries) = cx
                .background_spawn(async move {
                    let (root, label) = downloads_service::download_root_and_label();
                    let entries = downloads_service::load(&ctx);
                    (root, label, entries)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.profile_ctx() != Some(&expected_ctx) {
                    return;
                }
                view.downloads_ctl.download_root = root;
                view.downloads_ctl.download_dir_label = label;
                let mut auto_resume = Vec::new();
                let mut folder_missing = false;
                for mut entry in entries {
                    let inserted = view.downloads_ctl.entry(&entry.id).is_none();
                    let should_resume = inserted
                        && entry.session.resume_on_load
                        && entry.kind == DownloadKind::Torrent;
                    entry.session.resume_on_load = false;
                    if should_resume {
                        if entry.folder.is_dir() {
                            auto_resume.push(entry.id.clone());
                        } else {
                            entry.status = DownloadStatus::Failed {
                                message: "Download folder missing; Retry to recreate it"
                                    .to_string(),
                            };
                            folder_missing = true;
                        }
                    }
                    if inserted {
                        view.downloads_ctl.entries.push(entry);
                    }
                }
                let had_auto_resume = !auto_resume.is_empty();
                let mut persist_after_load = folder_missing;
                for id in auto_resume {
                    let started = view.restart_download(&id, cx);
                    if !started
                        && let Some(entry) = view.downloads_ctl.entry_mut(&id)
                        && !matches!(entry.status, DownloadStatus::Failed { .. })
                    {
                        entry.status = DownloadStatus::Failed {
                            message: "Download could not resume automatically; Retry to try again"
                                .to_string(),
                        };
                    }
                    persist_after_load = true;
                }
                if had_auto_resume {
                    view.ensure_download_poll(cx);
                }
                if persist_after_load {
                    view.persist_downloads(cx);
                }
                cx.notify();
            });
        });
        task.detach();
    }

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
                if !self.profiles_ctl.writes_blocked() {
                    self.submit_download_input(window, cx);
                }
            }
            DownloadAction::Play(id) => self.play_download(&id, window, cx),
            DownloadAction::Pause(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.pause_download(&id, cx);
                }
            }
            DownloadAction::Resume(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.resume_download(&id, cx);
                }
            }
            DownloadAction::Cancel(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.cancel_download(&id, cx);
                }
            }
            DownloadAction::Retry(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.retry_download(&id, cx);
                }
            }
            DownloadAction::Remove(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.remove_download(&id, cx);
                }
            }
        }
    }

    pub(crate) fn submit_download_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let input = self.downloads_ctl.add_input.clone();
        let raw = Self::raw_input_value(&input, cx);
        let trimmed = raw.trim();
        let Some(classified) = downloads_service::classify_download_input(trimmed) else {
            self.downloads_ctl.add_error = Some(EMPTY_INPUT_ERROR.to_string());
            cx.notify();
            return;
        };
        if matches!(classified.kind, DownloadInputKind::LocalFile) {
            self.downloads_ctl.add_error = Some(LOCAL_REJECTION.to_string());
            self.set_status_error(LOCAL_REJECTION, cx);
            cx.notify();
            return;
        }
        let Some(new_download) = new_download_from_classified(classified) else {
            return;
        };
        let outcome = self.add_new_download(new_download, cx);
        match outcome {
            DownloadAddOutcome::Started { title } => {
                self.downloads_ctl.add_error = None;
                Self::clear_input(&input, window, cx);
                self.set_status(format!("Download started · {title}"), cx);
            }
            DownloadAddOutcome::Failed { title, message } => {
                self.downloads_ctl.add_error = Some(message.clone());
                Self::clear_input(&input, window, cx);
                self.set_status_error(format!("Couldn't start “{title}”: {message}"), cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn download_search_link(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() || self.profiles_ctl.writes_blocked() {
            return;
        }
        let trimmed = query.trim();
        if trimmed.is_empty() || !downloads_service::is_download_direct(trimmed) {
            return;
        }
        let Some(classified) = downloads_service::classify_download_input(trimmed) else {
            return;
        };
        if matches!(classified.kind, DownloadInputKind::LocalFile) {
            return;
        }
        let Some(new_download) = new_download_from_classified(classified) else {
            return;
        };
        let outcome = self.add_new_download(new_download, cx);
        self.toast_download_outcome(outcome, cx);
        self.dismiss_header_search(window, cx);
        cx.notify();
    }

    pub(crate) fn download_details(
        &mut self,
        media: &MediaRef,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() || self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(plan) = downloads_service::media_download_plan(media) else {
            return;
        };
        let (origin, kind) = match plan.source {
            MediaDownloadSource::Magnet { magnet } => {
                (DownloadOrigin::Magnet { magnet }, DownloadKind::Torrent)
            }
            MediaDownloadSource::Link { url } => (DownloadOrigin::Link { url }, DownloadKind::Link),
            MediaDownloadSource::Title { query } => {
                (DownloadOrigin::Title { query }, DownloadKind::Torrent)
            }
        };
        let new_download = NewDownload {
            title: plan.title,
            origin,
            kind,
            season: plan.season,
            episode: plan.episode,
            episode_label: plan.episode_label,
            poster_path: media.poster_path.clone(),
        };
        let outcome = self.add_new_download(new_download, cx);
        self.toast_download_outcome(outcome, cx);
        cx.notify();
    }

    fn toast_download_outcome(&mut self, outcome: DownloadAddOutcome, cx: &mut Context<Self>) {
        match outcome {
            DownloadAddOutcome::Started { title } => {
                self.set_status(format!("Download started · {title}"), cx);
            }
            DownloadAddOutcome::Failed { title, message } => {
                self.set_status_error(format!("Couldn't start “{title}”: {message}"), cx);
            }
        }
    }

    fn add_new_download(&mut self, new: NewDownload, cx: &mut Context<Self>) -> DownloadAddOutcome {
        let NewDownload {
            title,
            origin,
            kind,
            season,
            episode,
            episode_label,
            poster_path,
        } = new;
        let id = downloads_service::new_download_id();
        let root = self.downloads_ctl.download_root.clone();
        let (folder, folder_error) =
            match downloads_service::create_dedicated_folder(&root, &title, &id) {
                Ok(folder) => (folder, None),
                Err(message) => (
                    downloads_service::planned_download_folder(&root, &title, &id),
                    Some(message),
                ),
            };
        let status = folder_error
            .clone()
            .map_or(DownloadStatus::Resolving, |message| {
                DownloadStatus::Failed { message }
            });
        let session = match &origin {
            DownloadOrigin::Magnet { magnet } => TorrentSessionMeta {
                infohash: TorrentSessionMeta::infohash_from_magnet(magnet),
                ..TorrentSessionMeta::default()
            },
            _ => TorrentSessionMeta::default(),
        };
        let entry = DownloadEntry {
            id: id.clone(),
            title: title.clone(),
            origin,
            kind,
            season,
            episode,
            episode_label,
            poster_path,
            folder,
            status,
            session,
        };
        self.downloads_ctl.insert_entry(entry);
        if let Some(message) = folder_error {
            self.persist_downloads(cx);
            cx.notify();
            return DownloadAddOutcome::Failed { title, message };
        }
        let started = if matches!(
            self.downloads_ctl.entry(&id).map(|entry| &entry.origin),
            Some(DownloadOrigin::Title { .. })
        ) {
            self.start_title_resolution(&id, cx)
        } else {
            self.start_download_engine(&id, cx)
        };
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
        cx.notify();
        if started {
            DownloadAddOutcome::Started { title }
        } else {
            let message = self
                .downloads_ctl
                .entry(&id)
                .and_then(|entry| match &entry.status {
                    DownloadStatus::Failed { message } => Some(message.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| "Download could not start".to_string());
            DownloadAddOutcome::Failed { title, message }
        }
    }

    fn start_title_resolution(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(query) = self
            .downloads_ctl
            .entry(id)
            .and_then(|entry| match &entry.origin {
                DownloadOrigin::Title { query } => Some(query.clone()),
                _ => None,
            })
        else {
            return false;
        };
        if let Some(previous) = self.downloads_ctl.take_pending(id) {
            previous.cancel();
        }
        let cancel = playback_service::ServeCancel::new();
        self.downloads_ctl
            .pending_titles
            .insert(id.to_string(), cancel.clone());
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Resolving;
        }
        let quality_cap = self.settings_ctl.settings.quality_cap;
        let allow_adult = self.profiles_ctl.visibility.allow_adult();
        let id_owned = id.to_string();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    playback_service::resolve_download_source(
                        &query,
                        quality_cap,
                        allow_adult,
                        &cancel,
                    )
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.finish_title_resolution(&id_owned, result, cx);
            });
        });
        task.detach();
        self.ensure_download_poll(cx);
        true
    }

    fn finish_title_resolution(
        &mut self,
        id: &str,
        result: std::result::Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        let token = self.downloads_ctl.take_pending(id);
        if token
            .as_ref()
            .is_some_and(playback_service::ServeCancel::is_cancelled)
        {
            if let Some(removed) = self.downloads_ctl.remove_entry(id) {
                Self::spawn_delete_download_folder(
                    self.downloads_ctl.download_root.clone(),
                    removed.folder,
                    cx,
                );
                self.persist_downloads(cx);
                cx.notify();
            }
            return;
        }
        let Some(entry) = self.downloads_ctl.entry(id) else {
            return;
        };
        if !matches!(entry.status, DownloadStatus::Resolving) {
            return;
        }
        match result {
            Ok(source) => {
                let Some((origin, kind)) = downloads_service::resolve_source_origin(&source) else {
                    self.fail_title_resolution(
                        id,
                        format!("Unsupported download source: {source}"),
                        cx,
                    );
                    return;
                };
                let infohash = match &origin {
                    DownloadOrigin::Magnet { magnet } => {
                        TorrentSessionMeta::infohash_from_magnet(magnet)
                    }
                    _ => None,
                };
                if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                    entry.origin = origin;
                    entry.kind = kind;
                    if infohash.is_some() {
                        entry.session.infohash = infohash;
                    }
                }
                self.start_download_engine(id, cx);
                self.ensure_download_poll(cx);
                self.persist_downloads(cx);
                cx.notify();
            }
            Err(message) => self.fail_title_resolution(id, message, cx),
        }
    }

    fn fail_title_resolution(&mut self, id: &str, message: String, cx: &mut Context<Self>) {
        let folder = if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Failed { message };
            Some(entry.folder.clone())
        } else {
            None
        };
        if let Some(folder) = folder {
            downloads_service::cleanup_empty_folder(&folder);
        }
        self.persist_downloads(cx);
        cx.notify();
    }

    fn start_download_engine(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if self.downloads_ctl.active.contains_key(id) {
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
                })
                .map(|handle| (ActiveDownload::Torrent(handle), DownloadKind::Torrent))
            }
            (DownloadOrigin::Link { url }, _) => downloads_service::start_link(&LinkStartRequest {
                url,
                output_dir: &entry.folder,
                quality_cap,
                audio_only: false,
                ytdlp_bin: ytdlp_bin.as_deref(),
            })
            .map(|handle| (ActiveDownload::Link(handle), DownloadKind::Link)),
            (DownloadOrigin::Title { .. }, _) => Err("No download source resolved yet".to_string()),
        };
        match started {
            Ok((handle, kind)) => {
                if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                    entry.status = DownloadStatus::Resolving;
                    entry.kind = kind;
                }
                self.downloads_ctl.active.insert(id.to_string(), handle);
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

    fn restart_download(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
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
        let Some(status) = self
            .downloads_ctl
            .entry(id)
            .map(|entry| entry.status.clone())
        else {
            return;
        };
        if !can_pause_status(&status) {
            return;
        }
        if let Some(active) = self.downloads_ctl.active.get(id)
            && active.pause_torrent()
        {
            let progress = active.progress();
            if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                entry.session.apply_progress(&progress);
                entry.status = DownloadStatus::Paused {
                    progress_bytes: progress.progress_bytes,
                    total_bytes: progress.total_bytes,
                };
            }
            self.persist_downloads(cx);
            self.ensure_download_poll(cx);
            cx.notify();
        }
    }

    fn resume_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(status) = self
            .downloads_ctl
            .entry(id)
            .map(|entry| entry.status.clone())
        else {
            return;
        };
        if !can_resume_status(&status) {
            return;
        }
        if matches!(status, DownloadStatus::Paused { .. })
            && let Some(active) = self.downloads_ctl.active.get(id)
            && active.resume_torrent()
        {
            self.ensure_download_poll(cx);
            cx.notify();
            return;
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
        self.restart_download(id, cx);
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
        cx.notify();
    }

    fn cancel_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        if !can_cancel_status(&entry.status) {
            return;
        }
        if let Some(token) = self.downloads_ctl.take_pending(id) {
            token.cancel();
            if let Some(removed) = self.downloads_ctl.remove_entry(id) {
                Self::spawn_delete_download_folder(
                    self.downloads_ctl.download_root.clone(),
                    removed.folder,
                    cx,
                );
            }
            self.persist_downloads(cx);
            cx.notify();
            return;
        }
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Cancelling;
        }
        let handle = self.downloads_ctl.take_active(id);
        let root = self.downloads_ctl.download_root.clone();
        let folder = entry.folder;
        let id_owned = id.to_string();
        let task = cx.spawn(async move |this, cx| {
            cx.background_spawn(async move {
                if let Some(handle) = handle {
                    handle.cancel();
                }
                if let Err(error) = downloads_service::remove_download_folder(&root, &folder) {
                    tracing::debug!(%error, "downloads: cancel cleanup failed");
                }
            })
            .await;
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

    fn remove_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(status) = self
            .downloads_ctl
            .entry(id)
            .map(|entry| entry.status.clone())
        else {
            return;
        };
        if !can_remove_status(&status) {
            return;
        }
        let delete_folder = !matches!(status, DownloadStatus::Completed { .. });
        let Some(removed) = self.downloads_ctl.remove_entry(id) else {
            return;
        };
        let handle = self.downloads_ctl.take_active(id);
        self.downloads_ctl.take_pending(id);
        self.persist_downloads(cx);
        if delete_folder || handle.is_some() {
            Self::spawn_remove_cleanup(
                handle,
                self.downloads_ctl.download_root.clone(),
                removed.folder,
                delete_folder,
                cx,
            );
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
        let DownloadStatus::Completed { path } = &entry.status else {
            return;
        };
        let path = path.clone();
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

    fn ensure_download_poll(&mut self, cx: &mut Context<Self>) {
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
        let snapshots: Vec<(String, downloads_service::DownloadProgress)> = self
            .downloads_ctl
            .active
            .iter()
            .map(|(id, active)| (id.clone(), active.progress()))
            .collect();
        let mut changed = false;
        let mut persist = false;
        let mut completed_title: Option<String> = None;
        let mut cancelled_folders: Vec<PathBuf> = Vec::new();
        for (id, progress) in snapshots {
            if progress.state == EngineDownloadState::Cancelled {
                self.downloads_ctl.active.remove(&id);
                if let Some(removed) = self.downloads_ctl.remove_entry(&id) {
                    cancelled_folders.push(removed.folder);
                }
                changed = true;
                persist = true;
                continue;
            }
            let Some(entry_snapshot) = self.downloads_ctl.entry(&id).cloned() else {
                self.downloads_ctl.active.remove(&id);
                continue;
            };
            let expected_len = progress.file_len.or(entry_snapshot.session.file_len);
            let Some(new_status) =
                DownloadStatus::from_progress_with_expected(&progress, expected_len)
            else {
                continue;
            };
            let terminal = new_status.is_terminal();
            let old_badge = entry_snapshot.status.badge_label();
            let old_was_completed =
                matches!(entry_snapshot.status, DownloadStatus::Completed { .. });
            let mut session_changed = false;
            let mut status_changed = false;
            let mut newly_completed = None;
            if let Some(entry) = self.downloads_ctl.entry_mut(&id) {
                let old_session = entry.session.clone();
                entry.session.apply_progress(&progress);
                session_changed = entry.session != old_session;
                if entry.status != new_status {
                    entry.status = new_status.clone();
                    status_changed = true;
                    if matches!(new_status, DownloadStatus::Completed { .. }) && !old_was_completed
                    {
                        newly_completed = Some(entry.title.clone());
                    }
                }
            }
            if session_changed || status_changed {
                changed = true;
            }
            if session_changed || old_badge != new_status.badge_label() {
                persist = true;
            }
            if terminal {
                self.downloads_ctl.active.remove(&id);
                persist = true;
                if let Some(title) = newly_completed {
                    completed_title = Some(title);
                }
            }
        }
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
        self.downloads_ctl.has_active_work()
    }

    fn persist_downloads(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        if let Err(error) = downloads_service::save(&ctx, &self.downloads_ctl.entries) {
            self.set_status_error(format!("Couldn't save downloads: {error}"), cx);
        }
    }

    fn spawn_delete_download_folder(root: PathBuf, folder: PathBuf, cx: &mut Context<Self>) {
        cx.background_spawn(async move {
            if let Err(error) = downloads_service::remove_download_folder(&root, &folder) {
                tracing::debug!(%error, "downloads: folder cleanup failed");
            }
        })
        .detach();
    }

    fn spawn_remove_cleanup(
        handle: Option<ActiveDownload>,
        root: PathBuf,
        folder: PathBuf,
        delete_folder: bool,
        cx: &mut Context<Self>,
    ) {
        cx.background_spawn(async move {
            if let Some(handle) = handle {
                handle.cancel();
            }
            if delete_folder
                && let Err(error) = downloads_service::remove_download_folder(&root, &folder)
            {
                tracing::debug!(%error, "downloads: remove cleanup failed");
            }
        })
        .detach();
    }
}

fn new_download_from_classified(classified: ClassifiedDownload) -> Option<NewDownload> {
    let ClassifiedDownload {
        kind,
        title,
        season,
        episode,
        episode_label,
    } = classified;
    let (origin, download_kind) = match kind {
        DownloadInputKind::Magnet { magnet } => {
            (DownloadOrigin::Magnet { magnet }, DownloadKind::Torrent)
        }
        DownloadInputKind::Link { url } => (DownloadOrigin::Link { url }, DownloadKind::Link),
        DownloadInputKind::Title { query } => {
            (DownloadOrigin::Title { query }, DownloadKind::Torrent)
        }
        DownloadInputKind::LocalFile => return None,
    };
    Some(NewDownload {
        title,
        origin,
        kind: download_kind,
        season,
        episode,
        episode_label,
        poster_path: None,
    })
}
