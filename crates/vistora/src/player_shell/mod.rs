mod autoplay;
mod chrome;
mod fallback;
mod fullscreen;
mod prefs;
mod seek_run;
mod snapshot;
mod speed_hold;
mod state;

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::app::UpNextPending;
use super::navigation::Page;
use super::player_backend::{PlayerBackend, SeekPreview};
use super::services::MediaRef;
use super::services::history_service;
use super::services::playback_service;
use super::services::player_preview::TimelinePreviewState;
use super::services::range_proxy::RangeProxySession;
use super::state::player_ui_state::{PlayerUiState, WheelAccumulator};

pub(crate) use autoplay::{
    AutoplayAttempt, UpNextArm, autoplay_episode_coords, autoplay_generation_consumed,
    loaded_series_for, should_autoplay_next_episode,
};
pub(crate) use chrome::ChromePhase;
pub(crate) use prefs::AudioSeed;
pub(crate) use seek_run::SeekRun;
pub(crate) use snapshot::SnapshotTracker;
pub(crate) use speed_hold::{
    HOLD_DELAY, HOLD_SPEED, HoldClick, HoldInput, HoldRelease, SPEED_HOLD_EPSILON, SpeedHold,
};

pub(crate) fn watched_secs_since(started_at: Option<Instant>, now: Instant) -> u64 {
    started_at
        .and_then(|started| now.checked_duration_since(started))
        .map_or(0, |elapsed| elapsed.as_secs())
}

pub(crate) fn known_duration_secs(duration_secs: f64) -> Option<u64> {
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    let secs = Duration::try_from_secs_f64(duration_secs).ok()?.as_secs();
    (secs > 0).then_some(secs)
}

#[derive(Clone, Debug)]
pub(crate) struct SeekPreviewImage {
    pub(crate) generation: u64,
    pub(crate) image: std::sync::Arc<gpui_kit::RenderImage>,
}

