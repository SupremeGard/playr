use std::time::{Duration, Instant};

use super::super::app::{close_player_should_record_history, should_record_outgoing_facts};
use super::super::navigation::Page;
use super::super::player_backend::PlayerBackend;
use super::super::player_snapshot::{
    IPC_KIND_BACK, IPC_KIND_FULLSCREEN, IPC_KIND_NEXT_EPISODE, IPC_KIND_PREV_EPISODE,
    IPC_KIND_SPEED_CYCLE, debounce_allows, ipc_recent,
};
use super::super::services::MediaRef;
use super::super::services::history_service;
use super::super::services::playback_service;
use super::super::services::player_html;
use super::super::services::player_preview::TimelinePreviewState;
use super::super::services::player_subtitle;
use super::super::services::remux_service;
use super::super::services::subtitle_service;
use super::super::state::player_ui_state::{PlayerCommand, PlayerUiState, WheelAccumulator};
use super::{
    ChromePhase, PlayerShellInputs, PlayerShellState, SeekRun, SessionFacts, SpeedHold,
    known_duration_secs, watched_secs_since,
};

impl PlayerShellState {
    pub(crate) fn idle(backend: Box<dyn PlayerBackend>, inputs: PlayerShellInputs) -> Self {
        Self {
            player_completed: false,
            player_session_started_at: None,
            autoplay_consumed_generation: None,
            up_next_pending: None,
            player_rate: 1.0,
            player_prefs_apply_stage: 0,
            player_audio_track_seed_pending: false,
            player_return_page: None,
            external_launch_in_progress: false,
            pending_fallback_position: None,
            pending_resume_secs: None,
            player_media: None,
            backend,
            player_poll_task: None,
            player_polling: false,
            player_ipc_task: None,
            embedded_session_generation: 0,
            last_esc_seq: 0,
            last_fs_seq: 0,
            last_spd_seq: 0,
            last_nxt_seq: 0,
            last_prv_seq: 0,
            last_menu_event_id: 0,
            last_ipc_at: None,
            last_back_at: None,
            last_fullscreen_at: None,
            last_cycle_speed_at: None,
            last_episode_nav_at: None,
            player_fullscreen: false,
            fullscreen_set_at: None,
            chrome_phase: ChromePhase::Visible,
            seek_run: SeekRun::default(),
            seek_hover: None,
            last_seek_preview: None,
            preview: TimelinePreviewState::new(),
            preview_source: None,
            preview_image: None,
            preview_debounce_task: None,
            preview_scale_factor: 1.0,
            #[cfg(feature = "native-player")]
            preview_results_task: None,
            #[cfg(feature = "native-player")]
            preview_worker: None,
            speed_hold: SpeedHold::default(),
            player_wheel: WheelAccumulator::default(),
            sleep_timer_active: None,
            sleep_timer_task: None,
            sleep_timer_generation: 0,
            sleep_timer_continue_for_autoplay: false,
            player_feedback_generation: 0,
            player_feedback_task: None,
            last_pointer_activity: Instant::now(),
            last_page_key: String::new(),
            last_mouse_pos: None,
            served_player: None,
            served_live_stats: None,
            served_vpn_protection: None,
            pending_serve_policy: None,
            source_proxy: None,
            serve_cancel: None,
            serve_pending_task: None,
            remuxed_player_path: None,
            remux_cancel: None,
            progressive_monitor_task: None,
            tracked_player_html_path: None,
            tracked_player_subtitle_path: None,
            player_subtitle_lang: None,
            player_subtitle_explicit: false,
            serve_generation: 0,
            subtitle_search_title_input: inputs.subtitle_search_title,
            subtitle_search_language_input: inputs.subtitle_search_language,
            video_filter_input: inputs.video_filter,
            audio_filter_input: inputs.audio_filter,
            audio_preset_name_input: inputs.audio_preset_name,
            goto_time_input: inputs.goto_time,
            subtitle_search_cancel: None,
            subtitle_search_task: None,
            subtitle_search_generation: 0,
            subtitle_search_base_url_override: None,
            ui: PlayerUiState::default(),
        }
    }

