use std::path::Path;
use std::time::Duration;

use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    App, AppContext as _, Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, TestAppContext, Window, point, px,
};
use playr_vistora::test_api::VistoraView;

use super::player_fullscreen::{hide_chrome, open_live_player_window_sized, show_full_chrome};
use super::support::{
    advance_clock, assert_id_absent, assert_id_visible, element_bounds, element_label,
};

#[path = "player_tracks.rs"]
mod player_tracks;

const RAPID_SEEK_URL: &str = "https://example.com/player-rapid-seek.mp4";
const VOLUME_WAKE_URL: &str = "https://example.com/player-volume-wake.mp4";
const SEEK_HOVER_URL: &str = "https://example.com/player-seek-hover.mp4";
const SPEED_HOLD_KEY_URL: &str = "https://example.com/player-speed-hold-key.mp4";
const SPEED_HOLD_POINTER_URL: &str = "https://example.com/player-speed-hold-pointer.mp4";
const OPTIONS_PANEL_URL: &str = "https://example.com/player-options-panel.mp4";
const COMPACT_OPTIONS_URL: &str = "https://example.com/player-compact-options-panel.mp4";
const COMPACT_VOLUME_URL: &str = "https://example.com/player-compact-volume.mp4";

pub fn player_feel_flow(cx: &mut TestAppContext, state_root: &Path) {
    rapid_seek_accumulation_flow(cx, state_root);
    controls_wake_volume_flow(cx, state_root);
    seek_hover_preview_flow(cx, state_root);
    speed_hold_flow(cx, state_root);
    options_panel_flow(
        cx,
        state_root,
        (1280., 800.),
        OPTIONS_PANEL_URL,
        "Options Panel",
    );
    options_panel_flow(
        cx,
        state_root,
        (1024., 640.),
        COMPACT_OPTIONS_URL,
        "Compact Options Panel",
    );
    compact_volume_slider_flow(cx, state_root);
    player_tracks::tracks_panel_subtitle_load_flow(cx, state_root);
}

fn assert_no_osd(window: &Window) {
    assert_id_absent(window, "player-osd", "no transient OSD banner renders");
    assert_id_absent(
        window,
        "player-speed-hold",
        "no inline speed-hold banner renders",
    );
}

fn assert_speed_button(window: &Window, label: &str, active: bool, context: &str) {
    assert_id_visible(window, "player-cycle-speed", context);
    assert_eq!(
        element_label(window, "player-cycle-speed"),
        Some(format!("Playback speed {label}")),
        "{context}: speed button label reflects the current speed"
    );
    assert_eq!(
        window.find("player-cycle-speed").checked(),
        Some(active),
        "{context}: speed button toggle state for {label}"
    );
    assert_no_osd(window);
}

fn assert_menu_dismissal(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    title: &str,
) {
    window.click("player-toggle-tracks", cx);
    window.render_frame(cx);
    assert!(
        view.read(cx).player_state().show_tracks,
        "{title}: tracks menu opens before Escape"
    );
    assert_id_visible(window, "player-tracks-panel", "tracks menu before Escape");
    window.press("escape", cx);
    window.render_frame(cx);
    assert!(
        !view.read(cx).player_state().show_tracks,
        "{title}: Escape closes the tracks menu"
    );
    assert_id_absent(
        window,
        "player-tracks-panel",
        "Escape hides the tracks menu",
    );
    assert_id_visible(window, "player-seek-bar", "Escape restores the seek bar");
    assert_eq!(
        window.find("player-toggle-tracks").checked(),
        Some(false),
        "{title}: Escape clears the tracks toggle highlight"
    );

    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    assert!(
        view.read(cx).player_state().show_options,
        "{title}: options menu opens before close"
    );
    assert_id_visible(window, "player-options-panel", "options menu before close");
    window.click("player-options-close", cx);
    window.render_frame(cx);
    assert!(
        !view.read(cx).player_state().show_options,
        "{title}: close button closes the options menu"
    );
    assert_id_absent(
        window,
        "player-options-panel",
        "close button hides the options menu",
    );
    assert_id_visible(
        window,
        "player-seek-bar",
        "options close button restores the seek bar",
    );
    assert_eq!(
        window.find("player-toggle-options").checked(),
        Some(false),
        "{title}: close button clears the options toggle highlight"
    );

    window.click("player-toggle-chapters", cx);
    window.render_frame(cx);
    assert!(
        view.read(cx).player_state().show_chapters,
        "{title}: chapters menu opens before close"
    );
    assert_id_visible(window, "player-chapter-list", "chapters menu before close");
    window.click("player-chapters-close", cx);
    window.render_frame(cx);
    assert!(
        !view.read(cx).player_state().show_chapters,
        "{title}: chapters close button closes the chapters menu"
    );
    assert_id_absent(
        window,
        "player-chapter-list",
        "chapters close button hides the chapters menu",
    );
    assert_id_visible(
        window,
        "player-seek-bar",
        "chapters close button restores the seek bar",
    );
}

