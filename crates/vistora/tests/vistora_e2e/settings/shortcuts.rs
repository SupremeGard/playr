use gpui_kit::base::Root;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, ElementId, Entity, Pixels, Role, ScrollDelta, TestAppContext, Window,
    WindowHandle, point, px, rgb,
};
use vistora::test_api::{Page, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::support::{
    open_search_page_via_palette, open_settings_from_menu, open_shell_window,
    open_shell_window_sized,
};

use super::click_settings_tab;

const PLAYER_URL: &str = "https://example.com/shortcuts-overlay-demo.mp4";

fn element_bounds(window: &Window, id: &'static str) -> Bounds<Pixels> {
    let element_id = ElementId::from(id);
    window
        .find_all(element_id.clone())
        .into_iter()
        .find(ElementSnapshot::visible)
        .unwrap_or_else(|| panic!("no visible element with id {element_id:?}"))
        .bounds()
}

fn page_scroll_anchor_id(window: &Window) -> ElementId {
    let page_scroll = ElementId::from("page-scroll");
    let viewport = window.viewport_size();
    let comfortable = |element: &ElementSnapshot| {
        let bounds = element.bounds();
        element.visible()
            && element.path().contains(&page_scroll)
            && bounds.top() >= px(110.0)
            && bounds.bottom() <= viewport.height - px(110.0)
    };
    let unique_last = |element: &ElementSnapshot| {
        let last = element
            .path()
            .last()
            .expect("observed element paths are nonempty");
        (window.find_all(last.clone()).len() == 1).then(|| last.clone())
    };
    window
        .elements()
        .iter()
        .filter(|element| comfortable(element) && element.role() == Some(Role::Button))
        .find_map(&unique_last)
        .or_else(|| {
            window
                .elements()
                .iter()
                .filter(|element| comfortable(element))
                .find_map(&unique_last)
        })
        .expect("a comfortably visible element inside the page scroll container")
}

fn scroll_comfortably_into_view(window: &mut Window, cx: &mut gpui_kit::App, id: &str) {
    let target = ElementId::from(id.to_owned());
    let margin_top = px(100.0);
    let margin_bottom = px(100.0);
    let mut last_bounds = Bounds::default();
    let mut last_visible = false;
    let mut history: Vec<String> = Vec::new();
    for _ in 0..16 {
        window.render_frame(cx);
        let snapshot = window
            .find_all(target.clone())
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("missing element {id}"));
        let bounds = snapshot.bounds();
        let viewport = window.viewport_size();
        last_bounds = bounds;
        last_visible = snapshot.visible();
        if snapshot.visible()
            && bounds.top() >= margin_top
            && bounds.bottom() <= viewport.height - margin_bottom
        {
            return;
        }
        let delta_y = if bounds.top() < margin_top {
            margin_top - bounds.top()
        } else {
            (viewport.height - margin_bottom) - bounds.bottom()
        };
        if f32::from(delta_y).abs() < 1.0 {
            return;
        }
        let anchor = page_scroll_anchor_id(window);
        let anchor_info = window
            .find_all(anchor.clone())
            .into_iter()
            .next()
            .map(|snapshot| snapshot.bounds());
        history.push(format!(
            "bounds={bounds:?} delta={delta_y:?} anchor={anchor:?} anchor_bounds={anchor_info:?}"
        ));
        if history.len() > 4 {
            history.remove(0);
        }
        window.scroll(anchor, ScrollDelta::Pixels(point(px(0.), delta_y)), cx);
    }
    let viewport = window.viewport_size();
    panic!(
        "element {id} did not scroll comfortably into view: bounds={last_bounds:?} visible={last_visible} viewport={viewport:?} history={history:?}"
    );
}

fn scroll_click(window: &mut Window, cx: &mut gpui_kit::App, id: &str) {
    scroll_comfortably_into_view(window, cx, id);
    window.render_frame(cx);
    window.click(ElementId::from(id.to_owned()), cx);
    window.render_frame(cx);
}

fn focused_endpoint_count(window: &Window) -> usize {
    window
        .elements()
        .into_iter()
        .filter(|element| element.focused() == Some(true))
        .count()
}

fn focused_label(window: &Window) -> Option<String> {
    window
        .elements()
        .into_iter()
        .filter(|element| element.focused() == Some(true))
        .max_by_key(|element| element.path().len())
        .and_then(|element| element.label().map(str::to_owned))
}

