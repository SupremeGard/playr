use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui_kit::{AppContext as _, ClipboardItem, Context, Window};

use super::app::VistoraView;
use super::pages::downloads::DownloadAction;
use super::services::downloads_service::{
    self, ClassifiedDownload, DownloadInputKind, EngineDownloadState, LinkStartRequest,
    MediaDownloadSource, SeedStartRequest, SeedingDecision, SeedingPolicy, ShareProgress,
    ShareStartRequest, TorrentSessionMeta, TorrentStartRequest, verified_completion_status,
};
use super::services::playback_service;
use super::services::settings_service;
use super::services::{ExternalIds, MediaKind, MediaRef};
use super::state::downloads_state::{
    ActiveDownload, DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus, ExportDialog,
    ExportTarget, RemoveConfirm, ShareEntry, can_cancel_entry, can_pause_status, can_remove_status,
    can_resume_status, can_retry_status,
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
                    downloads_service::cleanup_orphan_torrent_files(&ctx, &entries);
                    (root, label, entries)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.profile_ctx() != Some(&expected_ctx) {
                    return;
                }
                view.downloads_ctl.download_root = root;
                view.downloads_ctl.download_dir_label = label;
                let policy = view.settings_ctl.settings.seeding_policy;
                view.downloads_ctl.applied_seeding_policy = policy;
                let mut auto_resume = Vec::new();
                let mut loaded_ids = Vec::new();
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
                        loaded_ids.push(entry.id.clone());
                        view.downloads_ctl.entries.push(entry);
                    }
                }
                let (auto_seed, seeding_changed) =
                    view.prepare_loaded_seeding(&expected_ctx, policy, loaded_ids);
                let had_auto_resume = !auto_resume.is_empty();
                let mut persist_after_load = folder_missing || seeding_changed;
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
                for id in auto_seed {
                    if view.start_stored_seed(&id, cx) {
                        persist_after_load = true;
                    }
                }
                if had_auto_resume || view.downloads_ctl.has_active_work() {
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

    fn prepare_loaded_seeding(
        &mut self,
        ctx: &super::services::ProfileContext,
        policy: SeedingPolicy,
        loaded_ids: Vec<String>,
    ) -> (Vec<String>, bool) {
        let mut auto_seed = Vec::new();
        let mut seeding_changed = false;
        for id in loaded_ids {
            let Some(mut entry) = self.downloads_ctl.entry(&id).cloned() else {
                continue;
            };
            if entry.kind != DownloadKind::Torrent {
                continue;
            }
            let seedable = matches!(
                entry.status,
                DownloadStatus::Completed { .. } | DownloadStatus::Paused { .. }
            ) && downloads_service::can_seed_from_stored(ctx, &entry);
            let action = downloads_service::loaded_seeding_action(
                policy,
                seedable,
                entry.session.was_seeding,
                entry.seeding_prompt,
            );
            let was_seeding = entry.session.was_seeding;
            entry.session.was_seeding = false;
            match action {
                downloads_service::LoadedSeedingAction::None => {}
                downloads_service::LoadedSeedingAction::Prompt => {
                    if !entry.seeding_prompt {
                        entry.seeding_prompt = true;
                        seeding_changed = true;
                    }
                }
                downloads_service::LoadedSeedingAction::ClearPrompt => {
                    if entry.seeding_prompt {
                        entry.seeding_prompt = false;
                        seeding_changed = true;
                    }
                    if was_seeding {
                        seeding_changed = true;
                    }
                }
                downloads_service::LoadedSeedingAction::StartSeed => {
                    if entry.seeding_prompt {
                        entry.seeding_prompt = false;
                        seeding_changed = true;
                    }
                    if was_seeding {
                        seeding_changed = true;
                    }
                    auto_seed.push(id.clone());
                }
            }
            if let Some(current) = self.downloads_ctl.entry_mut(&id) {
                *current = entry;
            }
        }
        (auto_seed, seeding_changed)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "downloads action dispatcher maps every UI action to its view handler in one place"
    )]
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
            DownloadAction::RequestRemove(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.request_remove_download(&id, cx);
                }
            }
            DownloadAction::RemoveKeep(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.confirm_remove_keep(&id, cx);
                }
            }
            DownloadAction::RemoveDelete(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.confirm_remove_delete(&id, cx);
                }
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
                if !self.profiles_ctl.writes_blocked() {
                    self.submit_share(window, cx);
                }
            }
            DownloadAction::CopyShareMagnet(id) => {
                self.copy_share_magnet(&id, cx);
            }
            DownloadAction::PauseShare(id) => {
                self.pause_share(&id, cx);
            }
            DownloadAction::ResumeShare(id) => {
                self.resume_share(&id, cx);
            }
            DownloadAction::StopShare(id) => {
                self.stop_share(&id, cx);
            }
            DownloadAction::ExportTorrent(id) => {
                self.open_export_dialog(window, cx, ExportTarget::Entry(id), None);
            }
            DownloadAction::ExportShare(id) => {
                self.open_export_dialog(window, cx, ExportTarget::Share(id), None);
            }
            DownloadAction::ConfirmExport => {
                self.confirm_torrent_export(cx);
            }
            DownloadAction::CancelExport => {
                self.cancel_torrent_export(cx);
            }
            DownloadAction::SeedPromptAccept(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.accept_seeding_prompt(&id, cx);
                }
            }
            DownloadAction::SeedPromptDecline(id) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.decline_seeding_prompt(&id, cx);
                }
            }
            DownloadAction::PauseAll => {
                if !self.profiles_ctl.writes_blocked() {
                    self.pause_all_downloads(cx);
                }
            }
            DownloadAction::ResumeAll => {
                if !self.profiles_ctl.writes_blocked() {
                    self.resume_all_downloads(cx);
                }
            }
            DownloadAction::CycleSeedingPolicy => {
                if !self.profiles_ctl.writes_blocked() {
                    self.cycle_seeding_policy(cx);
                }
            }
            DownloadAction::AdjustDownloadLimit(increase) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.adjust_rate_limit(cx, increase, true);
                }
            }
            DownloadAction::AdjustUploadLimit(increase) => {
                if !self.profiles_ctl.writes_blocked() {
                    self.adjust_rate_limit(cx, increase, false);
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
            seeding_prompt: false,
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
                self.cleanup_entry_torrent_state(&removed);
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

    const fn limit_options(&self) -> (u32, u32) {
        (
            self.settings_ctl.settings.download_limit_bps,
            self.settings_ctl.settings.upload_limit_bps,
        )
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
                    download_limit_bps: (download_limit_bps != 0).then_some(download_limit_bps),
                    upload_limit_bps: (upload_limit_bps != 0).then_some(upload_limit_bps),
                    seed_after_complete,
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
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        if !can_pause_status(&entry.status) {
            return;
        }
        let completed_path = entry.completed_file().map(Path::to_path_buf);
        if let Some(active) = self.downloads_ctl.active.get(id)
            && active.pause_torrent()
        {
            let progress = active.progress();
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
        if let Some(handle) = self.downloads_ctl.active_seeds.get(id) {
            handle.pause();
            let progress = handle.progress();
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

    fn resume_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        if !can_resume_status(&entry.status) {
            return;
        }
        if matches!(entry.status, DownloadStatus::Paused { .. }) {
            if let Some(handle) = self.downloads_ctl.active_seeds.get(id) {
                handle.resume();
                self.ensure_download_poll(cx);
                cx.notify();
                return;
            }
            if let Some(active) = self.downloads_ctl.active.get(id)
                && active.resume_torrent()
            {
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
        if let Some(token) = self.downloads_ctl.take_pending(id) {
            token.cancel();
            if let Some(removed) = self.downloads_ctl.remove_entry(id) {
                self.cleanup_entry_torrent_state(&removed);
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
        if let Some(removed) = self.downloads_ctl.remove_entry(id) {
            self.cleanup_entry_torrent_state(&removed);
            self.persist_downloads(cx);
            cx.notify();
        }
    }

    fn cleanup_entry_torrent_state(&self, entry: &DownloadEntry) {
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
        self.downloads_ctl.take_pending(id);
        if let Some(handle) = self.downloads_ctl.take_active(id) {
            cx.background_spawn(async move {
                handle.stop_preserving_files();
            })
            .detach();
        }
        if let Some(handle) = self.downloads_ctl.take_active_seed(id) {
            cx.background_spawn(async move {
                handle.stop();
            })
            .detach();
        }
        if self
            .downloads_ctl
            .export_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.target == ExportTarget::Entry(id.to_string()))
        {
            self.downloads_ctl.export_dialog = None;
        }
        self.persist_downloads(cx);
        self.set_status(format!("Removed {} from the list", removed.title), cx);
        cx.notify();
    }

    fn confirm_remove_delete(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(confirm) = self.downloads_ctl.remove_confirm.clone() else {
            return;
        };
        if confirm.entry_id != id {
            return;
        }
        if let Some(error) = confirm.error {
            if let Some(current) = self.downloads_ctl.remove_confirm.as_mut() {
                current.error = Some(error);
            }
            cx.notify();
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
                if let Some(current) = self.downloads_ctl.remove_confirm.as_mut() {
                    current.error = Some(error.to_string());
                }
                cx.notify();
                return;
            }
        };
        if let Some(active) = self.downloads_ctl.take_active(id) {
            active.stop_preserving_files();
        }
        if let Some(handle) = self.downloads_ctl.take_active_seed(id) {
            handle.stop();
        }
        self.downloads_ctl.take_pending(id);
        match downloads_service::execute_entry_deletion(&plan) {
            Ok(count) => {
                if let Some(removed) = self.downloads_ctl.remove_entry(id) {
                    self.cleanup_entry_torrent_state(&removed);
                }
                self.downloads_ctl.remove_confirm = None;
                if self
                    .downloads_ctl
                    .export_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.target == ExportTarget::Entry(id.to_string()))
                {
                    self.downloads_ctl.export_dialog = None;
                }
                self.persist_downloads(cx);
                self.set_status(format!("Deleted {count} file(s) from {}", entry.title), cx);
                cx.notify();
            }
            Err(error) => {
                if let Some(current) = self.downloads_ctl.remove_confirm.as_mut() {
                    current.error = Some(error.to_string());
                }
                cx.notify();
            }
        }
    }

    fn copy_share_magnet(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(magnet) = self
            .downloads_ctl
            .share(id)
            .map(|share| share.magnet.clone())
        else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(magnet));
        self.downloads_ctl.share_feedback = Some("Magnet copied to clipboard".to_string());
        cx.notify();
    }

    fn pause_share(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(share) = self.downloads_ctl.share_mut(id) else {
            return;
        };
        share.handle.pause();
        share.progress = share.handle.progress();
        cx.notify();
    }

    fn resume_share(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(share) = self.downloads_ctl.share_mut(id) else {
            return;
        };
        share.handle.resume();
        share.progress = share.handle.progress();
        self.ensure_download_poll(cx);
        cx.notify();
    }

    fn stop_share(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(removed) = self.downloads_ctl.remove_share(id) else {
            return;
        };
        removed.handle.stop();
        if let Some(profile_ctx) = self.profile_ctx()
            && let Err(error) = downloads_service::remove_stored_torrent_for_id(profile_ctx, id)
        {
            tracing::debug!(%error, share = id, "downloads: could not remove share .torrent state");
        }
        if self
            .downloads_ctl
            .export_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.target == ExportTarget::Share(id.to_string()))
        {
            self.downloads_ctl.export_dialog = None;
        }
        self.downloads_ctl.share_feedback = Some(format!("Stopped sharing {}", removed.name));
        cx.notify();
    }

    pub(crate) fn submit_share(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() || self.downloads_ctl.share_busy {
            return;
        }
        let input = self.downloads_ctl.share_input.clone();
        let raw = Self::raw_input_value(&input, cx);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            self.downloads_ctl.share_error =
                Some("Enter a file or folder path to share.".to_string());
            cx.notify();
            return;
        }
        let Some(source) = expand_input_path(trimmed) else {
            self.downloads_ctl.share_error =
                Some("Use an absolute path or a ~/… path to share.".to_string());
            cx.notify();
            return;
        };
        let Some(profile_ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let discovery = settings_service::effective_torrent_discovery_config(
            self.profile_ctx(),
            self.settings_ctl.settings.torrent_discovery,
        );
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let (download_limit_bps, upload_limit_bps) = self.limit_options();
        let share_id = downloads_service::new_download_id();
        let id_for_state = share_id.clone();
        self.downloads_ctl.share_busy = true;
        self.downloads_ctl.share_error = None;
        self.downloads_ctl.share_feedback = Some("Preparing share…".to_string());
        cx.notify();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let plan =
                        downloads_service::plan_share_source(&source, &discovery).map_err(|error| {
                            format!("Couldn't share {}: {error}", source.display())
                        })?;
                    let handle = downloads_service::start_share_plan(&ShareStartRequest {
                        plan: &plan,
                        discovery: discovery.clone(),
                        vpn_iface: vpn_iface.as_deref(),
                        download_limit_bps,
                        upload_limit_bps,
                    })?;
                    let torrent_bytes = plan.torrent_bytes().to_vec();
                    if let Err(error) =
                        downloads_service::store_torrent_bytes(&profile_ctx, &share_id, &torrent_bytes)
                    {
                        tracing::debug!(%error, share = %share_id, "downloads: could not store share .torrent");
                    }
                    Ok::<_, String>((plan, handle))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.finish_submit_share(&id_for_state, result, cx);
            });
        });
        task.detach();
    }

    fn finish_submit_share(
        &mut self,
        id: &str,
        result: std::result::Result<
            (
                downloads_service::SharePlan,
                super::services::downloads_service::TorrentShareHandle,
            ),
            String,
        >,
        cx: &mut Context<Self>,
    ) {
        self.downloads_ctl.share_busy = false;
        match result {
            Ok((plan, handle)) => {
                let progress = handle.progress();
                let name = plan.name().to_string();
                self.downloads_ctl.shares.insert(
                    0,
                    ShareEntry {
                        id: id.to_string(),
                        name: name.clone(),
                        source: plan.source().to_path_buf(),
                        infohash: plan.info_hash().to_string(),
                        magnet: plan.magnet().to_string(),
                        handle,
                        progress,
                    },
                );
                self.downloads_ctl.share_dialog_open = false;
                self.downloads_ctl.share_feedback =
                    Some(format!("Sharing {name} · copy the magnet to share it"));
                self.ensure_download_poll(cx);
                cx.notify();
            }
            Err(message) => {
                self.downloads_ctl.share_error = Some(message);
                self.downloads_ctl.share_feedback = None;
                cx.notify();
            }
        }
    }

    fn open_export_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        target: ExportTarget,
        error: Option<String>,
    ) {
        let (title, default_title) = match &target {
            ExportTarget::Entry(id) => match self.downloads_ctl.entry(id) {
                Some(entry) => (entry.title.clone(), entry.title.clone()),
                None => return,
            },
            ExportTarget::Share(id) => match self.downloads_ctl.share(id) {
                Some(share) => (share.name.clone(), share.name.clone()),
                None => return,
            },
        };
        let default = downloads_service::default_export_path(
            &self.downloads_ctl.download_root,
            &default_title,
        );
        let input = self.downloads_ctl.export_input.clone();
        input.update(cx, |state, cx| {
            state.set_value(default.to_string_lossy().into_owned(), window, cx);
        });
        self.downloads_ctl.export_dialog = Some(ExportDialog {
            target,
            title,
            error,
        });
        cx.notify();
    }

    fn cancel_torrent_export(&mut self, cx: &mut Context<Self>) {
        self.downloads_ctl.export_dialog = None;
        cx.notify();
    }

    pub(crate) fn confirm_torrent_export(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(dialog) = self.downloads_ctl.export_dialog.clone() else {
            return;
        };
        let raw = Self::raw_input_value(&self.downloads_ctl.export_input, cx);
        let trimmed = raw.trim();
        let Some(destination) = expand_input_path(trimmed) else {
            self.set_export_error("Enter an absolute .torrent export path", cx);
            return;
        };
        let bytes = match &dialog.target {
            ExportTarget::Entry(id) => {
                let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
                    self.set_export_error("Download no longer exists", cx);
                    return;
                };
                let active_bytes = self
                    .downloads_ctl
                    .active
                    .get(id)
                    .and_then(ActiveDownload::torrent_bytes);
                let Some(profile_ctx) = self.profile_ctx().cloned() else {
                    return;
                };
                match downloads_service::entry_torrent_bytes(&profile_ctx, &entry, active_bytes) {
                    Ok(bytes) => bytes,
                    Err(message) => {
                        self.set_export_error(&message, cx);
                        return;
                    }
                }
            }
            ExportTarget::Share(id) => {
                let Some(share) = self.downloads_ctl.share(id) else {
                    self.set_export_error("Share no longer exists", cx);
                    return;
                };
                share.handle.torrent_bytes()
            }
        };
        match downloads_service::export_torrent_file(&destination, &bytes) {
            Ok(()) => {
                self.downloads_ctl.export_dialog = None;
                self.downloads_ctl.export_feedback =
                    Some(format!("Exported .torrent to {}", destination.display()));
                self.set_status(
                    format!("Exported .torrent to {}", destination.display()),
                    cx,
                );
                cx.notify();
            }
            Err(error) => self.set_export_error(&error.to_string(), cx),
        }
    }

    fn set_export_error(&mut self, message: &str, cx: &mut Context<Self>) {
        if let Some(dialog) = self.downloads_ctl.export_dialog.as_mut() {
            dialog.error = Some(message.to_string());
        }
        cx.notify();
    }

    fn accept_seeding_prompt(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return;
        };
        let Some(profile_ctx) = self.profile_ctx().cloned() else {
            return;
        };
        if !entry.can_seed_from_stored(&profile_ctx) {
            self.set_status_error(
                "Couldn't seed this download: its .torrent or files are missing",
                cx,
            );
            if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                entry.seeding_prompt = false;
            }
            self.persist_downloads(cx);
            cx.notify();
            return;
        }
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.seeding_prompt = false;
        }
        if self.start_stored_seed(id, cx) {
            self.ensure_download_poll(cx);
        }
        self.persist_downloads(cx);
        cx.notify();
    }

    fn decline_seeding_prompt(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.seeding_prompt = false;
        }
        self.persist_downloads(cx);
        cx.notify();
    }

    fn start_stored_seed(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if self.downloads_ctl.active_seeds.contains_key(id) {
            return true;
        }
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return false;
        };
        let Some(profile_ctx) = self.profile_ctx().cloned() else {
            return false;
        };
        if !entry.can_seed_from_stored(&profile_ctx) {
            return false;
        }
        let Some(torrent_path) = entry.session.torrent_path.clone() else {
            return false;
        };
        let bytes = match downloads_service::load_stored_torrent_bytes(&profile_ctx, &torrent_path)
        {
            Ok(bytes) => bytes,
            Err(message) => {
                self.set_status_error(format!("Couldn't seed: {message}"), cx);
                return false;
            }
        };
        let discovery = settings_service::effective_torrent_discovery_config(
            self.profile_ctx(),
            self.settings_ctl.settings.torrent_discovery,
        );
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let (download_limit_bps, upload_limit_bps) = self.limit_options();
        match downloads_service::start_stored_seed(&SeedStartRequest {
            torrent_bytes: &bytes,
            output_dir: &entry.folder,
            discovery,
            vpn_iface: vpn_iface.as_deref(),
            download_limit_bps,
            upload_limit_bps,
        }) {
            Ok(handle) => {
                self.downloads_ctl
                    .active_seeds
                    .insert(id.to_string(), handle);
                if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                    entry.seeding_prompt = false;
                    entry.session.was_seeding = true;
                    entry.status = DownloadStatus::Checking {
                        progress_bytes: 0,
                        total_bytes: entry.session.file_len.unwrap_or(0),
                    };
                }
                true
            }
            Err(message) => {
                self.set_status_error(format!("Couldn't seed: {message}"), cx);
                false
            }
        }
    }

    fn pause_all_downloads(&mut self, cx: &mut Context<Self>) {
        let active_ids: Vec<String> = self.downloads_ctl.active.keys().cloned().collect();
        for id in active_ids {
            let Some(entry) = self.downloads_ctl.entry(&id).cloned() else {
                continue;
            };
            if !can_pause_status(&entry.status) {
                continue;
            }
            let completed_path = entry.completed_file().map(Path::to_path_buf);
            let Some(active) = self.downloads_ctl.active.get(&id) else {
                continue;
            };
            if !active.pause_torrent() {
                continue;
            }
            let progress = active.progress();
            if let Some(entry) = self.downloads_ctl.entry_mut(&id) {
                if let Some(path) = completed_path {
                    entry.session.completed_path = Some(path);
                }
                entry.status = DownloadStatus::Paused {
                    progress_bytes: progress.progress_bytes,
                    total_bytes: progress.total_bytes,
                };
            }
        }
        let seed_ids: Vec<String> = self.downloads_ctl.active_seeds.keys().cloned().collect();
        for id in seed_ids {
            if let Some(handle) = self.downloads_ctl.active_seeds.get(&id) {
                handle.pause();
                let progress = handle.progress();
                if let Some(entry) = self.downloads_ctl.entry_mut(&id) {
                    if let Some(path) = entry.completed_file().map(Path::to_path_buf) {
                        entry.session.completed_path = Some(path);
                    }
                    entry.status = DownloadStatus::Paused {
                        progress_bytes: progress.verified_bytes,
                        total_bytes: progress.total_bytes,
                    };
                }
            }
        }
        for share in &mut self.downloads_ctl.shares {
            if share.is_active() {
                share.handle.pause();
                share.progress = share.handle.progress();
            }
        }
        self.persist_downloads(cx);
        self.ensure_download_poll(cx);
        cx.notify();
    }

    fn resume_all_downloads(&mut self, cx: &mut Context<Self>) {
        let active_ids: Vec<String> = self.downloads_ctl.active.keys().cloned().collect();
        for id in active_ids {
            let Some(entry) = self.downloads_ctl.entry(&id).cloned() else {
                continue;
            };
            if !matches!(entry.status, DownloadStatus::Paused { .. }) {
                continue;
            }
            let Some(active) = self.downloads_ctl.active.get(&id) else {
                continue;
            };
            if !active.resume_torrent() {
                continue;
            }
            let progress = active.progress();
            if let Some(entry) = self.downloads_ctl.entry_mut(&id) {
                entry.status = if entry.session.completed_path.is_some() {
                    DownloadStatus::Seeding {
                        path: entry.session.completed_path.clone().unwrap_or_default(),
                        total_bytes: progress.total_bytes,
                        uploaded_bytes: progress.uploaded_bytes,
                        upload_bps: progress.upload_bps,
                        peers: progress.peers,
                    }
                } else {
                    DownloadStatus::Downloading {
                        progress_bytes: progress.progress_bytes,
                        total_bytes: progress.total_bytes,
                        download_bps: progress.download_bps,
                        upload_bps: progress.upload_bps,
                        uploaded_bytes: progress.uploaded_bytes,
                        peers: progress.peers,
                    }
                };
            }
        }
        let seed_ids: Vec<String> = self.downloads_ctl.active_seeds.keys().cloned().collect();
        for id in seed_ids {
            if let Some(handle) = self.downloads_ctl.active_seeds.get(&id) {
                handle.resume();
                let progress = handle.progress();
                if let Some(entry) = self.downloads_ctl.entry_mut(&id) {
                    let path = entry
                        .session
                        .completed_path
                        .clone()
                        .or_else(|| entry.completed_file().map(Path::to_path_buf))
                        .unwrap_or_else(|| entry.folder.clone());
                    entry.status = DownloadStatus::Seeding {
                        path,
                        total_bytes: progress.total_bytes,
                        uploaded_bytes: progress.uploaded_bytes,
                        upload_bps: progress.upload_bps,
                        peers: progress.peers,
                    };
                }
            }
        }
        for share in &mut self.downloads_ctl.shares {
            if share.progress.state == super::services::downloads_service::ShareState::Paused {
                share.handle.resume();
                share.progress = share.handle.progress();
            }
        }
        let paused_ids: Vec<String> = self
            .downloads_ctl
            .entries
            .iter()
            .filter(|entry| {
                matches!(entry.status, DownloadStatus::Paused { .. })
                    && !self.downloads_ctl.active.contains_key(&entry.id)
                    && !self.downloads_ctl.active_seeds.contains_key(&entry.id)
            })
            .map(|entry| entry.id.clone())
            .collect();
        for id in paused_ids {
            self.resume_download(&id, cx);
        }
        self.persist_downloads(cx);
        self.ensure_download_poll(cx);
        cx.notify();
    }

    fn cycle_seeding_policy(&mut self, cx: &mut Context<Self>) {
        let next = match self.settings_ctl.settings.seeding_policy {
            SeedingPolicy::Ask => SeedingPolicy::Seed,
            SeedingPolicy::Seed => SeedingPolicy::Stop,
            SeedingPolicy::Stop => SeedingPolicy::Ask,
        };
        self.settings_ctl.settings.seeding_policy = next;
        self.apply_seeding_policy(cx);
        self.persist_settings_quiet(cx);
        cx.notify();
    }

    fn adjust_rate_limit(&mut self, cx: &mut Context<Self>, increase: bool, download: bool) {
        let field = if download {
            &mut self.settings_ctl.settings.download_limit_bps
        } else {
            &mut self.settings_ctl.settings.upload_limit_bps
        };
        *field = playr::backend::download::adjust_rate_limit_bps(*field, increase);
        self.apply_transfer_limits();
        self.persist_settings_quiet(cx);
        cx.notify();
    }

    pub(crate) fn apply_transfer_limits(&self) {
        let (download_limit_bps, upload_limit_bps) = self.limit_options();
        let download = (download_limit_bps != 0).then_some(download_limit_bps);
        let upload = (upload_limit_bps != 0).then_some(upload_limit_bps);
        for active in self.downloads_ctl.active.values() {
            active.set_limits(download, upload);
        }
        for handle in self.downloads_ctl.active_seeds.values() {
            handle.set_limits(download, upload);
        }
        for share in &self.downloads_ctl.shares {
            share.handle.set_limits(download, upload);
        }
    }

    #[expect(
        clippy::if_not_else,
        reason = "the safe ask/stop branch is the primary transition and the auto-seed branch mirrors it"
    )]
    pub(crate) fn apply_seeding_policy(&mut self, cx: &mut Context<Self>) {
        let policy = self.settings_ctl.settings.seeding_policy;
        self.downloads_ctl.applied_seeding_policy = policy;
        let decision = policy.decision();
        let keep = decision == SeedingDecision::Seed;
        for active in self.downloads_ctl.active.values() {
            active.set_seed_after_complete(keep);
        }
        if !keep {
            let seeding_ids: Vec<String> = self
                .downloads_ctl
                .active
                .iter()
                .filter(|(id, active)| {
                    matches!(active, ActiveDownload::Torrent(_))
                        && self.downloads_ctl.entry(id).is_some_and(|entry| {
                            matches!(entry.status, DownloadStatus::Seeding { .. })
                        })
                })
                .map(|(id, _)| id.clone())
                .collect();
            for id in seeding_ids {
                if let Some(active) = self.downloads_ctl.active.get(&id) {
                    active.stop_seeding();
                }
            }
            let seed_ids: Vec<String> = self.downloads_ctl.active_seeds.keys().cloned().collect();
            for id in seed_ids {
                if let Some(handle) = self.downloads_ctl.take_active_seed(&id) {
                    handle.stop();
                }
                if let Some(entry) = self.downloads_ctl.entry_mut(&id)
                    && let Some(path) = entry.session.completed_path.clone()
                {
                    entry.status = DownloadStatus::Completed { path };
                }
            }
            let profile_ctx = self.profile_ctx().cloned();
            for entry in &mut self.downloads_ctl.entries {
                if entry.kind != DownloadKind::Torrent {
                    continue;
                }
                let seedable = profile_ctx
                    .as_ref()
                    .is_some_and(|ctx| entry.can_seed_from_stored(ctx));
                entry.seeding_prompt = decision == SeedingDecision::Prompt && seedable;
            }
        } else {
            for entry in &mut self.downloads_ctl.entries {
                if entry.kind == DownloadKind::Torrent {
                    entry.seeding_prompt = false;
                }
            }
            let Some(profile_ctx) = self.profile_ctx().cloned() else {
                return;
            };
            let ids: Vec<String> = self
                .downloads_ctl
                .entries
                .iter()
                .filter(|entry| {
                    entry.kind == DownloadKind::Torrent
                        && entry.can_seed_from_stored(&profile_ctx)
                        && matches!(
                            entry.status,
                            DownloadStatus::Completed { .. } | DownloadStatus::Paused { .. }
                        )
                        && !self.downloads_ctl.active_seeds.contains_key(&entry.id)
                        && !self.downloads_ctl.active.contains_key(&entry.id)
                })
                .map(|entry| entry.id.clone())
                .collect();
            for id in ids {
                let _ = self.start_stored_seed(&id, cx);
            }
        }
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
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

    #[expect(
        clippy::too_many_lines,
        reason = "poll loop snapshots active downloads, stored seeds, and explicit shares, persists torrent metadata, and applies completion seeding policy atomically"
    )]
    fn poll_downloads_once(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let mut persist = false;
        let mut completed_title: Option<String> = None;
        let mut cancelled_folders: Vec<PathBuf> = Vec::new();
        let mut completed_ids: Vec<String> = Vec::new();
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
                changed = true;
                persist = true;
            }
        }
        let snapshots: Vec<(String, downloads_service::DownloadProgress)> = self
            .downloads_ctl
            .active
            .iter()
            .map(|(id, active)| (id.clone(), active.progress()))
            .collect();
        for (id, progress) in snapshots {
            if progress.state == EngineDownloadState::Cancelled {
                self.downloads_ctl.active.remove(&id);
                if let Some(removed) = self.downloads_ctl.remove_entry(&id) {
                    self.cleanup_entry_torrent_state(&removed);
                    cancelled_folders.push(removed.folder);
                }
                changed = true;
                persist = true;
                continue;
            }
            if progress.state == EngineDownloadState::Stopped {
                self.downloads_ctl.active.remove(&id);
                if let Some(entry) = self.downloads_ctl.entry_mut(&id) {
                    entry.status = DownloadStatus::Paused {
                        progress_bytes: progress.progress_bytes,
                        total_bytes: progress.total_bytes,
                    };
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
            let old_was_completed = matches!(
                entry_snapshot.status,
                DownloadStatus::Completed { .. } | DownloadStatus::Seeding { .. }
            );
            let old_was_completed_only =
                matches!(entry_snapshot.status, DownloadStatus::Completed { .. });
            let mut session_changed = false;
            let mut status_changed = false;
            let mut newly_completed = None;
            if let Some(entry) = self.downloads_ctl.entry_mut(&id) {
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
                    if matches!(new_status, DownloadStatus::Completed { .. })
                        && !old_was_completed_only
                        && entry_snapshot.kind == DownloadKind::Torrent
                    {
                        completed_ids.push(id.clone());
                    }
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
        for id in completed_ids {
            if self.handle_completed_torrent_seeding(&id, cx) {
                persist = true;
                changed = true;
            }
        }
        let seed_snapshots: Vec<(String, ShareProgress)> = self
            .downloads_ctl
            .active_seeds
            .iter()
            .map(|(id, handle)| (id.clone(), handle.progress()))
            .collect();
        for (id, share_progress) in seed_snapshots {
            let Some(entry_snapshot) = self.downloads_ctl.entry(&id).cloned() else {
                if let Some(handle) = self.downloads_ctl.take_active_seed(&id) {
                    handle.stop();
                }
                continue;
            };
            let Some(path) = entry_snapshot.session.completed_path.clone() else {
                if let Some(handle) = self.downloads_ctl.take_active_seed(&id) {
                    handle.stop();
                }
                continue;
            };
            let new_status = DownloadStatus::from_share_progress(&share_progress, &path);
            let old_badge = entry_snapshot.status.badge_label();
            let terminal_seed = matches!(
                share_progress.state,
                downloads_service::ShareState::Failed | downloads_service::ShareState::Stopped
            );
            if let Some(entry) = self.downloads_ctl.entry_mut(&id)
                && entry.status != new_status
            {
                entry.status = new_status.clone();
                changed = true;
            }
            if old_badge != new_status.badge_label() {
                persist = true;
            }
            if terminal_seed {
                self.downloads_ctl.active_seeds.remove(&id);
                persist = true;
                if share_progress.state == downloads_service::ShareState::Failed
                    && let Some(error) = share_progress.error
                {
                    tracing::debug!(%error, "downloads: stored-torrent seeding failed");
                }
            }
        }
        for share in &mut self.downloads_ctl.shares {
            let progress = share.handle.progress();
            if progress != share.progress {
                share.progress = progress;
                changed = true;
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

    fn handle_completed_torrent_seeding(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return false;
        };
        let Some(profile_ctx) = self.profile_ctx().cloned() else {
            return false;
        };
        let policy = self.settings_ctl.settings.seeding_policy;
        let seedable = downloads_service::can_seed_from_stored(&profile_ctx, &entry);
        match policy.decision() {
            SeedingDecision::Prompt => {
                let prompt = downloads_service::should_prompt_after_completion(policy, seedable);
                if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                    let changed = entry.seeding_prompt != prompt;
                    entry.seeding_prompt = prompt;
                    changed
                } else {
                    false
                }
            }
            SeedingDecision::Seed => {
                if seedable {
                    self.start_stored_seed(id, cx)
                } else {
                    false
                }
            }
            SeedingDecision::Stop => {
                if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                    let changed = entry.seeding_prompt;
                    entry.seeding_prompt = false;
                    changed
                } else {
                    false
                }
            }
        }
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
}

fn expand_input_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = std::env::var_os("HOME")?;
        PathBuf::from(home).join(rest)
    } else if trimmed == "~" {
        PathBuf::from(std::env::var_os("HOME")?)
    } else {
        PathBuf::from(trimmed)
    };
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return None;
    }
    Some(path)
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
