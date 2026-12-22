use std::path::Path;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, Pixels, TestAppContext, Window, WindowHandle, px, size};
use playr_vistora::test_api::{Page, VistoraView};

use super::seed;
use super::support::{
    assert_id_absent, assert_id_visible, click_id, element_bounds, open_shell_window,
};

const LAYOUT_URL: &str = "https://example.com/player-fullscreen-layout.mp4";
const COMPOSITOR_EXIT_URL: &str = "https://example.com/player-fullscreen-compositor-exit.mp4";
const EXTERNAL_ENTRY_URL: &str = "https://example.com/player-fullscreen-external-entry.mp4";

pub fn player_fullscreen_flow(cx: &mut TestAppContext, state_root: &Path) {
    fullscreen_layout_flow(cx, state_root);
    compositor_exit_inversion_flow(cx, state_root);
    external_entry_inversion_flow(cx, state_root);
}

fn open_live_player_window(
    cx: &mut TestAppContext,
    state_root: &Path,
    url: &str,
) -> (WindowHandle<Root>, Entity<VistoraView>) {
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.input(url, cx);
        window.press("enter", cx);
    })
    .expect("enter Player failed");
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.test_seed_live_embedded_session_state("Fullscreen Layout", 12.0);
            cx.notify();
        });
    });
    cx.run_until_parked();
    (handle, view)
}

fn pause_for_stable_chrome(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    window.render_frame(cx);
    window.press("k", cx);
    window.render_frame(cx);
    let state = view.read(cx);
    assert_eq!(state.page(), Page::Player, "seeded flow stays on Player");
    assert!(state.player_state().can_embed, "seeded live player embeds");
    assert!(
        !state.player_state().playing,
        "paused so fullscreen chrome stays visible while inspecting layout"
    );
    assert!(
        state.player_state().chrome_progress >= 1.0,
        "control bar chrome is fully visible"
    );
}

fn assert_pixels_close(actual: Pixels, expected: Pixels, context: &str) {
    assert!(
        (actual - expected).abs() <= px(1.0),
        "{context}: expected {expected:?}, got {actual:?}"
    );
}

fn assert_windowed_video_between_chrome(window: &Window, context: &str) {
    assert_id_visible(
        window,
        "title-bar",
        &format!("{context}: title bar visible"),
    );
    assert_id_visible(
        window,
        "player-back",
        &format!("{context}: control bar visible"),
    );
    let viewport = window.viewport_size();
    let title = element_bounds(window, "title-bar");
    let video = element_bounds(window, "player-video");
    let back = element_bounds(window, "player-back");
    assert!(
        video.top() >= title.bottom() - px(1.0),
        "{context}: video starts below title bar; title={title:?} video={video:?}"
    );
    assert!(
        video.bottom() <= back.top() + px(1.0),
        "{context}: windowed bar sits below video; video={video:?} back={back:?}"
    );
    assert!(
        video.size.height < viewport.height,
        "{context}: windowed video is shorter than viewport; video={video:?} viewport={viewport:?}"
    );
    assert!(
        video.bottom() <= viewport.height + px(1.0),
        "{context}: windowed video fits viewport; video={video:?} viewport={viewport:?}"
    );
}

fn assert_fullscreen_video_matches_viewport(window: &Window, context: &str) {
    let viewport = window.viewport_size();
    let video = element_bounds(window, "player-video");
    assert_pixels_close(video.top(), px(0.), &format!("{context}: video top"));
    assert_pixels_close(
        video.bottom(),
        viewport.height,
        &format!("{context}: video bottom"),
    );
    assert_pixels_close(
        video.size.width,
        viewport.width,
        &format!("{context}: video width"),
    );
    assert_pixels_close(
        video.size.height,
        viewport.height,
        &format!("{context}: video height"),
    );
}

