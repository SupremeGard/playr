use super::*;

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one test inventories the full reset surface field by field"
)]
fn player_shell_state_reset_session_clears_owned_fields_and_preserves_excluded() {
    use crate::navigation::Page;
    let now = Instant::now();
    let mut state = player_shell_state_fixture();
    state.serve_generation = 5;
    state.served_live_stats = Some(std::sync::Arc::new(std::sync::Mutex::new(None)));
    state.source_proxy = Some(
        crate::services::range_proxy::RangeProxySession::start(1024)
            .expect("start source proxy fixture"),
    );
    state.player_subtitle_lang = Some("en".to_string());
    state.player_subtitle_explicit = true;
    state.pending_resume_secs = Some(42.0);
    let (_tx, rx) = gpui_kit::base::async_util::unbounded::<String>();
    state
        .backend
        .test_install_ipc_commands(crate::player_backend::IpcCommands::new(rx));
    state.player_media = Some(MediaRef::default());
    state.player_poll_task = Some(gpui_kit::Task::ready(()));
    state.player_polling = true;
    state.player_ipc_task = Some(gpui_kit::Task::ready(()));
    let serve_cancel = crate::services::playback_service::ServeCancel::new();
    state.serve_cancel = Some(serve_cancel.clone());
    state.serve_pending_task = Some(gpui_kit::Task::ready(()));
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
    state.player_session_started_at = Some(now);
    state.player_prefs_apply_stage = 2;
    state.player_audio_track_seed_pending = true;
    state.player_rate = 3.0;
    state.last_esc_seq = 3;
    state.last_fs_seq = 4;
    state.last_spd_seq = 5;
    state.last_nxt_seq = 6;
    state.last_prv_seq = 7;
    state.last_menu_event_id = 8;
    state.last_ipc_at = Some((1, now));
    state.last_back_at = Some(now);
    state.last_fullscreen_at = Some(now);
    state.last_cycle_speed_at = Some(now);
    state.last_episode_nav_at = Some(now);
    state.player_fullscreen = true;
    state.fullscreen_set_at = Some(now);
    state.chrome_phase = super::ChromePhase::Hidden;
    let speed_generation = state
        .speed_hold
        .press(super::HoldInput::Key("k".to_string()))
        .expect("speed hold press");
    assert!(
        state.speed_hold.engage(speed_generation, 1.5),
        "speed hold engaged"
    );
    state.last_pointer_activity = now;
    state.last_page_key = "k".to_string();
    state.pending_fallback_position = Some(9.0);
    state.player_return_page = Some(Page::Home);
    state.external_launch_in_progress = true;
    state.remuxed_player_path = Some(std::path::PathBuf::from("/tmp/playr-remux/x.mp4"));
    let remux_cancel = crate::services::remux_service::RemuxCancel::new();
    state.remux_cancel = Some(remux_cancel.clone());
    let progressive = crate::services::remux_service::progressive::start_progressive(
        crate::services::remux_service::RemuxInput::Url("http://127.0.0.1:1/never.mkv".to_string()),
        crate::services::remux_service::progressive::ProgressivePlan::CopyH264,
        crate::services::remux_service::progressive::ProgressiveOptions::default(),
        crate::services::remux_service::RemuxCancel::new(),
    )
    .expect("start progressive session");
    state
        .backend
        .test_install_progressive_stream(progressive.session);
    state.progressive_monitor_task = Some(gpui_kit::Task::ready(()));
    state.tracked_player_html_path = Some(std::path::PathBuf::from("/tmp/player.html"));
    state.tracked_player_subtitle_path = Some(std::path::PathBuf::from("/tmp/player.vtt"));
    state
        .backend
        .test_set_build_outcome(crate::services::diagnostics_service::WebViewBuildOutcome::BuiltOk);
    state.autoplay_consumed_generation = Some(5);
    state.ui.episode_label = Some("S01E02".to_string());

    let served = state.reset_session(1.5);

    assert!(served.is_none(), "no served player to return");
    assert_eq!(state.serve_generation, 6, "generation bumps once");
    assert!(state.served_player.is_none(), "served player taken");
    assert!(state.served_live_stats.is_none(), "live stats cleared");
    assert!(state.source_proxy.is_none(), "source proxy dropped");
    assert!(!state.backend.is_mounted(), "webview cleared");
    assert!(
        state.player_subtitle_lang.is_none(),
        "subtitle lang cleared"
    );
    assert!(!state.player_subtitle_explicit, "subtitle explicit cleared");
    assert!(
        state.pending_resume_secs.is_none(),
        "pending resume cleared"
    );
    assert!(
        !state.backend.test_ipc_commands_present(),
        "ipc receiver cleared"
    );
    assert!(state.player_media.is_none(), "media cleared");
    assert!(state.player_poll_task.is_none(), "poll task cleared");
    assert!(!state.player_polling, "polling cleared");
    assert!(state.player_ipc_task.is_none(), "ipc task cleared");
    assert!(serve_cancel.is_cancelled(), "pending serve token cancelled");
    assert!(state.serve_cancel.is_none(), "serve cancel token cleared");
    assert!(
        state.serve_pending_task.is_none(),
        "pending serve task cleared"
    );
    assert!(!state.player_completed, "completed cleared");
    assert!(state.up_next_pending.is_none(), "up-next pending cleared");
    assert!(
        state.player_session_started_at.is_none(),
        "session start cleared"
    );
    assert_eq!(state.player_prefs_apply_stage, 0, "prefs stage cleared");
    assert!(
        !state.player_audio_track_seed_pending,
        "audio seed pending cleared"
    );
    assert_eq!(state.player_rate, 1.5, "rate param applied");
    assert_eq!(state.last_esc_seq, 3, "last_esc_seq preserved");
    assert_eq!(state.last_fs_seq, 4, "last_fs_seq preserved");
    assert_eq!(state.last_spd_seq, 5, "last_spd_seq preserved");
    assert_eq!(state.last_nxt_seq, 6, "last_nxt_seq preserved");
    assert_eq!(state.last_prv_seq, 7, "last_prv_seq preserved");
    assert_eq!(
        state.last_menu_event_id, 8,
        "last_menu_event_id preserved (same as gesture baselines)"
    );
    assert_eq!(state.last_ipc_at, Some((1, now)), "last_ipc_at preserved");
    assert_eq!(state.last_back_at, Some(now), "last_back_at preserved");
    assert_eq!(
        state.last_fullscreen_at,
        Some(now),
        "last_fullscreen_at preserved"
    );
    assert_eq!(
        state.last_cycle_speed_at,
        Some(now),
        "last_cycle_speed_at preserved"
    );
    assert_eq!(
        state.last_episode_nav_at,
        Some(now),
        "last_episode_nav_at preserved"
    );
    assert!(state.player_fullscreen, "fullscreen preserved");
    assert_eq!(
        state.fullscreen_set_at,
        Some(now),
        "fullscreen_set_at preserved"
    );
    assert!(!state.speed_hold.is_active(), "speed hold cleared by reset");
    assert!(
        !state.speed_hold.holding(),
        "engaged speed hold cleared by reset"
    );
    assert_eq!(
        state.chrome_phase,
        super::ChromePhase::Hidden,
        "chrome phase preserved"
    );
    assert_eq!(
        state.last_pointer_activity, now,
        "last pointer activity preserved"
    );
    assert_eq!(state.last_page_key, "k", "last page key preserved");
    assert_eq!(
        state.pending_fallback_position,
        Some(9.0),
        "pending fallback position preserved"
    );
    assert_eq!(
        state.player_return_page,
        Some(Page::Home),
        "return page preserved"
    );
    assert!(
        state.external_launch_in_progress,
        "external launch preserved"
    );
    assert_eq!(
        state.remuxed_player_path,
        Some(std::path::PathBuf::from("/tmp/playr-remux/x.mp4")),
        "remuxed path preserved (cleanup fn owns it)"
    );
    assert!(
        state.remux_cancel.is_some(),
        "remux cancel token preserved (cleanup fn owns it)"
    );
    assert!(
        state.backend.test_progressive_stream_live(),
        "progressive session preserved (cleanup fn owns it)"
    );
    assert!(
        state.progressive_monitor_task.is_none(),
        "progressive monitor task cleared"
    );
    assert!(
        !remux_cancel.is_cancelled(),
        "reset does not cancel active remux"
    );
    assert_eq!(state.ui.episode_label, None, "episode label reset");
    assert_eq!(
        state.tracked_player_html_path,
        Some(std::path::PathBuf::from("/tmp/player.html")),
        "tracked html path preserved (cleanup fn owns it)"
    );
    assert_eq!(
        state.tracked_player_subtitle_path,
        Some(std::path::PathBuf::from("/tmp/player.vtt")),
        "tracked subtitle path preserved (cleanup fn owns it)"
    );
    assert_eq!(
        state.backend.build_outcome(),
        crate::services::diagnostics_service::WebViewBuildOutcome::BuiltOk,
        "webview build outcome preserved"
    );
    assert_eq!(
        state.autoplay_consumed_generation,
        Some(5),
        "autoplay consumed generation preserved"
    );
}
