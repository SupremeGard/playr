use std::path::PathBuf;

use gpui_kit::{ClipboardItem, Context, Window};

use crate::services::ProfileContext;
use crate::services::downloads_service::{
    self, PreparedShare, ShareHandle, SharePlan, ShareStartOutcome, ShareStartRequest,
    ShareStartSubmission, StartedShare, TorrentDiscoveryConfig, VpnProtection,
};
use crate::services::settings_service::{self, TorrentStartIntent, VpnPolicy};
use crate::state::downloads_state::{DownloadEntry, ExportDialog, ExportTarget, ShareEntry};
use crate::state::ui_copy::STOPPED_TORRENTS_WITHOUT_VPN;

use super::VistoraView;
#[cfg(all(test, feature = "vistora-tests"))]
use super::test_support::ShareStartFactory;

struct ShareStartJob {
    source: PathBuf,
    discovery: TorrentDiscoveryConfig,
    vpn_iface: Option<String>,
    vpn_policy: VpnPolicy,
    download_limit_bps: u32,
    upload_limit_bps: u32,
    profile_ctx: ProfileContext,
    share_id: String,
    #[cfg(all(test, feature = "vistora-tests"))]
    test_share_start: Option<ShareStartFactory>,
}

impl ShareStartJob {
    fn run(mut self) -> std::result::Result<PreparedShare, String> {
        let plan = downloads_service::plan_share_source(&self.source, &self.discovery)
            .map_err(|error| format!("Couldn't share {}: {error}", self.source.display()))?;
        let handle = self.start_handle(&plan)?;
        let torrent_bytes = plan.torrent_bytes().to_vec();
        if let Err(error) = downloads_service::store_torrent_bytes(
            &self.profile_ctx,
            &self.share_id,
            &torrent_bytes,
        ) {
            tracing::debug!(%error, share = %self.share_id, "downloads: could not store share .torrent");
        }
        let started = StartedShare {
            name: plan.name().to_string(),
            source: plan.source().to_path_buf(),
            infohash: plan.info_hash().to_string(),
            magnet: plan.magnet().to_string(),
            progress: handle.progress(),
        };
        Ok(PreparedShare { handle, started })
    }

    fn start_handle(&mut self, plan: &SharePlan) -> std::result::Result<ShareHandle, String> {
        #[cfg(all(test, feature = "vistora-tests"))]
        if let Some(factory) = self.test_share_start.take() {
            return Ok(factory());
        }
        downloads_service::start_share_plan(&ShareStartRequest {
            plan,
            discovery: self.discovery.clone(),
            vpn_iface: self.vpn_iface.as_deref(),
            vpn_policy: self.vpn_policy,
            download_limit_bps: self.download_limit_bps,
            upload_limit_bps: self.upload_limit_bps,
        })
        .map(ShareHandle::Engine)
    }
}

struct OpenExportContext {
    target: ExportTarget,
    title: String,
    error: Option<String>,
    generation: u64,
    expected_ctx: Option<ProfileContext>,
}

struct ExportConfirmContext {
    destination: PathBuf,
    generation: u64,
    expected_ctx: Option<ProfileContext>,
}

