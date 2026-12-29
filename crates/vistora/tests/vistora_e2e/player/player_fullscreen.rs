use std::path::Path;

use gpui_kit::base::Root;
use gpui_kit::test::{ElementSnapshot, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, ElementId, Entity, Pixels, TestAppContext, Window, WindowHandle,
    point, px, size,
};
use vistora::test_api::{Page, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_id, element_bounds, element_label,
    open_shell_window_sized,
};

const LAYOUT_URL: &str = "https://example.com/player-fullscreen-layout.mp4";
const COMPOSITOR_EXIT_URL: &str = "https://example.com/player-fullscreen-compositor-exit.mp4";
const EXTERNAL_ENTRY_URL: &str = "https://example.com/player-fullscreen-external-entry.mp4";
const WINDOWED_GEOMETRY_URL: &str = "https://example.com/player-windowed-geometry.mp4";
const COMPACT_GEOMETRY_URL: &str = "https://example.com/player-compact-geometry.mp4";
const ERROR_LOADING_URL: &str = "https://example.com/player-error-loading-geometry.mp4";
const ARROW_CONTROLS_URL: &str = "https://example.com/player-arrow-controls.mp4";

fn open_live_player_window(
    cx: &mut TestAppContext,
    state_root: &Path,
    url: &str,
) -> (WindowHandle<Root>, Entity<VistoraView>) {
    open_live_player_window_sized(cx, state_root, (1280., 800.), url, "Fullscreen Layout")
}

