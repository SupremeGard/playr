use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle};
use vistora::test_api::{Page, VistoraView};

use super::{
    DIRECT_PROBE_ENV, WEBVIEW_OK_ENV, assert_visible, open_shell_window, set_env,
    trigger_direct_play,
};

const PROBE_ERROR_ENV: &str = "PLAYR_TEST_DIRECT_REMOTE_PROBE_ERROR";
const PROXY_URL: &str = "https://example.com/embedded-proxy.mp4";
const PROBE_FAIL_URL: &str = "https://example.com/embedded-probe-fail.mp4";
const SERVED_URL: &str = "https://example.com/embedded-served.mp4";
const MAGNET_QUERY: &str = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";

fn close_player_via_home(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
    baseline_proxies: usize,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("header-logo", cx);
        window.render_frame(cx);
    })
    .expect("navigate home from player");
    cx.run_until_parked();
    vistora::test_api::test_wait_for_live_range_proxy_sessions(baseline_proxies);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Home);
        assert_eq!(
            state.player_media_title(),
            None,
            "closing player clears its media"
        );
        assert!(
            !state.test_served_session_live(),
            "closing player closes the served handle"
        );
        assert!(
            !state.test_source_proxy_present(),
            "closing player drops the source proxy"
        );
        assert_eq!(
            vistora::test_api::test_live_range_proxy_sessions(),
            baseline_proxies,
            "closing player leaves no live proxy session"
        );
    })
    .expect("assert player close cleaned proxy and handle");
}

pub(super) fn remote_proxy_close_flow(cx: &mut TestAppContext) {
    set_env(WEBVIEW_OK_ENV, Some("1"));
    set_env(PROBE_ERROR_ENV, None);
    let baseline_proxies = vistora::test_api::test_live_range_proxy_sessions();
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        trigger_direct_play(window, PROXY_URL, cx);
    })
    .expect("start direct remote proxy open");
    cx.run_until_parked();
    set_env(WEBVIEW_OK_ENV, None);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(PROXY_URL));
        assert!(
            state.test_embedded_session_started(),
            "direct remote open starts the embedded session"
        );
        assert!(
            state.test_source_proxy_present(),
            "direct remote open stores the source proxy"
        );
        assert_eq!(
            vistora::test_api::test_live_range_proxy_sessions(),
            baseline_proxies + 1,
            "direct remote open owns one live proxy session"
        );
    })
    .expect("assert direct remote proxy stored");
    close_player_via_home(cx, handle, &view, baseline_proxies);
}

pub(super) fn probe_failure_flow(cx: &mut TestAppContext) {
    set_env(WEBVIEW_OK_ENV, None);
    set_env(PROBE_ERROR_ENV, None);
    let baseline_proxies = vistora::test_api::test_live_range_proxy_sessions();
    let (handle, view) = open_shell_window(cx);
    set_env(PROBE_ERROR_ENV, Some("simulated remote probe failure"));
    cx.update_window(handle.into(), |_, window, cx| {
        trigger_direct_play(window, PROBE_FAIL_URL, cx);
    })
    .expect("start direct remote probe failure open");
    cx.run_until_parked();
    set_env(PROBE_ERROR_ENV, None);
    vistora::test_api::test_wait_for_live_range_proxy_sessions(baseline_proxies);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        let ui = state.player_state();
        assert!(!ui.buffering, "probe failure stops the spinner");
        let note = ui.error_note.clone().unwrap_or_default();
        assert!(
            note.contains("Couldn’t prepare embedded player"),
            "prepare error note: {note:?}"
        );
        assert!(
            note.contains("simulated remote probe failure"),
            "error detail: {note:?}"
        );
        assert!(!state.test_embedded_session_started());
        assert!(!state.test_served_session_live());
        assert!(
            !state.test_source_proxy_present(),
            "probe failure leaves no source proxy"
        );
        assert_eq!(
            vistora::test_api::test_live_range_proxy_sessions(),
            baseline_proxies,
            "probe failure leaves no live proxy session"
        );
        assert_visible(window, "player-retry", "Retry offered after probe failure");
    })
    .expect("assert direct remote probe failure state");

    set_env(PROBE_ERROR_ENV, None);
    set_env(DIRECT_PROBE_ENV, Some("simulated direct probe env failure"));
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        trigger_direct_play(window, PROBE_FAIL_URL, cx);
    })
    .expect("start direct remote probe override failure open");
    cx.run_until_parked();
    set_env(DIRECT_PROBE_ENV, Some("ok"));
    vistora::test_api::test_wait_for_live_range_proxy_sessions(baseline_proxies);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        let note = state.player_state().error_note.clone().unwrap_or_default();
        assert!(
            note.contains("simulated direct probe env failure"),
            "error detail: {note:?}"
        );
        assert!(!state.test_embedded_session_started());
        assert!(!state.test_served_session_live());
        assert!(!state.test_source_proxy_present());
        assert_eq!(
            vistora::test_api::test_live_range_proxy_sessions(),
            baseline_proxies
        );
    })
    .expect("assert direct probe override failure state");
}

pub(super) fn served_remote_direct_cleanup_flow(cx: &mut TestAppContext) {
    set_env(WEBVIEW_OK_ENV, Some("1"));
    set_env(PROBE_ERROR_ENV, None);
    let baseline_proxies = vistora::test_api::test_live_range_proxy_sessions();
    let (handle, view) = open_shell_window(cx);
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_queue_serve_outcome("serving", SERVED_URL);
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        trigger_direct_play(window, MAGNET_QUERY, cx);
    })
    .expect("start served direct remote play");
    cx.run_until_parked();
    set_env(WEBVIEW_OK_ENV, None);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert!(
            state.test_embedded_session_started(),
            "served direct remote starts the embedded session"
        );
        assert!(
            state.test_served_session_live(),
            "served direct remote retains the served handle"
        );
        assert!(
            state.test_source_proxy_present(),
            "served direct remote stores the source proxy"
        );
        assert_eq!(
            vistora::test_api::test_live_range_proxy_sessions(),
            baseline_proxies + 1,
            "served direct remote owns one live proxy session"
        );
    })
    .expect("assert served direct remote open state");
    close_player_via_home(cx, handle, &view, baseline_proxies);
}
