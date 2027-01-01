use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    App, ElementId, Entity, Role, ScrollDelta, TestAppContext, Window, WindowHandle, point, px,
};
use vistora::test_api::{Page, VistoraView};

pub use crate::harness::common::set_process_env;

pub const fn palette_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-k"
    } else {
        "ctrl-k"
    }
}

pub const fn select_all_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    }
}

pub fn open_shell_window(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<VistoraView>) {
    open_shell_window_sized(cx, 1280., 800.)
}

pub fn open_shell_window_sized(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (WindowHandle<Root>, Entity<VistoraView>) {
    let (handle, view) = open_shell_window_raw_sized(cx, width, height);
    cx.run_until_parked();
    (handle, view)
}

pub fn open_shell_window_raw_sized(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (WindowHandle<Root>, Entity<VistoraView>) {
    crate::harness::common::open_shell_window_raw_sized(cx, width, height)
}

pub fn click_id(window: &mut Window, cx: &mut App, id: &str) {
    let id = ElementId::from(id.to_owned());
    window.render_frame(cx);
    window.click(id, cx);
}

pub fn click_expect_page(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    id: &str,
    page: Page,
) {
    click_id(window, cx, id);
    assert_eq!(view.read(cx).page(), page, "clicking {id}");
}

pub fn open_search_page_via_palette(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    window.press("escape", cx);
    let palette_key = palette_shortcut();
    window.press(palette_key, cx);
    assert!(
        view.read(cx).palette_is_open(),
        "{palette_key} opens the palette"
    );
    window.render_frame(cx);
    window.click("palette-item-go-search", cx);
    assert!(
        !view.read(cx).palette_is_open(),
        "clicking Go to Search closes the palette"
    );
}

pub fn open_settings_from_menu(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    window.click("header-profile-menu", cx);
    window.render_frame(cx);
    window.click("profile-menu-settings", cx);
    assert_eq!(view.read(cx).page(), Page::Settings);
}

pub fn assert_id_visible(window: &Window, id: &str, message: &str) {
    let id = ElementId::from(id.to_owned());
    assert!(
        window
            .find_all(id.clone())
            .iter()
            .any(ElementSnapshot::visible),
        "{message}; id: {id:?}"
    );
}

pub fn assert_element_visible(window: &Window, id: &ElementId, message: &str) {
    assert!(
        window
            .find_all(id.clone())
            .iter()
            .any(ElementSnapshot::visible),
        "{message}; id: {id:?}"
    );
}

pub fn assert_id_absent(window: &Window, id: &str, message: &str) {
    let id = ElementId::from(id.to_owned());
    assert!(
        window.find_all(id.clone()).is_empty(),
        "{message}; id: {id:?} was present"
    );
}

pub fn assert_single_player_back(window: &Window, message: &str) {
    let backs: Vec<ElementSnapshot> = window
        .find_all_by_label("Back")
        .into_iter()
        .filter(ElementSnapshot::visible)
        .collect();
    assert_eq!(
        backs.len(),
        1,
        "{message}: expected exactly one visible Back control, found {}: {:?}",
        backs.len(),
        backs.iter().map(ElementSnapshot::path).collect::<Vec<_>>()
    );
    let visible_id_count = |id: &str| {
        window
            .find_all(ElementId::from(id.to_owned()))
            .iter()
            .filter(|element| element.visible())
            .count()
    };
    assert_eq!(
        visible_id_count("player-back"),
        1,
        "{message}: the surviving Back keeps the player-back id"
    );
    assert_eq!(
        visible_id_count("player-back-bar"),
        0,
        "{message}: no duplicate player-back-bar id"
    );
}

pub fn assert_id_enabled(window: &Window, id: &str, message: &str) {
    let snapshot = window.find(ElementId::from(id.to_owned()));
    assert_ne!(
        snapshot.disabled(),
        Some(true),
        "{message}; id: {id} must be enabled"
    );
}

pub fn element_label(window: &Window, id: &str) -> Option<String> {
    window
        .try_find(ElementId::from(id.to_owned()))
        .and_then(|snapshot| snapshot.label().map(str::to_owned))
}

pub fn input_value(window: &Window, frame_id: &ElementId) -> Option<String> {
    window
        .find_all(frame_id.clone())
        .into_iter()
        .find_map(|snapshot| snapshot.value().map(str::to_owned))
}

pub fn text_input_with_value(window: &Window, want: &str) -> ElementId {
    let inputs: Vec<_> = window
        .elements()
        .into_iter()
        .filter(|element| element.role() == Some(Role::TextInput))
        .collect();
    let inner_id = ElementId::from("input-state");
    let found = inputs
        .iter()
        .filter(|element| element.value() == Some(want))
        .min_by_key(|element| element.path().last() == Some(&inner_id));
    let snapshot = found.unwrap_or_else(|| {
        panic!(
            "no text input with value {want:?}; inputs (last id segment, value, label, placeholder): {:?}",
            inputs
                .iter()
                .map(|element| (
                    element.path().last().cloned(),
                    element.value().map(str::to_owned),
                    element.label().map(str::to_owned),
                    element.placeholder().map(str::to_owned),
                ))
                .collect::<Vec<_>>()
        )
    });
    let last = snapshot
        .path()
        .last()
        .expect("observed element paths are nonempty");
    let frame = if last == &inner_id {
        snapshot
            .path()
            .iter()
            .rev()
            .nth(2)
            .expect("inner editor sits below its input frame segment")
    } else {
        last
    };
    frame.clone()
}

pub fn focused_snapshot(window: &Window) -> Option<ElementSnapshot> {
    window
        .elements()
        .into_iter()
        .filter(|element| element.focused() == Some(true))
        .max_by_key(|element| element.path().len())
}

pub fn tab_until_focused_label(
    window: &mut Window,
    cx: &mut App,
    label: &str,
    max_tabs: usize,
) -> bool {
    for _ in 0..max_tabs {
        window.press("tab", cx);
        if focused_snapshot(window)
            .and_then(|snapshot| snapshot.label().map(str::to_owned))
            .as_deref()
            == Some(label)
        {
            return true;
        }
    }
    false
}

pub fn tab_focus_labels(window: &mut Window, cx: &mut App, max_tabs: usize) -> Vec<String> {
    let mut labels = Vec::new();
    for _ in 0..max_tabs {
        window.press("tab", cx);
        if let Some(label) = focused_snapshot(window).and_then(|s| s.label().map(str::to_owned)) {
            labels.push(label);
        }
    }
    labels
}

pub fn advance_clock(cx: &mut TestAppContext, duration: Duration) {
    cx.executor().advance_clock(duration);
    cx.run_until_parked();
}

fn scroll_anchor_id(window: &Window) -> ElementId {
    let page_scroll = ElementId::from("page-scroll");
    let viewport = window.viewport_size();
    let inside =
        |element: &ElementSnapshot| element.visible() && element.path().contains(&page_scroll);
    let comfortably_inside = |element: &ElementSnapshot| {
        let center = element.bounds().center();
        center.y >= px(100.)
            && center.y <= viewport.height - px(60.)
            && center.x >= px(10.)
            && center.x <= viewport.width - px(10.)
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
        .filter(|element| {
            inside(element) && comfortably_inside(element) && element.role() == Some(Role::Button)
        })
        .find_map(&unique_last)
        .or_else(|| {
            window
                .elements()
                .iter()
                .filter(|element| inside(element) && comfortably_inside(element))
                .find_map(&unique_last)
        })
        .expect("a comfortably visible element inside the page scroll container")
}

pub fn scroll_until_visible(window: &mut Window, cx: &mut App, id: &str) {
    let target = ElementId::from(id.to_owned());
    let viewport = window.viewport_size();
    let comfortably_visible = |snapshot: &ElementSnapshot| {
        snapshot.visible()
            && snapshot.bounds().top() >= px(90.)
            && snapshot.bounds().bottom() <= viewport.height - px(30.)
    };
    for _ in 0..12 {
        window.render_frame(cx);
        let snapshots = window.find_all(target.clone());
        if snapshots.iter().any(comfortably_visible) {
            return;
        }
        let target_y = snapshots
            .first()
            .map_or(px(0.), |snapshot| snapshot.bounds().origin.y);
        let anchor = scroll_anchor_id(window);
        window.scroll(
            anchor,
            ScrollDelta::Pixels(point(px(0.), px(200.) - target_y)),
            cx,
        );
    }
    window.render_frame(cx);
    assert!(
        window
            .find_all(target.clone())
            .iter()
            .any(comfortably_visible),
        "element {id} never became comfortably visible after scrolling; snapshots: {:?}",
        window
            .find_all(target)
            .iter()
            .map(|s| format!("{:?} visible={}", s.bounds(), s.visible()))
            .collect::<Vec<_>>()
    );
}

fn scroll_anchor_id_visible(window: &Window) -> ElementId {
    let page_scroll = ElementId::from("page-scroll");
    let inside =
        |element: &ElementSnapshot| element.visible() && element.path().contains(&page_scroll);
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
        .filter(|element| inside(element) && element.role() == Some(Role::Button))
        .find_map(&unique_last)
        .or_else(|| {
            window
                .elements()
                .iter()
                .filter(|element| inside(element))
                .find_map(&unique_last)
        })
        .expect("a visible element inside the page scroll container")
}

pub fn scroll_until_visible_loose(window: &mut Window, cx: &mut App, id: &ElementId) {
    for _ in 0..6 {
        window.render_frame(cx);
        let snapshots = window.find_all(id.clone());
        if snapshots.iter().any(ElementSnapshot::visible) {
            return;
        }
        let target_y = snapshots
            .first()
            .map_or(px(0.), |snapshot| snapshot.bounds().origin.y);
        let anchor = scroll_anchor_id_visible(window);
        window.scroll(
            anchor,
            ScrollDelta::Pixels(point(px(0.), px(200.) - target_y)),
            cx,
        );
    }
    window.render_frame(cx);
    assert!(
        window
            .find_all(id.clone())
            .iter()
            .any(ElementSnapshot::visible),
        "element {id:?} never became visible after scrolling the settings page; snapshots: {:?}",
        window
            .find_all(id.clone())
            .iter()
            .map(|s| format!("{:?} visible={}", s.bounds(), s.visible()))
            .collect::<Vec<_>>()
    );
}

pub fn scroll_and_click(window: &mut Window, cx: &mut App, id: &str) {
    scroll_until_visible(window, cx, id);
    window.click(ElementId::from(id.to_owned()), cx);
}

pub fn element_bounds(window: &Window, id: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let element_id = ElementId::from(id.to_owned());
    window
        .find_all(element_id.clone())
        .into_iter()
        .find(ElementSnapshot::visible)
        .unwrap_or_else(|| panic!("no visible element with id {element_id:?}"))
        .bounds()
}