pub(super) fn open_live_player_window_sized(
    cx: &mut TestAppContext,
    state_root: &Path,
    (width, height): (f32, f32),
    url: &str,
    title: &str,
) -> (WindowHandle<Root>, Entity<VistoraView>) {
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window_sized(cx, width, height);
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
            view.test_seed_live_embedded_session_state(title, 12.0);
            view.test_set_live_player_chrome_visible();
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
    window.simulate_mouse_move(point(px(1.), px(1.)), cx);
    window.render_frame(cx);
    let state = view.read(cx);
    assert_eq!(state.page(), Page::Player, "seeded flow stays on Player");
    assert!(state.player_state().can_embed, "seeded live player embeds");
    assert!(
        !state.player_state().playing,
        "paused so the layout stays stable while inspecting geometry"
    );
    assert!(
        state.player_state().chrome_progress >= 1.0,
        "control bar chrome is fully visible after pointer activity"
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
    assert_pixels_close(
        video.bottom(),
        viewport.height,
        &format!("{context}: windowed video fills the page height"),
    );
    assert_pixels_close(
        video.size.width,
        viewport.width,
        &format!("{context}: windowed video width"),
    );
    assert!(
        back.top() < video.bottom() - px(1.0),
        "{context}: windowed control bar overlays the video; video={video:?} back={back:?}"
    );
    assert!(
        back.bottom() <= viewport.height + px(1.0),
        "{context}: windowed bar stays inside viewport; back={back:?} viewport={viewport:?}"
    );
}

fn assert_fullscreen_chrome_overlays_video(window: &Window, context: &str) {
    assert_id_visible(
        window,
        "player-back",
        &format!("{context}: fullscreen control bar visible"),
    );
    let viewport = window.viewport_size();
    let video = element_bounds(window, "player-video");
    let back = element_bounds(window, "player-back");
    assert!(
        back.top() < video.bottom() - px(1.0),
        "{context}: fullscreen control bar overlays the video; video={video:?} back={back:?}"
    );
    assert!(
        back.bottom() <= viewport.height + px(1.0),
        "{context}: fullscreen bar stays inside viewport; back={back:?} viewport={viewport:?}"
    );
}

fn assert_fullscreen_video_matches_viewport(window: &Window, context: &str) {
    let viewport = window.viewport_size();
    let video = element_bounds(window, "player-video");
    assert_pixels_close(video.top(), px(0.), &format!("{context}: video top"));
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
    assert_pixels_close(
        video.bottom(),
        viewport.height,
        &format!("{context}: video bottom"),
    );
}
#[gpui_kit::test]
fn fullscreen_layout_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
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
        assert_fullscreen_chrome_overlays_video(window, "fullscreen Player");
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
        assert_fullscreen_chrome_overlays_video(window, "resized fullscreen Player");
        let video = element_bounds(window, "player-video");
        assert_pixels_close(video.size.width, px(1024.), "resized video width");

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

#[gpui_kit::test]
fn compositor_exit_inversion_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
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

#[gpui_kit::test]
fn external_entry_inversion_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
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

#[derive(Clone, Copy, Debug)]
struct PlayerChromeGeometry {
    bar: Bounds<Pixels>,
    pill: Bounds<Pixels>,
    video: Bounds<Pixels>,
    fullscreen: Bounds<Pixels>,
    external: Bounds<Pixels>,
    mute: Bounds<Pixels>,
    volume: Bounds<Pixels>,
    play: Bounds<Pixels>,
    time: Bounds<Pixels>,
    episodes: Option<Bounds<Pixels>>,
    next_episode: Option<Bounds<Pixels>>,
}

fn optional_element_bounds(window: &Window, id: &str) -> Option<Bounds<Pixels>> {
    window
        .find_all(ElementId::from(id.to_owned()))
        .into_iter()
        .find(ElementSnapshot::visible)
        .map(|snapshot| snapshot.bounds())
}

fn capture_player_geometry(window: &Window) -> PlayerChromeGeometry {
    PlayerChromeGeometry {
        bar: element_bounds(window, "player-control-bar"),
        pill: element_bounds(window, "player-control-pill"),
        video: element_bounds(window, "player-video"),
        fullscreen: element_bounds(window, "player-fullscreen"),
        external: element_bounds(window, "player-open-external"),
        mute: element_bounds(window, "player-toggle-mute"),
        volume: element_bounds(window, "player-volume-slider"),
        play: element_bounds(window, "player-toggle-play"),
        time: element_bounds(window, "player-time-display"),
        episodes: optional_element_bounds(window, "player-episodes-button"),
        next_episode: optional_element_bounds(window, "player-next-episode"),
    }
}

fn assert_bounds_close(actual: Bounds<Pixels>, expected: Bounds<Pixels>, context: &str) {
    assert_pixels_close(actual.left(), expected.left(), &format!("{context} left"));
    assert_pixels_close(actual.top(), expected.top(), &format!("{context} top"));
    assert_pixels_close(
        actual.size.width,
        expected.size.width,
        &format!("{context} width"),
    );
    assert_pixels_close(
        actual.size.height,
        expected.size.height,
        &format!("{context} height"),
    );
}

pub(super) fn show_full_chrome(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
    pointer: (f32, f32),
    context: &str,
) {
    window.render_frame(cx);
    view.update(cx, |view, cx| {
        view.test_set_live_player_chrome_visible();
        cx.notify();
    });
    window.simulate_mouse_move(point(px(pointer.0), px(pointer.1)), cx);
    window.render_frame(cx);
    let state = view.read(cx);
    assert_eq!(state.page(), Page::Player, "{context}: stays on Player");
    assert!(
        state.player_state().can_embed,
        "{context}: seeded live player embeds"
    );
    assert!(
        state.player_state().chrome_progress >= 1.0,
        "{context}: control bar chrome is fully visible after pointer activity; got {}",
        state.player_state().chrome_progress
    );
    let controls_inset = state
        .test_last_player_controls_inset()
        .expect("visible chrome pushes an inset to the player backend");
    assert!(
        controls_inset > 0.0,
        "{context}: visible chrome lifts subtitles above the control bar; inset={controls_inset}"
    );
}

fn enter_mid_fade(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
    progress: f32,
    context: &str,
) {
    view.update(cx, |view, cx| {
        view.test_set_live_player_chrome_mid_fade(progress);
        cx.notify();
    });
    window.render_frame(cx);
    let current = view.read(cx).player_state().chrome_progress;
    assert!(
        current > 0.0 && current < 1.0,
        "{context}: expected fractional chrome_progress during mid-fade, got {current}"
    );
}

pub(super) fn hide_chrome(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
    context: &str,
) {
    view.update(cx, |view, cx| {
        view.test_set_live_player_chrome_hidden();
        cx.notify();
    });
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().chrome_progress,
        0.0,
        "{context}: chrome must be hidden"
    );
    assert!(
        window.try_find("player-control-bar").is_none(),
        "{context}: hidden control bar must not paint or take input"
    );
    assert_eq!(
        view.read(cx).test_last_player_controls_inset(),
        Some(0.0),
        "{context}: hidden chrome returns subtitles to the video bottom"
    );
}

