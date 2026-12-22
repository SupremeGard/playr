//! Focused regressions for the off-thread embedded-player HTML open path:
//! completion must preserve focused header search and navigation destinations,
//! and a slow/failed HTML write must leave a clean pending/error session so
//! stale polls, close, and Retry cannot corrupt state or record bogus history.
#![cfg(feature = "vistora-tests")]

use std::path::Path;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ElementId, Entity, TestAppContext, WindowHandle, px, size};
use playr_vistora::test_api::profile_service::{self, Avatar};
use playr_vistora::test_api::{Page, VistoraView, bind_keys, theme};
use serde_json::Value;

#[path = "vistora_embedded_open/proxy_flows.rs"]
mod proxy_flows;
#[path = "vistora_embedded_open/teardown.rs"]
mod teardown;

const FOCUS_URL: &str = "https://example.com/embedded-focus.mp4";
const NAV_URL: &str = "https://example.com/embedded-nav.mp4";
const CLOSE_URL: &str = "https://example.com/embedded-close.mp4";
const FAIL_URL: &str = "https://example.com/embedded-fail.mp4";

const WEBVIEW_OK_ENV: &str = "PLAYR_TEST_EMBEDDED_WEBVIEW_OK";
const WRITE_ERROR_ENV: &str = "PLAYR_TEST_EMBEDDED_HTML_WRITE_ERROR";
const DIRECT_PROBE_ENV: &str = "PLAYR_TEST_DIRECT_REMOTE_PROBE";

type ShellWindow = WindowHandle<Root>;

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env mutation unsafe; the single sequential test mutates hooks only on its test thread between flows"
)]
fn set_env(key: &str, value: Option<&str>) {
    // SAFETY: this binary's single sequential test performs every env read
    // and mutation on its test thread; GPUI's TestDispatcher runs app tasks
    // cooperatively there, and this helper is called only between flows when
    // no pending task reads the hook.
    unsafe {
        match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }
}

fn open_shell_window(cx: &mut TestAppContext) -> (ShellWindow, Entity<VistoraView>) {
    let mut content: Option<Entity<VistoraView>> = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        let view = cx.new(|cx| VistoraView::new(window, cx));
        content = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    (handle, content.expect("window builder ran"))
}

fn assert_visible(window: &gpui_kit::Window, id: &str, message: &str) {
    assert!(
        window
            .find_all(ElementId::from(id.to_owned()))
            .iter()
            .any(gpui_kit::test::ElementSnapshot::visible),
        "{message}; id: {id:?}"
    );
}

fn trigger_direct_play(window: &mut gpui_kit::Window, query: &str, cx: &mut gpui_kit::App) {
    window.render_frame(cx);
    window.click("search-input", cx);
    window.render_frame(cx);
    window.input(query, cx);
    window.render_frame(cx);
    window.press("enter", cx);
    window.render_frame(cx);
}

fn history_titles(state_root: &Path, slug: &str) -> Vec<String> {
    let path = state_root
        .join("playr")
        .join("profiles")
        .join(slug)
        .join("history.json");
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    value
        .get("entries")
        .and_then(Value::as_array)
        .map_or_default(|entries| {
            entries
                .iter()
                .filter_map(|entry| entry.get("title").and_then(Value::as_str))
                .map(str::to_string)
                .collect()
        })
}

fn focus_preserved_flow(cx: &mut TestAppContext) {
    let (handle, view) = open_shell_window(cx);
    set_env(WEBVIEW_OK_ENV, Some("1"));
    cx.update_window(handle.into(), |_, window, cx| {
        trigger_direct_play(window, FOCUS_URL, cx);
    })
    .expect("start async open before refocusing search");
    let mut typed_value = String::new();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("search-input", cx);
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "header search focuses while the HTML write is pending"
        );
        let before = view.read(cx).search_input().read(cx).value().to_string();
        window.input("x", cx);
        window.render_frame(cx);
        let after = view.read(cx).search_input().read(cx).value().to_string();
        assert_ne!(
            after, before,
            "typing reaches the focused search field before completion"
        );
        assert!(after.contains('x'), "typed character preserved: {after:?}");
        typed_value = after;
        assert_visible(
            window,
            "search-panel",
            "search panel is open before completion",
        );
    })
    .expect("arm focused search during async open");
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player, "the open path enters Player");
        assert!(
            state.player_state().buffering,
            "pending open keeps the loading state"
        );
    });
    cx.run_until_parked();
    set_env(WEBVIEW_OK_ENV, None);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(FOCUS_URL));
        assert!(
            state.test_embedded_session_started(),
            "completion starts the embedded session"
        );
        assert!(
            state.test_source_proxy_present(),
            "direct remote embedded open stores the source proxy"
        );
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "async completion must not steal header-search focus"
        );
        assert_visible(
            window,
            "search-panel",
            "search panel stays open after async completion",
        );
        assert_eq!(
            state.search_input().read(cx).value(),
            typed_value,
            "search typing is preserved across completion"
        );
    })
    .expect("assert focus preserved after completion");
    cx.run_until_parked();
}