fn options_panel_flow(
    cx: &mut TestAppContext,
    state_root: &Path,
    size: (f32, f32),
    url: &str,
    title: &str,
) {
    let (handle, view) = open_live_player_window_sized(cx, state_root, size, url, title);
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.test_seed_live_player_panel_state(true, &[(0.0, "Opening"), (300.0, "Part Two")]);
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), &format!("{title} full chrome"));
        let baseline_height = element_bounds(window, "player-control-bar").size.height;
        assert_options_closed(window, &view, cx);
        assert_options_open(window, &view, cx, baseline_height, title);
        player_tracks::assert_tracks_panel(window, &view, cx, baseline_height, title);
        assert_panels_exclusive(window, &view, cx, baseline_height, title);
        assert_menu_dismissal(window, &view, cx, title);
        assert_volume_slider_click_and_drag(window, &view, cx);
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "{title}: closing panels keeps the baseline control bar height"
        );
    })
    .expect("options panel flow failed");
    cx.run_until_parked();
}

fn assert_options_closed(window: &Window, view: &Entity<VistoraView>, cx: &mut App) {
    assert_id_visible(
        window,
        "player-toggle-tracks",
        "tracks toggle always visible",
    );
    assert_eq!(
        element_label(window, "player-toggle-tracks").as_deref(),
        Some("Audio & subtitles")
    );
    assert_id_visible(window, "player-toggle-options", "options toggle visible");
    assert_eq!(
        element_label(window, "player-toggle-options").as_deref(),
        Some("Playback options")
    );
    assert_id_visible(window, "player-toggle-chapters", "chapters toggle visible");
    assert_id_visible(
        window,
        "player-seek-bar",
        "seek bar visible while every control menu is closed",
    );
    assert_no_osd(window);
    let state = view.read(cx).player_state().clone();
    assert!(!state.show_options);
    assert!(!state.show_tracks);
    assert!(!state.show_chapters);
    for (id, reason) in [
        ("player-options-panel", "options panel starts closed"),
        ("player-tracks-panel", "tracks panel starts closed"),
        (
            "player-options-close",
            "options close control lives in its menu",
        ),
        (
            "player-tracks-close",
            "tracks close control lives in its menu",
        ),
        (
            "player-chapters-close",
            "chapters close control lives in its menu",
        ),
        (
            "player-toggle-subtitles",
            "subtitle toggle lives in the tracks panel",
        ),
        (
            "player-sub-offset-earlier",
            "subtitle controls only appear in the tracks panel",
        ),
        (
            "player-sub-offset-later",
            "subtitle controls only appear in the tracks panel",
        ),
        (
            "player-sub-size",
            "subtitle size only appears in the tracks panel",
        ),
        (
            "player-load-subtitle",
            "subtitle picker only appears in the tracks panel",
        ),
        ("player-loop-set-a", "loop controls only appear in options"),
        (
            "player-cycle-audio-track",
            "audio track control lives in the tracks panel",
        ),
        ("player-chapter-list", "chapter list starts closed"),
        (
            "player-prev-chapter",
            "chapter navigation lives in the chapter panel",
        ),
        (
            "player-next-chapter",
            "chapter navigation lives in the chapter panel",
        ),
        ("player-volume-down", "volume text buttons removed"),
        ("player-volume-up", "volume text buttons removed"),
    ] {
        assert_id_absent(window, id, reason);
    }
}

