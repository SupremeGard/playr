use std::path::PathBuf;

use gpui_kit::{AppContext as _, ClipboardItem, Context, Window};

use crate::services::ProfileContext;
use crate::services::downloads_service::{
    self, ShareHandle, SharePlan, ShareStartRequest, TorrentShareHandle,
};
use crate::services::settings_service;
use crate::state::downloads_state::{DownloadEntry, ExportDialog, ExportTarget, ShareEntry};

use super::VistoraView;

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
                    if let Err(error) = downloads_service::store_torrent_bytes(
                        &profile_ctx,
                        &share_id,
                        &torrent_bytes,
                    ) {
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
        result: std::result::Result<(SharePlan, TorrentShareHandle), String>,
        cx: &mut Context<Self>,
    ) {
        self.downloads_ctl.share_busy = false;
        match result {
            Ok((plan, handle)) => {
                let progress = handle.progress();
                let name = plan.name().to_string();
                if !self
                    .downloads_runtime
                    .insert_share(id.to_string(), ShareHandle::Engine(handle))
                {
                    self.downloads_ctl.share_error = Some("Could not start sharing".to_string());
                    self.downloads_ctl.share_feedback = None;
                    cx.notify();
                    return;
                }
                self.downloads_ctl.shares.insert(
                    0,
                    ShareEntry {
                        id: id.to_string(),
                        name: name.clone(),
                        source: plan.source().to_path_buf(),
                        infohash: plan.info_hash().to_string(),
                        magnet: plan.magnet().to_string(),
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
        let runtime = self.downloads_runtime.clone();
        let job_target = dialog.target;
        let job_destination = destination;
        let job = move || {
            execute_export(
                &runtime,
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
    runtime: &downloads_service::DownloadRuntime,
    target: &ExportTarget,
    entry: Option<DownloadEntry>,
    profile_ctx: Option<ProfileContext>,
    destination: &std::path::Path,
) -> std::result::Result<(), String> {
    let bytes = match target {
        ExportTarget::Entry(id) => {
            let entry = entry.ok_or_else(|| "Download no longer exists".to_string())?;
            let profile_ctx = profile_ctx.ok_or_else(|| "Download no longer exists".to_string())?;
            let active_bytes = runtime.active_torrent_bytes(id);
            downloads_service::entry_torrent_bytes(&profile_ctx, &entry, active_bytes)?
        }
        ExportTarget::Share(id) => runtime
            .share_torrent_bytes(id)
            .ok_or_else(|| "Share no longer exists".to_string())?,
    };
    downloads_service::export_torrent_file(destination, &bytes).map_err(|error| error.to_string())
}
