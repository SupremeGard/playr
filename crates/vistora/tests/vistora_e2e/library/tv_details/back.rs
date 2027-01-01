use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use vistora::test_api::{Page, VistoraView};

use super::mock::CLEAN_REPORTED_TITLE;
use super::play::{DIRECT_MP4_URL, click_details_play_loading};
use crate::harness::core::{back_from_player, deliver_serve, queue_serve, reset_serve};
use crate::harness::support::{advance_clock, assert_id_visible};

pub(super) fn tv_stale_poll_and_ipc_after_supersede_flow(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    let stale_session = cx.update(|cx| view.read(cx).test_embedded_session_generation());
    queue_serve(cx, view, "pending", "");
    click_details_play_loading(cx, handle, view);
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.test_apply_polled_snapshot_for_session(stale_session, 120.0, window, cx);
        });
        window.render_frame(cx);
        let state = view.read(cx);
        assert!(
            state.player_state().buffering,
            "a stale poll snapshot must not stop the pending spinner"
        );
        assert_eq!(
            state.player_state().position_secs,
            0.0,
            "a stale poll snapshot must not seed the pending session position"
        );
        assert!(
            !state.player_state().playing,
            "a stale poll snapshot must not mark the pending session playing"
        );
        view.update(cx, |view, cx| {
            view.test_apply_ipc_message_for_session(
                stale_session,
                "vistora-fullscreen",
                window,
                cx,
            );
        });
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "stale IPC from the previous WebView must be ignored"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
    deliver_serve(cx, view, "failed_vpn", "no matching VPN interface is up");
    advance_clock(cx, Duration::from_millis(60));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let note = view.read(cx).player_state().error_note.clone();
        assert!(note.is_some(), "failed serve has a persistent error note");
        view.update(cx, |view, cx| {
            view.test_apply_polled_snapshot_for_session(stale_session, 10.0, window, cx);
        });
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(
            state.player_state().error_note,
            note,
            "a stale poll snapshot must not clear the failed serve error note"
        );
        assert!(
            !state.player_state().buffering,
            "failed serve stays non-buffering after a stale snapshot"
        );
        assert_eq!(state.player_state().position_secs, 0.0);
        assert_eq!(state.page(), Page::Player);
        assert_id_visible(window, "player-retry", "Retry stays visible");
    })
    .expect("update_window failed");
    back_from_player(cx, handle, view, Page::Details, "Back returns to Details");
}

pub(super) fn tv_play_stale_outcome_after_back_flow(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    let details_title = cx.update(|cx| view.read(cx).details_media_title().map(str::to_string));
    queue_serve(cx, view, "pending", "");
    click_details_play_loading(cx, handle, view);
    cx.run_until_parked();
    back_from_player(cx, handle, view, Page::Details, "Back returns to Details");
    deliver_serve(cx, view, "serving", DIRECT_MP4_URL);
    advance_clock(cx, Duration::from_millis(60));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Details, "stale outcome is ignored");
        assert_eq!(state.details_media_title(), details_title.as_deref());
        assert_eq!(state.player_media_title(), None);
        assert!(
            !state.test_served_session_live(),
            "a late serving outcome after Back leaves no live served session"
        );
    })
    .expect("update_window failed");

    queue_serve(cx, view, "pending", "");
    click_details_play_loading(cx, handle, view);
    cx.run_until_parked();
    deliver_serve(cx, view, "serving", DIRECT_MP4_URL);
    advance_clock(cx, Duration::from_millis(60));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Player);
        assert_eq!(
            view.read(cx).player_media_title(),
            Some(CLEAN_REPORTED_TITLE)
        );
        assert!(
            view.read(cx)
                .status_text()
                .is_some_and(|text| { text.contains("Embedded player unavailable") })
        );
        assert!(
            !view.read(cx).test_served_session_live(),
            "headless serving fallback closes the served torrent session"
        );
    })
    .expect("update_window failed");
    back_from_player(cx, handle, view, Page::Details, "Back returns to Details");
    reset_serve(cx, view);
}
