mod recents;

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, Subscription};

use super::app::VistoraView;
use super::app_downloads::join_download_shutdown;
use super::components::states::LoadState;
use super::persistence::{
    FlushMode, PersistErrorReport, PersistKey, PersistPayload, PersistQueue, register_quit_flush,
};
use super::services::catalog_service::{CatalogFilters, remove_filter_preset};
use super::services::error::ServiceError;
use super::services::profile_service;
use super::services::ratings_service::{self, RatingChange, RatingValue};
use super::services::watchlist_service::{WatchlistChange, WatchlistItem};
use super::services::{MediaRef, ProfileContext, history_service, visibility_service};
use super::state::collections_state::rating_outcome;
use super::state::player_ui_state::SleepTimerAction;
use super::state::settings_form_state::SettingsFormFields;
use super::state::watchlist_state::watchlist_toggle_message;

impl VistoraView {
    pub(crate) fn new_persistence(cx: &mut Context<Self>) -> (PersistQueue, Subscription) {
        let queue = PersistQueue::new();
        let quit_subscription = register_quit_flush(queue.clone(), cx);
        (queue, quit_subscription)
    }

    pub(crate) fn schedule_state_write(
        &self,
        cx: &mut Context<Self>,
        ctx: &ProfileContext,
        payload: PersistPayload,
        report: PersistErrorReport,
    ) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(key) = self.persistence.schedule(ctx, payload, report) else {
            return;
        };
        self.spawn_persistence_worker(cx, key, |view, cx, last_report| {
            if let Some((report, message)) = last_report {
                view.report_persistence_error(report, &message, cx);
                cx.notify();
            }
        });
    }

    fn spawn_persistence_worker(
        &self,
        cx: &mut Context<Self>,
        key: PersistKey,
        on_finished: impl FnOnce(&mut Self, &mut Context<Self>, Option<(PersistErrorReport, String)>)
        + 'static,
    ) {
        let queue = self.persistence.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move { queue.run_worker(&key) })
                .await;
            let _ = this.update(cx, |view, cx| {
                on_finished(view, cx, outcome.last_report);
            });
        })
        .detach();
    }

    pub(crate) fn record_history_play(
        &mut self,
        entry: history_service::HistoryEntry,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let Some(key) = self.persistence.schedule(
            &ctx,
            PersistPayload::History(vec![entry]),
            PersistErrorReport::Silent,
        ) else {
            return;
        };
        self.spawn_persistence_worker(cx, key, |view, cx, last_report| {
            if let Some((report, message)) = last_report {
                view.report_persistence_error(report, &message, cx);
            }
            view.history_ctl.history_state = LoadState::Loading;
            view.load_history(cx);
            cx.notify();
        });
    }

    pub(crate) fn record_viewing_resume(
        &mut self,
        update: history_service::ViewingResumeUpdate,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        self.history_ctl.record_viewing_resume(update.clone());
        let Some(key) = self.persistence.schedule(
            &ctx,
            PersistPayload::ViewingResume(vec![update]),
            PersistErrorReport::Silent,
        ) else {
            return;
        };
        self.spawn_persistence_worker(cx, key, |view, cx, last_report| {
            if let Some((report, message)) = last_report {
                tracing::debug!(?report, %message, "viewing resume persistence failed");
                view.report_persistence_error(report, &message, cx);
            }
        });
    }

    fn report_persistence_error(
        &mut self,
        report: PersistErrorReport,
        message: &str,
        cx: &mut Context<Self>,
    ) {
        match report {
            PersistErrorReport::Silent => {}
            PersistErrorReport::Watchlist => {
                self.set_status_error(format!("Couldn’t update watchlist: {message}"), cx);
            }
            PersistErrorReport::Rating => {
                self.set_status_error(format!("Couldn’t update your rating: {message}"), cx);
            }
            PersistErrorReport::SettingsForm => {
                self.set_status_error(format!("Couldn’t save settings: {message}"), cx);
            }
            PersistErrorReport::Downloads => {
                self.set_status_error(format!("Couldn't save downloads: {message}"), cx);
            }
            PersistErrorReport::Flush => {
                self.set_status_error(format!("Couldn’t save pending changes: {message}"), cx);
            }
        }
    }

    pub(crate) fn switch_profile_flushing_pending(&mut self, slug: &str, cx: &mut Context<Self>) {
        self.profiles_ctl.pin_reset_armed = false;
        if !self.profiles_ctl.begin_profile_mutation() {
            let message = "Finish the current profile operation first".to_string();
            self.profiles_ctl.profile_message = Some(message.clone());
            if let Some(gate) = &mut self.profiles_ctl.pin_gate
                && gate.corrupt
            {
                gate.message = Some(message);
            }
            cx.notify();
            return;
        }
        self.persist_player_volume_muted(cx);
        self.record_outgoing_session_facts(cx);
        let root = self.profiles_ctl.state_root.clone();
        let slug = slug.to_string();
        let queue = self.persistence.clone();
        let writes_blocked = self.profiles_ctl.writes_blocked();
        let mode = if writes_blocked {
            FlushMode::Drop
        } else {
            FlushMode::Write
        };
        let runtime = self.downloads_runtime.clone();
        cx.spawn(async move |this, cx| {
            let flush_queue = queue.clone();
            let pre_shutdown = cx
                .background_spawn(async move {
                    if let Some((report, message)) = flush_queue.flush_pending(mode) {
                        tracing::warn!(
                            ?report,
                            "profile switch aborted: pending save failed: {message}"
                        );
                        return Err(ServiceError::External(format!(
                            "Could not save pending changes before switching profiles: {message}. The switch was cancelled; try again."
                        )));
                    }
                    Ok(())
                })
                .await;
            let result = if let Err(error) = pre_shutdown {
                Err(error)
            } else {
                let shutdown = runtime.shutdown();
                join_download_shutdown(shutdown, cx).await;
                let snapshot = this
                    .update(cx, |view, _cx| view.downloads_snapshot())
                    .ok();
                cx.background_spawn(async move {
                    let save_failure = if mode == FlushMode::Write {
                        snapshot.and_then(|snapshot| snapshot.flush(&queue))
                    } else {
                        None
                    };
                    if let Some((report, message)) = save_failure {
                        tracing::warn!(
                            ?report,
                            "profile switch aborted: downloads save failed: {message}"
                        );
                        return Err(ServiceError::External(format!(
                            "Could not save downloads before switching profiles: {message}. The switch was cancelled; try again."
                        )));
                    }
                    profile_service::set_default(root.as_deref(), &slug)
                })
                .await
            };
            let updated = this.update(cx, |view, cx| {
                view.profiles_ctl.finish_profile_mutation();
                match result {
                    Ok(()) => cx.restart(),
                    Err(error) => {
                        let message = error.to_string();
                        view.profiles_ctl.profile_message = Some(message.clone());
                        if let Some(gate) = &mut view.profiles_ctl.pin_gate
                            && gate.corrupt
                        {
                            gate.message =
                                Some(format!("Could not switch profile: {message}"));
                        }
                        view.set_status_error(message, cx);
                        cx.notify();
                    }
                }
            });
            if updated.is_err() {
                tracing::debug!("profile switch result ignored: view closed");
            }
        })
        .detach();
    }

    pub(crate) fn persist_hash_duplicates_setting(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn toggle_watchlist(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            cx.notify();
            return;
        }
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error, cx);
            cx.notify();
            return;
        }
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let change = if self.watchlist_ctl.contains(&media.id) {
            self.watchlist_ctl.remove_item(&media.id);
            WatchlistChange::Remove(media.id.clone())
        } else {
            let item = WatchlistItem::from(media);
            if !visibility_service::watchlist_item_is_visible(&item, self.profiles_ctl.visibility) {
                cx.notify();
                return;
            }
            self.watchlist_ctl.insert_item(item.clone());
            WatchlistChange::Add(item)
        };
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::Watchlist(vec![change]),
            PersistErrorReport::Watchlist,
        );
        let present_after = self.watchlist_ctl.contains(&media.id);
        self.set_status(watchlist_toggle_message(&media.title, present_after), cx);
        cx.notify();
    }

    pub(crate) fn rate_media(
        &mut self,
        media: &MediaRef,
        value: RatingValue,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() {
            self.set_status("Unlock the profile PIN first", cx);
            cx.notify();
            return;
        }
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error, cx);
            cx.notify();
            return;
        }
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let current = ratings_service::rating_for(&self.collections_ctl.ratings, media);
        let outcome = rating_outcome(current, value);
        if let Err(error) =
            self.collections_ctl
                .apply_rating_change(media, outcome, self.profiles_ctl.visibility)
        {
            self.set_status_error(format!("Couldn’t update your rating: {error}"), cx);
            cx.notify();
            return;
        }
        let change = if outcome.clears() {
            RatingChange::Clear {
                media: media.clone(),
            }
        } else {
            RatingChange::Set {
                media: media.clone(),
                value,
            }
        };
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::Ratings(vec![change]),
            PersistErrorReport::Rating,
        );
        self.set_status(outcome.message(&media.title), cx);
        cx.notify();
    }

    fn save_player_settings_quiet(&self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::Settings(Box::new(self.settings_ctl.settings.clone())),
            PersistErrorReport::Silent,
        );
    }

    pub(crate) fn persist_player_volume_muted(&mut self, cx: &mut Context<Self>) {
        if self.player_ctl.player_media.is_none() || self.profiles_ctl.writes_blocked() {
            return;
        }
        let (volume, muted) = (self.player_ctl.ui.volume, self.player_ctl.ui.muted);
        self.settings_ctl.apply_volume_muted(volume, muted);
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_playback_speed(&mut self, speed: f32, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.settings_ctl.apply_playback_speed(speed);
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_sleep_timer_action(
        &mut self,
        action: SleepTimerAction,
        cx: &mut Context<Self>,
    ) {
        self.settings_ctl.settings.sleep_timer_action = action;
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_bookmarks(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_audio_track(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.settings_ctl.apply_audio_track_pref(index);
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_player_audio_preferences(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let audio = self.player_ctl.ui.effective_audio_preferences().sanitized();
        self.player_ctl.ui.preferences.audio = audio.clone();
        self.settings_ctl.settings.player_preferences.audio = audio;
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_player_audio_effects(&mut self, cx: &mut Context<Self>) {
        let effects = self.player_ctl.ui.effective_audio_effects().sanitized();
        self.player_ctl.ui.preferences.audio_effects = effects.clone();
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.settings_ctl.apply_audio_effects_pref(effects);
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_catalog_filters(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.settings_ctl
            .apply_catalog_filters(&self.explore_ctl.catalog_filters);
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_filter_preset(
        &mut self,
        name: &str,
        filters: CatalogFilters,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        if self.settings_ctl.apply_filter_preset(name, filters) {
            self.save_player_settings_quiet(cx);
        }
    }

    pub(crate) fn remove_filter_preset_by_name(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        if remove_filter_preset(&mut self.settings_ctl.settings.filter_presets, name) {
            self.save_player_settings_quiet(cx);
        }
    }

    pub(crate) fn persist_settings_quiet(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let settings = self.settings_ctl.settings.clone().normalized();
        self.settings_ctl.settings = settings.clone();
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::Settings(Box::new(settings)),
            PersistErrorReport::SettingsForm,
        );
    }

    pub(crate) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error, cx);
            cx.notify();
            return;
        }
        if self.profiles_ctl.pin_locked() {
            self.set_status("Unlock the profile PIN first", cx);
            cx.notify();
            return;
        }
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let read = |input: &Entity<InputState>, cx: &mut Context<Self>| {
            input.read(cx).value().trim().to_string()
        };
        let player = read(&self.settings_ctl.settings_player.clone(), cx);
        let subtitle = read(&self.settings_ctl.settings_subtitle.clone(), cx);
        let library_raw = read(&self.settings_ctl.settings_library.clone(), cx);
        let ytdlp = read(&self.settings_ctl.settings_ytdlp.clone(), cx);
        let tmdb = read(&self.settings_ctl.settings_tmdb.clone(), cx);
        let opensubtitles = read(&self.settings_ctl.settings_opensubtitles.clone(), cx);
        let vpn = read(&self.settings_ctl.settings_vpn.clone(), cx);
        let artwork_cap_raw = read(&self.settings_ctl.settings_artwork_cap.clone(), cx);
        let screenshots_folder = read(&self.settings_ctl.settings_capture_screenshots.clone(), cx);
        let recordings_folder = read(&self.settings_ctl.settings_capture_recordings.clone(), cx);
        let (settings, cap_invalid) = self.settings_ctl.collect_form(&SettingsFormFields {
            player: &player,
            subtitle: &subtitle,
            library_raw: &library_raw,
            ytdlp: &ytdlp,
            tmdb: &tmdb,
            opensubtitles: &opensubtitles,
            vpn: &vpn,
            artwork_cap_raw: &artwork_cap_raw,
            screenshots_folder: &screenshots_folder,
            recordings_folder: &recordings_folder,
        });
        self.settings_ctl.settings = settings.clone();
        self.settings_ctl.cancel_shortcut_capture();
        self.apply_accessibility_settings(cx);
        self.apply_transfer_limits();
        if self.downloads_ctl.applied_seeding_policy != settings.seeding_policy {
            self.apply_seeding_policy(cx);
        }
        self.player_ctl.ui.preferences.capture = settings.player_preferences.capture.clone();
        self.set_status(
            if cap_invalid {
                "Settings saved (artwork cap kept: not a number)"
            } else {
                "Settings saved"
            },
            cx,
        );
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::Settings(Box::new(settings)),
            PersistErrorReport::SettingsForm,
        );
        self.library_ctl.library_state = LoadState::Loading;
        self.load_library(cx);
        cx.notify();
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests;
