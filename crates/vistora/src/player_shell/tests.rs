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
        preview: crate::services::player_preview::TimelinePreviewState::new(),
        preview_source: None,
        preview_image: None,
        preview_debounce_task: None,
        preview_scale_factor: 1.0,
        #[cfg(feature = "native-player")]
        preview_results_task: None,
        #[cfg(feature = "native-player")]
        preview_worker: None,
        speed_hold: SpeedHold::default(),
        player_wheel: crate::state::player_ui_state::WheelAccumulator::default(),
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
        subtitle_search_title_input: None,
        subtitle_search_language_input: None,
        video_filter_input: None,
        audio_filter_input: None,
        audio_preset_name_input: None,
        goto_time_input: None,
        subtitle_search_cancel: None,
        subtitle_search_task: None,
        subtitle_search_generation: 0,
        subtitle_search_base_url_override: None,
        ui: PlayerUiState::default(),
    }
}

mod embedded;
mod lifecycle;
mod session;

#[cfg(feature = "native-player")]
#[test]
fn terminating_embedded_session_disposes_preview_worker_and_state() {
    use std::time::Instant;

    use crate::player_backend::PreviewWorker;
    use crate::services::player_preview::{PreviewEligibility, PreviewHoverTarget};

    let dir = tempfile::tempdir().expect("tempdir");
    let clip = dir.path().join("preview.mkv");
    std::fs::write(&clip, b"fixture").expect("write fixture");
    let clip_path = clip.to_string_lossy().into_owned();
    let mut state = player_shell_state_fixture();
    state.preview_source = Some(clip_path.clone());
    let (worker, _receiver) = PreviewWorker::spawn(clip_path).expect("spawn preview worker");
    assert!(worker.is_running(), "preview worker starts running");
    state.preview_worker = Some(worker);
    let transition = state.preview.hover(
        PreviewHoverTarget {
            fraction: 0.5,
            time_secs: 30.0,
            chapter: None,
        },
        PreviewEligibility::Frame,
        Instant::now(),
    );
    assert!(transition.schedule_debounce.is_some());

    state.terminate_embedded_session();
    assert!(
        state.preview_worker.is_none(),
        "terminating the embedded session joins and drops the preview worker"
    );
    assert!(state.preview_source.is_none());
    assert!(state.preview_image.is_none());
    assert_eq!(
        state.preview.status(),
        crate::services::player_preview::PreviewStatus::Idle
    );
    assert!(state.preview.card().is_none());
}

#[test]
fn subtitle_search_cancel_token_is_flipped_and_stale_generation_rejected() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let mut state = player_shell_state_fixture();
    let generation = state.subtitle_search_generation;
    let cancel = Arc::new(AtomicBool::new(false));
    state.subtitle_search_cancel = Some(Arc::clone(&cancel));
    state.cancel_subtitle_search();
    assert!(cancel.load(Ordering::Relaxed), "cancel flag is signalled");
    assert!(state.subtitle_search_cancel.is_none());
    assert!(!state.subtitle_search_is_current(generation));
    assert!(state.subtitle_search_is_current(state.subtitle_search_generation));
}

#[test]
fn reset_subtitle_search_clears_open_ui_and_note() {
    use super::super::state::player_ui_state::PlayerUiState;

    let mut state = player_shell_state_fixture();
    state.ui = PlayerUiState {
        subtitle_search_available: true,
        subtitle_search_note: Some("Loaded".to_string()),
        ..PlayerUiState::default()
    };
    state
        .ui
        .toggle_menu(crate::state::player_ui_state::PlayerMenu::Tracks);
    state.ui.open_subtitle_search(Some("en"), true);
    state
        .ui
        .begin_subtitle_search("Film".to_string(), "en".to_string());
    assert!(state.ui.subtitle_search.open);
    state.reset_subtitle_search();
    assert!(!state.ui.subtitle_search.open);
    assert_eq!(state.ui.subtitle_search.query, "");
    assert_eq!(state.ui.subtitle_search_note, None);
    assert_eq!(
        state.ui.subtitle_search.phase,
        crate::state::player_ui_state::SubtitleSearchPhase::Idle
    );
}
