use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, Window};
use vistora::test_api::{Page, VistoraView};

use super::mock::CLEAN_REPORTED_TITLE;
use crate::harness::support::{
    advance_clock, assert_id_visible, assert_single_player_back, scroll_until_visible,
};

pub(super) const DIRECT_MP4_URL: &str = "https://example.com/the-oc-s01e01.mp4";
pub(super) const SERVED_MKV_URL: &str = "http://127.0.0.1:3347/The.OC.S01E01.mkv";

pub(super) type ShellWindow = gpui_kit::WindowHandle<gpui_kit::base::Root>;

pub(super) fn queue_serve(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    kind: &str,
    payload: &str,
) {
    cx.update(|cx| {
        view.update(cx, |view, _| view.test_queue_serve_outcome(kind, payload));
    });
}

pub(super) fn deliver_pending_serve(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    kind: &str,
    payload: &str,
) {
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_deliver_pending_serve_outcome(kind, payload);
        });
    });
}

pub(super) fn queue_stream_remux(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    kind: &str,
    payload: &str,
) {
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_queue_stream_remux_result(kind, payload);
        });
    });
}

pub(super) fn deliver_pending_stream_remux(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    kind: &str,
    payload: &str,
) {
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_deliver_pending_stream_remux_outcome(kind, payload);
        });
    });
}

pub(super) fn click_details_play_loading(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("details-play", cx);
        window.render_frame(cx);
        assert_loading_player_state(window, view, cx);
    })
    .expect("update_window failed");
}

fn assert_loading_player_state(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    let state = view.read(cx);
    assert_eq!(
        state.page(),
        Page::Player,
        "Play must immediately enter the Player loading state"
    );
    assert_eq!(state.player_media_title(), Some(CLEAN_REPORTED_TITLE));
    assert_eq!(
        state.player_media_episode_label(),
        Some("S01E01"),
        "Play resolves the explicit S01E01 episode"
    );
    let ui = state.player_state();
    assert!(ui.buffering, "pending serve shows the buffering spinner");
    assert_eq!(ui.error_note, None, "pending serve is not an error state");
    assert_eq!(ui.title, CLEAN_REPORTED_TITLE);
    assert_eq!(
        state.status_text(),
        Some("Starting “The O.C.” over the torrent engine…"),
        "progress copy is visible while serving"
    );
    assert_id_visible(window, "player-back", "Back is available while pending");
    assert_single_player_back(window, "pending loading Player");
}

pub(super) fn back_to_details(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    std::thread::sleep(Duration::from_millis(650));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, "player-back", "Back visible before click");
        assert_single_player_back(window, "Player before Back click");
        window.click("player-back", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).page(),
            Page::Details,
            "Back returns to Details; status={:?}",
            view.read(cx).status_text()
        );
        assert_eq!(view.read(cx).player_media_title(), None);
    })
    .expect("update_window failed");
}

pub(super) fn tv_episode_row_play_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "pending", "");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "episode-play-1-1");
        window.click("episode-play-1-1", cx);
        window.render_frame(cx);
        assert_loading_player_state(window, view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    deliver_pending_serve(cx, view, "failed_no_match", "no match for \"The O.C.\"");
    advance_clock(cx, Duration::from_millis(60));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Player,
            "failed episode-row serve stays on Player"
        );
        assert!(
            !state.player_state().buffering,
            "failed episode-row serve is not stuck buffering"
        );
        let note = state.player_state().error_note.as_deref().unwrap_or("");
        assert!(
            note.contains("No playable source found for “The O.C.”"),
            "note: {note:?}"
        );
        assert_eq!(state.player_media_episode_label(), Some("S01E01"));
    })
    .expect("update_window failed");
    back_to_details(cx, handle, view);
}

pub(super) fn tv_play_pending_failed_and_retry_flow(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "pending", "");
    click_details_play_loading(cx, handle, view);
    cx.run_until_parked();
    deliver_pending_serve(cx, view, "failed_vpn", "IPv4 route for 1.1.1.1 uses eth0");
    advance_clock(cx, Duration::from_millis(60));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player, "failed serve stays on Player");
        let ui = state.player_state();
        assert!(!ui.buffering, "failed serve is not stuck buffering");
        let note = ui.error_note.as_deref().unwrap_or("");
        assert!(note.contains("VPN is not connected"), "note: {note:?}");
        assert!(note.contains("not your default route"), "note: {note:?}");
        assert!(note.contains("Connect your VPN"), "note: {note:?}");
        assert!(note.contains("Settings → VPN interface"), "note: {note:?}");
        assert!(
            note.contains("IPv4 route for 1.1.1.1 uses eth0"),
            "safe VPN detail must surface: {note:?}"
        );
        assert!(
            !note.contains("--vpn-iface") && !note.contains("--allow-no-vpn"),
            "no CLI bypass flags: {note:?}"
        );
        assert_eq!(state.status_text(), Some(note));
        assert_id_visible(window, "player-retry", "Retry action is visible");
        assert_id_visible(window, "player-back", "Back is visible after failure");
        assert_single_player_back(window, "failed loading Player");
    })
    .expect("update_window failed");
    queue_serve(cx, view, "serving", DIRECT_MP4_URL);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-retry", cx);
        window.render_frame(cx);
        assert!(
            view.read(cx).player_state().buffering,
            "Retry re-enters loading"
        );
        assert_eq!(view.read(cx).page(), Page::Player);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(CLEAN_REPORTED_TITLE));
        assert!(
            !state.player_state().can_embed,
            "headless mp4 Serving outcome runs the player open path and lands on the no-WebView fallback"
        );
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Embedded player unavailable")),
            "player open path ran; status={:?}",
            state.status_text()
        );
    })
    .expect("update_window failed");
    back_to_details(cx, handle, view);
}

pub(super) fn serve_dropped_sender_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "dropped", "");
    click_details_play_loading(cx, handle, view);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        let ui = state.player_state();
        assert!(!ui.buffering, "dropped sender must not hang buffering");
        assert_eq!(
            ui.error_note.as_deref(),
            Some("Torrent engine stopped before “The O.C.” was ready")
        );
        assert_id_visible(window, "player-retry", "Retry visible on dropped sender");
    })
    .expect("update_window failed");
    back_to_details(cx, handle, view);
}
