use std::path::Path;

use gpui_kit::Context;

use crate::services::ProfileContext;
use crate::services::downloads_service::{
    self, SeedStartFailure, SeedStartOutcome, SeedStartRequest, SeedStartSubmission,
    SeedingDecision, SeedingPolicy, ShareHandle, ShareState, VpnProtection,
};
use crate::services::settings_service::{self, TorrentStartIntent};
use crate::state::downloads_state::{
    DownloadEntry, DownloadKind, DownloadStatus, can_pause_status,
};
use crate::state::ui_copy::STOPPED_TORRENTS_WITHOUT_VPN;

use super::VistoraView;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SeedStartIntent {
    Auto,
    AcceptPrompt,
    ResumePaused,
}

impl SeedStartIntent {
    const fn torrent_intent(self) -> TorrentStartIntent {
        match self {
            Self::Auto => TorrentStartIntent::Automatic,
            Self::AcceptPrompt | Self::ResumePaused => TorrentStartIntent::Manual,
        }
    }
}

struct SeedStartContext {
    id: String,
    intent: SeedStartIntent,
    expected_ctx: Option<ProfileContext>,
}

struct CompletedSeedContext {
    id: String,
    policy: SeedingPolicy,
    expected_ctx: ProfileContext,
}

impl VistoraView {
    pub(super) fn accept_seeding_prompt(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.downloads_ctl.entry(id).is_none() || self.profile_ctx().is_none() {
            return;
        }
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.seeding_prompt = false;
        }
        self.persist_downloads(cx);
        if self.start_stored_seed_with_intent(id, SeedStartIntent::AcceptPrompt, cx) {
            self.ensure_download_poll(cx);
        }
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
        self.start_stored_seed_with_intent(id, SeedStartIntent::Auto, cx)
    }

    pub(super) fn start_stored_seed_with_intent(
        &mut self,
        id: &str,
        intent: SeedStartIntent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.downloads_runtime.has_seed(id) {
            return true;
        }
        let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
            return false;
        };
        let Some(profile_ctx) = self.profile_ctx().cloned() else {
            return false;
        };
        let discovery = settings_service::effective_torrent_discovery_config(
            self.profile_ctx(),
            self.settings_ctl.settings.torrent_discovery,
        );
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let vpn_policy = self.torrent_vpn_policy(intent.torrent_intent());
        let (download_limit_bps, upload_limit_bps) = self.limit_options();
        let context = SeedStartContext {
            id: id.to_string(),
            intent,
            expected_ctx: Some(profile_ctx.clone()),
        };
        let job_ctx = profile_ctx.clone();
        let job = move || {
            let Some(torrent_path) = entry.session.torrent_path.clone() else {
                return Err(SeedStartFailure::NotEligible);
            };
            if !downloads_service::can_seed_from_stored(&job_ctx, &entry) {
                return Err(SeedStartFailure::NotEligible);
            }
            let bytes = downloads_service::load_stored_torrent_bytes(&job_ctx, &torrent_path)
                .map_err(SeedStartFailure::Failed)?;
            let request = SeedStartRequest {
                torrent_bytes: &bytes,
                output_dir: &entry.folder,
                discovery,
                vpn_iface: vpn_iface.as_deref(),
                vpn_policy,
                download_limit_bps,
                upload_limit_bps,
            };
            downloads_service::start_stored_seed(&request)
                .map(ShareHandle::Engine)
                .map_err(SeedStartFailure::Failed)
        };
        match self.downloads_runtime.spawn_seed_start(id.to_string(), job) {
            SeedStartSubmission::AlreadyRunning | SeedStartSubmission::AlreadyStarting => true,
            SeedStartSubmission::Unavailable => false,
            SeedStartSubmission::Submitted(done) => {
                super::ops::spawn_completion(cx, done, move |view, outcome, cx| {
                    view.finish_stored_seed(context, outcome, cx);
                });
                true
            }
        }
    }

    fn finish_stored_seed(
        &mut self,
        context: SeedStartContext,
        outcome: SeedStartOutcome,
        cx: &mut Context<Self>,
    ) {
        if self.profile_ctx() != context.expected_ctx.as_ref() {
            if matches!(outcome, SeedStartOutcome::Started) {
                let _ = self.downloads_runtime.stop_seed(&context.id);
            }
            return;
        }
        match outcome {
            SeedStartOutcome::Started => self.finish_seed_started_checked(&context.id, cx),
            SeedStartOutcome::NotEligible => self.finish_seed_not_eligible(context, cx),
            SeedStartOutcome::Failed(message) => {
                self.set_status_error(format!("Couldn't seed: {message}"), cx);
                if context.intent == SeedStartIntent::ResumePaused {
                    self.fallback_resume_download(&context.id, cx);
                }
                cx.notify();
            }
            SeedStartOutcome::Discarded => {}
        }
    }

    fn finish_seed_started_checked(&mut self, id: &str, cx: &mut Context<Self>) {
        let protection = self.downloads_runtime.seed_vpn_protection(id);
        let unprotected = matches!(protection, Some(VpnProtection::Unprotected));
        if super::policy::must_stop_unprotected(
            protection.as_ref(),
            self.settings_ctl.settings.allow_torrents_without_vpn,
        ) {
            let _ = self.downloads_runtime.stop_seed(id);
            self.downloads_ctl.unprotected_entries.remove(id);
            if let Some(entry) = self.downloads_ctl.entry_mut(id) {
                entry.session.was_seeding = false;
                if let Some(path) = entry.session.completed_path.clone() {
                    entry.status = DownloadStatus::Completed { path };
                } else {
                    entry.status = DownloadStatus::Failed {
                        message: STOPPED_TORRENTS_WITHOUT_VPN.to_string(),
                    };
                }
            }
            self.persist_downloads(cx);
            cx.notify();
            return;
        }
        self.finish_seed_started(id, cx);
        if self.downloads_runtime.has_seed(id) && unprotected {
            self.downloads_ctl
                .unprotected_entries
                .insert(id.to_string());
        } else {
            self.downloads_ctl.unprotected_entries.remove(id);
        }
    }

    fn finish_seed_started(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.downloads_ctl.entry(id).is_none() || !self.downloads_runtime.has_seed(id) {
            let _ = self.downloads_runtime.stop_seed(id);
            self.downloads_ctl.unprotected_entries.remove(id);
            return;
        }
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.seeding_prompt = false;
            entry.session.was_seeding = true;
            entry.status = DownloadStatus::Checking {
                progress_bytes: 0,
                total_bytes: entry.session.file_len.unwrap_or(0),
            };
        }
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
        cx.notify();
    }

    fn finish_seed_not_eligible(&mut self, context: SeedStartContext, cx: &mut Context<Self>) {
        match context.intent {
            SeedStartIntent::AcceptPrompt => {
                self.set_status_error(
                    "Couldn't seed this download: its .torrent or files are missing",
                    cx,
                );
                self.persist_downloads(cx);
                cx.notify();
            }
            SeedStartIntent::ResumePaused => self.fallback_resume_download(&context.id, cx),
            SeedStartIntent::Auto => {}
        }
    }

    fn fallback_resume_download(&mut self, id: &str, cx: &mut Context<Self>) {
        self.restart_download(id, cx);
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
        cx.notify();
    }

    pub(super) fn pause_all_downloads(&mut self, cx: &mut Context<Self>) {
        let active_ids = self.downloads_runtime.active_ids();
        for id in active_ids {
            let Some(entry) = self.downloads_ctl.entry(&id).cloned() else {
                continue;
            };
            if !can_pause_status(&entry.status) {
                continue;
            }
            let completed_path = entry.completed_file().map(Path::to_path_buf);
            let Some(progress) = self.downloads_runtime.pause_active(&id) else {
                continue;
            };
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
        let seed_ids = self.downloads_runtime.seed_ids();
        for id in seed_ids {
            let Some(progress) = self.downloads_runtime.pause_seed(&id) else {
                continue;
            };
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
        let active_share_ids: Vec<String> = self
            .downloads_ctl
            .shares
            .iter()
            .filter(|share| share.is_active())
            .map(|share| share.id.clone())
            .collect();
        for id in active_share_ids {
            let Some(progress) = self.downloads_runtime.pause_share(&id) else {
                continue;
            };
            if let Some(share) = self.downloads_ctl.share_mut(&id) {
                share.progress = progress;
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
        let active_ids = self.downloads_runtime.active_ids();
        for id in active_ids {
            let Some(entry) = self.downloads_ctl.entry(&id).cloned() else {
                continue;
            };
            if !matches!(entry.status, DownloadStatus::Paused { .. }) {
                continue;
            }
            let Some(progress) = self.downloads_runtime.resume_active(&id) else {
                continue;
            };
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
        let seed_ids = self.downloads_runtime.seed_ids();
        for id in seed_ids {
            let Some(progress) = self.downloads_runtime.resume_seed(&id) else {
                continue;
            };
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

    fn resume_paused_shares(&mut self) {
        let paused_ids: Vec<String> = self
            .downloads_ctl
            .shares
            .iter()
            .filter(|share| share.progress.state == ShareState::Paused)
            .map(|share| share.id.clone())
            .collect();
        for id in paused_ids {
            let Some(progress) = self.downloads_runtime.resume_share(&id) else {
                continue;
            };
            if let Some(share) = self.downloads_ctl.share_mut(&id) {
                share.progress = progress;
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
                    && !self.downloads_runtime.has_active(&entry.id)
                    && !self.downloads_runtime.has_seed(&entry.id)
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
        self.downloads_runtime.set_transfer_limits(download, upload);
    }

    pub(crate) fn apply_seeding_policy(&mut self, cx: &mut Context<Self>) {
        let policy = self.settings_ctl.settings.seeding_policy;
        self.downloads_ctl.applied_seeding_policy = policy;
        let decision = policy.decision();
        let keep = decision == SeedingDecision::Seed;
        self.downloads_runtime.set_seed_after_complete_all(keep);
        if keep {
            for entry in &mut self.downloads_ctl.entries {
                if entry.kind == DownloadKind::Torrent {
                    entry.seeding_prompt = false;
                }
            }
            let ids: Vec<String> = self
                .downloads_ctl
                .entries
                .iter()
                .filter(|entry| {
                    entry.kind == DownloadKind::Torrent
                        && matches!(
                            entry.status,
                            DownloadStatus::Completed { .. } | DownloadStatus::Paused { .. }
                        )
                        && !self.downloads_runtime.has_seed(&entry.id)
                        && !self.downloads_runtime.has_active(&entry.id)
                })
                .map(|entry| entry.id.clone())
                .collect();
            for id in ids {
                let _ = self.start_stored_seed(&id, cx);
            }
        } else {
            self.stop_seeding_for_policy(cx);
            self.apply_policy_prompts(policy, cx);
        }
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
    }

    fn stop_seeding_for_policy(&mut self, cx: &mut Context<Self>) {
        let seeding_ids: Vec<String> = self
            .downloads_runtime
            .active_ids()
            .into_iter()
            .filter(|id| {
                self.downloads_ctl
                    .entry(id)
                    .is_some_and(|entry| matches!(entry.status, DownloadStatus::Seeding { .. }))
            })
            .collect();
        for id in seeding_ids {
            self.downloads_runtime.stop_active_seeding(&id);
        }
        self.downloads_runtime.cancel_pending_seed_starts();
        let seed_ids = self.downloads_runtime.seed_ids();
        for id in seed_ids {
            self.downloads_runtime.stop_seed(&id);
            self.downloads_ctl.unprotected_entries.remove(&id);
            if let Some(entry) = self.downloads_ctl.entry_mut(&id)
                && let Some(path) = entry.session.completed_path.clone()
            {
                entry.status = DownloadStatus::Completed { path };
            }
        }
        cx.notify();
    }

    fn apply_policy_prompts(&mut self, policy: SeedingPolicy, cx: &mut Context<Self>) {
        if policy.decision() != SeedingDecision::Prompt {
            for entry in &mut self.downloads_ctl.entries {
                if entry.kind == DownloadKind::Torrent {
                    entry.seeding_prompt = false;
                }
            }
            return;
        }
        let Some(profile_ctx) = self.profile_ctx().cloned() else {
            for entry in &mut self.downloads_ctl.entries {
                if entry.kind == DownloadKind::Torrent {
                    entry.seeding_prompt = false;
                }
            }
            return;
        };
        let entries: Vec<DownloadEntry> = self
            .downloads_ctl
            .entries
            .iter()
            .filter(|entry| entry.kind == DownloadKind::Torrent)
            .cloned()
            .collect();
        if entries.is_empty() {
            return;
        }
        let expected_ctx = profile_ctx.clone();
        let job = move || {
            entries
                .into_iter()
                .map(|entry| {
                    let seedable = downloads_service::can_seed_from_stored(&profile_ctx, &entry);
                    (entry.id, seedable)
                })
                .collect::<Vec<_>>()
        };
        let _ = super::ops::spawn_download_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, results, cx| {
                view.finish_policy_prompts(expected_ctx, policy, results, cx);
            },
        );
    }

    fn finish_policy_prompts(
        &mut self,
        expected_ctx: ProfileContext,
        policy: SeedingPolicy,
        results: Vec<(String, bool)>,
        cx: &mut Context<Self>,
    ) {
        if self.profile_ctx() != Some(&expected_ctx)
            || self.settings_ctl.settings.seeding_policy != policy
        {
            return;
        }
        let mut changed = false;
        for (id, seedable) in results {
            let Some(entry) = self.downloads_ctl.entry_mut(&id) else {
                continue;
            };
            if entry.kind != DownloadKind::Torrent {
                continue;
            }
            let prompt = policy.decision() == SeedingDecision::Prompt && seedable;
            if entry.seeding_prompt != prompt {
                entry.seeding_prompt = prompt;
                changed = true;
            }
        }
        if changed {
            self.persist_downloads(cx);
            cx.notify();
        }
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
        if !self
            .downloads_ctl
            .pending_completed_seed_checks
            .insert(id.to_string())
        {
            return false;
        }
        let context = CompletedSeedContext {
            id: id.to_string(),
            policy: self.settings_ctl.settings.seeding_policy,
            expected_ctx: profile_ctx.clone(),
        };
        let job = move || downloads_service::can_seed_from_stored(&profile_ctx, &entry);
        let scheduled = super::ops::spawn_download_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, seedable, cx| {
                view.finish_completed_torrent_seeding(context, seedable, cx);
            },
        );
        if !scheduled {
            self.downloads_ctl.pending_completed_seed_checks.remove(id);
        }
        false
    }

    fn finish_completed_torrent_seeding(
        &mut self,
        context: CompletedSeedContext,
        seedable: bool,
        cx: &mut Context<Self>,
    ) {
        self.downloads_ctl
            .pending_completed_seed_checks
            .remove(&context.id);
        if self.profile_ctx() != Some(&context.expected_ctx)
            || self.settings_ctl.settings.seeding_policy != context.policy
            || self.downloads_ctl.entry(&context.id).is_none()
        {
            return;
        }
        match context.policy.decision() {
            SeedingDecision::Prompt => {
                let prompt =
                    downloads_service::should_prompt_after_completion(context.policy, seedable);
                if self.set_seeding_prompt(&context.id, prompt) {
                    self.persist_downloads(cx);
                    cx.notify();
                }
            }
            SeedingDecision::Seed => {
                if seedable && self.start_stored_seed(&context.id, cx) {
                    self.persist_downloads(cx);
                    cx.notify();
                }
            }
            SeedingDecision::Stop => {
                if self.set_seeding_prompt(&context.id, false) {
                    self.persist_downloads(cx);
                    cx.notify();
                }
            }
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
