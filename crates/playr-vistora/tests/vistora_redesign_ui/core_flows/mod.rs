mod explore;
mod explore_filters;
mod mock;
mod search;
mod tv_play;

use std::path::Path;
use std::time::{Duration, Instant};

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, ElementId, Entity, TestAppContext, Window, WindowHandle};
use playr_vistora::test_api::{Page, VistoraView};

use self::mock::MockServer;
use super::seed;
use super::support::{
    advance_clock, assert_id_visible, assert_single_player_back, open_shell_window_sized,
    scroll_until_visible, set_process_env,
};

pub(super) type ShellWindow = WindowHandle<Root>;
pub(super) const WAIT: Duration = Duration::from_secs(5);
pub(super) const DIRECT_MP4_URL: &str = "https://example.com/core-direct.mp4";

pub fn core_flows(
    cx: &mut TestAppContext,
    state_root: &Path,
    movies_library: &Path,
    tv_library: &Path,
    seeded_library: &Path,
) {
    let mock = MockServer::start();
    let tv_cache = tempfile::tempdir().expect("core TVMaze cache tempdir");
    set_loopback_env(&mock, tv_cache.path());
    seed::seed_core_movies_profile(state_root, "movies-tmdb", movies_library);
    explore::run(cx, state_root, movies_library, &mock);
    seed::seed_core_tv_profile(state_root, "tv", tv_library);
    tv_play::run(cx, state_root, tv_library, &mock);
    seed::seed_core_search_profile(state_root, "shell", seeded_library);
    search::run(cx, state_root, seeded_library, &mock);
    clear_loopback_env();
    seed::select_profile(state_root, "");
}

pub(super) fn set_loopback_env(mock: &MockServer, tv_cache: &Path) {
    let base = mock.base();
    set_process_env(
        "PLAYR_KNABEN_URL",
        Some(&format!("{base}/knaben/v2/search")),
    );
    set_process_env(
        "PLAYR_YTS_URL",
        Some(&format!("{base}/yts/list_movies.json")),
    );
    set_process_env(
        "PLAYR_ARCHIVE_API",
        Some(&format!("{base}/archive/advancedsearch.php")),
    );
    set_process_env(
        "PLAYR_ARCHIVE_METADATA",
        Some(&format!("{base}/archive/metadata")),
    );
    set_process_env("PLAYR_TMDB_API", Some(&format!("{base}/tmdb/3")));
    set_process_env(
        "PLAYR_WIKIPEDIA_API",
        Some(&format!("{base}/wiki/w/api.php")),
    );
    set_process_env("PLAYR_TVMAZE_API", Some(base));
    set_process_env(
        "PLAYR_TVMAZE_CACHE_DIR",
        Some(&tv_cache.display().to_string()),
    );
    set_process_env("PLAYR_TEST_ARTWORK_HOOK", Some("1"));
}

pub(super) fn clear_loopback_env() {
    for key in [
        "PLAYR_KNABEN_URL",
        "PLAYR_YTS_URL",
        "PLAYR_ARCHIVE_API",
        "PLAYR_ARCHIVE_METADATA",
        "PLAYR_TMDB_API",
        "PLAYR_WIKIPEDIA_API",
        "PLAYR_TVMAZE_API",
        "PLAYR_TVMAZE_CACHE_DIR",
        "PLAYR_TEST_ARTWORK_HOOK",
        "PLAYR_TEST_ARTWORK_DELAY_MS",
    ] {
        set_process_env(key, None);
    }
}

pub(super) fn wait_until<F>(cx: &mut TestAppContext, timeout: Duration, mut predicate: F) -> bool
where
    F: FnMut(&mut TestAppContext) -> bool,
{
    let start = Instant::now();
    loop {
        let _ = cx.executor().tick();
        if predicate(cx) {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(super) fn wait_for_id(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    id: &str,
    timeout: Duration,
) {
    let element = ElementId::from(id.to_owned());
    let seen = wait_until(cx, timeout, |cx| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.try_find(element.clone()).is_some()
        })
        .unwrap_or(false)
    });
    assert!(seen, "element {id} did not appear within {timeout:?}");
}