fn assert_hidden_chrome_preserves_geometry(
    window: &Window,
    full: &PlayerChromeGeometry,
    context: &str,
) {
    assert!(
        window.try_find("player-control-bar").is_none(),
        "{context}: hidden control bar leaves the layout"
    );
    assert_bounds_close(
        element_bounds(window, "player-video"),
        full.video,
        &format!("{context}: hidden chrome keeps video bounds"),
    );
}

fn verify_fullscreen_hidden_chrome(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
    fullscreen: &PlayerChromeGeometry,
) {
    hide_chrome(window, view, cx, "1024x640 fullscreen hidden");
    assert_hidden_chrome_preserves_geometry(window, fullscreen, "1024x640 fullscreen hidden");
    view.update(cx, |view, cx| {
        view.test_set_live_player_chrome_visible();
        cx.notify();
    });
    window.render_frame(cx);
    assert!(
        view.read(cx).player_state().chrome_progress >= 1.0,
        "1024x640 fullscreen restored: control bar visible again"
    );
}

fn assert_player_chrome_toggles(window: &Window, context: &str) {
    assert_id_visible(
        window,
        "player-toggle-tracks",
        &format!("{context}: Audio & subtitles toggle visible"),
    );
    assert_id_visible(
        window,
        "player-toggle-options",
        &format!("{context}: playback options toggle visible"),
    );
    assert_id_absent(
        window,
        "player-osd",
        &format!("{context}: no transient OSD banner"),
    );
    assert_id_absent(
        window,
        "player-speed-hold",
        &format!("{context}: no inline speed-hold banner"),
    );
}

fn assert_player_chrome_grouped(window: &Window, geometry: &PlayerChromeGeometry, context: &str) {
    let viewport = window.viewport_size();
    assert_player_chrome_toggles(window, context);
    assert_pixels_close(
        geometry.bar.left(),
        px(0.),
        &format!("{context}: controller bar left edge"),
    );
    assert_pixels_close(
        geometry.bar.right(),
        viewport.width,
        &format!("{context}: controller bar right edge"),
    );
    assert!(
        geometry.bar.bottom() <= viewport.height + px(1.),
        "{context}: controller bar stays inside viewport; bar={:?} viewport={viewport:?}",
        geometry.bar
    );
    assert!(
        geometry.pill.left() >= geometry.bar.left() - px(1.)
            && geometry.pill.right() <= geometry.bar.right() + px(1.)
            && geometry.pill.top() >= geometry.bar.top() - px(1.)
            && geometry.pill.bottom() <= geometry.bar.bottom() + px(1.),
        "{context}: control pill stays inside the controller bar; pill={:?} bar={:?}",
        geometry.pill,
        geometry.bar
    );
    assert!(
        geometry.pill.size.width <= px(960.) + px(1.),
        "{context}: control pill respects its max width; pill={:?}",
        geometry.pill
    );
    assert!(
        geometry.volume.size.width > px(0.),
        "{context}: volume slider has layout width; volume={:?}",
        geometry.volume
    );
    assert!(
        geometry.volume.left() >= px(0.)
            && geometry.volume.top() >= px(0.)
            && geometry.volume.right() <= viewport.width + px(1.)
            && geometry.volume.bottom() <= viewport.height + px(1.),
        "{context}: volume slider must stay inside viewport; volume={:?} viewport={viewport:?}",
        geometry.volume
    );
    assert!(
        geometry.volume.left() >= geometry.bar.left() - px(1.)
            && geometry.volume.right() <= geometry.bar.right() + px(1.)
            && geometry.volume.top() >= geometry.bar.top() - px(1.)
            && geometry.volume.bottom() <= geometry.bar.bottom() + px(1.),
        "{context}: volume slider must stay inside controller bar; volume={:?} bar={:?}",
        geometry.volume,
        geometry.bar
    );
    assert!(
        geometry.fullscreen.left() >= px(0.)
            && geometry.fullscreen.top() >= px(0.)
            && geometry.fullscreen.right() <= viewport.width + px(1.)
            && geometry.fullscreen.bottom() <= viewport.height + px(1.),
        "{context}: fullscreen icon must stay inside viewport; fullscreen={:?} viewport={viewport:?}",
        geometry.fullscreen
    );
    assert!(
        geometry.fullscreen.top() >= geometry.bar.top() - px(1.)
            && geometry.fullscreen.bottom() <= geometry.bar.bottom() + px(1.),
        "{context}: fullscreen icon must stay inside controller bar; fullscreen={:?} bar={:?}",
        geometry.fullscreen,
        geometry.bar
    );
    assert_pixels_close(
        geometry.fullscreen.center().y,
        geometry.mute.center().y,
        &format!("{context}: fullscreen shares the right-control row"),
    );
    assert_pixels_close(
        geometry.fullscreen.center().y,
        geometry.external.center().y,
        &format!("{context}: external shares the right-control row"),
    );
    assert_pixels_close(
        geometry.volume.center().y,
        geometry.mute.center().y,
        &format!("{context}: volume shares the right-control row"),
    );
    assert!(
        geometry.mute.right() <= geometry.volume.left() + px(1.)
            && geometry.volume.right() <= geometry.external.left() + px(1.)
            && geometry.external.right() <= geometry.fullscreen.left() + px(1.),
        "{context}: right controls stay ordered mute -> volume -> external -> fullscreen; mute={:?} volume={:?} external={:?} fullscreen={:?}",
        geometry.mute,
        geometry.volume,
        geometry.external,
        geometry.fullscreen
    );
}

