use super::super::player_backend::default_player_backend;
use super::super::player_snapshot::{
    COMMAND_DEBOUNCE, IPC_DEDUP_WINDOW, IPC_KIND_BACK, IPC_KIND_FULLSCREEN, IPC_KIND_NEXT_EPISODE,
    IPC_KIND_PREV_EPISODE, IPC_KIND_SPEED_CYCLE,
};
use super::super::services::remux_service;
use super::super::state::player_ui_state::PlayerCommand;
use super::*;

#[cfg(test)]
pub(crate) fn player_shell_state_fixture() -> PlayerShellState {
    PlayerShellState {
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
        backend: default_player_backend(),
        player_poll_task: None,
        player_polling: false,
        player_ipc_task: None,
        embedded_session_generation: 0,
        last_esc_seq: 0,
        last_fs_seq: 0,
        last_spd_seq: 0,
        last_nxt_seq: 0,
        last_prv_seq: 0,
        last_ipc_at: None,
        last_back_at: None,
        last_fullscreen_at: None,
        last_cycle_speed_at: None,
        last_episode_nav_at: None,
        player_fullscreen: false,
        fullscreen_set_at: None,
        chrome_phase: ChromePhase::Visible,
        osd: PlayerOsdState::default(),
        seek_run: SeekRun::default(),
        seek_hover: None,
        last_seek_preview: None,
        speed_hold: SpeedHold::default(),
        last_pointer_activity: Instant::now(),
        last_page_key: String::new(),
        last_mouse_pos: None,
        served_player: None,
        served_live_stats: None,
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
        ui: PlayerUiState::default(),
    }
}

mod embedded;
mod lifecycle;
mod session;
