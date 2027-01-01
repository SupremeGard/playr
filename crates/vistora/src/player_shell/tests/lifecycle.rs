mod reset_inventory;

use super::*;

#[cfg(feature = "vistora-tests")]
use gpui_kit::TestAppContext;

#[test]
fn player_shell_state_reset_session_returns_served_handle() {
    let mut state = player_shell_state_fixture();
    state.serve_generation = 5;
    state.served_player = Some(super::playback_service::ServeCloseHandle::none());
    state.player_poll_task = Some(gpui_kit::Task::ready(()));
    state.player_ipc_task = Some(gpui_kit::Task::ready(()));
    state.progressive_monitor_task = Some(gpui_kit::Task::ready(()));
    let serve_cancel = super::playback_service::ServeCancel::new();
    state.serve_cancel = Some(serve_cancel.clone());
    state.serve_pending_task = Some(gpui_kit::Task::ready(()));

    let served = state.reset_session(2.0);

    let handle = served.expect("served handle returned to the shell");
    handle.close();
    assert!(state.served_player.is_none(), "served player taken");
    assert_eq!(state.serve_generation, 6, "generation bumps once");
    assert_eq!(state.player_rate, 2.0, "rate param applied");
    assert!(state.player_poll_task.is_none(), "poll task handle cleared");
    assert!(state.player_ipc_task.is_none(), "ipc task handle cleared");
    assert!(
        state.progressive_monitor_task.is_none(),
        "progressive monitor task handle cleared"
    );
    assert!(serve_cancel.is_cancelled(), "pending serve token cancelled");
    assert!(state.serve_cancel.is_none(), "serve cancel token cleared");
    assert!(
        state.serve_pending_task.is_none(),
        "pending serve task handle cleared"
    );
}

#[test]
fn player_shell_state_supersede_previous_returns_handle_and_bumps_generation() {
    let mut state = player_shell_state_fixture();
    state.serve_generation = 5;
    state.served_player = Some(super::playback_service::ServeCloseHandle::none());
    state.served_live_stats = Some(std::sync::Arc::new(std::sync::Mutex::new(None)));
    state.player_media = Some(MediaRef::default());

    let (served, generation) = state.supersede_previous();

    let handle = served.expect("served handle returned to the shell");
    handle.close();
    assert_eq!(generation, 6, "returned generation is the bumped one");
    assert_eq!(state.serve_generation, 6, "generation bumps once");
    assert!(state.served_player.is_none(), "served player taken");
    assert!(state.served_live_stats.is_none(), "live stats cleared");
    assert!(
        state.player_media.is_some(),
        "still-old media preserved for the outgoing-facts recording"
    );
}

#[test]
fn js_retry_only_for_live_webview_with_started_session() {
    assert!(
        should_js_retry_live_webview(true, true),
        "a temporary error over a live current WebView uses the JS play() retry"
    );
    assert!(
        !should_js_retry_live_webview(true, false),
        "a serve-start failure with a leftover old WebView (no new session start) must re-run playback, not JS-retry the old page"
    );
    assert!(
        !should_js_retry_live_webview(false, true),
        "without a WebView Retry must re-run playback"
    );
    assert!(!should_js_retry_live_webview(false, false));
}

