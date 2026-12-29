use gpui_kit::test::{ElementSnapshot, TestWindowExt as _};
use gpui_kit::{Bounds, ElementId, Entity, Pixels, Window, point, px};
use vistora::test_api::{Page, VistoraView};

use super::assert_pixels_close;
use crate::harness::support::{assert_id_absent, assert_id_visible, element_bounds, element_label};

#[derive(Clone, Copy, Debug)]
pub(crate) struct PlayerChromeGeometry {
    pub(crate) bar: Bounds<Pixels>,
    pub(crate) pill: Bounds<Pixels>,
    pub(crate) video: Bounds<Pixels>,
    pub(crate) fullscreen: Bounds<Pixels>,
    pub(crate) external: Bounds<Pixels>,
    pub(crate) mute: Bounds<Pixels>,
    pub(crate) volume: Bounds<Pixels>,
    pub(crate) play: Bounds<Pixels>,
    pub(crate) time: Bounds<Pixels>,
    pub(crate) episodes: Option<Bounds<Pixels>>,
    pub(crate) next_episode: Option<Bounds<Pixels>>,
}

pub(crate) fn optional_element_bounds(window: &Window, id: &str) -> Option<Bounds<Pixels>> {
    window
        .find_all(ElementId::from(id.to_owned()))
        .into_iter()
        .find(ElementSnapshot::visible)
        .map(|snapshot| snapshot.bounds())
}

pub(crate) fn capture_player_geometry(window: &Window) -> PlayerChromeGeometry {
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

pub(crate) fn assert_bounds_close(actual: Bounds<Pixels>, expected: Bounds<Pixels>, context: &str) {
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

pub(crate) fn show_full_chrome(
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

pub(crate) fn enter_mid_fade(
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

pub(crate) fn hide_chrome(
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

pub(crate) fn assert_hidden_chrome_preserves_geometry(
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

pub(crate) fn verify_fullscreen_hidden_chrome(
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

pub(crate) fn assert_player_chrome_toggles(window: &Window, context: &str) {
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

pub(crate) fn assert_player_chrome_grouped(
    window: &Window,
    geometry: &PlayerChromeGeometry,
    context: &str,
) {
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

pub(crate) fn assert_external_icon_only(
    window: &Window,
    geometry: &PlayerChromeGeometry,
    context: &str,
) {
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

pub(crate) fn assert_player_video_usable(
    window: &Window,
    geometry: &PlayerChromeGeometry,
    context: &str,
) {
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

pub(crate) fn assert_player_geometry_matches(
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

pub(crate) fn assert_fade_preserves_geometry(
    full: PlayerChromeGeometry,
    fade: PlayerChromeGeometry,
    context: &str,
) {
    assert_player_geometry_matches(fade, full, context);
}