fn assert_external_icon_only(window: &Window, geometry: &PlayerChromeGeometry, context: &str) {
    assert!(
        geometry.external.size.width <= geometry.fullscreen.size.width * 2.0,
        "{context}: external button is icon-only at every width; external={:?} fullscreen={:?}",
        geometry.external,
        geometry.fullscreen
    );
    assert_eq!(
        element_label(window, "player-open-external").as_deref(),
        Some("OPEN IN EXTERNAL PLAYER"),
        "{context}: external keeps its accessible name"
    );
}

fn assert_player_video_usable(window: &Window, geometry: &PlayerChromeGeometry, context: &str) {
    let viewport = window.viewport_size();
    assert_pixels_close(
        geometry.video.size.width,
        viewport.width,
        &format!("{context}: video width"),
    );
    assert!(
        geometry.video.size.height >= px(120.),
        "{context}: video remains usable; video={:?} viewport={viewport:?}",
        geometry.video
    );
    assert!(
        geometry.video.top() >= px(0.)
            && geometry.video.bottom() <= viewport.height + px(1.)
            && geometry.bar.top() < geometry.video.bottom() - px(1.),
        "{context}: video fills the page under the overlaid controller; video={:?} bar={:?} viewport={viewport:?}",
        geometry.video,
        geometry.bar
    );
}

fn assert_player_geometry_matches(
    actual: PlayerChromeGeometry,
    expected: PlayerChromeGeometry,
    context: &str,
) {
    assert_bounds_close(
        actual.bar,
        expected.bar,
        &format!("{context}: controller bounds"),
    );
    assert_bounds_close(
        actual.pill,
        expected.pill,
        &format!("{context}: control pill bounds"),
    );
    assert_bounds_close(
        actual.video,
        expected.video,
        &format!("{context}: video bounds"),
    );
    assert_bounds_close(
        actual.fullscreen,
        expected.fullscreen,
        &format!("{context}: fullscreen bounds"),
    );
    assert_bounds_close(
        actual.external,
        expected.external,
        &format!("{context}: external bounds"),
    );
    assert_bounds_close(
        actual.mute,
        expected.mute,
        &format!("{context}: mute bounds"),
    );
    assert_bounds_close(
        actual.volume,
        expected.volume,
        &format!("{context}: volume bounds"),
    );
    assert_bounds_close(
        actual.play,
        expected.play,
        &format!("{context}: play bounds"),
    );
    assert_bounds_close(
        actual.time,
        expected.time,
        &format!("{context}: time bounds"),
    );
    assert_eq!(
        actual.episodes.is_some(),
        expected.episodes.is_some(),
        "{context}: episodes control presence"
    );
    if let (Some(actual_episodes), Some(expected_episodes)) = (actual.episodes, expected.episodes) {
        assert_bounds_close(
            actual_episodes,
            expected_episodes,
            &format!("{context}: episodes bounds"),
        );
    }
    assert_eq!(
        actual.next_episode.is_some(),
        expected.next_episode.is_some(),
        "{context}: next episode control presence"
    );
    if let (Some(actual_next), Some(expected_next)) = (actual.next_episode, expected.next_episode) {
        assert_bounds_close(
            actual_next,
            expected_next,
            &format!("{context}: next episode bounds"),
        );
    }
}