#[derive(Default)]
pub(crate) struct PlayerShellInputs {
    pub(crate) subtitle_search_title: Option<Entity<InputState>>,
    pub(crate) subtitle_search_language: Option<Entity<InputState>>,
    pub(crate) video_filter: Option<Entity<InputState>>,
    pub(crate) audio_filter: Option<Entity<InputState>>,
    pub(crate) audio_preset_name: Option<Entity<InputState>>,
    pub(crate) goto_time: Option<Entity<InputState>>,
}

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent playback-session flags, not interrelated states"
)]
pub(crate) struct PlayerShellState {
    pub(crate) player_completed: bool,
    pub(crate) player_session_started_at: Option<Instant>,
    pub(crate) autoplay_consumed_generation: Option<u64>,
    pub(crate) up_next_pending: Option<UpNextPending>,
    pub(crate) player_rate: f32,
    pub(crate) player_prefs_apply_stage: u8,
    pub(crate) player_audio_track_seed_pending: bool,
    pub(crate) player_return_page: Option<Page>,
    pub(crate) external_launch_in_progress: bool,
    pub(crate) pending_fallback_position: Option<f64>,
    pub(crate) pending_resume_secs: Option<f64>,
    pub(crate) player_media: Option<MediaRef>,
    pub(crate) backend: Box<dyn PlayerBackend>,
    pub(crate) player_poll_task: Option<gpui_kit::Task<()>>,
    pub(crate) player_polling: bool,
    pub(crate) player_ipc_task: Option<gpui_kit::Task<()>>,
    pub(crate) embedded_session_generation: u64,
    pub(crate) last_esc_seq: u64,
    pub(crate) last_fs_seq: u64,
    pub(crate) last_spd_seq: u64,
    pub(crate) last_nxt_seq: u64,
    pub(crate) last_prv_seq: u64,
    pub(crate) last_menu_event_id: u64,
    pub(crate) last_ipc_at: Option<(u8, Instant)>,
    pub(crate) last_back_at: Option<Instant>,
    pub(crate) last_fullscreen_at: Option<Instant>,
    pub(crate) last_cycle_speed_at: Option<Instant>,
    pub(crate) last_episode_nav_at: Option<Instant>,
    pub(crate) player_fullscreen: bool,
    pub(crate) fullscreen_set_at: Option<Instant>,
    pub(crate) chrome_phase: ChromePhase,
    pub(crate) seek_run: SeekRun,
    pub(crate) seek_hover: Option<f32>,
    pub(crate) last_seek_preview: Option<SeekPreview>,
    pub(crate) preview: TimelinePreviewState,
    pub(crate) preview_source: Option<String>,
    pub(crate) preview_image: Option<SeekPreviewImage>,
    pub(crate) preview_debounce_task: Option<gpui_kit::Task<()>>,
    pub(crate) preview_scale_factor: f32,
    #[cfg(feature = "native-player")]
    pub(crate) preview_results_task: Option<gpui_kit::Task<()>>,
    #[cfg(feature = "native-player")]
    pub(crate) preview_worker: Option<super::player_backend::PreviewWorker>,
    pub(crate) speed_hold: SpeedHold,
    pub(crate) player_wheel: WheelAccumulator,
    pub(crate) sleep_timer_active: Option<super::services::playback::sleep_timer::ActiveSleepTimer>,
    pub(crate) sleep_timer_task: Option<gpui_kit::Task<()>>,
    pub(crate) sleep_timer_generation: u64,
    pub(crate) sleep_timer_continue_for_autoplay: bool,
    pub(crate) player_feedback_generation: u64,
    pub(crate) player_feedback_task: Option<gpui_kit::Task<()>>,
    pub(crate) last_pointer_activity: Instant,
    pub(crate) last_page_key: String,
    pub(crate) last_mouse_pos: Option<gpui_kit::Point<gpui_kit::Pixels>>,
    pub(crate) served_player: Option<playback_service::ServeCloseHandle>,
    pub(crate) served_live_stats: Option<playback_service::LiveStatsCell>,
    pub(crate) served_vpn_protection: Option<super::services::settings_service::VpnProtection>,
    pub(crate) pending_serve_policy: Option<super::services::settings_service::VpnPolicy>,
    pub(crate) source_proxy: Option<RangeProxySession>,
    pub(crate) serve_cancel: Option<playback_service::ServeCancel>,
    pub(crate) serve_pending_task: Option<gpui_kit::Task<()>>,
    pub(crate) remuxed_player_path: Option<std::path::PathBuf>,
    pub(crate) remux_cancel: Option<super::services::remux_service::RemuxCancel>,
    pub(crate) progressive_monitor_task: Option<gpui_kit::Task<()>>,
    pub(crate) tracked_player_html_path: Option<std::path::PathBuf>,
    pub(crate) tracked_player_subtitle_path: Option<std::path::PathBuf>,
    pub(crate) player_subtitle_lang: Option<String>,
    pub(crate) player_subtitle_explicit: bool,
    pub(crate) serve_generation: u64,
    pub(crate) subtitle_search_title_input: Option<Entity<InputState>>,
    pub(crate) subtitle_search_language_input: Option<Entity<InputState>>,
    pub(crate) video_filter_input: Option<Entity<InputState>>,
    pub(crate) audio_filter_input: Option<Entity<InputState>>,
    pub(crate) audio_preset_name_input: Option<Entity<InputState>>,
    pub(crate) goto_time_input: Option<Entity<InputState>>,
    pub(crate) subtitle_search_cancel: Option<Arc<AtomicBool>>,
    pub(crate) subtitle_search_task: Option<gpui_kit::Task<()>>,
    pub(crate) subtitle_search_generation: u64,
    pub(crate) subtitle_search_base_url_override: Option<String>,
    pub(crate) ui: PlayerUiState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionFacts {
    pub(crate) title: String,
    pub(crate) episode_label: Option<String>,
    pub(crate) tmdb_id: Option<String>,
    pub(crate) genres: Vec<String>,
    pub(crate) subtitle_pref: Option<history_service::SubtitlePref>,
    pub(crate) position: u64,
    pub(crate) facts: history_service::PlayFacts,
    pub(crate) torrent_resume: Option<history_service::TorrentResumeKey>,
}

pub(crate) const fn serve_generation_is_current(captured: u64, current: u64) -> bool {
    captured == current
}

#[must_use]
pub(crate) const fn should_js_retry_live_webview(
    player_webview_open: bool,
    session_started: bool,
) -> bool {
    player_webview_open && session_started
}

#[cfg(test)]
pub(crate) use tests::player_shell_state_fixture;

#[cfg(test)]
mod tests;