fn assert_options_open(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    baseline_height: Pixels,
    title: &str,
) {
    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    let state = view.read(cx).player_state().clone();
    assert!(state.show_options, "options panel opens");
    assert!(
        !state.show_tracks,
        "opening options closes the tracks panel"
    );
    player_tracks::assert_player_menu_geometry(
        window,
        "player-options-panel",
        baseline_height,
        &format!("{title} options menu"),
    );
    for (id, reason) in [
        ("player-options-panel", "options panel opens"),
        ("player-options-close", "options menu close action"),
        ("player-loop-set-a", "loop A appears in options"),
        ("player-loop-set-b", "loop B appears in options"),
        ("player-loop-clear", "loop clear appears in options"),
    ] {
        assert_id_visible(window, id, reason);
    }
    assert_eq!(
        element_label(window, "player-options-close").as_deref(),
        Some("Close playback options")
    );
    for (id, reason) in [
        (
            "player-sub-offset-earlier",
            "subtitle controls moved to the tracks panel",
        ),
        (
            "player-sub-offset-later",
            "subtitle controls moved to the tracks panel",
        ),
        ("player-sub-size", "subtitle size moved to the tracks panel"),
        (
            "player-load-subtitle",
            "subtitle picker moved to the tracks panel",
        ),
        (
            "player-cycle-audio-track",
            "audio track moved to the tracks panel",
        ),
        ("player-tracks-panel", "tracks panel stays closed"),
    ] {
        assert_id_absent(window, id, reason);
    }
    assert_eq!(
        element_label(window, "player-loop-clear").as_deref(),
        Some("Clear loop")
    );
    assert_eq!(
        element_label(window, "player-loop-set-a").as_deref(),
        Some("Set loop A")
    );
    assert_eq!(
        element_label(window, "player-loop-set-b").as_deref(),
        Some("Set loop B")
    );
    window.click("player-loop-set-a", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().loop_a,
        Some(12.0),
        "options panel loop A marks the current position"
    );
    assert_id_visible(
        window,
        "player-loop-status",
        "loop status reflects marker A",
    );
    let status = element_label(window, "player-loop-status").unwrap_or_default();
    assert!(
        status.contains("A 0:12"),
        "options panel loop status reflects marker A; got {status:?}"
    );
    let menu_height = element_bounds(window, "player-control-bar").size.height;
    assert!(
        menu_height <= baseline_height + px(16.),
        "{title}: loop status keeps the slim control bar height; baseline={baseline_height:?} menu={menu_height:?}"
    );
}

fn assert_chapters_menu_open(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    baseline_height: Pixels,
    title: &str,
) {
    window.click("player-toggle-chapters", cx);
    window.render_frame(cx);
    let state = view.read(cx).player_state().clone();
    assert!(state.show_chapters, "chapter panel opens");
    assert!(!state.show_options, "opening chapters closes options");
    assert!(!state.show_tracks, "opening chapters closes tracks");
    player_tracks::assert_player_menu_geometry(
        window,
        "player-chapter-list",
        baseline_height,
        &format!("{title} chapters menu"),
    );
    assert_eq!(
        element_label(window, "player-chapters-close").as_deref(),
        Some("Close chapters")
    );
    for (id, reason) in [
        ("player-chapters-close", "chapters menu close action"),
        ("player-chapter-list", "chapter list visible"),
        ("player-chapter-0", "first chapter row visible"),
        ("player-chapter-1", "second chapter row visible"),
    ] {
        assert_id_visible(window, id, reason);
    }
    for (id, reason) in [
        (
            "player-tracks-panel",
            "tracks panel hidden while chapters open",
        ),
        (
            "player-options-panel",
            "options panel hidden while chapters open",
        ),
        (
            "player-loop-set-a",
            "loop controls hidden while chapters open",
        ),
    ] {
        assert_id_absent(window, id, reason);
    }
}

fn assert_chapter_navigation(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    for (id, reason, label) in [
        (
            "player-prev-chapter",
            "previous chapter icon visible",
            "Previous chapter",
        ),
        (
            "player-next-chapter",
            "next chapter icon visible",
            "Next chapter",
        ),
    ] {
        assert_id_visible(window, id, reason);
        assert_eq!(element_label(window, id).as_deref(), Some(label));
    }
    window.click("player-next-chapter", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().position_secs,
        300.0,
        "chapter header next seeks to the next chapter"
    );
}