    pub(crate) fn cancel_pending_serve(&mut self) {
        if let Some(cancel) = self.serve_cancel.take() {
            cancel.cancel();
        }
        self.pending_serve_policy = None;
        self.serve_pending_task = None;
    }

    pub(crate) fn finish_pending_serve(&mut self) {
        self.serve_cancel = None;
        self.pending_serve_policy = None;
        if let Some(task) = self.serve_pending_task.take() {
            task.detach();
        }
    }

    pub(crate) fn terminate_embedded_session(&mut self) {
        self.backend.detach_surface();
        self.player_poll_task = None;
        self.player_polling = false;
        self.player_ipc_task = None;
        self.embedded_session_generation = self.embedded_session_generation.saturating_add(1);
        self.dispose_seek_preview();
        self.cancel_subtitle_search();
        self.ui.close_goto_time();
        self.clear_player_feedback();
    }

    pub(crate) fn dispose_seek_preview(&mut self) {
        self.preview.cancel();
        self.preview_debounce_task = None;
        self.preview_scale_factor = 1.0;
        #[cfg(feature = "native-player")]
        {
            self.preview_results_task = None;
            self.preview_worker = None;
        }
        self.preview_image = None;
        self.preview_source = None;
    }

    pub(crate) fn cancel_subtitle_search(&mut self) {
        if let Some(cancel) = self.subtitle_search_cancel.take() {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.subtitle_search_task = None;
        self.subtitle_search_generation = self.subtitle_search_generation.wrapping_add(1);
    }

    pub(crate) fn reset_subtitle_search(&mut self) {
        self.cancel_subtitle_search();
        self.ui.reset_subtitle_search();
    }

    #[must_use]
    pub(crate) const fn subtitle_search_is_current(&self, generation: u64) -> bool {
        generation == self.subtitle_search_generation
    }

    #[must_use]
    pub(crate) const fn embedded_session_is_current(&self, captured: u64) -> bool {
        captured == self.embedded_session_generation
    }

    pub(crate) fn reset_session(
        &mut self,
        rate: f32,
    ) -> Option<playback_service::ServeCloseHandle> {
        self.cancel_pending_serve();
        self.serve_generation = self.serve_generation.saturating_add(1);
        let served = self.served_player.take();
        self.served_live_stats = None;
        self.served_vpn_protection = None;
        self.source_proxy = None;
        self.terminate_embedded_session();
        self.progressive_monitor_task = None;
        self.player_subtitle_lang = None;
        self.player_subtitle_explicit = false;
        self.pending_resume_secs = None;
        self.player_media = None;
        self.player_completed = false;
        self.up_next_pending = None;
        self.player_session_started_at = None;
        self.player_prefs_apply_stage = 0;
        self.player_audio_track_seed_pending = false;
        self.player_rate = rate;
        self.seek_run.reset();
        self.seek_hover = None;
        self.last_seek_preview = None;
        self.speed_hold.clear();
        self.player_wheel.clear();
        self.clear_player_feedback();
        self.clear_sleep_timer();
        self.ui = PlayerUiState::default();
        served
    }

    pub(crate) fn clear_sleep_timer(&mut self) {
        self.sleep_timer_active = None;
        self.sleep_timer_task = None;
        self.sleep_timer_generation = self.sleep_timer_generation.wrapping_add(1);
        self.sleep_timer_continue_for_autoplay = false;
        self.ui.clear_sleep_timer();
    }

    pub(crate) fn clear_player_feedback(&mut self) {
        self.player_feedback_generation = self.player_feedback_generation.wrapping_add(1);
        self.player_feedback_task = None;
        self.ui.clear_feedback();
    }

    pub(crate) fn cleanup_tracked_remux(&mut self) {
        self.source_proxy = None;
        self.progressive_monitor_task = None;
        self.backend.cleanup_progressive();
        if let Some(cancel) = self.remux_cancel.take() {
            cancel.cancel();
        }
        if let Some(path) = self.remuxed_player_path.take() {
            remux_service::cleanup_remux_output(&path);
        }
    }

    pub(crate) fn take_tracked_player_html(&mut self) -> Option<std::path::PathBuf> {
        let path = self.tracked_player_html_path.take()?;
        player_html::is_managed_temp_path(&path).then_some(path)
    }

    pub(crate) fn take_tracked_player_subtitle(&mut self) -> Option<std::path::PathBuf> {
        let path = self.tracked_player_subtitle_path.take()?;
        player_subtitle::is_managed_temp_path(&path).then_some(path)
    }

    pub(crate) const fn debounce_slot(
        &mut self,
        command: &PlayerCommand,
    ) -> Option<&mut Option<Instant>> {
        match command {
            PlayerCommand::Back | PlayerCommand::Escape => Some(&mut self.last_back_at),
            PlayerCommand::Fullscreen => Some(&mut self.last_fullscreen_at),
            PlayerCommand::CycleSpeed => Some(&mut self.last_cycle_speed_at),
            PlayerCommand::NextEpisode | PlayerCommand::PrevEpisode => {
                Some(&mut self.last_episode_nav_at)
            }
            _ => None,
        }
    }

    pub(crate) fn admit_command(&mut self, command: &PlayerCommand, now: Instant) -> bool {
        let Some(slot) = self.debounce_slot(command) else {
            return true;
        };
        if !debounce_allows(*slot, now) {
            return false;
        }
        *slot = Some(now);
        true
    }

    pub(crate) const fn note_ipc_command(&mut self, command: &PlayerCommand, now: Instant) {
        let kind = match command {
            PlayerCommand::Escape => Some(IPC_KIND_BACK),
            PlayerCommand::Fullscreen => Some(IPC_KIND_FULLSCREEN),
            PlayerCommand::CycleSpeed => Some(IPC_KIND_SPEED_CYCLE),
            PlayerCommand::NextEpisode => Some(IPC_KIND_NEXT_EPISODE),
            PlayerCommand::PrevEpisode => Some(IPC_KIND_PREV_EPISODE),
            _ => None,
        };
        if let Some(kind) = kind {
            self.last_ipc_at = Some((kind, now));
        }
    }

    pub(crate) fn ipc_recent(&self, kind: u8, now: Instant) -> bool {
        ipc_recent(self.last_ipc_at, kind, now)
    }

    pub(crate) fn install_served_session(
        &mut self,
        close: playback_service::ServeCloseHandle,
        live_stats: Option<playback_service::LiveStatsCell>,
        vpn_protection: Option<super::super::services::settings_service::VpnProtection>,
    ) {
        self.served_player = Some(close);
        self.served_live_stats = live_stats;
        self.served_vpn_protection = vpn_protection;
    }

    pub(crate) fn take_served_session(&mut self) -> Option<playback_service::ServeCloseHandle> {
        let served = self.served_player.take();
        self.served_live_stats = None;
        self.served_vpn_protection = None;
        served
    }

    pub(crate) fn install_source_proxy(&mut self, proxy: super::RangeProxySession) {
        self.source_proxy = Some(proxy);
    }

    pub(crate) fn note_surface_built(&mut self) {
        self.player_poll_task = None;
        self.player_ipc_task = None;
        self.embedded_session_generation = self.embedded_session_generation.saturating_add(1);
        self.player_polling = false;
    }

    pub(crate) const fn begin_external_launch(&mut self) -> bool {
        if self.external_launch_in_progress {
            return false;
        }
        self.external_launch_in_progress = true;
        true
    }

    pub(crate) const fn finish_external_launch(&mut self) {
        self.external_launch_in_progress = false;
    }

    pub(crate) fn present_not_embeddable(&mut self, media: &MediaRef, rate: f32) {
        self.cancel_pending_serve();
        self.serve_generation = self.serve_generation.saturating_add(1);
        if let Some(handle) = self.take_served_session() {
            handle.close();
        }
        self.cleanup_tracked_remux();
        self.terminate_embedded_session();
        self.player_media = Some(media.clone());
        self.player_completed = false;
        self.up_next_pending = None;
        self.player_session_started_at = None;
        self.player_rate = rate;
        self.player_subtitle_lang = None;
        self.player_subtitle_explicit = false;
        self.pending_resume_secs = None;
        self.player_audio_track_seed_pending = false;
        self.seek_run.reset();
        self.seek_hover = None;
        self.last_seek_preview = None;
        self.speed_hold.clear();
        self.player_wheel.clear();
        self.clear_player_feedback();
        self.clear_sleep_timer();
    }

    pub(crate) fn supersede_previous(
        &mut self,
    ) -> (Option<playback_service::ServeCloseHandle>, u64) {
        let served = self.take_served_session();
        self.source_proxy = None;
        self.progressive_monitor_task = None;
        self.terminate_embedded_session();
        self.cancel_pending_serve();
        self.serve_generation = self.serve_generation.saturating_add(1);
        self.last_seek_preview = None;
        self.speed_hold.clear();
        self.player_wheel.clear();
        (served, self.serve_generation)
    }

    pub(crate) fn finish_embedded_start(
        &mut self,
        audio_seed_pending: bool,
        subtitle_lang: Option<String>,
        rate: f32,
        pending_resume: Option<f64>,
    ) {
        self.player_audio_track_seed_pending = audio_seed_pending;
        self.player_subtitle_lang = subtitle_lang;
        self.player_subtitle_explicit = false;
        self.last_esc_seq = 0;
        self.last_fs_seq = 0;
        self.last_spd_seq = 0;
        self.last_nxt_seq = 0;
        self.last_prv_seq = 0;
        self.last_menu_event_id = 0;
        self.player_completed = false;
        self.up_next_pending = None;
        self.player_session_started_at = Some(Instant::now());
        self.player_rate = rate;
        self.last_ipc_at = None;
        self.last_back_at = None;
        self.last_fullscreen_at = None;
        self.last_cycle_speed_at = None;
        self.last_episode_nav_at = None;
        self.player_prefs_apply_stage = 1;
        self.pending_resume_secs = pending_resume;
    }

    pub(crate) fn session_facts(&self, now: Instant) -> Option<SessionFacts> {
        let media = self.player_media.as_ref()?;
        let subtitle_pref = subtitle_service::explicit_subtitle_pref(
            self.player_subtitle_explicit,
            self.ui.subtitles_enabled,
            self.player_subtitle_lang.as_deref(),
        );
        let position = Duration::try_from_secs_f64(
            self.ui
                .position_secs
                .clamp(0.0, Duration::MAX.as_secs_f64()),
        )
        .map_or(0, |duration| duration.as_secs());
        Some(SessionFacts {
            title: media.title.clone(),
            episode_label: media.episode_label.clone(),
            tmdb_id: media.external_ids.tmdb.clone(),
            genres: media.genres.clone(),
            subtitle_pref,
            position,
            facts: history_service::PlayFacts {
                duration_secs: known_duration_secs(self.ui.duration_secs),
                completed: self.player_completed.then_some(true),
                watched_secs: watched_secs_since(self.player_session_started_at, now),
            },
            torrent_resume: history_service::media_torrent_resume_key(media),
        })
    }

    pub(crate) fn is_recordable(&self, superseding: bool) -> bool {
        if superseding {
            should_record_outgoing_facts(
                self.player_session_started_at.is_some(),
                self.served_player.is_some(),
                self.backend.is_mounted(),
                self.ui.position_secs,
            )
        } else {
            close_player_should_record_history(
                self.served_player.is_some(),
                self.backend.is_mounted(),
                self.ui.position_secs,
            )
        }
    }

    pub(crate) const fn capture_return_page(&mut self, current: Page) {
        if !matches!(current, Page::Player) {
            self.player_return_page = Some(current);
        }
    }

    pub(crate) const fn take_return_page(&mut self) -> Option<Page> {
        self.player_return_page.take()
    }
}

impl Drop for PlayerShellState {
    fn drop(&mut self) {
        self.cancel_pending_serve();
        self.dispose_seek_preview();
    }
}
