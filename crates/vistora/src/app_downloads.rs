use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, Window};

use super::app::VistoraView;
use super::persistence::{FlushMode, PersistErrorReport, PersistPayload, PersistQueue};
use super::services::MediaRef;
use super::services::ProfileContext;
use super::services::downloads_service::{
    self, ClassifiedDownload, DownloadInputKind, DownloadRuntime, EntryCleanup,
    MediaDownloadSource, SeedingPolicy, TorrentSessionMeta,
};
use super::services::playback_service;
use super::services::settings_service::TorrentStartIntent;
use super::state::downloads_state::{
    DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus, ExportTarget,
};

mod actions;
mod ops;
mod policy;
mod poll;
mod seeding;
mod share;
pub(crate) use ops::{flush_downloads_snapshot, join_download_shutdown};
#[cfg(all(test, feature = "vistora-tests"))]
pub(crate) mod test_support;
#[cfg(all(test, feature = "vistora-tests"))]
mod tests;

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

#[derive(Clone, Copy)]
pub(super) enum AddNotice {
    Input,
    Toast,
}

struct LoadedEntry {
    entry: DownloadEntry,
    folder_exists: bool,
    seedable: bool,
}

struct LoadedDownloads {
    root: PathBuf,
    label: String,
    entries: Vec<LoadedEntry>,
}

pub(crate) struct DownloadsSnapshot {
    entries: Vec<DownloadEntry>,
    profile_ctx: Option<ProfileContext>,
    writes_blocked: bool,
}

impl DownloadsSnapshot {
    pub(crate) fn flush(self, queue: &PersistQueue) -> Option<(PersistErrorReport, String)> {
        if self.writes_blocked {
            return None;
        }
        let ctx = self.profile_ctx?;
        flush_downloads_snapshot(queue, &ctx, self.entries)
    }
}