fn assert_menu_switching(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    baseline_height: Pixels,
    title: &str,
) {
    window.click("player-toggle-tracks", cx);
    window.render_frame(cx);
    let state = view.read(cx).player_state().clone();
    assert!(state.show_tracks, "tracks panel opens from chapters");
    assert!(!state.show_chapters, "opening tracks closes chapters");
    assert_id_visible(window, "player-tracks-panel", "tracks panel visible");
    player_tracks::assert_player_menu_geometry(
        window,
        "player-tracks-panel",
        baseline_height,
        &format!("{title} tracks menu from chapters"),
    );
    assert_id_absent(
        window,
        "player-chapter-list",
        "chapter list hidden while tracks open",
    );

    window.click("player-toggle-chapters", cx);
    window.render_frame(cx);
    let state = view.read(cx).player_state().clone();
    assert!(state.show_chapters, "chapters reopen");
    assert!(!state.show_tracks, "opening chapters closes tracks");
    assert_id_absent(
        window,
        "player-tracks-panel",
        "tracks panel hidden while chapters open",
    );
    player_tracks::assert_player_menu_geometry(
        window,
        "player-chapter-list",
        baseline_height,
        &format!("{title} chapters menu reopened"),
    );

    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    let state = view.read(cx).player_state().clone();
    assert!(state.show_options, "options panel reopens");
    assert!(!state.show_chapters, "opening options closes chapters");
    assert!(!state.show_tracks);
    assert_id_visible(
        window,
        "player-options-panel",
        "options panel visible again",
    );
    player_tracks::assert_player_menu_geometry(
        window,
        "player-options-panel",
        baseline_height,
        &format!("{title} options menu reopened"),
    );
    assert_id_absent(
        window,
        "player-chapter-list",
        "chapter list hidden while options open",
    );
    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    assert_id_absent(window, "player-options-panel", "options panel closes");
    assert_id_absent(
        window,
        "player-loop-set-a",
        "loop controls close with options",
    );
    assert_id_visible(
        window,
        "player-seek-bar",
        "seek bar returns after closing the options menu",
    );
    assert_eq!(
        element_bounds(window, "player-control-bar").size.height,
        baseline_height,
        "{title}: closing every menu leaves the control bar height at baseline"
    );
}

fn assert_panels_exclusive(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    baseline_height: Pixels,
    title: &str,
) {
    assert_chapters_menu_open(window, view, cx, baseline_height, title);
    assert_chapter_navigation(window, view, cx);
    assert_menu_switching(window, view, cx, baseline_height, title);
}

fn assert_volume_slider_click_and_drag(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
) {
    let slider = element_bounds(window, "player-volume-slider");
    let viewport = window.viewport_size();
    let bar = element_bounds(window, "player-control-bar");
    assert!(slider.size.width > px(0.), "volume slider has layout width");
    assert!(
        slider.left() >= px(0.) && slider.right() <= viewport.width + px(1.),
        "volume slider stays inside viewport; slider={slider:?} viewport={viewport:?}"
    );
    assert!(
        slider.top() >= bar.top() - px(1.) && slider.bottom() <= bar.bottom() + px(1.),
        "volume slider stays inside the control bar; slider={slider:?} bar={bar:?}"
    );
    let quarter = point(
        slider.origin.x + slider.size.width * 0.25,
        slider.center().y,
    );
    window.pointer_down(quarter, MouseButton::Left, cx);
    window.pointer_up(quarter, MouseButton::Left, cx);
    window.render_frame(cx);
    let volume = view.read(cx).player_state().volume;
    assert!(
        (volume - 0.25).abs() < 0.05,
        "clicking the volume slider maps x fraction to volume; got {volume}"
    );
    assert_no_osd(window);
    let slider = element_bounds(window, "player-volume-slider");
    let start = point(slider.origin.x + slider.size.width * 0.2, slider.center().y);
    let end = point(
        slider.origin.x + slider.size.width * 0.75,
        slider.center().y,
    );
    window.pointer_down(start, MouseButton::Left, cx);
    window.pointer_move(end, Some(MouseButton::Left), cx);
    window.pointer_up(end, MouseButton::Left, cx);
    window.render_frame(cx);
    let volume = view.read(cx).player_state().volume;
    assert!(
        (volume - 0.75).abs() < 0.05,
        "dragging the volume slider updates volume; got {volume}"
    );
    assert_no_osd(window);
}