fn assert_fade_preserves_geometry(
    full: PlayerChromeGeometry,
    fade: PlayerChromeGeometry,
    context: &str,
) {
    assert_player_geometry_matches(fade, full, context);
}

#[gpui_kit::test]
fn windowed_chrome_fade_geometry_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (1280., 800.),
        WINDOWED_GEOMETRY_URL,
        "Windowed Geometry",
    );
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), "1280x800 full chrome");
        {
            let state = view.read(cx);
            assert!(
                state.player_state().playing,
                "1280x800 seeded player stays playing"
            );
            assert_eq!(
                state.player_state().duration_secs,
                600.0,
                "1280x800 seeded known duration"
            );
        }
        let full = capture_player_geometry(window);
        assert_pixels_close(
            full.bar.size.height,
            px(112.0),
            "1280x800: natural single-row controller height",
        );
        assert_player_chrome_grouped(window, &full, "1280x800 full chrome");
        assert_player_video_usable(window, &full, "1280x800 full chrome");
        assert_external_icon_only(window, &full, "1280x800 full chrome");

        enter_mid_fade(window, &view, cx, 0.9, "1280x800 mid-fade");
        let fade = capture_player_geometry(window);
        assert_pixels_close(
            fade.bar.size.height,
            full.bar.size.height,
            "1280x800: controller keeps natural height during fade",
        );
        assert_fade_preserves_geometry(full, fade, "1280x800 mid-fade");
        assert_player_chrome_grouped(window, &fade, "1280x800 mid-fade");
        assert_player_video_usable(window, &fade, "1280x800 mid-fade");

        hide_chrome(window, &view, cx, "1280x800 hidden");
        assert_hidden_chrome_preserves_geometry(window, &full, "1280x800 hidden");
    })
    .expect("windowed chrome fade geometry failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn compact_playing_controls_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (1024., 640.),
        COMPACT_GEOMETRY_URL,
        "Windowed Geometry",
    );
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), "1024x640 playing");
        {
            let state = view.read(cx);
            assert!(
                state.player_state().playing,
                "1024x640 seeded player stays playing"
            );
            assert_eq!(
                state.player_state().duration_secs,
                600.0,
                "1024x640 seeded known duration"
            );
        }
        let full = capture_player_geometry(window);
        assert_pixels_close(
            full.bar.size.height,
            px(104.0),
            "1024x640: single-row controller height",
        );
        assert_player_chrome_grouped(window, &full, "1024x640 full chrome");
        assert_player_video_usable(window, &full, "1024x640 full chrome");
        assert_external_icon_only(window, &full, "1024x640 full chrome");
        assert_eq!(
            element_label(window, "player-open-external").as_deref(),
            Some("OPEN IN EXTERNAL PLAYER")
        );
        assert_eq!(
            window.find("player-open-external").description(),
            None,
            "controller controls must not request hover tooltip popups"
        );
        assert_eq!(
            element_label(window, "player-seek-forward").as_deref(),
            Some("Forward 10 seconds")
        );
        assert_eq!(
            window.find("player-seek-forward").description(),
            None,
            "controller icon buttons keep accessible names without tooltip popups"
        );

        window.press("f", cx);
        window.render_frame(cx);
        assert!(window.is_fullscreen(), "1024x640: f enters OS fullscreen");
        assert!(
            view.read(cx).player_is_fullscreen(),
            "1024x640: f flags fullscreen"
        );
        assert_id_absent(window, "title-bar", "1024x640 fullscreen hides title bar");
        let fullscreen = capture_player_geometry(window);
        assert_pixels_close(
            fullscreen.bar.size.height,
            px(104.0),
            "1024x640 fullscreen: single-row controller height",
        );
        assert_player_chrome_grouped(window, &fullscreen, "1024x640 fullscreen");
        assert_player_video_usable(window, &fullscreen, "1024x640 fullscreen");

        verify_fullscreen_hidden_chrome(window, &view, cx, &fullscreen);

        window.press("escape", cx);
        window.render_frame(cx);
        assert!(
            !window.is_fullscreen(),
            "1024x640: Escape exits OS fullscreen"
        );
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "1024x640: Escape clears fullscreen flag"
        );
        assert_id_visible(window, "title-bar", "1024x640 windowed title bar returns");
        let after = capture_player_geometry(window);
        assert_pixels_close(
            after.bar.size.height,
            px(104.0),
            "1024x640 after fullscreen exit: single-row controller height",
        );
        assert_player_chrome_grouped(window, &after, "1024x640 after fullscreen exit");
        assert_player_video_usable(window, &after, "1024x640 after fullscreen exit");
        assert_bounds_close(
            after.bar,
            full.bar,
            "1024x640 after fullscreen exit: controller bounds",
        );
    })
    .expect("compact playing controls geometry failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn loading_playing_controller_parity_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (1024., 640.),
        COMPACT_GEOMETRY_URL,
        "Windowed Geometry",
    );
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.test_seed_live_series_session_state("Parity Show", "S01E04", 12.0);
            cx.notify();
        });
    });
    cx.run_until_parked();
    for (width, height) in [(1280., 800.), (1024., 640.), (960., 640.), (820., 640.)] {
        let context = format!("{width}x{height} loading/playing parity");
        cx.simulate_window_resize(handle.into(), size(px(width), px(height)));
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            show_full_chrome(window, &view, cx, (1., 1.), &format!("{context}: playing"));
            {
                let state = view.read(cx);
                assert!(state.player_state().playing, "{context}: playing state");
                assert!(
                    !state.player_state().buffering,
                    "{context}: playing is not buffering"
                );
                assert_eq!(
                    state.player_state().duration_secs,
                    600.0,
                    "{context}: playing has known duration"
                );
            }
            let playing = capture_player_geometry(window);

            view.update(cx, |view, cx| {
                view.test_set_live_player_playing(false);
                view.test_set_live_player_state(0.0, true, None);
                cx.notify();
            });
            show_full_chrome(window, &view, cx, (2., 2.), &format!("{context}: loading"));
            {
                let state = view.read(cx);
                assert!(!state.player_state().playing, "{context}: loading state");
                assert!(state.player_state().buffering, "{context}: loading buffers");
                assert_eq!(
                    state.player_state().duration_secs,
                    0.0,
                    "{context}: loading has unknown duration"
                );
            }
            let loading = capture_player_geometry(window);
            assert!(
                playing.episodes.is_some(),
                "{context}: playing exposes the episodes control"
            );
            assert!(
                playing.next_episode.is_some(),
                "{context}: playing exposes the next episode control"
            );
            assert_player_geometry_matches(loading, playing, &context);

            view.update(cx, |view, cx| {
                view.test_set_live_player_playing(true);
                view.test_set_live_player_state(600.0, false, None);
                cx.notify();
            });
            window.render_frame(cx);
        })
        .expect("loading/playing controller parity failed");
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn responsive_player_geometry_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    for (width, height) in [(1440., 900.), (820., 900.), (390., 844.)] {
        let url = format!("https://example.com/player-responsive-{width}.mp4");
        let (handle, view) = open_live_player_window_sized(
            cx,
            state_root,
            (width, height),
            &url,
            "Windowed Geometry",
        );
        let context = format!("{width}x{height}");
        cx.update_window(handle.into(), |_, window, cx| {
            show_full_chrome(
                window,
                &view,
                cx,
                (1., 1.),
                &format!("{context} full chrome"),
            );
            let full = capture_player_geometry(window);
            assert_player_chrome_grouped(window, &full, &format!("{context} full chrome"));
            assert_player_video_usable(window, &full, &format!("{context} full chrome"));
            assert_external_icon_only(window, &full, &format!("{context} full chrome"));
            let expected_height = if width >= 1100. {
                112.
            } else if width >= 760. {
                104.
            } else {
                156.
            };
            assert_pixels_close(
                full.bar.size.height,
                px(expected_height),
                &format!("{context}: natural controller height"),
            );

            enter_mid_fade(window, &view, cx, 0.9, &format!("{context} mid-fade"));
            let fade = capture_player_geometry(window);
            assert_fade_preserves_geometry(full, fade, &format!("{context} mid-fade"));
            assert_player_chrome_grouped(window, &fade, &format!("{context} mid-fade"));
            assert_player_video_usable(window, &fade, &format!("{context} mid-fade"));
        })
        .expect("responsive player geometry failed");
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn windowed_loading_error_geometry_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (1024., 640.),
        ERROR_LOADING_URL,
        "Windowed Geometry",
    );
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.test_set_live_player_state(0.0, true, None);
            cx.notify();
        });
        show_full_chrome(window, &view, cx, (1., 1.), "1024x640 loading");
        {
            let state = view.read(cx);
            assert_eq!(
                state.player_state().duration_secs,
                0.0,
                "1024x640 loading has unknown duration"
            );
            assert!(state.player_state().buffering, "1024x640 loading buffers");
            assert_eq!(
                state.player_state().error_note,
                None,
                "1024x640 loading has no error note"
            );
        }
        assert_id_visible(window, "player-back", "1024x640 loading shows Back");
        assert_id_absent(
            window,
            "player-retry",
            "1024x640 loading has no retry panel",
        );
        let loading = capture_player_geometry(window);
        assert_pixels_close(
            loading.bar.size.height,
            px(104.0),
            "1024x640 loading: single-row controller height",
        );
        assert_player_chrome_grouped(window, &loading, "1024x640 loading");
        assert_player_video_usable(window, &loading, "1024x640 loading");

        view.update(cx, |view, cx| {
            view.test_set_live_player_state(0.0, false, Some("The stream is having trouble"));
            cx.notify();
        });
        show_full_chrome(window, &view, cx, (2., 2.), "1024x640 error");
        {
            let state = view.read(cx);
            assert_eq!(
                state.player_state().duration_secs,
                0.0,
                "1024x640 error has unknown duration"
            );
            assert!(
                !state.player_state().buffering,
                "1024x640 error is not buffering"
            );
            assert_eq!(
                state.player_state().error_note.as_deref(),
                Some("The stream is having trouble"),
                "1024x640 error note is set"
            );
        }
        assert_id_visible(window, "player-retry", "1024x640 error shows Retry");
        assert_id_visible(window, "player-back", "1024x640 error shows Back");
        let error = capture_player_geometry(window);
        assert_pixels_close(
            error.bar.size.height,
            px(104.0),
            "1024x640 error: single-row controller height",
        );
        assert_player_chrome_grouped(window, &error, "1024x640 error");
        assert_player_video_usable(window, &error, "1024x640 error");
        assert_bounds_close(
            error.bar,
            loading.bar,
            "1024x640 loading and error controller bounds",
        );
    })
    .expect("windowed loading/error geometry failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn overlay_arrow_controls_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (1280., 800.),
        ARROW_CONTROLS_URL,
        "Arrow Controls",
    );
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), "arrow controls");
        assert_eq!(
            view.read(cx).player_state().position_secs,
            12.0,
            "arrow controls start at the seeded position"
        );
        window.click("player-seek-forward", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            22.0,
            "clicking the forward arrow seeks forward"
        );
        window.click("player-seek-back", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            12.0,
            "clicking the back arrow seeks back"
        );
        window.press("right", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            22.0,
            "the right arrow key still reaches the player after clicking a control"
        );
        window.press("left", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            12.0,
            "the left arrow key should also step back"
        );
    })
    .expect("overlay arrow controls failed");
    cx.run_until_parked();
}
