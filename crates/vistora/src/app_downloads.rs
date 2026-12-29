use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::{AppContext as _, Context, Window};

use super::app::VistoraView;
use super::services::MediaRef;
use super::services::downloads_service::{
    self, ClassifiedDownload, DownloadInputKind, DownloadRuntime, EntryCleanup,
    MediaDownloadSource, SeedingPolicy, TorrentSessionMeta,
};
use super::services::playback_service;
use super::state::downloads_state::{
    DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus, ExportTarget,
};

mod actions;
mod poll;
mod seeding;
mod share;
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
                if had_auto_resume || view.has_download_work() {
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
            let update = downloads_service::apply_loaded_seeding_action(&mut entry, action);
            if update.changed {
                seeding_changed = true;
            }
            if update.should_start {
                auto_seed.push(id.clone());
            }
            if let Some(current) = self.downloads_ctl.entry_mut(&id) {
                *current = entry;
            }
        }
        (auto_seed, seeding_changed)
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
        let cancel = self.downloads_runtime.begin_title_resolution(id);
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
        if self.downloads_runtime.finish_title_resolution(id) {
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
            Ok(source) => self.apply_resolved_title_source(id, source, cx),
            Err(message) => self.fail_title_resolution(id, message, cx),
        }
    }

    fn apply_resolved_title_source(&mut self, id: &str, source: String, cx: &mut Context<Self>) {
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
        self.start_download_engine(id, cx);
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

    pub(super) fn persist_downloads(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn has_download_work(&self) -> bool {
        self.downloads_runtime.has_active_work()
    }

    pub(crate) fn register_downloads_quit(
        runtime: DownloadRuntime,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Subscription {
        cx.on_app_quit(move |view, cx| {
            let entries = view.downloads_ctl.entries.clone();
            let profile_ctx = view.profile_ctx().cloned();
            let writes_blocked = view.profiles_ctl.writes_blocked();
            let shutdown = runtime.shutdown();
            let flush = cx.background_spawn(async move {
                #[cfg(all(test, feature = "vistora-tests"))]
                shutdown.await;
                #[cfg(not(all(test, feature = "vistora-tests")))]
                shutdown.wait();
                if writes_blocked {
                    return;
                }
                let Some(ctx) = profile_ctx else {
                    return;
                };
                if let Err(error) = downloads_service::save(&ctx, &entries) {
                    tracing::warn!(%error, "downloads: could not persist entries on quit");
                }
            });
            async move {
                flush.await;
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