fn focus_player_root(window: &mut Window, cx: &mut gpui_kit::App) {
    window.render_frame(cx);
    for _ in 0..80 {
        window.press("tab", cx);
        if window.focused(cx).is_some() && focused_endpoint_count(window) == 0 {
            return;
        }
    }
    panic!("tabbing did not reach the root focus handle");
}

fn open_player_url(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
    url: &str,
) {
    window.render_frame(cx);
    open_search_page_via_palette(window, view, cx);
    window.render_frame(cx);
    window.click("search-input", cx);
    window.input(url, cx);
    window.press("enter", cx);
}

fn assert_accessible_hit_target(window: &Window, id: &'static str) {
    let bounds = element_bounds(window, id);
    assert!(
        bounds.size.width >= px(43.5) && bounds.size.height >= px(43.5),
        "{id} hit target must be at least 44x44 px, got {:?}",
        bounds.size
    );
}

fn assert_responsive_header_geometry(window: &Window, label: &str, captions_allowed: bool) {
    let viewport = window.viewport_size();
    let mut ids = vec![
        "header-profile-menu",
        "header-logo",
        "header-nav-home",
        "header-nav-movies",
        "header-nav-tv-shows",
        "header-nav-my-list",
        "header-nav-downloads",
        "search-input",
        "page-scroll",
    ];
    if captions_allowed {
        ids.extend(["window-minimize", "window-zoom", "window-close"]);
    }
    for id in ids {
        let bounds = element_bounds(window, id);
        assert!(
            bounds.left() >= px(-0.5)
                && bounds.right() <= viewport.width + px(0.5)
                && bounds.top() >= px(-0.5)
                && bounds.bottom() <= viewport.height + px(0.5),
            "{label}: {id} bounds {bounds:?} overflow viewport {viewport:?}"
        );
    }
    if captions_allowed {
        assert_accessible_hit_target(window, "window-close");
        assert_ne!(
            window.find("window-close").disabled(),
            Some(true),
            "{label}: close control must stay enabled"
        );
    }
}

#[gpui_kit::test]
fn shortcuts_accessibility_flow(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        window.render_frame(cx);

        settings_accessibility_controls(window, &view, cx);
        click_settings_tab(window, cx, "Shortcuts");
        settings_shortcut_capture_and_conflict(window, &view, cx);
        settings_shortcut_reset_preset_and_save(window, &view, cx);
    })
    .expect("settings accessibility and shortcuts update failed");
    cx.run_until_parked();

    cx.update(|cx| cx.set_reduce_motion(false));
    let (handle2, view2) = open_shell_window(cx);
    assert_saved_settings_at_boot(cx, &view2);
    assert_reloaded_settings_and_open_player(cx, handle2, &view2);
    enter_player_session(cx, &view2);
    run_player_shortcut_flow(cx, handle2, &view2);
    assert_narrow_settings_layout(cx);
}

