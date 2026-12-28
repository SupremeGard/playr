use std::path::Path;

use gpui_kit::Context;

use crate::services::downloads_service::{
    self, SeedStartRequest, SeedingDecision, SeedingPolicy, ShareState,
};
use crate::services::settings_service;
use crate::state::downloads_state::{
    ActiveDownload, DownloadKind, DownloadStatus, can_pause_status,
};

use super::VistoraView;

impl VistoraView {
    pub(super) fn accept_seeding_prompt(&mut self, id: &str, cx: &mut Context<Self>) {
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

    pub(super) fn decline_seeding_prompt(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.seeding_prompt = false;
        }
        self.persist_downloads(cx);
        cx.notify();
    }

    pub(super) fn start_stored_seed(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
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

    pub(super) fn pause_all_downloads(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn resume_all_downloads(&mut self, cx: &mut Context<Self>) {
        self.resume_active_torrents();
        self.resume_active_seeds();
        self.resume_paused_shares();
        self.resume_paused_entries(cx);
        self.persist_downloads(cx);
        self.ensure_download_poll(cx);
        cx.notify();
    }

    fn resume_active_torrents(&mut self) {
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
    }

    fn resume_active_seeds(&mut self) {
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
    }

    fn resume_paused_shares(&mut self) {
        for share in &mut self.downloads_ctl.shares {
            if share.progress.state == ShareState::Paused {
                share.handle.resume();
                share.progress = share.handle.progress();
            }
        }
    }

    fn resume_paused_entries(&mut self, cx: &mut Context<Self>) {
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
    }

    pub(super) fn cycle_seeding_policy(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn adjust_rate_limit(
        &mut self,
        cx: &mut Context<Self>,
        increase: bool,
        download: bool,
    ) {
        let field = if download {
            &mut self.settings_ctl.settings.download_limit_bps
        } else {
            &mut self.settings_ctl.settings.upload_limit_bps
        };
        *field = downloads_service::adjust_rate_limit_bps(*field, increase);
        self.apply_transfer_limits();
        self.persist_settings_quiet(cx);
        cx.notify();
    }

    pub(crate) fn apply_transfer_limits(&self) {
        let (download_limit_bps, upload_limit_bps) = self.limit_options();
        let download = downloads_service::limit_option(download_limit_bps);
        let upload = downloads_service::limit_option(upload_limit_bps);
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

    pub(crate) fn apply_seeding_policy(&mut self, cx: &mut Context<Self>) {
        let policy = self.settings_ctl.settings.seeding_policy;
        self.downloads_ctl.applied_seeding_policy = policy;
        let decision = policy.decision();
        let keep = decision == SeedingDecision::Seed;
        for active in self.downloads_ctl.active.values() {
            active.set_seed_after_complete(keep);
        }
        if keep {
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
        } else {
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
        }
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
    }

    pub(super) fn handle_completed_torrent_seeding(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> bool {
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
                self.set_seeding_prompt(id, prompt)
            }
            SeedingDecision::Seed => seedable && self.start_stored_seed(id, cx),
            SeedingDecision::Stop => self.set_seeding_prompt(id, false),
        }
    }

    fn set_seeding_prompt(&mut self, id: &str, prompt: bool) -> bool {
        self.downloads_ctl.entry_mut(id).is_some_and(|entry| {
            let changed = entry.seeding_prompt != prompt;
            entry.seeding_prompt = prompt;
            changed
        })
    }
}