struct AddContext {
    id: String,
    title: String,
    notice: AddNotice,
    expected_ctx: Option<ProfileContext>,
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
        let job = move || {
            let (root, label) = downloads_service::download_root_and_label();
            let entries = downloads_service::load(&ctx);
            downloads_service::cleanup_orphan_torrent_files(&ctx, &entries);
            let entries = entries
                .into_iter()
                .map(|entry| {
                    let folder_exists = downloads_service::folder_is_dir(&entry.folder);
                    let seedable = entry.kind == DownloadKind::Torrent
                        && matches!(
                            entry.status,
                            DownloadStatus::Completed { .. } | DownloadStatus::Paused { .. }
                        )
                        && downloads_service::can_seed_from_stored(&ctx, &entry);
                    LoadedEntry {
                        entry,
                        folder_exists,
                        seedable,
                    }
                })
                .collect();
            LoadedDownloads {
                root,
                label,
                entries,
            }
        };
        let _ =
            ops::spawn_download_job(&self.downloads_runtime, cx, job, move |view, loaded, cx| {
                view.finish_load_downloads(&expected_ctx, loaded, cx);
            });
    }

    fn finish_load_downloads(
        &mut self,
        expected_ctx: &ProfileContext,
        loaded: LoadedDownloads,
        cx: &mut Context<Self>,
    ) {
        if self.profile_ctx() != Some(expected_ctx) {
            return;
        }
        self.downloads_ctl.download_root = loaded.root;
        self.downloads_ctl.download_dir_label = loaded.label;
        let policy = self.settings_ctl.settings.seeding_policy;
        self.downloads_ctl.applied_seeding_policy = policy;
        let mut auto_resume = Vec::new();
        let mut loaded_ids = Vec::new();
        let mut folder_missing = false;
        for loaded_entry in loaded.entries {
            let LoadedEntry {
                mut entry,
                folder_exists,
                seedable,
            } = loaded_entry;
            let inserted = self.downloads_ctl.entry(&entry.id).is_none();
            let should_resume =
                inserted && entry.session.resume_on_load && entry.kind == DownloadKind::Torrent;
            entry.session.resume_on_load = false;
            if should_resume {
                if folder_exists {
                    auto_resume.push(entry.id.clone());
                } else {
                    entry.status = DownloadStatus::Failed {
                        message: "Download folder missing; Retry to recreate it".to_string(),
                    };
                    folder_missing = true;
                }
            }
            if inserted {
                loaded_ids.push((entry.id.clone(), seedable));
                self.downloads_ctl.entries.push(entry);
            }
        }
        let (auto_seed, seeding_changed) = self.apply_loaded_seeding(policy, &loaded_ids);
        let had_auto_resume = !auto_resume.is_empty();
        let mut persist_after_load = folder_missing || seeding_changed;
        for id in auto_resume {
            let started = self.restart_download_with_intent(&id, TorrentStartIntent::Automatic, cx);
            if !started
                && let Some(entry) = self.downloads_ctl.entry_mut(&id)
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
            if self.start_stored_seed(&id, cx) {
                persist_after_load = true;
            }
        }
        if had_auto_resume || self.has_download_work() {
            self.ensure_download_poll(cx);
        }
        if persist_after_load {
            self.persist_downloads(cx);
        }
        cx.notify();
    }

    fn apply_loaded_seeding(
        &mut self,
        policy: SeedingPolicy,
        loaded_ids: &[(String, bool)],
    ) -> (Vec<String>, bool) {
        let mut auto_seed = Vec::new();
        let mut seeding_changed = false;
        for (id, seedable) in loaded_ids {
            let Some(mut entry) = self.downloads_ctl.entry(id).cloned() else {
                continue;
            };
            if entry.kind != DownloadKind::Torrent {
                continue;
            }
            let action = downloads_service::loaded_seeding_action(
                policy,
                *seedable,
                entry.session.was_seeding,
                entry.seeding_prompt,
            );
            let update = downloads_service::apply_loaded_seeding_action(&mut entry, action);
            if update.changed {
                seeding_changed = true;
            }
            if update.should_start {
                auto_seed.push(id.clone());
            }
            if let Some(current) = self.downloads_ctl.entry_mut(id) {
                *current = entry;
            }
        }
        (auto_seed, seeding_changed)
    }

    pub(crate) fn submit_download_input(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let input = self.downloads_ctl.add_input.clone();
        let raw = Self::raw_input_value(&input, cx);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            self.downloads_ctl.add_error = Some(EMPTY_INPUT_ERROR.to_string());
            cx.notify();
            return;
        }
        let expected_ctx = self.profile_ctx().cloned();
        let query = trimmed.to_string();
        let job = move || downloads_service::classify_download_input(&query);
        let input_for_callback = input.clone();
        let _ = ops::spawn_download_window_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, classified, window, cx| {
                if view.profile_ctx() != expected_ctx.as_ref() {
                    return;
                }
                view.finish_submit_classification(classified, &input_for_callback, window, cx);
            },
        );
    }

    fn finish_submit_classification(
        &mut self,
        classified: Option<ClassifiedDownload>,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(classified) = classified else {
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
        self.downloads_ctl.add_error = None;
        Self::clear_input(input, window, cx);
        self.add_new_download(new_download, AddNotice::Input, cx);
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
        let expected_ctx = self.profile_ctx().cloned();
        let query = trimmed.to_string();
        let job = move || downloads_service::classify_download_input(&query);
        let _ = ops::spawn_download_job(
            &self.downloads_runtime,
            cx,
            job,
            move |view, classified, cx| {
                if view.profile_ctx() != expected_ctx.as_ref() {
                    return;
                }
                let Some(classified) = classified else {
                    return;
                };
                if matches!(classified.kind, DownloadInputKind::LocalFile) {
                    return;
                }
                let Some(new_download) = new_download_from_classified(classified) else {
                    return;
                };
                view.add_new_download(new_download, AddNotice::Toast, cx);
                cx.notify();
            },
        );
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
        let media = media.clone();
        let expected_ctx = self.profile_ctx().cloned();
        let poster_path = media.poster_path.clone();
        let job = move || downloads_service::media_download_plan(&media);
        let _ = ops::spawn_download_job(&self.downloads_runtime, cx, job, move |view, plan, cx| {
            if view.profile_ctx() != expected_ctx.as_ref() {
                return;
            }
            let Some(plan) = plan else {
                return;
            };
            let (origin, kind) = match plan.source {
                MediaDownloadSource::Magnet { magnet } => {
                    (DownloadOrigin::Magnet { magnet }, DownloadKind::Torrent)
                }
                MediaDownloadSource::Link { url } => {
                    (DownloadOrigin::Link { url }, DownloadKind::Link)
                }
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
                poster_path,
            };
            view.add_new_download(new_download, AddNotice::Toast, cx);
            cx.notify();
        });
    }

    fn add_new_download(&mut self, new: NewDownload, notice: AddNotice, cx: &mut Context<Self>) {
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
        let folder = downloads_service::planned_download_folder(&root, &title, &id);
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
            status: DownloadStatus::Resolving,
            session,
            seeding_prompt: false,
        };
        self.downloads_ctl.insert_entry(entry);
        self.persist_downloads(cx);
        cx.notify();
        let fallback_id = id.clone();
        let context = AddContext {
            id: id.clone(),
            title: title.clone(),
            notice,
            expected_ctx: self.profile_ctx().cloned(),
        };
        let job_root = root;
        let job_title = title;
        let job_id = id;
        let job =
            move || downloads_service::create_dedicated_folder(&job_root, &job_title, &job_id);
        let scheduled =
            ops::spawn_download_job(&self.downloads_runtime, cx, job, move |view, result, cx| {
                view.finish_folder_creation(context, result, cx);
            });
        if !scheduled {
            self.fail_add_without_folder(fallback_id, notice, cx);
        }
    }

    fn fail_add_without_folder(&mut self, id: String, notice: AddNotice, cx: &mut Context<Self>) {
        let Some(entry) = self.downloads_ctl.entry(&id) else {
            return;
        };
        let title = entry.title.clone();
        let message = "Download could not start".to_string();
        if let Some(entry) = self.downloads_ctl.entry_mut(&id) {
            entry.status = DownloadStatus::Failed {
                message: message.clone(),
            };
        }
        self.persist_downloads(cx);
        self.report_add_failed(notice, &title, &message, cx);
    }

    fn finish_folder_creation(
        &mut self,
        context: AddContext,
        result: std::result::Result<PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        if self.profile_ctx() != context.expected_ctx.as_ref() {
            if let Ok(folder) = result {
                let _ = self.downloads_runtime.cleanup_empty_folder(folder);
            }
            return;
        }
        let folder = match result {
            Ok(folder) => folder,
            Err(message) => {
                let is_resolving = self
                    .downloads_ctl
                    .entry(&context.id)
                    .is_some_and(|entry| matches!(entry.status, DownloadStatus::Resolving));
                if !is_resolving {
                    return;
                }
                if let Some(entry) = self.downloads_ctl.entry_mut(&context.id) {
                    entry.status = DownloadStatus::Failed {
                        message: message.clone(),
                    };
                }
                self.persist_downloads(cx);
                self.report_add_failed(context.notice, &context.title, &message, cx);
                return;
            }
        };
        let is_title = match self.downloads_ctl.entry_mut(&context.id) {
            Some(entry) if matches!(entry.status, DownloadStatus::Resolving) => {
                entry.folder.clone_from(&folder);
                matches!(entry.origin, DownloadOrigin::Title { .. })
            }
            _ => {
                let _ = self.downloads_runtime.cleanup_empty_folder(folder);
                return;
            }
        };
        self.persist_downloads(cx);
        if is_title {
            if self.start_title_resolution(&context.id, TorrentStartIntent::Manual, cx) {
                self.ensure_download_poll(cx);
                self.report_add_started(context.notice, &context.title, cx);
            } else {
                self.fail_add_without_folder(context.id, context.notice, cx);
            }
            return;
        }
        let started = self.start_download_engine_with_notice(
            &context.id,
            Some(context.notice),
            TorrentStartIntent::Manual,
            cx,
        );
        if started {
            self.ensure_download_poll(cx);
        }
        cx.notify();
    }

    pub(super) fn report_add_started(
        &mut self,
        notice: AddNotice,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        if matches!(notice, AddNotice::Input) {
            self.downloads_ctl.add_error = None;
        }
        self.set_status(format!("Download started · {title}"), cx);
        cx.notify();
    }

    pub(super) fn report_add_failed(
        &mut self,
        notice: AddNotice,
        title: &str,
        message: &str,
        cx: &mut Context<Self>,
    ) {
        if matches!(notice, AddNotice::Input) {
            self.downloads_ctl.add_error = Some(message.to_string());
        }
        self.set_status_error(format!("Couldn't start “{title}”: {message}"), cx);
        cx.notify();
    }

    fn start_title_resolution(
        &mut self,
        id: &str,
        intent: TorrentStartIntent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.downloads_runtime.has_pending_title(id) {
            return true;
        }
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
        let cancel = self.downloads_runtime.begin_title_resolution(id);
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Resolving;
        }
        let quality_cap = self.settings_ctl.settings.quality_cap;
        let allow_adult = self.profiles_ctl.visibility.allow_adult();
        let id_owned = id.to_string();
        let expected_ctx = self.profile_ctx().cloned();
        let job = move || {
            playback_service::resolve_download_source(&query, quality_cap, allow_adult, &cancel)
        };
        let scheduled =
            ops::spawn_download_job(&self.downloads_runtime, cx, job, move |view, result, cx| {
                if view.profile_ctx() != expected_ctx.as_ref() {
                    return;
                }
                view.finish_title_resolution(&id_owned, result, intent, cx);
            });
        if !scheduled {
            let _ = self.downloads_runtime.cancel_pending_title(id);
            return false;
        }
        self.ensure_download_poll(cx);
        true
    }

    fn finish_title_resolution(
        &mut self,
        id: &str,
        result: std::result::Result<String, String>,
        intent: TorrentStartIntent,
        cx: &mut Context<Self>,
    ) {
        if self.downloads_runtime.finish_title_resolution(id) {
            if self.downloads_runtime.is_shutting_down() {
                return;
            }
            if self.discard_cancelled_entry(id) {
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
            Ok(source) => self.apply_resolved_title_source(id, source, intent, cx),
            Err(message) => self.fail_title_resolution(id, message, cx),
        }
    }

    fn apply_resolved_title_source(
        &mut self,
        id: &str,
        source: String,
        intent: TorrentStartIntent,
        cx: &mut Context<Self>,
    ) {
        let Some((origin, kind)) = downloads_service::resolve_source_origin(&source) else {
            self.fail_title_resolution(id, format!("Unsupported download source: {source}"), cx);
            return;
        };
        let infohash = match &origin {
            DownloadOrigin::Magnet { magnet } => TorrentSessionMeta::infohash_from_magnet(magnet),
            _ => None,
        };
        if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.origin = origin;
            entry.kind = kind;
            if infohash.is_some() {
                entry.session.infohash = infohash;
            }
        }
        self.start_download_engine_with_intent(id, intent, cx);
        self.ensure_download_poll(cx);
        self.persist_downloads(cx);
        cx.notify();
    }

    fn discard_cancelled_entry(&mut self, id: &str) -> bool {
        let Some(removed) = self.downloads_ctl.remove_entry(id) else {
            return false;
        };
        let root = self.downloads_ctl.download_root.clone();
        let folder = removed.folder.clone();
        let profile_ctx = self.profile_ctx().cloned();
        self.downloads_runtime.cleanup_entry(EntryCleanup {
            root,
            folder,
            profile_ctx,
            entry: removed,
        });
        true
    }

    fn fail_title_resolution(&mut self, id: &str, message: String, cx: &mut Context<Self>) {
        let folder = if let Some(entry) = self.downloads_ctl.entry_mut(id) {
            entry.status = DownloadStatus::Failed { message };
            Some(entry.folder.clone())
        } else {
            None
        };
        if let Some(folder) = folder {
            let _ = self.downloads_runtime.cleanup_empty_folder(folder);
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

    pub(super) fn close_export_dialog_for(&mut self, target: ExportTarget) {
        if self
            .downloads_ctl
            .export_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.target == target)
        {
            self.downloads_ctl.export_dialog = None;
        }
    }

    pub(crate) fn downloads_snapshot(&self) -> DownloadsSnapshot {
        DownloadsSnapshot {
            entries: self.downloads_ctl.entries.clone(),
            profile_ctx: self.profile_ctx().cloned(),
            writes_blocked: self.profiles_ctl.writes_blocked(),
        }
    }

    pub(super) fn persist_downloads(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let entries = self.downloads_ctl.entries.clone();
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::Downloads(entries),
            PersistErrorReport::Downloads,
        );
    }

    pub(super) fn has_download_work(&self) -> bool {
        self.downloads_runtime.has_active_work()
    }

    pub(crate) fn register_downloads_quit(
        runtime: DownloadRuntime,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Subscription {
        cx.on_app_quit(move |view, cx| {
            let queue: PersistQueue = view.persistence.clone();
            let shutdown = runtime.shutdown();
            let mut app = cx.to_async();
            async move {
                join_download_shutdown(shutdown, &mut app).await;
                app.background_spawn(async move {
                    if let Some((report, message)) = queue.flush_pending(FlushMode::Write) {
                        tracing::warn!(
                            ?report,
                            "downloads: could not persist entries on quit: {message}"
                        );
                    }
                })
                .await;
            }
        })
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
