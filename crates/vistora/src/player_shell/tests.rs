use super::super::player_backend::{SurfaceKind, default_player_backend};
use super::super::player_snapshot::{
    COMMAND_DEBOUNCE, IPC_DEDUP_WINDOW, IPC_KIND_BACK, IPC_KIND_FULLSCREEN, IPC_KIND_NEXT_EPISODE,
    IPC_KIND_PREV_EPISODE, IPC_KIND_SPEED_CYCLE,
};
use super::super::services::remux_service;
use super::super::state::player_ui_state::PlayerCommand;
use super::*;

#[cfg(test)]
pub(crate) fn player_shell_state_fixture() -> PlayerShellState {
    PlayerShellState::idle(default_player_backend(), PlayerShellInputs::default())
}

mod embedded;
mod lifecycle;
mod session;

#[test]
fn idle_player_state_has_clean_session_defaults() {
    let mut state = player_shell_state_fixture();

    assert_eq!(state.backend.surface_kind(), SurfaceKind::HtmlPage);
    assert!(!state.backend.is_mounted());
    assert!(!state.player_completed);
    assert!(state.player_session_started_at.is_none());
    assert!(state.autoplay_consumed_generation.is_none());
    assert!(state.up_next_pending.is_none());
    assert_eq!(state.player_rate, 1.0);
    assert_eq!(state.player_prefs_apply_stage, 0);
    assert!(!state.player_audio_track_seed_pending);
    assert!(state.player_return_page.is_none());
    assert!(!state.external_launch_in_progress);
    assert!(state.pending_fallback_position.is_none());
    assert!(state.pending_resume_secs.is_none());
    assert!(state.player_media.is_none());
    assert!(state.player_poll_task.is_none());
    assert!(!state.player_polling);
    assert!(state.player_ipc_task.is_none());
    assert_eq!(state.embedded_session_generation, 0);
    assert_eq!(
        (
            state.last_esc_seq,
            state.last_fs_seq,
            state.last_spd_seq,
            state.last_nxt_seq,
            state.last_prv_seq,
            state.last_menu_event_id,
        ),
        (0, 0, 0, 0, 0, 0)
    );
    assert!(state.last_ipc_at.is_none());
    assert!(state.last_back_at.is_none());
    assert!(state.last_fullscreen_at.is_none());
    assert!(state.last_cycle_speed_at.is_none());
    assert!(state.last_episode_nav_at.is_none());
    assert!(!state.player_fullscreen);
    assert!(state.fullscreen_set_at.is_none());
    assert_eq!(state.chrome_phase, ChromePhase::Visible);
    assert!(state.seek_hover.is_none());
    assert!(state.last_seek_preview.is_none());
    assert_eq!(
        state.preview,
        crate::services::player_preview::TimelinePreviewState::default()
    );
    assert!(state.preview_source.is_none());
    assert!(state.preview_image.is_none());
    assert!(state.preview_debounce_task.is_none());
    assert_eq!(state.preview_scale_factor, 1.0);
    #[cfg(feature = "native-player")]
    {
        assert!(state.preview_results_task.is_none());
        assert!(state.preview_worker.is_none());
    }
    assert!(!state.speed_hold.is_active());
    assert!(!state.speed_hold.holding());
    assert_eq!(
        state.player_wheel,
        crate::state::player_ui_state::WheelAccumulator::default()
    );
    assert!(state.sleep_timer_active.is_none());
    assert!(state.sleep_timer_task.is_none());
    assert_eq!(state.sleep_timer_generation, 0);
    assert!(!state.sleep_timer_continue_for_autoplay);
    assert_eq!(state.player_feedback_generation, 0);
    assert!(state.player_feedback_task.is_none());
    assert_eq!(state.last_page_key, "");
    assert!(state.last_mouse_pos.is_none());
    assert_eq!(state.ui, PlayerUiState::default());

    let now = Instant::now();
    assert_eq!(state.seek_run.step(100.0, 10.0, 600.0, now), 110.0);
    assert_eq!(
        state.seek_run.step(
            100.0,
            10.0,
            600.0,
            now + std::time::Duration::from_millis(300)
        ),
        120.0
    );
    assert!(!state.is_recordable(false));
    assert!(state.session_facts(now).is_none());
    assert!(!state.ipc_recent(IPC_KIND_BACK, now));
}

#[test]
fn idle_player_state_has_no_served_tracked_or_search_resources() {
    let mut state = player_shell_state_fixture();

    assert!(state.served_player.is_none());
    assert!(state.served_live_stats.is_none());
    assert!(state.served_vpn_protection.is_none());
    assert!(state.pending_serve_policy.is_none());
    assert!(state.source_proxy.is_none());
    assert!(state.serve_cancel.is_none());
    assert!(state.serve_pending_task.is_none());
    assert!(state.remuxed_player_path.is_none());
    assert!(state.remux_cancel.is_none());
    assert!(state.progressive_monitor_task.is_none());
    assert!(state.tracked_player_html_path.is_none());
    assert!(state.tracked_player_subtitle_path.is_none());
    assert!(state.player_subtitle_lang.is_none());
    assert!(!state.player_subtitle_explicit);
    assert_eq!(state.serve_generation, 0);
    assert!(state.subtitle_search_title_input.is_none());
    assert!(state.subtitle_search_language_input.is_none());
    assert!(state.video_filter_input.is_none());
    assert!(state.audio_filter_input.is_none());
    assert!(state.audio_preset_name_input.is_none());
    assert!(state.goto_time_input.is_none());
    assert!(state.subtitle_search_cancel.is_none());
    assert!(state.subtitle_search_task.is_none());
    assert_eq!(state.subtitle_search_generation, 0);
    assert!(state.subtitle_search_base_url_override.is_none());
    assert!(state.take_served_session().is_none());
    assert!(state.take_return_page().is_none());
    assert!(state.take_tracked_player_html().is_none());
    assert!(state.take_tracked_player_subtitle().is_none());
}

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