impl VistoraView {
    pub(super) fn copy_share_magnet(&mut self, id: &str, cx: &mut Context<Self>) {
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

    pub(super) fn pause_share(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(progress) = self.downloads_runtime.pause_share(id) else {
            return;
        };
        if let Some(share) = self.downloads_ctl.share_mut(id) {
            share.progress = progress;
        }
        cx.notify();
    }

    pub(super) fn resume_share(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(progress) = self.downloads_runtime.resume_share(id) else {
            return;
        };
        if let Some(share) = self.downloads_ctl.share_mut(id) {
            share.progress = progress;
        }
        self.ensure_download_poll(cx);
        cx.notify();
    }

    pub(super) fn stop_share(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(removed) = self.downloads_ctl.remove_share(id) else {
            return;
        };
        self.downloads_runtime.stop_share(id);
        if let Some(profile_ctx) = self.profile_ctx().cloned() {
            let _ = self
                .downloads_runtime
                .remove_stored_torrent_for_id(profile_ctx, id.to_string());
        }
        self.close_export_dialog_for(ExportTarget::Share(id.to_string()));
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
        let Some(source) = downloads_service::expand_input_path(trimmed) else {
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
        let vpn_policy = self.torrent_vpn_policy(TorrentStartIntent::Manual);
        let (download_limit_bps, upload_limit_bps) = self.limit_options();
        let share_id = downloads_service::new_download_id();
        let id_for_state = share_id.clone();
        let cleanup_id = share_id.clone();
        self.downloads_ctl.share_busy = true;
        self.downloads_ctl.share_error = None;
        self.downloads_ctl.share_feedback = Some("Preparing share…".to_string());
        cx.notify();
        let job = ShareStartJob {
            source,
            discovery,
            vpn_iface,
            vpn_policy,
            download_limit_bps,
            upload_limit_bps,
            profile_ctx: profile_ctx.clone(),
            share_id: share_id.clone(),
            #[cfg(all(test, feature = "vistora-tests"))]
            test_share_start: self.test_share_start.take(),
        };
        let runtime = self.downloads_runtime.clone();
        match self
            .downloads_runtime
            .spawn_share_start(share_id, profile_ctx, move || job.run())
        {
            ShareStartSubmission::Unavailable => {
                self.fail_share_start("Could not start sharing".to_string(), cx);
            }
            ShareStartSubmission::Submitted(done) => {
                super::ops::spawn_completion_with_closed(
                    cx,
                    done,
                    move |view, outcome, cx| {
                        view.finish_submit_share(&id_for_state, outcome, cx);
                    },
                    move |outcome| {
                        if matches!(outcome, ShareStartOutcome::Started(_)) {
                            let _ = runtime.discard_pending_share(&cleanup_id);
                        }
                    },
                );
            }
        }
    }

    fn fail_share_start(&mut self, message: String, cx: &mut Context<Self>) {
        self.downloads_ctl.share_busy = false;
        self.downloads_ctl.share_error = Some(message);
        self.downloads_ctl.share_feedback = None;
        cx.notify();
    }

    fn finish_submit_share(
        &mut self,
        id: &str,
        outcome: ShareStartOutcome,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            ShareStartOutcome::Started(started) => {
                let protection = self.downloads_runtime.share_vpn_protection(id);
                let unprotected = matches!(protection, Some(VpnProtection::Unprotected));
                if super::policy::must_stop_share_start(
                    protection.as_ref(),
                    self.settings_ctl.settings.allow_torrents_without_vpn,
                ) {
                    let _ = self.downloads_runtime.discard_pending_share(id);
                    self.downloads_ctl.unprotected_shares.remove(id);
                    self.fail_share_start(STOPPED_TORRENTS_WITHOUT_VPN.to_string(), cx);
                    return;
                }
                if !self.downloads_runtime.confirm_share(id) {
                    self.downloads_runtime.discard_pending_share(id);
                    self.downloads_ctl.unprotected_shares.remove(id);
                    self.fail_share_start("Could not start sharing".to_string(), cx);
                    return;
                }
                self.downloads_ctl.share_busy = false;
                if unprotected {
                    self.downloads_ctl.unprotected_shares.insert(id.to_string());
                } else {
                    self.downloads_ctl.unprotected_shares.remove(id);
                }
                let StartedShare {
                    name,
                    source,
                    infohash,
                    magnet,
                    progress,
                } = started;
                self.downloads_ctl.shares.insert(
                    0,
                    ShareEntry {
                        id: id.to_string(),
                        name: name.clone(),
                        source,
                        infohash,
                        magnet,
                        progress,
                    },
                );
                self.downloads_ctl.share_dialog_open = false;
                self.downloads_ctl.share_feedback =
                    Some(format!("Sharing {name} · copy the magnet to share it"));
                self.ensure_download_poll(cx);
                cx.notify();
            }
            ShareStartOutcome::Failed(message) => self.fail_share_start(message, cx),
            ShareStartOutcome::Unavailable => {
                self.fail_share_start("Could not start sharing".to_string(), cx);
            }
        }
    }

    pub(super) fn open_export_dialog(
        &mut self,
        _window: &mut Window,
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
        self.downloads_ctl.export_generation = self.downloads_ctl.export_generation.wrapping_add(1);
        let context = OpenExportContext {
            target,
            title,
            error,
            generation: self.downloads_ctl.export_generation,
            expected_ctx: self.profile_ctx().cloned(),
        };
        let root = self.downloads_ctl.download_root.clone();
        let job = move || downloads_service::default_export_path(&root, &default_title);
        let _ = super::ops::spawn_download_window_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, path, window, cx| {
                view.finish_open_export_dialog(context, path, window, cx);
            },
        );
    }

