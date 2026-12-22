use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle, px, size};
use playr_vistora::test_api::{Page, VistoraView};

pub(super) fn click_id(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App, id: &'static str) {
    window.render_frame(cx);
    window.click(id, cx);
}

pub(super) fn click_expect_page(
    window: &mut gpui_kit::Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
    id: &'static str,
    page: Page,
) {
    click_id(window, cx, id);
    assert_eq!(view.read(cx).page(), page, "clicking {id}");
}

pub(super) fn open_legacy_search_page(
    window: &mut gpui_kit::Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    window.render_frame(cx);
    window.press("escape", cx);
    window.press("ctrl-k", cx);
    assert!(view.read(cx).palette_is_open(), "ctrl-k opens the palette");
    window.render_frame(cx);
    window.click("palette-item-go-search", cx);
    assert!(
        !view.read(cx).palette_is_open(),
        "clicking Go to Search closes the palette"
    );
}

pub(super) fn open_settings_from_menu(
    window: &mut gpui_kit::Window,
    view: &Entity<VistoraView>,
    cx: &mut gpui_kit::App,
) {
    window.render_frame(cx);
    window.click("header-profile-menu", cx);
    window.render_frame(cx);
    window.click("profile-menu-settings", cx);
    assert_eq!(view.read(cx).page(), Page::Settings);
}

pub(super) fn open_shell_window_sized(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (WindowHandle<gpui_kit::base::Root>, Entity<VistoraView>) {
    let mut content: Option<Entity<VistoraView>> = None;
    let handle = cx.open_window(size(px(width), px(height)), |window, cx| {
        let view = cx.new(|cx| VistoraView::new(window, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = content.expect("window builder ran");
    cx.run_until_parked();
    (handle, view)
}

pub(super) fn open_shell_window(
    cx: &mut TestAppContext,
) -> (WindowHandle<gpui_kit::base::Root>, Entity<VistoraView>) {
    open_shell_window_sized(cx, 1280., 800.)
}

pub(super) fn assert_id_visible(
    window: &gpui_kit::Window,
    id: &gpui_kit::ElementId,
    message: &str,
) {
    assert!(
        window
            .find_all(id.clone())
            .iter()
            .any(gpui_kit::test::ElementSnapshot::visible),
        "{message}; id: {id:?}"
    );
}

pub(super) fn element_bounds(
    window: &gpui_kit::Window,
    id: &'static str,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    let element_id = gpui_kit::ElementId::from(id);
    window
        .find_all(element_id.clone())
        .into_iter()
        .find(gpui_kit::test::ElementSnapshot::visible)
        .unwrap_or_else(|| panic!("no visible element with id {element_id:?}"))
        .bounds()
}

pub(super) fn input_value(
    window: &gpui_kit::Window,
    frame_id: &gpui_kit::ElementId,
) -> Option<String> {
    let inner_id = gpui_kit::ElementId::from("input-state");
    window
        .elements()
        .iter()
        .find_map(|element| {
            let path = element.path();
            if path.last() == Some(&inner_id) && path.iter().rev().nth(2) == Some(frame_id) {
                element.value().map(str::to_owned)
            } else {
                None
            }
        })
        .or_else(|| {
            window
                .find_all(frame_id.clone())
                .into_iter()
                .find_map(|snapshot| snapshot.value().map(str::to_owned))
        })
}

pub(super) fn text_input_with_value(window: &gpui_kit::Window, want: &str) -> gpui_kit::ElementId {
    let inputs: Vec<_> = window
        .elements()
        .into_iter()
        .filter(|element| element.role() == Some(gpui_kit::Role::TextInput))
        .collect();
    let inner_id = gpui_kit::ElementId::from("input-state");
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

fn scroll_anchor_id(window: &gpui_kit::Window) -> gpui_kit::ElementId {
    let page_scroll = gpui_kit::ElementId::from("page-scroll");
    let inside = |element: &gpui_kit::test::ElementSnapshot| {
        element.visible() && element.path().contains(&page_scroll)
    };
    let unique_last = |element: &gpui_kit::test::ElementSnapshot| {
        let last = element
            .path()
            .last()
            .expect("observed element paths are nonempty");
        (window.find_all(last.clone()).len() == 1).then(|| last.clone())
    };
    window
        .elements()
        .iter()
        .filter(|element| inside(element) && element.role() == Some(gpui_kit::Role::Button))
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

pub(super) fn scroll_until_visible(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
    id: &gpui_kit::ElementId,
) {
    for _ in 0..6 {
        window.render_frame(cx);
        let snapshots = window.find_all(id.clone());
        if snapshots
            .iter()
            .any(gpui_kit::test::ElementSnapshot::visible)
        {
            return;
        }
        let target_y = snapshots
            .first()
            .map_or(px(0.), |snapshot| snapshot.bounds().origin.y);
        let anchor = scroll_anchor_id(window);
        window.scroll(
            anchor,
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(200.) - target_y)),
            cx,
        );
    }
    window.render_frame(cx);
    assert!(
        window
            .find_all(id.clone())
            .iter()
            .any(gpui_kit::test::ElementSnapshot::visible),
        "element {id:?} never became visible after scrolling the settings page; snapshots: {:?}",
        window
            .find_all(id.clone())
            .iter()
            .map(|s| format!("{:?} visible={}", s.bounds(), s.visible()))
            .collect::<Vec<_>>()
    );
}