#[test]
fn player_shell_state_supersede_previous_terminates_polling_and_ipc_state() {
    let mut state = player_shell_state_fixture();
    state.serve_generation = 5;
    state.served_player = Some(super::playback_service::ServeCloseHandle::none());
    state.player_poll_task = Some(gpui_kit::Task::ready(()));
    state.player_polling = true;
    state.player_ipc_task = Some(gpui_kit::Task::ready(()));
    state.progressive_monitor_task = Some(gpui_kit::Task::ready(()));
    let serve_cancel = super::playback_service::ServeCancel::new();
    state.serve_cancel = Some(serve_cancel.clone());
    state.serve_pending_task = Some(gpui_kit::Task::ready(()));
    let (_tx, rx) = gpui_kit::base::async_util::unbounded::<String>();
    state
        .backend
        .test_install_ipc_commands(crate::player_backend::IpcCommands::new(rx));
    state.player_media = Some(MediaRef::default());
    state.player_session_started_at = Some(Instant::now());
    let previous_session = state.embedded_session_generation;

    let (served, generation) = state.supersede_previous();

    let handle = served.expect("served handle returned to the shell");
    handle.close();
    assert_eq!(generation, 6, "returned generation is the bumped one");
    assert!(!state.player_polling, "supersede must stop the old poller");
    assert!(
        state.player_poll_task.is_none(),
        "supersede must drop the old poll task"
    );
    assert!(
        state.player_ipc_task.is_none(),
        "supersede must drop the old IPC task"
    );
    assert!(
        !state.backend.test_ipc_commands_present(),
        "supersede must drop the old IPC receiver"
    );
    assert!(
        state.progressive_monitor_task.is_none(),
        "supersede must drop the old progressive monitor task"
    );
    assert!(
        serve_cancel.is_cancelled(),
        "supersede cancels pending serve"
    );
    assert!(
        state.serve_cancel.is_none(),
        "supersede clears serve cancel token"
    );
    assert!(
        state.serve_pending_task.is_none(),
        "supersede drops the pending serve task handle"
    );
    assert!(
        !state.embedded_session_is_current(previous_session),
        "supersede must make the previous embedded session token stale"
    );
    assert!(
        state.embedded_session_is_current(state.embedded_session_generation),
        "the new embedded session generation is current"
    );
    assert!(
        state.player_media.is_some(),
        "still-old media preserved for outgoing-facts recording"
    );
    assert!(
        state.player_session_started_at.is_some(),
        "session start preserved until the caller seeds the new session"
    );
}

#[test]
fn player_shell_state_supersede_previous_without_handle_returns_none_and_bumps() {
    let mut state = player_shell_state_fixture();
    state.serve_generation = 5;

    let (served, generation) = state.supersede_previous();

    assert!(served.is_none(), "no served player to return");
    assert_eq!(generation, 6, "returned generation is the bumped one");
    assert_eq!(state.serve_generation, 6, "generation bumps once");
    assert!(state.served_player.is_none(), "served player stays taken");
    assert!(state.served_live_stats.is_none(), "live stats stay None");
}

#[test]
fn player_shell_state_admit_command_debounces_by_family_slot() {
    let t0 = Instant::now();
    let mut state = player_shell_state_fixture();
    assert!(state.admit_command(&PlayerCommand::TogglePlay, t0));
    assert!(state.admit_command(&PlayerCommand::TogglePlay, t0));
    assert_eq!(state.last_back_at, None, "TogglePlay stamps no slot");
    assert_eq!(state.last_fullscreen_at, None, "TogglePlay stamps no slot");
    assert_eq!(state.last_cycle_speed_at, None, "TogglePlay stamps no slot");
    assert_eq!(state.last_episode_nav_at, None, "TogglePlay stamps no slot");
    assert!(state.admit_command(&PlayerCommand::Escape, t0));
    assert_eq!(state.last_back_at, Some(t0), "Escape stamps last_back_at");
    assert!(!state.admit_command(&PlayerCommand::Escape, t0));
    assert!(!state.admit_command(&PlayerCommand::Back, t0 + Duration::from_millis(599)));
    assert_eq!(
        state.last_back_at,
        Some(t0),
        "debounced repeats do not restamp"
    );
    let fs_at = t0 + Duration::from_millis(599);
    assert!(state.admit_command(&PlayerCommand::Fullscreen, fs_at));
    assert_eq!(state.last_fullscreen_at, Some(fs_at));
    let later = t0 + COMMAND_DEBOUNCE;
    assert!(state.admit_command(&PlayerCommand::Escape, later));
    assert_eq!(state.last_back_at, Some(later), "admitted repeat restamps");
}