fn settings_accessibility_controls(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    let captions_allowed = !cx.platform_info().is_mac();
    scroll_click(window, cx, "settings-text-scale");
    assert_eq!(
        view.read(cx).test_text_scale_percent(),
        115,
        "text scale cycles 100% -> 115%"
    );
    assert!(
        (cx.theme().font_size.as_f32() - 18.4).abs() < 0.05,
        "text scale applies the rem base live: {:?}",
        cx.theme().font_size
    );
    scroll_click(window, cx, "settings-text-scale");
    assert_eq!(
        view.read(cx).test_text_scale_percent(),
        130,
        "text scale cycles 115% -> 130%"
    );
    assert!(
        (cx.theme().font_size.as_f32() - 20.8).abs() < 0.05,
        "130% text scale applies: {:?}",
        cx.theme().font_size
    );
    window.render_frame(cx);
    assert_responsive_header_geometry(window, "130% text scale", captions_allowed);
    scroll_click(window, cx, "settings-text-scale");
    assert_eq!(
        view.read(cx).test_text_scale_percent(),
        150,
        "text scale cycles 130% -> 150%"
    );
    assert!(
        (cx.theme().font_size.as_f32() - 24.0).abs() < 0.05,
        "150% text scale applies: {:?}",
        cx.theme().font_size
    );
    window.render_frame(cx);
    assert_responsive_header_geometry(window, "150% text scale", captions_allowed);
    scroll_click(window, cx, "settings-text-scale");
    assert_eq!(
        view.read(cx).test_text_scale_percent(),
        85,
        "text scale cycles 150% -> 85%"
    );
    assert!(
        (cx.theme().font_size.as_f32() - 13.6).abs() < 0.05,
        "85% text scale shrinks the rem base: {:?}",
        cx.theme().font_size
    );
    scroll_comfortably_into_view(window, cx, "settings-text-scale");
    window.render_frame(cx);
    assert_accessible_hit_target(window, "settings-text-scale");
    scroll_click(window, cx, "settings-high-contrast");
    assert!(view.read(cx).test_high_contrast());
    let black: gpui_kit::Hsla = rgb(0x0000_0000).into();
    assert_eq!(
        cx.theme().background,
        black,
        "high contrast switches the live palette"
    );

    scroll_click(window, cx, "settings-reduce-motion");
    assert_eq!(view.read(cx).test_reduce_motion_mode(), "reduced");
    assert!(cx.reduce_motion(), "reduced motion preference applies live");
    scroll_click(window, cx, "settings-reduce-motion");
    assert_eq!(view.read(cx).test_reduce_motion_mode(), "full");
    assert!(!cx.reduce_motion(), "full motion clears reduce motion");
    scroll_click(window, cx, "settings-reduce-motion");
    assert_eq!(view.read(cx).test_reduce_motion_mode(), "system");
    assert!(!cx.reduce_motion(), "system follows the test baseline");
    scroll_click(window, cx, "settings-reduce-motion");
    assert_eq!(view.read(cx).test_reduce_motion_mode(), "reduced");
    assert!(cx.reduce_motion());
}

fn settings_shortcut_capture_and_conflict(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    scroll_click(window, cx, "settings-shortcut-rebind-toggle_play");
    assert_eq!(
        view.read(cx).test_shortcut_capture().as_deref(),
        Some("toggle_play")
    );
    window.render_frame(cx);
    assert!(window.find("settings-shortcut-capture").visible());
    assert_eq!(
        window.find("settings-shortcut-capture").role(),
        Some(Role::Status)
    );
    window.press("backspace", cx);
    window.render_frame(cx);
    let (kind, text) = view
        .read(cx)
        .test_shortcut_feedback()
        .expect("reserved Backspace shows validation feedback");
    assert_eq!(kind, "error", "{text}");
    assert!(text.contains("Backspace"), "{text}");
    assert_eq!(
        view.read(cx).test_shortcut_capture().as_deref(),
        Some("toggle_play"),
        "reserved rejection keeps capture open for another key"
    );
    assert!(window.find("settings-shortcut-feedback").visible());
    assert_eq!(
        window.find("settings-shortcut-feedback").role(),
        Some(Role::Note)
    );
    window.press("escape", cx);
    window.render_frame(cx);
    assert_eq!(view.read(cx).test_shortcut_capture(), None);
    assert_eq!(view.read(cx).test_shortcut_feedback(), None);

    scroll_click(window, cx, "settings-shortcut-rebind-toggle_play");
    window.press("p", cx);
    window.render_frame(cx);
    let (kind, text) = view
        .read(cx)
        .test_shortcut_feedback()
        .expect("conflict feedback");
    assert_eq!(kind, "conflict", "{text}");
    assert!(text.contains("Previous episode"), "{text}");
    assert_eq!(
        view.read(cx).test_shortcut_binding_labels("toggle_play"),
        ["P"]
    );
    assert_eq!(
        view.read(cx).test_shortcut_binding_labels("prev_episode"),
        Vec::<String>::new()
    );
    assert!(
        window
            .find("settings-shortcut-keys-toggle_play")
            .label()
            .unwrap_or_default()
            .ends_with(": P")
    );

    scroll_click(window, cx, "settings-shortcut-unbind-toggle_play");
    let labels = view.read(cx).test_shortcut_binding_labels("toggle_play");
    assert_eq!(
        labels,
        Vec::<String>::new(),
        "disabled={:?} feedback={:?} capture={:?}",
        window
            .find("settings-shortcut-unbind-toggle_play")
            .disabled(),
        view.read(cx).test_shortcut_feedback(),
        view.read(cx).test_shortcut_capture(),
    );
    assert!(
        window
            .find("settings-shortcut-keys-toggle_play")
            .label()
            .unwrap_or_default()
            .contains("Unbound")
    );
    assert_eq!(
        window
            .find("settings-shortcut-unbind-toggle_play")
            .disabled(),
        Some(true)
    );
}

