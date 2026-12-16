//! User-action persistence helpers extracted from `app.rs` (issue #112):
//! every handler updates controller state optimistically on the GPUI
//! thread and schedules an off-thread, coalesced write for the active
//! profile. Inherent impl placement in a sibling module changes no
//! behavior; the guard rules stay on the UI thread before any write is
//! scheduled.

use gpui_kit::component::input::InputState;
use gpui_kit::{AppContext as _, Context, Entity, Subscription};

use super::app::VistoraView;
use super::components::states::LoadState;
use super::persistence::{
    FlushMode, PersistErrorReport, PersistPayload, PersistQueue, register_quit_flush,
};
use super::services::catalog_service::{CatalogFilters, remove_filter_preset};
use super::services::profile_service;
use super::services::ratings_service::{self, RatingChange, RatingValue};
use super::services::watchlist_service::{WatchlistChange, WatchlistItem};
use super::services::{MediaRef, ProfileContext, visibility_service};
use super::state::collections_state::rating_outcome;
use super::state::settings_form_state::SettingsFormFields;
use super::state::watchlist_state::watchlist_toggle_message;

impl VistoraView {
    /// Construct the shell's persistence queue and its app-quit flush
    /// subscription (issue #112): pending profile state drains
    /// off-thread before shutdown.
    pub(crate) fn new_persistence(cx: &mut Context<Self>) -> (PersistQueue, Subscription) {
        let queue = PersistQueue::new();
        let quit_subscription = register_quit_flush(queue.clone(), cx);
        (queue, quit_subscription)
    }

