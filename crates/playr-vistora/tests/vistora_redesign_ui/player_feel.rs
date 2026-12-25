use std::path::Path;
use std::time::Duration;

use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    App, AppContext as _, Entity, InputEvent as _, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, Pixels, Point, Role, TestAppContext, Window, point, px,
};
use playr_vistora::test_api::VistoraView;

use super::player_fullscreen::{hide_chrome, open_live_player_window_sized, show_full_chrome};
use super::support::{
    advance_clock, assert_id_absent, assert_id_visible, element_bounds, element_label,
};

const RAPID_SEEK_URL: &str = "https://example.com/player-rapid-seek.mp4";
const OSD_WAKE_URL: &str = "https://example.com/player-osd-wake.mp4";
const SEEK_HOVER_URL: &str = "https://example.com/player-seek-hover.mp4";
const SPEED_HOLD_KEY_URL: &str = "https://example.com/player-speed-hold-key.mp4";
const SPEED_HOLD_POINTER_URL: &str = "https://example.com/player-speed-hold-pointer.mp4";
const OPTIONS_PANEL_URL: &str = "https://example.com/player-options-panel.mp4";
const COMPACT_OPTIONS_URL: &str = "https://example.com/player-compact-options-panel.mp4";
const COMPACT_VOLUME_URL: &str = "https://example.com/player-compact-volume.mp4";

pub fn player_feel_flow(cx: &mut TestAppContext, state_root: &Path) {
    rapid_seek_accumulation_flow(cx, state_root);
    osd_controls_wake_flow(cx, state_root);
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
        assert_options_closed(window, &view, cx);
        assert_options_open(window, &view, cx);
        assert_chapters_and_options_exclusive(window, &view, cx);
        assert_volume_slider_click_and_drag(window, &view, cx);
    })
    .expect("options panel flow failed");
    cx.run_until_parked();
}

fn assert_options_closed(window: &Window, view: &Entity<VistoraView>, cx: &mut App) {
    assert_id_visible(window, "player-toggle-options", "options toggle visible");
    assert_id_visible(window, "player-toggle-chapters", "chapters toggle visible");
    assert_id_visible(window, "player-toggle-subtitles", "CC toggle visible");
    assert!(!view.read(cx).player_state().show_options);
    for (id, reason) in [
        ("player-options-panel", "options panel starts closed"),
        (
            "player-sub-offset-earlier",
            "subtitle controls only appear in the options panel",
        ),
        (
            "player-sub-offset-later",
            "subtitle controls only appear in the options panel",
        ),
        (
            "player-sub-size",
            "subtitle controls only appear in the options panel",
        ),
        ("player-loop-set-a", "loop controls only appear in options"),
        ("player-cycle-audio-track", "audio track lives in options"),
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

fn assert_options_open(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    assert!(view.read(cx).player_state().show_options);
    for (id, reason) in [
        ("player-options-panel", "options panel opens"),
        (
            "player-sub-offset-earlier",
            "subtitle earlier control appears in options",
        ),
        (
            "player-sub-offset-later",
            "subtitle later control appears in options",
        ),
        ("player-sub-size", "subtitle size appears in options"),
        ("player-loop-set-a", "loop A appears in options"),
        ("player-loop-set-b", "loop B appears in options"),
        ("player-loop-clear", "loop clear appears in options"),
    ] {
        assert_id_visible(window, id, reason);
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
        element_label(window, "player-sub-size").as_deref(),
        Some("Subtitle size")
    );
    window.click("player-sub-offset-later", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().subtitle_offset_secs,
        0.5,
        "options panel subtitle later steps the offset"
    );
    window.click("player-loop-set-a", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().loop_a,
        Some(12.0),
        "options panel loop A marks the current position"
    );
}

fn assert_chapters_and_options_exclusive(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
) {
    window.click("player-toggle-chapters", cx);
    window.render_frame(cx);
    let state = view.read(cx).player_state();
    assert!(state.show_chapters, "chapter panel opens");
    assert!(!state.show_options, "opening chapters closes options");
    assert_id_absent(
        window,
        "player-options-panel",
        "options panel hidden while chapters open",
    );
    assert_id_absent(
        window,
        "player-loop-set-a",
        "loop controls hidden while chapters open",
    );
    assert_id_visible(window, "player-chapter-list", "chapter list visible");
    assert_id_visible(
        window,
        "player-prev-chapter",
        "previous chapter icon visible",
    );
    assert_id_visible(window, "player-next-chapter", "next chapter icon visible");
    assert_eq!(
        element_label(window, "player-prev-chapter").as_deref(),
        Some("Previous chapter")
    );
    assert_eq!(
        element_label(window, "player-next-chapter").as_deref(),
        Some("Next chapter")
    );
    window.click("player-next-chapter", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().position_secs,
        300.0,
        "chapter header next seeks to the next chapter"
    );
    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    let state = view.read(cx).player_state();
    assert!(state.show_options, "options panel reopens");
    assert!(!state.show_chapters, "opening options closes chapters");
    assert_id_visible(
        window,
        "player-options-panel",
        "options panel visible again",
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
}

fn compact_volume_slider_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (390., 844.),
        COMPACT_VOLUME_URL,
        "Compact Volume",
    );
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), "compact volume");
        let slider = element_bounds(window, "player-volume-slider");
        assert!(
            slider.size.width > px(0.) && slider.size.width <= px(64.),
            "390x844 compact volume slider stays short; slider={slider:?}"
        );
        assert_volume_slider_click_and_drag(window, &view, cx);
    })
    .expect("compact volume slider flow failed");
    cx.run_until_parked();
}