pub(super) fn wait_for_episodes_finished(cx: &mut TestAppContext, view: &Entity<VistoraView>) {
    let finished = wait_until(cx, WAIT, |cx| {
        cx.update(|cx| view.read(cx).details_episodes_finished())
    });
    assert!(finished, "details episode lookup did not finish");
}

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

pub(super) fn deliver_serve(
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

pub(super) fn reset_serve(cx: &mut TestAppContext, view: &Entity<VistoraView>) {
    cx.update(|cx| {
        view.update(cx, |view, _| view.test_reset_serve_outcomes());
    });
}

pub(super) fn assert_player_loading(
    window: &Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    title: &str,
) {
    let state = view.read(cx);
    assert_eq!(
        state.page(),
        Page::Player,
        "play enters the Player loading state"
    );
    assert_eq!(state.player_media_title(), Some(title));
    let ui = state.player_state();
    assert!(ui.buffering, "pending serve shows buffering for {title}");
    assert_eq!(ui.error_note, None, "pending serve is not an error state");
    assert_eq!(ui.title, title);
    assert_id_visible(window, "player-back", "Back available while pending");
    assert_single_player_back(window, "pending Player");
}

pub(super) fn click_visible_expect_loading(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
    id: &str,
    title: &str,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, id);
        window.click(ElementId::from(id.to_owned()), cx);
        window.render_frame(cx);
        assert_player_loading(window, view, cx, title);
    })
    .expect("update_window failed");
}

pub(super) fn deliver_failed_serve(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    title: &str,
) {
    cx.run_until_parked();
    deliver_serve(
        cx,
        view,
        "failed_no_match",
        &format!("no match for \"{title}\""),
    );
    advance_clock(cx, Duration::from_millis(60));
}

pub(super) fn assert_player_failed_no_source(
    window: &Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    title: &str,
) {
    let state = view.read(cx);
    assert_eq!(state.page(), Page::Player, "failed serve stays on Player");
    assert!(!state.player_state().buffering, "failed serve never hangs");
    let note = state.player_state().error_note.as_deref().unwrap_or("");
    let expected = format!("No playable source found for “{title}”");
    assert!(note.contains(&expected), "no-source note: {note:?}");
    assert!(note.contains("Try a different title"), "note: {note:?}");
    assert!(
        state
            .status_text()
            .is_some_and(|text| text.contains("No playable source found")),
        "status mirrors failure: {:?}",
        state.status_text()
    );
    assert_id_visible(window, "player-retry", "Retry visible after failure");
    assert_id_visible(window, "player-back", "Back visible after failure");
    assert_single_player_back(window, "failed Player");
}

pub(super) fn click_retry_expect_loading(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
    title: &str,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-retry", cx);
        window.render_frame(cx);
        assert_player_loading(window, view, cx, title);
    })
    .expect("update_window failed");
}

pub(super) fn assert_player_serving_fallback(
    window: &Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    title: &str,
) {
    let state = view.read(cx);
    assert_eq!(state.page(), Page::Player);
    assert_eq!(state.player_media_title(), Some(title));
    assert!(
        !state.player_state().can_embed,
        "headless mp4 Serving outcome runs the open path"
    );
    assert!(
        state
            .status_text()
            .is_some_and(|text| text.contains("Embedded player unavailable")),
        "player open path ran; status={:?}",
        state.status_text()
    );
    assert_single_player_back(window, "serving fallback Player");
}

pub(super) fn back_from_player(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
    expected_page: Page,
    context: &str,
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
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            expected_page,
            "{context}; status={:?}",
            state.status_text()
        );
        assert_eq!(state.player_media_title(), None);
    })
    .expect("update_window failed");
}

pub(super) fn open_shell(cx: &mut TestAppContext) -> (ShellWindow, Entity<VistoraView>) {
    open_shell_window_sized(cx, 1280., 900.)
}
