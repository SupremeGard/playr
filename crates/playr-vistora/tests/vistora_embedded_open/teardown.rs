use std::path::{Path, PathBuf};

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle};

use playr_vistora::test_api::{Page, VistoraView};

use super::{
    WEBVIEW_OK_ENV, WRITE_ERROR_ENV, assert_visible, history_titles, open_shell_window, set_env,
};

const FAIL_TITLE: &str = "Embedded Teardown Fail";
const FAIL_URL: &str = "https://example.com/embedded-teardown-fail.mp4";
const BUILD_FAIL_TITLE: &str = "Embedded Build Fail";
const BUILD_FAIL_URL: &str = "https://example.com/embedded-build-fail.mp4";

type ShellHandle = WindowHandle<Root>;

fn assert_resources_seeded(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    remux_path: &Path,
    html_path: &Path,
    subtitle_path: &Path,
) {
    cx.update(|cx| {
        let state = view.read(cx);
        assert!(
            state.test_progressive_stream_live(),
            "progressive stream live"
        );
        assert!(
            state.test_progressive_monitor_present(),
            "progressive monitor task stored"
        );
        assert!(
            state.test_progressive_timeline_present(),
            "progressive timeline installed"
        );
        assert!(
            state.test_remux_state_tracked(),
            "remux cancel/path tracked"
        );
        assert!(state.test_served_session_live(), "served session live");
        assert!(
            state.test_served_live_stats_present(),
            "served live stats retained"
        );
        assert!(
            state.test_source_proxy_present(),
            "source proxy retained for failed-open cleanup"
        );
        assert!(state.test_pending_serve_live(), "pending serve still live");
        assert!(state.test_embedded_polling(), "embedded poller active");
        assert!(
            state.test_embedded_ipc_rx_present(),
            "embedded IPC receiver retained"
        );
        assert!(
            state.test_tracked_player_html_present(),
            "tracked player HTML retained"
        );
        assert!(
            state.test_tracked_player_subtitle_present(),
            "tracked player subtitle retained"
        );
    });
    assert!(
        remux_path.exists(),
        "remux fixture exists: {}",
        remux_path.display()
    );
    assert!(
        html_path.exists(),
        "HTML fixture exists: {}",
        html_path.display()
    );
    assert!(
        subtitle_path.exists(),
        "subtitle fixture exists: {}",
        subtitle_path.display()
    );
}

fn assert_resources_cleaned(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    paths: (&Path, &Path, &Path),
    expected_generation: u64,
) {
    let (remux_path, html_path, subtitle_path) = paths;
    cx.update(|cx| {
        let state = view.read(cx);
        assert!(
            !state.test_progressive_stream_live(),
            "progressive stream shut down"
        );
        assert!(
            !state.test_progressive_monitor_present(),
            "progressive monitor task dropped"
        );
        assert!(
            !state.test_progressive_timeline_present(),
            "progressive timeline cleared"
        );
        assert!(
            state.test_remux_cleaned(),
            "remux cancel/path cleared and cancel token cancelled"
        );
        assert!(
            !state.test_served_session_live(),
            "served session handle cleared"
        );
        assert!(
            !state.test_served_live_stats_present(),
            "served live stats cleared"
        );
        assert!(
            !state.test_source_proxy_present(),
            "source proxy stopped on failed-open cleanup"
        );
        assert!(!state.test_embedded_polling(), "embedded poller stopped");
        assert!(
            !state.test_embedded_ipc_rx_present(),
            "embedded IPC receiver dropped"
        );
        assert!(
            state.test_pending_serve_cleaned(),
            "pending serve cleared, cancelled, and task dropped"
        );
        assert!(
            !state.test_tracked_player_html_present(),
            "tracked player HTML cleared"
        );
        assert!(
            !state.test_tracked_player_subtitle_present(),
            "tracked player subtitle cleared"
        );
        assert_eq!(
            state.test_serve_generation(),
            expected_generation,
            "failed open bumps serve generation once"
        );
    });
    assert!(
        !remux_path.exists(),
        "remux temp output removed: {}",
        remux_path.display()
    );
    assert!(
        remux_path.parent().is_some_and(|dir| !dir.exists()),
        "remux temp dir removed"
    );
    assert!(
        !html_path.exists(),
        "stale tracked HTML removed: {}",
        html_path.display()
    );
    assert!(
        !subtitle_path.exists(),
        "stale tracked subtitle removed: {}",
        subtitle_path.display()
    );
}

fn arm_failure_resources(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
) -> (u64, u64, PathBuf, PathBuf, PathBuf) {
    let old_generation = cx.update(|cx| view.read(cx).test_serve_generation());
    let stale_session = cx.update(|cx| view.read(cx).test_embedded_session_generation());
    let (remux_path, html_path, subtitle_path) = cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.test_seed_embedded_open_failure_resources(cx)
        })
    });
    assert_resources_seeded(cx, view, &remux_path, &html_path, &subtitle_path);
    (
        old_generation,
        stale_session,
        remux_path,
        html_path,
        subtitle_path,
    )
}