fn assert_inline_speed_hold(window: &Window, baseline_height: Pixels) {
    assert_id_visible(
        window,
        "player-speed-hold",
        "2x hold status shows inline while held",
    );
    let label = element_label(window, "player-speed-hold").expect("hold status label");
    assert_eq!(
        label, "2x playback while held",
        "hold status announces 2x playback while held"
    );
    assert_eq!(
        window.find("player-speed-hold").role(),
        Some(Role::Status),
        "hold status keeps the status role"
    );
    let hold = element_bounds(window, "player-speed-hold");
    let play = element_bounds(window, "player-toggle-play");
    assert!(
        (hold.center().y - play.center().y).abs() <= px(1.),
        "speed hold renders inline in the controls row; hold={hold:?} play={play:?}"
    );
    assert_eq!(
        element_bounds(window, "player-control-bar").size.height,
        baseline_height,
        "inline speed hold must not add a row or change the control bar height"
    );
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
            window.click("player-cycle-speed", cx);
            window.render_frame(cx);
            let state = view.read(cx).player_state();
            assert_eq!(state.speed, 1.25, "one speed click selects 1.25x");
            assert!(state.playing, "seeded player is playing before hold");
            window.key_down("k", false, cx);
            assert_eq!(
                view.read(cx).player_state().speed,
                1.25,
                "press does not change speed before delay"
            );
            assert_id_absent(
                window,
                "player-speed-hold",
                "hold status waits for 350 ms delay",
            );
            baseline_height
        })
        .expect("keyboard speed hold press failed");

    advance_clock(cx, Duration::from_millis(370));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx).player_state();
        assert_eq!(state.speed, 2.0, "held key engages 2x");
        assert!(state.playing, "engaged hold stays playing");
        assert_inline_speed_hold(window, baseline_height);
        window.key_up("k", cx);
        window.render_frame(cx);
        let restored = view.read(cx).player_state();
        assert_eq!(restored.speed, 1.25, "release restores exact prior speed");
        assert!(
            restored.playing,
            "releasing a held key does not toggle pause"
        );
        assert_id_absent(window, "player-speed-hold", "hold status hides on release");

        window.press("space", cx);
        window.render_frame(cx);
        let paused = view.read(cx).player_state();
        assert!(!paused.playing, "quick space tap toggles pause");
        assert_eq!(paused.speed, 1.25, "tap leaves speed unchanged");
        assert_id_absent(window, "player-speed-hold", "tap never shows hold status");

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
            let center = element_bounds(window, "player-toggle-play").center();
            window.pointer_down(center, MouseButton::Left, cx);
            assert_eq!(
                view.read(cx).player_state().speed,
                1.0,
                "pointer press does not change speed before delay"
            );
            assert_id_absent(
                window,
                "player-speed-hold",
                "hold status waits for pointer delay",
            );
            baseline_height
        })
        .expect("pointer hold press failed");

    advance_clock(cx, Duration::from_millis(370));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx).player_state();
        assert_eq!(state.speed, 2.0, "held pointer engages 2x");
        assert!(state.playing, "pointer hold stays playing");
        assert_inline_speed_hold(window, baseline_height);
        let center = element_bounds(window, "player-toggle-play").center();
        window.pointer_up(center, MouseButton::Left, cx);
        window.render_frame(cx);
        let restored = view.read(cx).player_state();
        assert_eq!(restored.speed, 1.0, "pointer release restores prior speed");
        assert!(restored.playing, "release click is swallowed, no pause");
        assert_id_absent(
            window,
            "player-speed-hold",
            "hold status hides after release",
        );

        let center = element_bounds(window, "player-toggle-play").center();
        window.pointer_down(center, MouseButton::Left, cx);
        window.pointer_up(center, MouseButton::Left, cx);
        window.render_frame(cx);
        let tapped = view.read(cx).player_state();
        assert!(!tapped.playing, "quick pointer click still toggles pause");
        assert_eq!(tapped.speed, 1.0, "quick click keeps speed unchanged");
        assert_id_absent(
            window,
            "player-speed-hold",
            "quick click shows no hold status",
        );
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
        window.pointer_up(point(px(1.), px(1.)), MouseButton::Left, cx);
        window.render_frame(cx);
        let released = view.read(cx).player_state();
        assert_eq!(released.speed, 1.0, "release outside restores speed");
        assert!(released.playing, "release outside does not toggle playback");
        assert_id_absent(
            window,
            "player-speed-hold",
            "hold status hides after outside release",
        );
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
        assert_id_visible(window, "player-osd", "rapid seek shows the accumulated OSD");
        let forward_label = element_label(window, "player-osd").expect("OSD label");
        assert!(
            forward_label.contains("+20 s"),
            "two quick forwards show +20 s; got {forward_label:?}"
        );

        window.click("player-seek-back", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            22.0,
            "a quick back click seeks back from the accumulated position"
        );
        let back_label = element_label(window, "player-osd").expect("OSD label after back");
        assert!(
            back_label.contains("10 s") && !back_label.contains("20 s"),
            "OSD updates after seeking back; got {back_label:?}"
        );
    })
    .expect("rapid seek accumulation failed");
    cx.run_until_parked();
}