fn settings_shortcut_reset_preset_and_save(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    scroll_click(window, cx, "settings-shortcut-reset-toggle_play");
    assert_eq!(
        view.read(cx).test_shortcut_binding_labels("toggle_play"),
        ["Space"]
    );
    scroll_click(window, cx, "settings-shortcut-reset-prev_episode");
    assert_eq!(
        view.read(cx).test_shortcut_binding_labels("prev_episode"),
        ["P"]
    );

    scroll_click(window, cx, "settings-shortcut-preset");
    assert_eq!(view.read(cx).test_shortcut_preset(), "mpv");
    assert_eq!(
        view.read(cx).test_shortcut_binding_labels("toggle_play"),
        ["Space", "P"]
    );
    assert!(
        window
            .find("settings-shortcut-preset")
            .label()
            .unwrap_or_default()
            .contains("mpv-inspired")
    );
    scroll_click(window, cx, "settings-shortcut-preset");
    assert_eq!(view.read(cx).test_shortcut_preset(), "vlc");
    scroll_click(window, cx, "settings-shortcut-reset-all");
    assert_eq!(view.read(cx).test_shortcut_preset(), "vlc");
    assert_eq!(
        view.read(cx).test_shortcut_binding_labels("shuttle_faster"),
        ["+"]
    );
    scroll_click(window, cx, "settings-shortcut-preset");
    assert_eq!(view.read(cx).test_shortcut_preset(), "default");
    assert_eq!(
        view.read(cx).test_shortcut_binding_labels("toggle_play"),
        ["Space"]
    );

    scroll_click(window, cx, "settings-shortcut-rebind-toggle_play");
    window.press("t", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).test_shortcut_binding_labels("toggle_play"),
        ["T"]
    );
    scroll_click(window, cx, "settings-shortcut-unbind-toggle_info");
    assert_eq!(
        view.read(cx).test_shortcut_binding_labels("toggle_info"),
        Vec::<String>::new()
    );
    scroll_click(window, cx, "settings-save");
}

fn assert_saved_settings_at_boot(cx: &mut TestAppContext, view: &Entity<VistoraView>) {
    cx.update(|cx| {
        assert!(
            cx.reduce_motion(),
            "saved reduced-motion preference applies when the window boots"
        );
        assert!(
            (cx.theme().font_size.as_f32() - 13.6).abs() < 0.05,
            "saved text scale applies at boot: {:?}",
            cx.theme().font_size
        );
        let black: gpui_kit::Hsla = rgb(0x0000_0000).into();
        assert_eq!(
            cx.theme().background,
            black,
            "saved high contrast applies at boot"
        );
        let state = view.read(cx);
        assert_eq!(state.test_text_scale_percent(), 85);
        assert!(state.test_high_contrast());
        assert_eq!(state.test_reduce_motion_mode(), "reduced");
        assert_eq!(state.test_shortcut_preset(), "default");
        assert_eq!(state.test_shortcut_binding_labels("toggle_play"), ["T"]);
        assert_eq!(
            state.test_shortcut_binding_labels("toggle_info"),
            Vec::<String>::new()
        );
    });
}

fn assert_reloaded_settings_and_open_player(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        open_settings_from_menu(window, view, cx);
        window.render_frame(cx);
        click_settings_tab(window, cx, "Shortcuts");
        scroll_comfortably_into_view(window, cx, "settings-shortcut-keys-toggle_play");
        assert_eq!(
            window.find("settings-shortcut-keys-toggle_play").label(),
            Some("Play / pause: T"),
            "reloaded shortcut row shows the persisted custom key"
        );
        scroll_comfortably_into_view(window, cx, "settings-shortcut-keys-toggle_info");
        assert!(
            window
                .find("settings-shortcut-keys-toggle_info")
                .label()
                .unwrap_or_default()
                .contains("Unbound")
        );

        open_player_url(window, view, cx, PLAYER_URL);
    })
    .expect("reloaded settings + player open failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let play_id = format!("search-play-{PLAYER_URL}");
        scroll_comfortably_into_view(window, cx, &play_id);
        window.render_frame(cx);
        window.click(gpui_kit::ElementId::from(play_id), cx);
    })
    .expect("play result click failed");
    cx.run_until_parked();
}