fn compact_volume_slider_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (390., 844.),
        COMPACT_VOLUME_URL,
        "Compact Volume",
    );
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.test_seed_live_player_panel_state(true, &[(0.0, "Opening"), (300.0, "Part Two")]);
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), "compact volume");
        assert_id_visible(
            window,
            "player-toggle-tracks",
            "compact keeps the captions icon",
        );
        assert_id_visible(
            window,
            "player-toggle-options",
            "compact keeps the options icon",
        );
        let slider = element_bounds(window, "player-volume-slider");
        assert!(
            slider.size.width > px(0.) && slider.size.width <= px(64.),
            "390x844 compact volume slider stays short; slider={slider:?}"
        );
        assert_volume_slider_click_and_drag(window, &view, cx);

        let baseline_height = element_bounds(window, "player-control-bar").size.height;
        player_tracks::assert_compact_menus_fit(window, cx, baseline_height);
    })
    .expect("compact volume slider flow failed");
    cx.run_until_parked();
}

fn speed_hold_flow(cx: &mut TestAppContext, state_root: &Path) {
    speed_hold_keyboard_flow(cx, state_root);
    speed_hold_pointer_flow(cx, state_root);
}

fn speed_hold_keyboard_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (1280., 800.),
        SPEED_HOLD_KEY_URL,
        "Speed Hold Keys",
    );
    let baseline_height = cx
        .update_window(handle.into(), |_, window, cx| {
            show_full_chrome(window, &view, cx, (1., 1.), "speed hold keys");
            let baseline_height = element_bounds(window, "player-control-bar").size.height;
            assert_speed_button(window, "1x", false, "fresh 1x speed");
            window.click("player-cycle-speed", cx);
            window.render_frame(cx);
            let state = view.read(cx).player_state();
            assert_eq!(state.speed, 1.25, "one speed click selects 1.25x");
            assert!(state.playing, "seeded player is playing before hold");
            assert_speed_button(window, "1.25x", true, "1.25x speed button");
            window.key_down("k", false, cx);
            assert_eq!(
                view.read(cx).player_state().speed,
                1.25,
                "press does not change speed before delay"
            );
            assert_speed_button(window, "1.25x", true, "before hold delay");
            baseline_height
        })
        .expect("keyboard speed hold press failed");

    advance_clock(cx, Duration::from_millis(370));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx).player_state();
        assert_eq!(state.speed, 2.0, "held key engages 2x");
        assert!(state.playing, "engaged hold stays playing");
        assert_speed_button(window, "2x", true, "held 2x button");
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "speed hold must not add a row or change the control bar height"
        );
        window.key_up("k", cx);
        window.render_frame(cx);
        let restored = view.read(cx).player_state();
        assert_eq!(restored.speed, 1.25, "release restores exact prior speed");
        assert!(
            restored.playing,
            "releasing a held key does not toggle pause"
        );
        assert_speed_button(window, "1.25x", true, "restored 1.25x button");

        window.press("space", cx);
        window.render_frame(cx);
        let paused = view.read(cx).player_state();
        assert!(!paused.playing, "quick space tap toggles pause");
        assert_eq!(paused.speed, 1.25, "tap leaves speed unchanged");
        assert_speed_button(window, "1.25x", true, "tap leaves speed button");

        window.key_down("space", false, cx);
        window.render_frame(cx);
        assert!(
            view.read(cx).player_state().playing,
            "space resumes immediately on press when paused"
        );
        window.key_up("space", cx);
        window.render_frame(cx);
        assert!(
            view.read(cx).player_state().playing,
            "swallowed keyup does not toggle again"
        );
        assert_eq!(
            view.read(cx).player_state().speed,
            1.25,
            "resume keeps speed"
        );
    })
    .expect("keyboard speed hold verification failed");
    cx.run_until_parked();
}