    fn finish_open_export_dialog(
        &mut self,
        context: OpenExportContext,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.downloads_ctl.export_generation != context.generation
            || self.profile_ctx() != context.expected_ctx.as_ref()
        {
            return;
        }
        let target_exists = match &context.target {
            ExportTarget::Entry(id) => self.downloads_ctl.entry(id).is_some(),
            ExportTarget::Share(id) => self.downloads_ctl.share(id).is_some(),
        };
        if !target_exists {
            return;
        }
        let input = self.downloads_ctl.export_input.clone();
        input.update(cx, |state, cx| {
            state.set_value(path.to_string_lossy().into_owned(), window, cx);
        });
        self.downloads_ctl.export_dialog = Some(ExportDialog {
            target: context.target,
            title: context.title,
            error: context.error,
        });
        cx.notify();
    }

    pub(super) fn cancel_torrent_export(&mut self, cx: &mut Context<Self>) {
        self.downloads_ctl.export_generation = self.downloads_ctl.export_generation.wrapping_add(1);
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
        let Some(destination) = downloads_service::expand_input_path(trimmed) else {
            self.set_export_error("Enter an absolute .torrent export path", cx);
            return;
        };
        let (job_entry, profile_ctx) = match &dialog.target {
            ExportTarget::Entry(id) => {
                let Some(entry) = self.downloads_ctl.entry(id).cloned() else {
                    self.set_export_error("Download no longer exists", cx);
                    return;
                };
                let Some(profile_ctx) = self.profile_ctx().cloned() else {
                    return;
                };
                (Some(entry), Some(profile_ctx))
            }
            ExportTarget::Share(_) => (None, None),
        };
        let context = ExportConfirmContext {
            destination: destination.clone(),
            generation: self.downloads_ctl.export_generation,
            expected_ctx: self.profile_ctx().cloned(),
        };
        let torrent_bytes = self.downloads_runtime.torrent_bytes_source();
        let job_target = dialog.target;
        let job_destination = destination;
        let job = move || {
            execute_export(
                &torrent_bytes,
                &job_target,
                job_entry,
                profile_ctx,
                &job_destination,
            )
        };
        let _ = super::ops::spawn_download_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, result, cx| {
                view.finish_torrent_export(context, result, cx);
            },
        );
    }

    fn finish_torrent_export(
        &mut self,
        context: ExportConfirmContext,
        result: std::result::Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if self.profile_ctx() != context.expected_ctx.as_ref()
            || self.downloads_ctl.export_generation != context.generation
        {
            return;
        }
        match result {
            Ok(()) => {
                self.downloads_ctl.export_dialog = None;
                self.downloads_ctl.export_feedback = Some(format!(
                    "Exported .torrent to {}",
                    context.destination.display()
                ));
                self.set_status(
                    format!("Exported .torrent to {}", context.destination.display()),
                    cx,
                );
                cx.notify();
            }
            Err(error) => self.set_export_error(&error, cx),
        }
    }

    fn set_export_error(&mut self, message: &str, cx: &mut Context<Self>) {
        if let Some(dialog) = self.downloads_ctl.export_dialog.as_mut() {
            dialog.error = Some(message.to_string());
        }
        cx.notify();
    }
}

fn execute_export(
    torrent_bytes: &downloads_service::TorrentBytesSource,
    target: &ExportTarget,
    entry: Option<DownloadEntry>,
    profile_ctx: Option<ProfileContext>,
    destination: &std::path::Path,
) -> std::result::Result<(), String> {
    let bytes = match target {
        ExportTarget::Entry(id) => {
            let entry = entry.ok_or_else(|| "Download no longer exists".to_string())?;
            let profile_ctx = profile_ctx.ok_or_else(|| "Download no longer exists".to_string())?;
            let active_bytes = torrent_bytes.active_torrent_bytes(id);
            downloads_service::entry_torrent_bytes(&profile_ctx, &entry, active_bytes)?
        }
        ExportTarget::Share(id) => torrent_bytes
            .share_torrent_bytes(id)
            .ok_or_else(|| "Share no longer exists".to_string())?,
    };
    downloads_service::export_torrent_file(destination, &bytes).map_err(|error| error.to_string())
}
