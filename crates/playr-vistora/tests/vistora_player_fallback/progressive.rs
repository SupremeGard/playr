use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, ElementId, Entity, TestAppContext, Window};

use playr_vistora::test_api::{Page, VistoraView};

use super::{WEBVIEW_OK_ENV, drive_direct_play, open_shell_window, set_test_env};

fn rect_id(id: &str) -> ElementId {
    ElementId::from(id.to_owned())
}

fn focus_root(window: &mut Window, cx: &mut gpui_kit::App) {
    let focused_endpoint_count = |window: &Window| {
        window
            .elements()
            .iter()
            .filter(|element| element.focused() == Some(true))
            .count()
    };
    for _ in 0..80 {
        window.press("tab", cx);
        if window.focused(cx).is_some() && focused_endpoint_count(window) == 0 {
            return;
        }
    }
    panic!("tabbing should reach the root focus handle");
}

fn open_progressive_player(
    cx: &mut TestAppContext,
    query: &str,
) -> (
    gpui_kit::WindowHandle<gpui_kit::base::Root>,
    Entity<VistoraView>,
) {
    set_test_env(WEBVIEW_OK_ENV, Some("1"));
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, _| {
            view.test_queue_stream_remux_result("progressive", "");
        });
        drive_direct_play(window, query, cx);
    })
    .expect("progressive open failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert!(
            state.test_progressive_monitor_present(),
            "progressive monitor task handle stored for the live session"
        );
        assert_eq!(
            state.player_state().duration_secs,
            120.0,
            "duration known before any bridge snapshot"
        );
        let seek_forward = window.find(rect_id("player-seek-forward"));
        assert_ne!(
            seek_forward.disabled(),
            Some(true),
            "progressive seek controls enabled from probed duration"
        );
        let seek_back = window.find(rect_id("player-seek-back"));
        assert_ne!(seek_back.disabled(), Some(true));
    })
    .expect("progressive initial state failed");
    (handle, view)
}

pub(super) fn progressive_seek_flow(cx: &mut TestAppContext, query: &str) {
    let (handle, view) = open_progressive_player(cx, query);
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("player-seek-forward", cx);
        let state = view.read(cx);
        assert_eq!(
            state.player_state().position_secs,
            10.0,
            "seek-forward starts at source 0 + 10s"
        );
        assert!(
            state.player_state().buffering,
            "progressive seek shows the buffering spinner"
        );
        assert_eq!(state.test_progressive_seek_generation(), 1);
        assert!(
            state.test_progressive_stream_live(),
            "seek-at-target restarts a live loopback stream"
        );
        assert!(
            state.test_progressive_monitor_present(),
            "seek-at-target stores the replacement monitor task handle"
        );
        let session = state.test_embedded_session_generation();

        view.update(cx, |view, cx| {
            view.test_apply_polled_snapshot_for_session(session, 55.0, window, cx);
        });
        let state = view.read(cx);
        assert_eq!(
            state.player_state().position_secs,
            10.0,
            "stale token snapshot must not overwrite seek target"
        );
        assert!(
            state.player_state().buffering,
            "stale snapshot must not clear seek spinner"
        );

        view.update(cx, |view, cx| {
            view.test_apply_live_progressive_segment_snapshot_for_session(
                session, 0.25, window, cx,
            );
        });
        let state = view.read(cx);
        assert!(!state.player_state().buffering);
        assert!(state.player_state().playing);
        assert_eq!(
            state.player_state().position_secs,
            10.25,
            "position = seek_base + segment currentTime"
        );

        focus_root(window, cx);
        window.press("right", cx);
        let state = view.read(cx);
        assert_eq!(
            state.player_state().position_secs,
            20.25,
            "keyboard seek-forward adds 10s to timeline position"
        );
        assert_eq!(state.test_progressive_seek_generation(), 2);
        assert!(state.player_state().buffering);

        window.render_frame(cx);
        window.click("player-seek-bar", cx);
        let state = view.read(cx);
        assert_eq!(
            state.test_progressive_seek_generation(),
            3,
            "seek-bar mouse click triggers progressive restart"
        );
        assert!(state.player_state().buffering);
        assert!(
            state.player_state().position_secs > 0.0 && state.player_state().position_secs < 120.0,
            "seek-bar position stays within source duration: {}",
            state.player_state().position_secs
        );

        window.click("player-back", cx);
    })
    .expect("progressive seek flow failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Home, "Back returns to origin");
        assert!(
            !state.test_progressive_stream_live(),
            "Back after seek shuts down the restarted loopback stream"
        );
        assert!(
            !state.test_progressive_monitor_present(),
            "Back after seek clears the progressive monitor task handle"
        );
        assert!(state.player_media_title().is_none());
    });
    set_test_env(WEBVIEW_OK_ENV, None);
}

pub(super) fn progressive_seek_end_flow(cx: &mut TestAppContext, query: &str) {
    let (handle, view) = open_progressive_player(cx, query);
    cx.update_window(handle.into(), |_, window, cx| {
        let session = view.read(cx).test_embedded_session_generation();
        view.update(cx, |view, cx| {
            view.test_apply_live_progressive_segment_snapshot_for_session(
                session, 500.0, window, cx,
            );
        });
        let state = view.read(cx);
        assert_eq!(
            state.player_state().position_secs,
            120.0,
            "segment mapping clamps to source duration"
        );
        window.click("player-seek-forward", cx);
        let state = view.read(cx);
        assert_eq!(
            state.player_state().position_secs,
            120.0,
            "forward seek beyond end clamps to duration"
        );
        assert!(!state.player_state().playing, "end-clamped seek pauses");
        assert!(
            !state.player_state().buffering,
            "end-clamped seek stops spinner"
        );
        assert_eq!(
            state.player_state().error_note,
            None,
            "end-clamped seek is graceful, not an error"
        );
        assert!(
            !state.test_progressive_stream_live(),
            "end-clamped seek stops the loopback ffmpeg session"
        );
        assert!(
            !state.test_progressive_monitor_present(),
            "end-clamped seek clears the progressive monitor task handle"
        );
        window.click("player-toggle-play", cx);
        let state = view.read(cx);
        assert_eq!(
            state.player_state().position_secs,
            0.0,
            "Play after end restarts from the beginning"
        );
        assert!(state.player_state().playing);
        assert!(state.player_state().buffering);
        assert_eq!(state.test_progressive_seek_generation(), 2);
        assert!(
            state.test_progressive_stream_live(),
            "replay after end starts a fresh live loopback session"
        );
        assert!(
            state.test_progressive_monitor_present(),
            "replay after end stores a fresh progressive monitor task handle"
        );
        window.click("player-back", cx);
    })
    .expect("progressive seek end flow failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Home);
        assert!(
            !state.test_progressive_monitor_present(),
            "Back after end clears the progressive monitor task handle"
        );
    });
    set_test_env(WEBVIEW_OK_ENV, None);
}