#[test]
fn player_shell_state_note_ipc_command_maps_kinds() {
    let t0 = Instant::now();
    let cases = [
        (PlayerCommand::Escape, IPC_KIND_BACK),
        (PlayerCommand::Fullscreen, IPC_KIND_FULLSCREEN),
        (PlayerCommand::CycleSpeed, IPC_KIND_SPEED_CYCLE),
        (PlayerCommand::NextEpisode, IPC_KIND_NEXT_EPISODE),
        (PlayerCommand::PrevEpisode, IPC_KIND_PREV_EPISODE),
    ];
    for (command, kind) in &cases {
        let mut state = player_shell_state_fixture();
        state.note_ipc_command(command, t0);
        assert_eq!(
            state.last_ipc_at,
            Some((*kind, t0)),
            "{command:?} stamps its dedup kind"
        );
    }
    let mut state = player_shell_state_fixture();
    state.note_ipc_command(&PlayerCommand::TogglePlay, t0);
    assert_eq!(state.last_ipc_at, None, "TogglePlay has no dedup kind");
}

#[test]
fn player_shell_state_ipc_recent_method_matches_kind_and_window() {
    let t0 = Instant::now();
    let mut state = player_shell_state_fixture();
    assert!(!state.ipc_recent(IPC_KIND_BACK, t0), "no IPC record yet");
    state.note_ipc_command(&PlayerCommand::Escape, t0);
    assert!(state.ipc_recent(IPC_KIND_BACK, t0), "same kind is recent");
    assert!(
        !state.ipc_recent(IPC_KIND_FULLSCREEN, t0),
        "different kind does not match"
    );
    assert!(!state.ipc_recent(
        IPC_KIND_BACK,
        t0 + IPC_DEDUP_WINDOW + Duration::from_millis(1)
    ));
}