fn html_write_failure_stage(
    cx: &mut TestAppContext,
    state_root: &Path,
    slug: &str,
    handle: ShellHandle,
    view: &Entity<VistoraView>,
) {
    set_env(WEBVIEW_OK_ENV, None);
    set_env(WRITE_ERROR_ENV, None);
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_seed_live_embedded_session_state("Old Live", 120.0);
        });
    });
    set_env(WRITE_ERROR_ENV, Some("simulated disk full"));
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.test_spawn_embedded_open(FAIL_TITLE, FAIL_URL, window, cx);
        });
    })
    .expect("spawn embedded open before HTML write failure");
    let (old_generation, stale_session, remux_path, html_path, subtitle_path) =
        arm_failure_resources(cx, view);
    cx.run_until_parked();
    set_env(WRITE_ERROR_ENV, None);
    assert_resources_cleaned(
        cx,
        view,
        (&remux_path, &html_path, &subtitle_path),
        old_generation + 1,
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(FAIL_TITLE));
        let ui = state.player_state();
        assert!(!ui.buffering, "failed HTML write stops the spinner");
        let note = ui.error_note.clone().unwrap_or_default();
        assert!(
            note.contains("Couldn’t prepare embedded player"),
            "prepare error note: {note:?}"
        );
        assert!(
            note.contains("simulated disk full"),
            "error detail: {note:?}"
        );
        assert!(!state.test_embedded_session_started());
        assert!(!state.test_embedded_completed());
        assert_visible(
            window,
            "player-retry",
            "Retry offered after failed Open cleanup",
        );
        view.update(cx, |view, cx| {
            view.test_apply_polled_snapshot_for_session(stale_session, 120.0, window, cx);
        });
        window.render_frame(cx);
        let after = view.read(cx);
        assert_eq!(
            after.player_state().error_note.as_deref(),
            Some(note.as_str()),
            "stale poll snapshot cannot overwrite the failure note"
        );
        assert!(!after.player_state().buffering);
        assert_eq!(after.player_state().position_secs, 0.0);
    })
    .expect("assert HTML-write failure cleanup state");
    let titles = history_titles(state_root, slug);
    assert!(
        !titles.iter().any(|title| title == FAIL_TITLE),
        "failed media adds no history: {titles:?}"
    );
}

fn retry_success_stage(cx: &mut TestAppContext, handle: ShellHandle, view: &Entity<VistoraView>) {
    set_env(WEBVIEW_OK_ENV, Some("1"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-retry", cx);
        window.render_frame(cx);
    })
    .expect("click Retry after failed embedded open");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(FAIL_TITLE));
        assert!(
            state.test_embedded_session_started(),
            "Retry starts a fresh embedded session"
        );
        assert_eq!(
            state.player_state().error_note,
            None,
            "Retry clears the prepare error"
        );
        assert!(state.player_state().can_embed);
        assert!(!state.test_progressive_stream_live());
        assert!(!state.test_progressive_timeline_present());
        assert!(!state.test_progressive_monitor_present());
        assert!(state.test_remux_cleaned());
    })
    .expect("assert Retry success");
}

fn webview_build_failure_stage(
    cx: &mut TestAppContext,
    state_root: &Path,
    slug: &str,
    handle: ShellHandle,
    view: &Entity<VistoraView>,
) {
    set_env(WEBVIEW_OK_ENV, None);
    set_env(WRITE_ERROR_ENV, None);
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.test_spawn_embedded_open(BUILD_FAIL_TITLE, BUILD_FAIL_URL, window, cx);
        });
    })
    .expect("spawn embedded open before WebView build failure");
    let (old_generation, _stale_session, remux_path, html_path, subtitle_path) =
        arm_failure_resources(cx, view);
    cx.run_until_parked();
    assert_resources_cleaned(
        cx,
        view,
        (&remux_path, &html_path, &subtitle_path),
        old_generation + 1,
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(BUILD_FAIL_TITLE));
        let ui = state.player_state();
        assert!(!ui.can_embed, "WebView build failure shows fallback page");
        let note = ui.embed_note.as_deref().unwrap_or_default();
        assert!(
            note.contains("the integrated player couldn't be started"),
            "fallback note: {note:?}"
        );
        assert!(!ui.buffering);
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Embedded player unavailable")),
            "status: {:?}",
            state.status_text()
        );
    })
    .expect("assert WebView-build failure cleanup state");
    let titles = history_titles(state_root, slug);
    assert!(
        !titles.iter().any(|title| title == BUILD_FAIL_TITLE),
        "failed WebView build adds no history: {titles:?}"
    );
}

pub(super) fn failed_open_cleanup_flow(cx: &mut TestAppContext, state_root: &Path, slug: &str) {
    let (handle, view) = open_shell_window(cx);
    html_write_failure_stage(cx, state_root, slug, handle, &view);
    retry_success_stage(cx, handle, &view);
    webview_build_failure_stage(cx, state_root, slug, handle, &view);
}