fn navigation_page_preserved_flow(cx: &mut TestAppContext) {
    let (handle, view) = open_shell_window(cx);
    set_env(WEBVIEW_OK_ENV, Some("1"));
    cx.update_window(handle.into(), |_, window, cx| {
        trigger_direct_play(window, NAV_URL, cx);
    })
    .expect("start async open before navigation");
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(NAV_URL));
    });
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_set_page_for_async_open(Page::Home);
        });
    });
    cx.run_until_parked();
    set_env(WEBVIEW_OK_ENV, None);
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Home,
            "async embedded-open completion must not yank the page back to Player"
        );
        assert_eq!(
            state.player_media_title(),
            Some(NAV_URL),
            "the successor session updates while the navigated page stays put"
        );
        assert_eq!(state.player_state().title, NAV_URL);
        assert!(state.player_state().can_embed);
        assert!(state.test_embedded_session_started());
    });
    cx.run_until_parked();
}

#[expect(
    clippy::too_many_lines,
    reason = "one sequential flow exercises pending navigation, stale snapshots, and stale proxy cleanup"
)]
fn close_during_pending_open_flow(cx: &mut TestAppContext, state_root: &Path) {
    set_env(WEBVIEW_OK_ENV, None);
    set_env(WRITE_ERROR_ENV, None);
    let baseline_proxies = playr_vistora::test_api::test_live_range_proxy_sessions();
    let (handle, view) = open_shell_window(cx);
    let old_generation = cx.update(|cx| view.read(cx).test_embedded_session_generation());
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_seed_live_embedded_session_state("Old Live", 120.0);
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        trigger_direct_play(window, CLOSE_URL, cx);
    })
    .expect("start slow async open over prior live session");
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(CLOSE_URL));
        assert!(state.player_state().buffering);
        assert!(
            !state.test_embedded_session_started(),
            "pending open clears the prior session start"
        );
        assert!(
            !state.test_embedded_completed(),
            "pending open clears the prior completion latch"
        );
        assert!(
            !state.test_embedded_polling(),
            "pending open terminates the prior poller"
        );
        assert!(
            !state.test_embedded_ipc_rx_present(),
            "pending open drops the prior IPC receiver"
        );
        assert!(
            !state.test_served_session_live(),
            "pending open closes the prior served session handle"
        );
        assert!(
            state.test_embedded_session_generation() > old_generation,
            "pending open bumps the embedded session generation"
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.test_apply_polled_snapshot_for_session(old_generation, 120.0, window, cx);
        });
        view.update(cx, |view, cx| {
            view.test_apply_ipc_message_for_session(
                old_generation,
                "vistora-fullscreen",
                window,
                cx,
            );
        });
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(
            state.player_state().position_secs,
            0.0,
            "a stale poll snapshot cannot mutate the pending open"
        );
        assert!(
            state.player_state().buffering,
            "a stale poll snapshot cannot clear the pending spinner"
        );
        assert!(
            !state.player_is_fullscreen(),
            "stale IPC cannot mutate the pending open"
        );
    })
    .expect("stale snapshot and IPC during pending open");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("header-logo", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).page(),
            Page::Home,
            "navigation away during the async write stays respected"
        );
    })
    .expect("navigate away while HTML write is pending");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Home);
        assert_eq!(
            state.player_media_title(),
            None,
            "pending embedded open is canceled by navigation away"
        );
        assert!(
            !state.test_source_proxy_present(),
            "stale remote prep drops its proxy without opening"
        );
        assert_eq!(
            playr_vistora::test_api::test_live_range_proxy_sessions(),
            baseline_proxies,
            "stale remote prep leaves no live proxy session"
        );
    });
    let titles = history_titles(state_root, "embedded-close");
    assert!(
        !titles.iter().any(|title| title == CLOSE_URL),
        "closing during a pending open must not record new-media history: {titles:?}"
    );
    cx.run_until_parked();
}

