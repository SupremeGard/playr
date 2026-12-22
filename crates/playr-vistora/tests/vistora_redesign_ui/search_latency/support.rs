use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window};
use playr_vistora::test_api::{SearchState, VistoraView};

use super::mock::MockServer;
use crate::support::{click_id, open_shell_window, set_process_env};

pub(super) fn poll_state<F>(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    timeout: Duration,
    mut matched: F,
) -> (SearchState, Duration)
where
    F: FnMut(&SearchState) -> bool,
{
    let start = Instant::now();
    loop {
        let worked = cx.executor().tick();
        let state = cx.update(|cx| view.read(cx).search_state().clone());
        if matched(&state) || start.elapsed() >= timeout {
            return (state, start.elapsed());
        }
        if !worked {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

pub(super) fn poll_ready(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    query: &str,
    timeout: Duration,
) -> (SearchState, Duration) {
    poll_state(
        cx,
        view,
        timeout,
        |state| matches!(state, SearchState::Ready { query: ready, .. } if ready == query),
    )
}

pub(super) fn wait_for_request_count(
    cx: &mut TestAppContext,
    server: &MockServer,
    needle: &str,
    timeout: Duration,
) -> bool {
    let start = Instant::now();
    loop {
        let worked = cx.executor().tick();
        if server.count(needle) >= 1 {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        if !worked {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

pub(super) fn settle_search(cx: &mut TestAppContext, wait: Duration) {
    let start = Instant::now();
    while start.elapsed() < wait {
        cx.executor().tick();
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.run_until_parked();
}

pub(super) fn hold_enrichment(state_root: &Path, name: &str) -> PathBuf {
    let path = state_root.join(name);
    std::fs::write(&path, b"hold").expect("write enrichment hold file");
    set_process_env(
        "PLAYR_TEST_ENRICH_HOLD_FILE",
        Some(&path.display().to_string()),
    );
    path
}

pub(super) fn release_enrichment(path: &Path) {
    let _ = std::fs::remove_file(path);
    set_process_env("PLAYR_TEST_ENRICH_HOLD_FILE", None);
}

pub(super) fn clear_input(window: &mut Window, query_chars: usize, cx: &mut App) {
    for _ in 0..query_chars {
        window.press("backspace", cx);
    }
}

pub(super) fn open_and_type(
    cx: &mut TestAppContext,
    query: &str,
) -> (
    gpui_kit::WindowHandle<gpui_kit::base::Root>,
    Entity<VistoraView>,
) {
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-k", cx);
        window.render_frame(cx);
        click_id(window, cx, "palette-item-go-search");
        window.render_frame(cx);
        click_id(window, cx, "search-page-input");
        window.input(query, cx);
        window.press("enter", cx);
    })
    .expect("submit search query");
    (handle, view)
}