fn speed_hold_pointer_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (1280., 800.),
        SPEED_HOLD_POINTER_URL,
        "Speed Hold Pointer",
    );
    let baseline_height = cx
        .update_window(handle.into(), |_, window, cx| {
            show_full_chrome(window, &view, cx, (1., 1.), "speed hold pointer");
            let baseline_height = element_bounds(window, "player-control-bar").size.height;
            assert_speed_button(window, "1x", false, "fresh pointer speed");
            let center = element_bounds(window, "player-toggle-play").center();
            window.pointer_down(center, MouseButton::Left, cx);
            assert_eq!(
                view.read(cx).player_state().speed,
                1.0,
                "pointer press does not change speed before delay"
            );
            assert_speed_button(window, "1x", false, "pointer before delay");
            baseline_height
        })
        .expect("pointer hold press failed");

    advance_clock(cx, Duration::from_millis(370));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx).player_state();
        assert_eq!(state.speed, 2.0, "held pointer engages 2x");
        assert!(state.playing, "pointer hold stays playing");
        assert_speed_button(window, "2x", true, "pointer held 2x button");
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "pointer speed hold must not change the control bar height"
        );
        let center = element_bounds(window, "player-toggle-play").center();
        window.pointer_up(center, MouseButton::Left, cx);
        window.render_frame(cx);
        let restored = view.read(cx).player_state();
        assert_eq!(restored.speed, 1.0, "pointer release restores prior speed");
        assert!(restored.playing, "release click is swallowed, no pause");
        assert_speed_button(window, "1x", false, "pointer restored 1x button");

        let center = element_bounds(window, "player-toggle-play").center();
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
        window.render_frame(cx);
        let tapped = view.read(cx).player_state();
        assert!(!tapped.playing, "quick pointer click still toggles pause");
        assert_eq!(tapped.speed, 1.0, "quick click keeps speed unchanged");
        assert_speed_button(window, "1x", false, "quick click keeps 1x button");
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
        window.render_frame(cx);
        assert!(
            view.read(cx).player_state().playing,
            "second quick click resumes playback"
        );
        window.pointer_down(center, MouseButton::Left, cx);
    })
    .expect("pointer hold release failed");

    advance_clock(cx, Duration::from_millis(370));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().speed,
            2.0,
            "second hold engages"
        );
        assert!(view.read(cx).player_state().playing);
        assert_speed_button(window, "2x", true, "second pointer hold button");
        window.pointer_up(point(px(1.), px(1.)), MouseButton::Left, cx);
        window.render_frame(cx);
        let released = view.read(cx).player_state();
        assert_eq!(released.speed, 1.0, "release outside restores speed");
        assert!(released.playing, "release outside does not toggle playback");
        assert_speed_button(window, "1x", false, "released outside 1x button");
    })
    .expect("pointer outside release failed");
    cx.run_until_parked();
}

fn dispatch_click(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    let modifiers = Modifiers::default();
    window.dispatch_event(
        MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        cx,
    );
    window.dispatch_event(
        MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count: 1,
        }
        .to_platform_input(),
        cx,
    );
}

fn rapid_seek_accumulation_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) =
        open_live_player_window_sized(cx, state_root, (1280., 800.), RAPID_SEEK_URL, "Rapid Seek");
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), "rapid seek");
        assert_eq!(
            view.read(cx).player_state().position_secs,
            12.0,
            "rapid seeks start from the seeded position"
        );
        let baseline_height = element_bounds(window, "player-control-bar").size.height;
        let forward = element_bounds(window, "player-seek-forward").center();
        window.simulate_mouse_move(forward, cx);
        window.render_frame(cx);
        dispatch_click(window, forward, cx);
        dispatch_click(window, forward, cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            32.0,
            "two quick forward clicks accumulate instead of reusing the stale position"
        );
        assert_no_osd(window);
        assert_eq!(
            element_label(window, "player-time-display").as_deref(),
            Some("0:32 / 10:00"),
            "seek updates the time display"
        );
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "seeking must not change the control bar height"
        );

        window.click("player-seek-back", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            22.0,
            "a quick back click seeks back from the accumulated position"
        );
        assert_no_osd(window);
        assert_eq!(
            element_label(window, "player-time-display").as_deref(),
            Some("0:22 / 10:00"),
            "seek-back updates the time display"
        );
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "seek-back must not change the control bar height"
        );
    })
    .expect("rapid seek accumulation failed");
    cx.run_until_parked();
}