#[expect(
    clippy::too_many_lines,
    reason = "one sequential flow covers HTML-write failure cleanup, stale snapshot rejection, and retry"
)]
fn failed_html_write_flow(cx: &mut TestAppContext) {
    set_env(WEBVIEW_OK_ENV, None);
    let baseline_proxies = playr_vistora::test_api::test_live_range_proxy_sessions();
    let (handle, view) = open_shell_window(cx);
    let old_generation = cx.update(|cx| view.read(cx).test_embedded_session_generation());
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_seed_live_embedded_session_state("Old Live", 120.0);
        });
    });
    set_env(WRITE_ERROR_ENV, Some("simulated disk full"));
    cx.update_window(handle.into(), |_, window, cx| {
        trigger_direct_play(window, FAIL_URL, cx);
    })
    .expect("start async open with forced HTML write failure");
    cx.run_until_parked();
    set_env(WRITE_ERROR_ENV, None);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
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
        assert!(
            !state.test_embedded_session_started(),
            "failed open leaves no prior session start"
        );
        assert!(!state.test_embedded_completed());
        assert!(!state.test_embedded_polling());
        assert!(!state.test_embedded_ipc_rx_present());
        assert!(!state.test_served_session_live());
        assert!(
            !state.test_source_proxy_present(),
            "failed embedded open drops the source proxy"
        );
        assert_eq!(
            playr_vistora::test_api::test_live_range_proxy_sessions(),
            baseline_proxies,
            "failed embedded open leaves no live proxy session"
        );
        assert_visible(
            window,
            "player-retry",
            "Retry offered after prepare failure",
        );
        view.update(cx, |view, cx| {
            view.test_apply_polled_snapshot_for_session(old_generation, 120.0, window, cx);
        });
        window.render_frame(cx);
        let after = view.read(cx);
        assert_eq!(
            after.player_state().error_note.as_deref(),
            Some(note.as_str()),
            "a stale poll snapshot must not overwrite the prepare error note"
        );
        assert!(!after.player_state().buffering);
        assert_eq!(
            after.player_state().position_secs,
            0.0,
            "a stale poll snapshot must not seed a position into the failed open"
        );
    })
    .expect("assert failed HTML write state");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-retry", cx);
        window.render_frame(cx);
    })
    .expect("click Retry");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(
            state.player_media_title(),
            Some(FAIL_URL),
            "Retry reissues playback for the failed new media"
        );
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Embedded player unavailable")),
            "retry re-runs the embedded open path; status={:?}",
            state.status_text()
        );
        let note = state.player_state().error_note.clone().unwrap_or_default();
        assert!(
            !note.contains("simulated disk full"),
            "the prepare error is replaced by the retried open result: {note:?}"
        );
    })
    .expect("assert Retry reissued new playback");
    cx.run_until_parked();
}

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env::set_var unsafe; the single sequential test mutates env only on its test thread"
)]
#[gpui_kit::test]
fn async_embedded_open_preserves_focus_navigation_and_session_state(cx: &mut TestAppContext) {
    let state = tempfile::tempdir().expect("state tempdir");
    let library = tempfile::tempdir().expect("library tempdir");
    // SAFETY: this binary's single sequential test performs every env read
    // and mutation on its test thread; GPUI's TestDispatcher runs app tasks
    // cooperatively there. These config vars are set once before any view or
    // task exists, and the test hooks are later changed only via `set_env`
    // between flows.
    unsafe {
        std::env::set_var("XDG_STATE_HOME", state.path());
        std::env::set_var("PLAYR_LIBRARY", library.path());
        std::env::set_var("PLAYR_PROFILE", "");
        std::env::remove_var("TMDB_API_KEY");
    }
    set_env(WEBVIEW_OK_ENV, None);
    set_env(WRITE_ERROR_ENV, None);
    set_env(DIRECT_PROBE_ENV, Some("ok"));
    cx.update(|cx| {
        playr_vistora::test_api::ensure_tls_provider_for_test();
        gpui_kit::init(cx);
        theme::apply(cx);
        bind_keys(cx);
    });
    for (slug, name) in [
        ("embedded-focus", "Embedded Focus Tester"),
        ("embedded-nav", "Embedded Nav Tester"),
        ("embedded-close", "Embedded Close Tester"),
        ("embedded-fail", "Embedded Fail Tester"),
        ("embedded-teardown", "Embedded Teardown Tester"),
        ("embedded-proxy", "Embedded Proxy Tester"),
        ("embedded-probe-fail", "Embedded Probe Fail Tester"),
        ("embedded-served", "Embedded Served Tester"),
    ] {
        profile_service::create(Some(state.path()), slug, name, Avatar::Orbit)
            .expect("create embedded-open profile");
    }

    profile_service::set_default(Some(state.path()), "embedded-focus")
        .expect("select embedded-focus");
    focus_preserved_flow(cx);

    profile_service::set_default(Some(state.path()), "embedded-nav").expect("select embedded-nav");
    navigation_page_preserved_flow(cx);

    profile_service::set_default(Some(state.path()), "embedded-close")
        .expect("select embedded-close");
    close_during_pending_open_flow(cx, state.path());

    profile_service::set_default(Some(state.path()), "embedded-fail")
        .expect("select embedded-fail");
    failed_html_write_flow(cx);
    cx.run_until_parked();

    profile_service::set_default(Some(state.path()), "embedded-teardown")
        .expect("select embedded-teardown");
    teardown::failed_open_cleanup_flow(cx, state.path(), "embedded-teardown");
    cx.run_until_parked();

    profile_service::set_default(Some(state.path()), "embedded-proxy")
        .expect("select embedded-proxy");
    proxy_flows::remote_proxy_close_flow(cx);

    profile_service::set_default(Some(state.path()), "embedded-probe-fail")
        .expect("select embedded-probe-fail");
    proxy_flows::probe_failure_flow(cx);

    profile_service::set_default(Some(state.path()), "embedded-served")
        .expect("select embedded-served");
    proxy_flows::served_remote_direct_cleanup_flow(cx);
}