fn enter_player_session(cx: &mut TestAppContext, view: &Entity<VistoraView>) {
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).page(),
            Page::Player,
            "direct URL result opens the player page"
        );
        view.update(cx, |view, cx| {
            view.test_seed_live_embedded_session_state("Shortcut Flow", 12.0);
            view.test_set_live_player_chrome_visible();
            cx.notify();
        });
    });
    cx.run_until_parked();
}

fn run_player_shortcut_flow(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        assert_player_shortcut_rebind_and_overlay(window, view, cx);
        assert_overlay_keyboard_close_and_player_hit_targets(window, view, cx);
        assert_player_tab_order(window, view, cx);
    })
    .expect("player shortcut and overlay flow failed");
    cx.run_until_parked();
}

fn assert_player_shortcut_rebind_and_overlay(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    window.render_frame(cx);
    focus_player_root(window, cx);

    assert!(
        view.read(cx).player_state().playing,
        "seeded player starts playing"
    );
    window.press("t", cx);
    window.render_frame(cx);
    assert!(
        !view.read(cx).player_state().playing,
        "rebound T pauses playback"
    );
    window.press("space", cx);
    window.render_frame(cx);
    assert!(
        !view.read(cx).player_state().playing,
        "old Space binding no longer toggles after rebind"
    );
    window.press("t", cx);
    window.render_frame(cx);
    assert!(
        view.read(cx).player_state().playing,
        "rebound T resumes playback"
    );

    window.press("?", cx);
    window.render_frame(cx);
    assert!(
        view.read(cx).test_shortcuts_overlay_open(),
        "? opens the shortcuts overlay"
    );
    let panel_id = ElementId::from("shortcuts-overlay-panel");
    let panel = window.find(panel_id.clone());
    assert!(panel.visible(), "overlay panel is visible");
    assert_eq!(panel.role(), Some(Role::Dialog));
    assert_eq!(panel.label(), Some("Keyboard shortcuts"));
    assert_eq!(
        panel.focused(),
        Some(true),
        "overlay focus moves to the panel"
    );
    let panel_bounds = panel.bounds();
    let viewport = window.viewport_size();
    assert!(
        panel_bounds.left() >= px(0.0)
            && panel_bounds.top() >= px(0.0)
            && panel_bounds.right() <= viewport.width
            && panel_bounds.bottom() <= viewport.height,
        "shortcuts overlay stays inside the viewport: panel={panel_bounds:?} viewport={viewport:?}"
    );
    assert!(
        panel_bounds.size.width <= px(704.0) + px(0.5),
        "shortcuts overlay keeps its 44rem max width: panel={panel_bounds:?}"
    );
    let row_id = ElementId::from("shortcuts-overlay-row-toggle_play");
    assert!(
        window
            .find_all(row_id.clone())
            .iter()
            .any(ElementSnapshot::visible),
        "overlay lists TogglePlay"
    );
    assert_eq!(window.find(row_id).label(), Some("Play / pause: T"));
    assert!(
        window
            .find_all(ElementId::from("shortcuts-overlay-row-toggle_info"))
            .iter()
            .all(|element| !element.visible()),
        "unbound ToggleInfo is omitted from the overlay"
    );

    window.render_frame(cx);
    window.scroll(
        ElementId::from("shortcuts-overlay-scroll"),
        ScrollDelta::Pixels(point(px(0.), px(-260.))),
        cx,
    );
    window.render_frame(cx);
    let offset = view.read(cx).test_shortcuts_overlay_scroll_y();
    assert!(
        offset < -0.5,
        "overlay content scrolls inside the existing window, offset={offset}"
    );

    window.press("escape", cx);
    window.render_frame(cx);
    assert!(!view.read(cx).test_shortcuts_overlay_open());
    assert_eq!(
        view.read(cx).page(),
        Page::Player,
        "Escape closes the overlay without leaving the player"
    );
    assert!(
        window.focused(cx).is_some() && focused_endpoint_count(window) == 0,
        "closing the overlay restores focus to the player root"
    );
}