fn controls_wake_volume_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (1280., 800.),
        VOLUME_WAKE_URL,
        "Volume Wake",
    );
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), "volume wake");
        let baseline_height = element_bounds(window, "player-control-bar").size.height;
        let full_fill_width = element_bounds(window, "player-volume-fill").size.width;
        assert!(full_fill_width > px(0.), "volume fill has width at full volume");
        hide_chrome(window, &view, cx, "volume wake");
        window.press("down", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().chrome_progress,
            1.0,
            "a key action wakes hidden controls immediately"
        );
        assert_id_visible(window, "player-control-bar", "controls visible after wake");
        let state = view.read(cx).player_state().clone();
        assert!(
            (state.volume - 0.9).abs() < 1e-4,
            "volume down from full shows 0.9; got {}",
            state.volume
        );
        assert!(!state.muted);
        assert_no_osd(window);
        let reduced_fill_width = element_bounds(window, "player-volume-fill").size.width;
        assert!(
            reduced_fill_width < full_fill_width,
            "volume down shrinks the slider fill; full={full_fill_width:?} reduced={reduced_fill_width:?}"
        );
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "volume key must not change the control bar height"
        );

        hide_chrome(window, &view, cx, "mute wake");
        window.press("m", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().chrome_progress,
            1.0,
            "mute key wakes hidden controls"
        );
        assert!(view.read(cx).player_state().muted);
        assert_eq!(
            element_label(window, "player-toggle-mute").as_deref(),
            Some("Unmute"),
            "mute key updates the mute button state"
        );
        assert_no_osd(window);
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "mute key must not change the control bar height"
        );
        window.press("m", cx);
        window.render_frame(cx);
        assert!(!view.read(cx).player_state().muted);
        assert_eq!(
            element_label(window, "player-toggle-mute").as_deref(),
            Some("Mute")
        );

        hide_chrome(window, &view, cx, "seek wake");
        window.press("right", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().chrome_progress,
            1.0,
            "seek key wakes hidden controls"
        );
        assert_eq!(
            view.read(cx).player_state().position_secs,
            22.0,
            "seek key advances the timeline"
        );
        assert_no_osd(window);
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "seek key must not change the control bar height"
        );
    })
    .expect("controls wake and volume flow failed");
    cx.run_until_parked();
}

fn seek_hover_preview_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) =
        open_live_player_window_sized(cx, state_root, (1280., 800.), SEEK_HOVER_URL, "Seek Hover");
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), "seek hover");
        let bar = element_bounds(window, "player-seek-bar");
        assert!(bar.size.width > px(0.), "seek bar has layout width");
        let baseline_height = element_bounds(window, "player-control-bar").size.height;
        let quarter = point(bar.origin.x + bar.size.width * 0.25, bar.center().y);
        window.simulate_mouse_move(quarter, cx);
        window.render_frame(cx);
        assert_id_absent(
            window,
            "player-seek-preview",
            "WebView hover must not paint the GPUI fallback preview row",
        );
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "hover preview must not grow the control bar or paint a black band"
        );
        let preview = view
            .read(cx)
            .test_last_seek_preview()
            .expect("hover forwards a WebView seek preview");
        assert!(
            (preview.0 - 150.0).abs() < 1.0,
            "25% of 10:00 previews 150s; got {}",
            preview.0
        );
        assert!(
            (preview.1 - 0.25).abs() < 0.01,
            "preview fraction follows the pointer; got {}",
            preview.1
        );
        assert!(
            preview.2 > 0.0,
            "preview sits above the controls; got {}",
            preview.2
        );
        assert!(
            preview.3.contains("2:30"),
            "25% preview label carries 2:30; got {:?}",
            preview.3
        );

        let three_quarters = point(bar.origin.x + bar.size.width * 0.75, bar.center().y);
        window.simulate_mouse_move(three_quarters, cx);
        window.render_frame(cx);
        let high = view
            .read(cx)
            .test_last_seek_preview()
            .expect("moved hover updates the WebView seek preview");
        assert!(
            (high.0 - 450.0).abs() < 1.0,
            "75% of 10:00 previews 450s; got {}",
            high.0
        );
        assert!(
            (high.1 - 0.75).abs() < 0.01,
            "preview fraction follows the moved pointer; got {}",
            high.1
        );
        assert!(
            high.3.contains("7:30"),
            "75% preview label carries 7:30; got {:?}",
            high.3
        );
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "moving the hover preview keeps the control bar height stable"
        );

        window.simulate_mouse_move(point(px(1.), px(1.)), cx);
        window.render_frame(cx);
        assert_id_absent(
            window,
            "player-seek-preview",
            "hover preview hides after leaving",
        );
        assert_eq!(
            view.read(cx).test_last_seek_preview(),
            None,
            "leaving the seek bar clears the WebView preview"
        );
    })
    .expect("seek hover preview flow failed");
    cx.run_until_parked();
}