fn assert_fullscreen_bar_overlays_video(window: &Window, context: &str) {
    assert_id_visible(
        window,
        "player-back",
        &format!("{context}: fullscreen control bar visible"),
    );
    let viewport = window.viewport_size();
    let video = element_bounds(window, "player-video");
    let back = element_bounds(window, "player-back");
    assert!(
        back.top() < video.bottom() && back.bottom() > video.top(),
        "{context}: control bar overlaps fullscreen video; video={video:?} back={back:?}"
    );
    assert!(
        back.bottom() <= viewport.height + px(1.0),
        "{context}: overlay bar stays inside viewport; back={back:?} viewport={viewport:?}"
    );
}

fn fullscreen_layout_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) = open_live_player_window(cx, state_root, LAYOUT_URL);
    cx.update_window(handle.into(), |_, window, cx| {
        pause_for_stable_chrome(window, &view, cx);
        assert!(!window.is_fullscreen(), "Player starts windowed");
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "cached state starts windowed"
        );
        assert_windowed_video_between_chrome(window, "windowed Player");

        window.press("f", cx);
        window.render_frame(cx);
        assert!(window.is_fullscreen(), "f enters OS fullscreen");
        assert!(view.read(cx).player_is_fullscreen(), "f flags fullscreen");
        assert_id_absent(window, "title-bar", "fullscreen hides title bar");
        assert_fullscreen_video_matches_viewport(window, "fullscreen Player");
        assert_fullscreen_bar_overlays_video(window, "fullscreen Player");
    })
    .expect("windowed and fullscreen layout failed");

    cx.simulate_window_resize(handle.into(), size(px(1024.), px(640.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.is_fullscreen(), "resize keeps OS fullscreen");
        assert!(
            view.read(cx).player_is_fullscreen(),
            "resize keeps fullscreen flag"
        );
        assert_fullscreen_video_matches_viewport(window, "resized fullscreen Player");
        assert_fullscreen_bar_overlays_video(window, "resized fullscreen Player");
        let video = element_bounds(window, "player-video");
        assert_pixels_close(video.size.width, px(1024.), "resized video width");
        assert_pixels_close(video.size.height, px(640.), "resized video height");

        window.press("escape", cx);
        window.render_frame(cx);
        assert!(!window.is_fullscreen(), "Escape exits OS fullscreen");
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "Escape clears fullscreen flag"
        );
        assert_windowed_video_between_chrome(window, "windowed after fullscreen exit");
    })
    .expect("fullscreen resize and exit failed");
    cx.run_until_parked();
}

fn compositor_exit_inversion_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) = open_live_player_window(cx, state_root, COMPOSITOR_EXIT_URL);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("f", cx);
        window.render_frame(cx);
        assert!(window.is_fullscreen(), "f enters OS fullscreen");
        assert!(view.read(cx).player_is_fullscreen(), "f flags fullscreen");

        window.toggle_fullscreen();
        assert!(
            !window.is_fullscreen(),
            "external toggle exits OS fullscreen"
        );
        assert!(
            view.read(cx).player_is_fullscreen(),
            "cached flag stays fullscreen inside grace"
        );

        window.press("escape", cx);
        window.render_frame(cx);
        assert!(
            !window.is_fullscreen(),
            "Escape must not re-enter fullscreen after a compositor exit"
        );
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "Escape clears the fullscreen flag"
        );
    })
    .expect("compositor exit inversion flow failed");
    cx.run_until_parked();
}

fn external_entry_inversion_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) = open_live_player_window(cx, state_root, EXTERNAL_ENTRY_URL);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(!window.is_fullscreen(), "Player starts windowed");
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "cached state starts windowed"
        );

        window.toggle_fullscreen();
        assert!(
            window.is_fullscreen(),
            "external entry makes the OS window fullscreen"
        );
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "cached state still reports windowed"
        );

        window.press("f", cx);
        window.render_frame(cx);
        assert!(
            window.is_fullscreen(),
            "f must not toggle out of an externally fullscreen window"
        );
        assert!(
            view.read(cx).player_is_fullscreen(),
            "f adopts the fullscreen state"
        );
        assert_id_absent(
            window,
            "title-bar",
            "adopted fullscreen uses the fullscreen layout",
        );
    })
    .expect("external entry inversion flow failed");
    cx.run_until_parked();
}