    /// Queue a coalesced off-thread write for `ctx`'s profile. Guarded
    /// on the UI thread: blocked/locked profiles schedule nothing.
    fn schedule_state_write(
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
        let queue = self.persistence.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move { queue.run_worker(&key) })
                .await;
            if let Some((report, message)) = outcome.last_report {
                let _ = this.update(cx, |view, cx| {
                    view.report_persistence_error(report, &message);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Record one history playback through the coalescing writer
    /// (issues #112/#113): plays batched per profile apply in schedule
    /// order with one atomic load/save, then the UI snapshot reloads.
    /// Blocked profiles drop pending writes.
    pub(crate) fn record_history_play(
        &mut self,
        entry: crate::history::HistoryEntry,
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
        let queue = self.persistence.clone();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move { queue.run_worker(&key) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if let Some((report, message)) = outcome.last_report {
                    view.report_persistence_error(report, &message);
                }
                view.history_ctl.history_state = LoadState::Loading;
                view.load_history(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Surface a failed background write on the status strip (silent
    /// failures are already logged by the queue).
    fn report_persistence_error(&mut self, report: PersistErrorReport, message: &str) {
        match report {
            PersistErrorReport::Silent => {}
            PersistErrorReport::Watchlist => {
                self.set_status_error(format!("Couldn’t update watchlist: {message}"));
            }
            PersistErrorReport::Rating => {
                self.set_status_error(format!("Couldn’t update your rating: {message}"));
            }
            PersistErrorReport::SettingsForm => {
                self.set_status_error(format!("Couldn’t save settings: {message}"));
            }
        }
    }

    /// Flush pending writes for the active profile and switch to
    /// `slug`, then restart (issue #112): the old profile's latest state
    /// is persisted off-thread before the process restarts; blocked
    /// profiles drop pending writes instead.
    pub(crate) fn switch_profile_flushing_pending(&mut self, slug: &str, cx: &mut Context<Self>) {
        let root = self.profiles_ctl.state_root.clone();
        let slug = slug.to_string();
        let queue = self.persistence.clone();
        let mode = if self.profiles_ctl.writes_blocked() {
            FlushMode::Drop
        } else {
            FlushMode::Write
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let _ = queue.flush_pending(mode);
                    profile_service::set_default(root.as_deref(), &slug)
                })
                .await;
            let _ = this.update(cx, |view, cx| match result {
                Ok(()) => cx.restart(),
                Err(error) => {
                    view.profiles_ctl.profile_message = Some(error.to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Persist the hashing opt-in immediately and quietly
    /// (issue #62), like the filter-set persistence: behind the PIN
    /// gate / boot block this writes nothing at all.
    pub(crate) fn persist_hash_duplicates_setting(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.save_player_settings_quiet(cx);
    }

    /// Record a submitted query in the recents list and persist it.
    /// Only explicit submits (Enter, the search button paths, a
    /// recent-click) record — debounced auto-searches as the user
    /// types pass `explicit = false` and never touch recents
    /// (issue #64). Save failures are non-fatal (the in-memory list
    /// still updates): a search must never fail because its history
    /// could not be written.
    pub(crate) fn record_recent_search(
        &mut self,
        query: &str,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.writes_blocked() {
            return; // issue #51/#58: blocked/locked boot persists no recents
        }
        if !self.search_ctl.record_explicit(query, explicit) {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::SearchRecents(self.search_ctl.recent.clone()),
            PersistErrorReport::Silent,
        );
    }

    /// Clear every recorded recent search and persist the empty list
    /// (issue #64, the Search page's clear-recents button). Same
    /// blocked/locked-boot guard as recording: nothing persists while
    /// the profile is booting blocked or PIN-locked.
    pub(crate) fn clear_recent_searches(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return; // issue #51/#58: blocked/locked boot persists no recents
        }
        if !self.search_ctl.clear_recents() {
            return;
        }
        if let Some(ctx) = self.profile_ctx().cloned() {
            self.schedule_state_write(
                cx,
                &ctx,
                PersistPayload::SearchRecents(self.search_ctl.recent.clone()),
                PersistErrorReport::Silent,
            );
        }
        cx.notify();
    }

    /// Record a run command id in the bounded recents (best-effort save,
    /// mirroring `record_recent_search`).
    pub(crate) fn record_recent_command(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return; // issue #51/#58: blocked/locked boot persists no recents
        }
        if !self.palette_ctl.record_recent(id) {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::CommandRecents(self.palette_ctl.recent_commands.clone()),
            PersistErrorReport::Silent,
        );
    }

    /// Toggle `media` on the watchlist (issue #112): the controller
    /// state updates immediately and the full ordered mutation batch is
    /// persisted off-thread; hidden rows on disk stay untouched.
    pub(crate) fn toggle_watchlist(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            cx.notify();
            return; // issue #58: locked profiles persist nothing
        }
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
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
            if visibility_service::watchlist_item_is_visible(&item, self.profiles_ctl.visibility) {
                self.watchlist_ctl.insert_item(item.clone());
            }
            WatchlistChange::Add(item)
        };
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::Watchlist(vec![change]),
            PersistErrorReport::Watchlist,
        );
        let present_after = self.watchlist_ctl.contains(&media.id);
        self.set_status(watchlist_toggle_message(&media.title, present_after));
        cx.notify();
    }

    /// Like/dislike `media` (issue #65): rating the active value
    /// again clears it; the other value replaces it. PIN- and
    /// boot-guards mirror `toggle_watchlist`: while locked or
    /// boot-blocked, nothing loads or persists.
    pub(crate) fn rate_media(
        &mut self,
        media: &MediaRef,
        value: RatingValue,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() {
            self.set_status("Unlock the profile PIN first");
            cx.notify();
            return; // issue #58: locked profiles persist nothing
        }
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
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
            self.set_status_error(format!("Couldn’t update your rating: {error}"));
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
        self.set_status(outcome.message(&media.title));
        cx.notify();
    }

    /// Save the in-memory settings, logging (never surfacing) a
    /// failure: playback-pref persistence must not interrupt play.
    /// The actual write runs off-thread, coalesced by profile+file.
    fn save_player_settings_quiet(&self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return; // issue #51/#58: blocked/locked boot writes no settings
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

    /// Persist the current session's volume/muted (issue #36).
    ///
    /// Persistence points, documented choice: volume/muted are saved
    /// when a session ends — `close_player`, and the superseding
    /// `open_embedded_player_url` reseeding (autoplay-next/Next/Prev
    /// start the next episode without an intervening close) — because
    /// volume also changes page-side (bridge `m` key, snapshot
    /// reconciled) and only the final UI state is authoritative.
    /// Speed instead saves on every CycleSpeed press (the button is
    /// its only changer), in [`Self::persist_playback_speed`]. No-op
    /// without a live session (`player_media`), so a stray close can
    /// never overwrite stored prefs with idle defaults.
    pub(crate) fn persist_player_volume_muted(&mut self, cx: &mut Context<Self>) {
        if self.player_ctl.player_media.is_none() {
            return;
        }
        let (volume, muted) = (self.player_ctl.ui.volume, self.player_ctl.ui.muted);
        self.settings_ctl.apply_volume_muted(volume, muted);
        self.save_player_settings_quiet(cx);
    }

    /// Persist a newly cycled playback speed (issue #36): immediate,
    /// on the CycleSpeed press (see [`Self::persist_player_volume_muted`]
    /// for why speed differs from volume/muted).
    pub(crate) fn persist_playback_speed(&mut self, speed: f32, cx: &mut Context<Self>) {
        self.settings_ctl.apply_playback_speed(speed);
        self.save_player_settings_quiet(cx);
    }

    /// Persist a newly chosen subtitle size/delay or audio track
    /// (issue #55): immediate, on the explicit player change only
    /// (mirroring [`Self::persist_playback_speed`]), never
    /// speculatively on session open. The per-title subtitle-pref
    /// intent flag is set by the command handlers, unchanged.
    pub(crate) fn persist_subtitle_size(&mut self, size: u32, cx: &mut Context<Self>) {
        self.settings_ctl.apply_subtitle_size_pref(size);
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_subtitle_delay(&mut self, delay: f64, cx: &mut Context<Self>) {
        self.settings_ctl.apply_subtitle_delay_pref(delay);
        self.save_player_settings_quiet(cx);
    }

    pub(crate) fn persist_audio_track(&mut self, index: usize, cx: &mut Context<Self>) {
        self.settings_ctl.apply_audio_track_pref(index);
        self.save_player_settings_quiet(cx);
    }

    /// Persist the active Explore/Library filter set (issue #61) into
    /// settings and save quietly. Called from the filter-bar handler
    /// only — never per search-within keystroke (the query rides
    /// along on the next bar change). While PIN-locked or
    /// boot-blocked this writes nothing at all (issue #58/#51):
    /// no filter state persists behind the gate.
    pub(crate) fn persist_catalog_filters(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        self.settings_ctl
            .apply_catalog_filters(&self.explore_ctl.catalog_filters);
        self.save_player_settings_quiet(cx);
    }

    /// Save `filters` as a named preset in settings (issue #61),
    /// guarded exactly like [`persist_catalog_filters`](Self::persist_catalog_filters).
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

    /// Delete a named preset from settings (issue #61), guarded
    /// exactly like [`persist_catalog_filters`](Self::persist_catalog_filters).
    pub(crate) fn remove_filter_preset_by_name(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        if remove_filter_preset(&mut self.settings_ctl.settings.filter_presets, name) {
            self.save_player_settings_quiet(cx);
        }
    }

    /// Persist the settings form values (quality keeps its cycled value).
    /// The in-memory settings update before the write is scheduled;
    /// the coalesced background save reports failure back to the status
    /// strip without a fatal UI error.
    pub(crate) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(error) = self.profiles_ctl.profile_boot_error.clone() {
            self.set_status_error(error);
            cx.notify();
            return;
        }
        if self.profiles_ctl.pin_locked() {
            self.set_status("Unlock the profile PIN first");
            cx.notify();
            return; // issue #58: a locked profile writes nothing
        }
        // `ctx` is `None` only while boot-blocked, already returned
        // on above; this is defensive.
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
        let vpn = read(&self.settings_ctl.settings_vpn.clone(), cx);
        let artwork_cap_raw = read(&self.settings_ctl.settings_artwork_cap.clone(), cx);
        let (settings, cap_invalid) = self.settings_ctl.collect_form(&SettingsFormFields {
            player: &player,
            subtitle: &subtitle,
            library_raw: &library_raw,
            ytdlp: &ytdlp,
            tmdb: &tmdb,
            vpn: &vpn,
            artwork_cap_raw: &artwork_cap_raw,
        });
        self.settings_ctl.settings = settings.clone();
        self.set_status(if cap_invalid {
            "Settings saved (artwork cap kept: not a number)"
        } else {
            "Settings saved"
        });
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