#[test]
fn player_shell_state_install_served_session_installs_handle_and_stats() {
    let mut state = player_shell_state_fixture();
    assert!(state.served_player.is_none(), "no served handle yet");
    assert!(state.served_live_stats.is_none(), "no live stats yet");

    state.install_served_session(
        super::playback_service::ServeCloseHandle::none(),
        Some(std::sync::Arc::new(std::sync::Mutex::new(None))),
        None,
    );

    assert!(state.served_player.is_some(), "close handle installed");
    assert!(state.served_live_stats.is_some(), "live stats installed");
    let handle = state
        .served_player
        .take()
        .expect("installed handle is taken back");
    handle.close();

    state.install_served_session(
        super::playback_service::ServeCloseHandle::none(),
        None,
        None,
    );
    assert!(state.served_player.is_some(), "close handle installed");
    assert!(
        state.served_live_stats.is_none(),
        "no stats cell for a direct hit"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn player_shell_state_replaced_and_terminated_tasks_cancel(cx: &mut TestAppContext) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use crate::app_playback::test_serve;

    let first_poll = Arc::new(AtomicBool::new(false));
    let mut state = player_shell_state_fixture();
    state.player_poll_task = Some(test_serve::pending_task(cx, &first_poll));
    cx.run_until_parked();
    assert!(
        !first_poll.load(Ordering::SeqCst),
        "poll task stays live before replacement"
    );

    let replacement_poll = Arc::new(AtomicBool::new(false));
    state.player_poll_task = Some(test_serve::pending_task(cx, &replacement_poll));
    cx.run_until_parked();
    assert!(
        first_poll.load(Ordering::SeqCst),
        "replacing the poll task handle cancels the previous task"
    );
    assert!(
        !replacement_poll.load(Ordering::SeqCst),
        "replacement poll task stays live before teardown"
    );

    let ipc = Arc::new(AtomicBool::new(false));
    state.player_ipc_task = Some(test_serve::pending_task(cx, &ipc));
    cx.run_until_parked();

    state.terminate_embedded_session();

    assert!(
        state.player_poll_task.is_none(),
        "terminate clears the poll task handle"
    );
    assert!(
        state.player_ipc_task.is_none(),
        "terminate clears the IPC task handle"
    );
    cx.run_until_parked();
    assert!(
        replacement_poll.load(Ordering::SeqCst),
        "terminate cancels the stored poll task"
    );
    assert!(
        ipc.load(Ordering::SeqCst),
        "terminate cancels the stored IPC task"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn player_polling_and_ipc_tasks_store_handles_until_terminate(cx: &mut TestAppContext) {
    let harness = crate::app_profiles::test_support::open_shell(cx);
    let (ipc_tx, ipc_rx) = gpui_kit::base::async_util::unbounded::<String>();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.player_ctl
                .backend
                .test_install_ipc_commands(crate::player_backend::IpcCommands::new(ipc_rx));
            view.start_player_polling(cx);
            view.start_player_ipc_task(cx);

            assert!(
                view.player_ctl.player_poll_task.is_some(),
                "start_player_polling stores the poll task handle"
            );
            assert!(
                view.player_ctl.player_ipc_task.is_some(),
                "start_player_ipc_task stores the IPC task handle"
            );
            assert!(
                view.player_ctl.player_polling,
                "polling flag remains active"
            );
            assert!(
                !view.player_ctl.backend.test_ipc_commands_present(),
                "IPC receiver is moved into the task"
            );

            view.player_ctl.terminate_embedded_session();

            assert!(
                view.player_ctl.player_poll_task.is_none(),
                "terminate clears the poll task handle"
            );
            assert!(
                view.player_ctl.player_ipc_task.is_none(),
                "terminate clears the IPC task handle"
            );
            assert!(
                !view.player_ctl.player_polling,
                "terminate clears the polling flag"
            );
        });
    });
    cx.run_until_parked();
    assert!(
        ipc_tx.try_send("ping".to_string()).is_err(),
        "terminate drops the IPC receiver through task cancellation"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn progressive_monitor_handle_cancels_on_replace_cleanup_reset_and_supersede(
    cx: &mut TestAppContext,
) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use crate::app_playback::test_serve;

    let mut state = player_shell_state_fixture();
    let replaced = Arc::new(AtomicBool::new(false));
    state.progressive_monitor_task = Some(test_serve::pending_task(cx, &replaced));
    cx.run_until_parked();
    assert!(
        !replaced.load(Ordering::SeqCst),
        "monitor task stays live before replacement"
    );
    let live = Arc::new(AtomicBool::new(false));
    state.progressive_monitor_task = Some(test_serve::pending_task(cx, &live));
    cx.run_until_parked();
    assert!(
        replaced.load(Ordering::SeqCst),
        "replacing the monitor handle cancels the previous task"
    );
    assert!(
        !live.load(Ordering::SeqCst),
        "replacement monitor task stays live before cleanup"
    );
    state.cleanup_tracked_remux();
    assert!(
        state.progressive_monitor_task.is_none(),
        "cleanup clears the progressive monitor task handle"
    );
    cx.run_until_parked();
    assert!(
        live.load(Ordering::SeqCst),
        "cleanup cancels the stored progressive monitor task"
    );

    let reset = Arc::new(AtomicBool::new(false));
    state.progressive_monitor_task = Some(test_serve::pending_task(cx, &reset));
    cx.run_until_parked();
    state.reset_session(1.0);
    assert!(
        state.progressive_monitor_task.is_none(),
        "reset clears the progressive monitor task handle"
    );
    cx.run_until_parked();
    assert!(
        reset.load(Ordering::SeqCst),
        "reset cancels the stored progressive monitor task"
    );

    let superseded = Arc::new(AtomicBool::new(false));
    state.progressive_monitor_task = Some(test_serve::pending_task(cx, &superseded));
    cx.run_until_parked();
    state.supersede_previous();
    assert!(
        state.progressive_monitor_task.is_none(),
        "supersede drops the progressive monitor task handle"
    );
    cx.run_until_parked();
    assert!(
        superseded.load(Ordering::SeqCst),
        "supersede cancels the stored progressive monitor task"
    );
}
