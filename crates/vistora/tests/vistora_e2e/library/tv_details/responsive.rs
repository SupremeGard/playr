use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ElementId, Entity, TestAppContext, px, size};
use vistora::test_api::{Page, VistoraView};

use super::episodes::wait_for_episodes;
use super::mock::{CLEAN_LONG_TITLE, LONG_RELEASE};
use super::result::set_search_text;
use crate::harness::support::{
    assert_id_enabled, assert_id_visible, click_id, element_bounds, element_label,
    scroll_until_visible,
};

pub(super) fn open_long_title_result(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        set_search_text(window, view, "long show", cx);
        let long_id = view.update(cx, |view, cx| {
            view.inject_search_release("long show", LONG_RELEASE, cx)
        });
        let long_row = format!("search-panel-result-{long_id}");
        window.render_frame(cx);
        assert_id_visible(window, &long_row, "long-title result row visible");
        window.click(ElementId::from(long_row), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some(CLEAN_LONG_TITLE));
        assert_eq!(view.read(cx).status_text(), None);
        assert_eq!(view.read(cx).player_media_title(), None);
        assert_eq!(
            element_label(window, "details-title").as_deref(),
            Some(CLEAN_LONG_TITLE)
        );
    })
    .expect("update_window failed");
}

pub(super) fn assert_phone_layout_and_empty_state(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    wait_for_episodes(cx, view);
    cx.simulate_window_resize(handle.into(), size(px(390.), px(844.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, "details-title", "phone long clean title");
        let title = element_bounds(window, "details-title");
        let viewport = window.viewport_size();
        assert!(
            title.left() >= px(0.)
                && title.right() <= viewport.width
                && title.size.height <= px(96.),
            "phone long title stays clamped inside the viewport: title={title:?} viewport={viewport:?}"
        );
        assert_id_visible(window, "details-play", "phone Play action visible");
        assert_id_enabled(
            window,
            "details-play",
            "searched series details Play is enabled, not just visible",
        );
        let play = element_bounds(window, "details-play");
        assert!(
            play.left() >= px(0.) && play.right() <= viewport.width,
            "phone Play action fits the viewport: {play:?}"
        );
        scroll_until_visible(window, cx, "details-episodes-empty");
        assert_eq!(
            element_label(window, "details-episodes-empty").as_deref(),
            Some("No additional episode metadata available."),
            "honest no-metadata episode empty state"
        );
        assert_eq!(
            element_label(window, "details-empty-note").as_deref(),
            Some("No additional details available."),
            "honest no-details note stays readable"
        );
        assert_eq!(
            element_label(window, "details-play").as_deref(),
            Some("Play"),
            "explicit Play action remains available"
        );
    })
    .expect("update_window failed");
}
