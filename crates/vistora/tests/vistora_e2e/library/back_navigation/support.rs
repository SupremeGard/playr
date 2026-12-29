use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, Bounds, ElementId, Entity, Pixels, ScrollDelta, Window, point, px};
use vistora::test_api::{Page, VistoraView};

use crate::harness::support::{
    assert_id_visible, element_bounds, element_label, scroll_until_visible,
};

pub(super) fn assert_back_visible(window: &Window, expected_label: &str) {
    assert_id_visible(window, "details-back", "Details Back control");
    assert_eq!(
        element_label(window, "details-back").as_deref(),
        Some(expected_label),
        "origin-aware Back accessible label"
    );
}

pub(super) fn assert_details_top(window: &Window, view: &Entity<VistoraView>, cx: &App) {
    assert_eq!(
        view.read(cx).page_scroll_offset_y(),
        0.0,
        "Details opens at the top"
    );
    let back = element_bounds(window, "details-back");
    let viewport = window.viewport_size();
    assert!(
        back.top() >= px(0.)
            && back.bottom() <= viewport.height
            && back.left() >= px(0.)
            && back.right() <= viewport.width,
        "Back control inside the viewport: {back:?} viewport={viewport:?}"
    );
    assert!(
        back.top() < px(180.),
        "Back control sits in the hero/top area: {back:?}"
    );
}

pub(super) struct Origin<'a> {
    pub(super) page: Page,
    pub(super) target_id: &'a str,
    pub(super) offset: f32,
    pub(super) bounds: Bounds<Pixels>,
}

pub(super) fn open_from_origin(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    target_id: &str,
    expected: (&str, &str),
) -> (f32, Bounds<Pixels>) {
    let (expected_title, expected_back_label) = expected;
    scroll_until_visible(window, cx, target_id);
    window.render_frame(cx);
    let saved_offset = view.read(cx).page_scroll_offset_y();
    assert!(
        saved_offset < 0.0,
        "expected {target_id} to be reached by scrolling down, offset={saved_offset}"
    );
    let bounds_before = element_bounds(window, target_id);
    window.click(ElementId::from(target_id.to_owned()), cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).page(),
        Page::Details,
        "opening {target_id} from its origin"
    );
    assert_eq!(view.read(cx).details_media_title(), Some(expected_title));
    assert_back_visible(window, expected_back_label);
    assert_details_top(window, view, cx);
    (saved_offset, bounds_before)
}

pub(super) fn assert_origin_restored(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &App,
    origin: &Origin<'_>,
) {
    assert_eq!(
        view.read(cx).page(),
        origin.page,
        "Back returns to the origin page"
    );
    let restored = view.read(cx).page_scroll_offset_y();
    assert!(
        (restored - origin.offset).abs() <= 0.5,
        "Back restores the origin scroll offset: expected {}, got {restored}",
        origin.offset
    );
    assert_eq!(
        element_bounds(window, origin.target_id),
        origin.bounds,
        "Back restores {} to its exact scrolled position",
        origin.target_id
    );
}

pub(super) fn click_details_back_and_assert(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    origin: &Origin<'_>,
) {
    window.click("details-back", cx);
    window.render_frame(cx);
    assert_origin_restored(window, view, cx, origin);
}

pub(super) fn scroll_page_down(window: &mut Window, cx: &mut App, anchor_id: &str, pixels: f32) {
    window.scroll(
        ElementId::from(anchor_id.to_owned()),
        ScrollDelta::Pixels(point(px(0.), px(-pixels))),
        cx,
    );
    window.render_frame(cx);
}