fn assert_overlay_keyboard_close_and_player_hit_targets(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    window.press("?", cx);
    window.render_frame(cx);
    let mut closed_with_keyboard = false;
    for _ in 0..8 {
        window.press("tab", cx);
        window.render_frame(cx);
        if focused_label(window).as_deref() == Some("Close keyboard shortcuts") {
            window.press("enter", cx);
            window.render_frame(cx);
            closed_with_keyboard = true;
            break;
        }
    }
    assert!(
        closed_with_keyboard,
        "Tab reaches the overlay close button; focused={:?}",
        focused_label(window)
    );
    assert!(!view.read(cx).test_shortcuts_overlay_open());
    assert_eq!(view.read(cx).page(), Page::Player);
    assert!(
        window.focused(cx).is_some() && focused_endpoint_count(window) == 0,
        "Enter on Close restores player root focus"
    );

    window.render_frame(cx);
    for id in [
        "player-back",
        "player-toggle-play",
        "player-seek-back",
        "player-seek-forward",
        "player-cycle-speed",
        "player-toggle-tracks",
        "player-toggle-options",
        "player-toggle-mute",
        "player-open-external",
        "player-fullscreen",
    ] {
        assert_accessible_hit_target(window, id);
    }
    assert_eq!(window.find("player-back").label(), Some("Back"));
    assert_eq!(window.find("player-fullscreen").label(), Some("Fullscreen"));
    for id in [
        "player-back",
        "player-toggle-play",
        "player-seek-forward",
        "player-toggle-options",
        "player-open-external",
        "player-fullscreen",
    ] {
        assert_eq!(
            window.find(id).description(),
            None,
            "{id}: controller must not open native tooltip popups on hover"
        );
    }
}

fn assert_player_tab_order(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    focus_player_root(window, cx);
    let mut labels: Vec<String> = Vec::new();
    for _ in 0..80 {
        window.press("tab", cx);
        window.render_frame(cx);
        if let Some(label) = focused_label(window)
            && labels.last() != Some(&label)
        {
            labels.push(label);
        }
    }
    let position = |want: &str| labels.iter().position(|label| label == want);
    let play_label = if view.read(cx).player_state().playing {
        "PAUSE"
    } else {
        "PLAY"
    };
    let back = position("Back");
    let play = position(play_label);
    let tracks = position("Audio & subtitles");
    let options = position("Playback options");
    let mute = position("Mute");
    let fullscreen = position("Fullscreen");
    for (name, index) in [
        ("Back", back),
        (play_label, play),
        ("Audio & subtitles", tracks),
        ("Playback options", options),
        ("Mute", mute),
        ("Fullscreen", fullscreen),
    ] {
        assert!(
            index.is_some(),
            "tab traversal misses {name}; labels={labels:?}"
        );
    }
    assert!(
        back < play && play < tracks && tracks < options && options < mute && mute < fullscreen,
        "tab order follows visual/control order: labels={labels:?}"
    );
}

fn assert_narrow_settings_layout(cx: &mut TestAppContext) {
    let (handle3, view3) = open_shell_window_sized(cx, 390., 820.);
    cx.update_window(handle3.into(), |_, window, cx| {
        window.render_frame(cx);
        open_settings_from_menu(window, &view3, cx);
        window.render_frame(cx);
        {
            let id = "settings-accessibility-text-scale";
            scroll_comfortably_into_view(window, cx, id);
            window.render_frame(cx);
            let bounds = element_bounds(window, id);
            let viewport = window.viewport_size();
            assert!(
                bounds.left() >= px(-1.0) && bounds.right() <= viewport.width + px(1.0),
                "narrow layout keeps {id} inside 390px: bounds={bounds:?} viewport={viewport:?}"
            );
        }
        click_settings_tab(window, cx, "Shortcuts");
        for id in [
            "settings-shortcut-row-toggle_play",
            "settings-shortcut-rebind-toggle_play",
        ] {
            scroll_comfortably_into_view(window, cx, id);
            window.render_frame(cx);
            let bounds = element_bounds(window, id);
            let viewport = window.viewport_size();
            assert!(
                bounds.left() >= px(-1.0) && bounds.right() <= viewport.width + px(1.0),
                "narrow layout keeps {id} inside 390px: bounds={bounds:?} viewport={viewport:?}"
            );
        }
    })
    .expect("narrow settings accessibility layout failed");
    cx.run_until_parked();
}
