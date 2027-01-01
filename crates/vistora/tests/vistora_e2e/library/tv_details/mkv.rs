use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use vistora::test_api::{Page, VistoraView};

use super::mock::CLEAN_REPORTED_TITLE;
use super::play::{
    SERVED_MKV_URL, ShellWindow, click_details_play_loading, serve_dropped_sender_flow,
};
use crate::harness::core::{
    back_from_player, deliver_stream_remux, queue_serve, queue_stream_remux,
};
use crate::harness::support::{advance_clock, assert_id_absent, assert_id_visible};

fn mkv_external_only_fallback(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "external_only", SERVED_MKV_URL);
    click_details_play_loading(cx, handle, view);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(CLEAN_REPORTED_TITLE));
        let ui = state.player_state();
        assert!(!ui.can_embed, "external-only outcome cannot embed");
        let note = ui.embed_note.as_deref().unwrap_or("");
        assert_eq!(
            note,
            "the container (mkv) can't be played by the integrated player. Open it in your external player instead."
        );
        assert!(!note.contains("(this container)"));
        assert_id_visible(window, "player-open-external-embed", "external offer visible");
    })
    .expect("update_window failed");
    back_from_player(cx, handle, view, Page::Details, "Back returns to Details");
}

fn mkv_serving_remux_success(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "serving", SERVED_MKV_URL);
    queue_stream_remux(cx, view, "ok", "/tmp/playr-tv-remux.mp4");
    click_details_play_loading(cx, handle, view);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(CLEAN_REPORTED_TITLE));
        let ui = state.player_state();
        assert!(!ui.can_embed, "headless WebView build fails after remux");
        let note = ui.embed_note.as_deref().unwrap_or("");
        assert_eq!(
            note,
            "the integrated player couldn't be started. Open it in your external player instead."
        );
        assert!(!note.contains("(mkv)"), "no container fallback: {note:?}");
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Embedded player unavailable")),
            "remuxed MP4 open path ran; status={:?}",
            state.status_text()
        );
        assert!(
            !view.read(cx).test_served_session_live(),
            "served torrent session closes after remux success"
        );
        assert_id_visible(
            window,
            "player-open-external-embed",
            "external offer visible",
        );
    })
    .expect("update_window failed");
    back_from_player(cx, handle, view, Page::Details, "Back returns to Details");
}

fn mkv_serving_remux_failure(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "serving", SERVED_MKV_URL);
    queue_stream_remux(cx, view, "error", "fixture remux failed");
    click_details_play_loading(cx, handle, view);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        let ui = state.player_state();
        assert!(!ui.buffering, "failed stream remux must not hang buffering");
        let note = ui.embed_note.as_deref().unwrap_or("");
        assert!(note.contains("Couldn’t prepare"), "note: {note:?}");
        assert!(note.contains("fixture remux failed"), "note: {note:?}");
        assert!(!note.contains("(mkv)"), "note: {note:?}");
        assert!(
            note.contains("Open it in your external player instead."),
            "fallback offer text: {note:?}"
        );
        assert!(
            !view.read(cx).test_served_session_live(),
            "failed remux closes served session"
        );
        assert_id_visible(
            window,
            "player-open-external-embed",
            "external offer visible",
        );
    })
    .expect("update_window failed");
    back_from_player(cx, handle, view, Page::Details, "Back returns to Details");
}

fn mkv_serving_pending_stale_completion(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "serving", SERVED_MKV_URL);
    queue_stream_remux(cx, view, "pending", "");
    click_details_play_loading(cx, handle, view);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert!(
            state.player_state().buffering,
            "pending remux stays loading"
        );
        assert!(
            view.read(cx).test_served_session_live(),
            "served MKV keeps the torrent range session alive during remux"
        );
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Preparing")),
            "status names preparation: {:?}",
            state.status_text()
        );
        assert_id_absent(
            window,
            "player-open-external-embed",
            "no fallback while remuxing",
        );
    })
    .expect("update_window failed");
    back_from_player(cx, handle, view, Page::Details, "Back returns to Details");
    cx.update(|cx| {
        assert!(
            !view.read(cx).test_served_session_live(),
            "Back closes the served session while remux is pending"
        );
    });
    deliver_stream_remux(cx, view, "error", "late remux error");
    advance_clock(cx, Duration::from_millis(60));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Details,
            "stale remux completion is ignored"
        );
        assert_eq!(state.player_media_title(), None);
        assert!(!view.read(cx).test_served_session_live());
    })
    .expect("update_window failed");
}

pub(super) fn tv_play_mkv_external_only_and_dropped_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    mkv_external_only_fallback(cx, handle, view);
    mkv_serving_remux_success(cx, handle, view);
    mkv_serving_remux_failure(cx, handle, view);
    mkv_serving_pending_stale_completion(cx, handle, view);
    serve_dropped_sender_flow(cx, handle, view);
}