fn osd_controls_wake_flow(cx: &mut TestAppContext, state_root: &Path) {
    let (handle, view) =
        open_live_player_window_sized(cx, state_root, (1280., 800.), OSD_WAKE_URL, "OSD Wake");
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, &view, cx, (1., 1.), "osd wake");
        let baseline_height = element_bounds(window, "player-control-bar").size.height;
        hide_chrome(window, &view, cx, "osd wake");
        window.press("down", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().chrome_progress,
            1.0,
            "a key action wakes hidden controls immediately"
        );
        assert_id_visible(window, "player-control-bar", "controls visible after wake");
        assert_id_visible(window, "player-osd", "volume key shows the OSD");
        let label = element_label(window, "player-osd").expect("volume OSD label");
        assert_eq!(label, "Volume 90%", "volume down from full shows 90%");
        assert_eq!(
            window.find("player-osd").role(),
            Some(Role::Status),
            "volume OSD keeps the status role"
        );
        let osd = element_bounds(window, "player-osd");
        let play = element_bounds(window, "player-toggle-play");
        let seek = element_bounds(window, "player-seek-bar");
        assert!(
            (osd.center().y - play.center().y).abs() <= px(1.),
            "volume OSD renders inline in the controls row; osd={osd:?} play={play:?}"
        );
        assert!(
            osd.top() >= seek.bottom() - px(1.),
            "volume OSD sits in the controls row below the seek bar; osd={osd:?} seek={seek:?}"
        );
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "inline OSD must not add a row or change the control bar height"
        );
    })
    .expect("OSD wake flow failed");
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
