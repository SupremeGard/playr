use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ElementId, Entity, TestAppContext, Window};
use vistora::test_api::{Page, VistoraView};

use super::mock::{CLEAN_REPORTED_TITLE, REPORTED_RELEASE};
use crate::harness::support::{assert_id_absent, assert_id_visible, click_id, element_label};

pub(super) fn set_search_text(
    window: &mut Window,
    view: &Entity<VistoraView>,
    text: &str,
    cx: &mut gpui_kit::App,
) {
    let input = view.read(cx).search_input();
    input.update(cx, |state, cx| {
        state.set_value(text, window, cx);
    });
}

pub(super) fn open_reported_result(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) -> String {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        assert_eq!(window.find("search-input").focused(), Some(true));
        set_search_text(window, view, "the o.c", cx);
        let result_id = view.update(cx, |view, cx| {
            view.inject_search_release("the o.c", REPORTED_RELEASE, cx)
        });
        let row_id = format!("search-panel-result-{result_id}");
        window.render_frame(cx);
        assert_id_visible(window, "search-panel", "search dropdown open");
        assert_id_visible(window, &row_id, "catalog result row visible");
        let row_label = element_label(window, &row_id).unwrap_or_default();
        assert!(
            row_label.contains(CLEAN_REPORTED_TITLE),
            "search row uses clean title, got: {row_label:?}"
        );
        assert!(
            !row_label.contains("Season 01") && !row_label.contains("NoGroup"),
            "search row label has no raw release name: {row_label:?}"
        );
        window.click(ElementId::from(row_id.clone()), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(
            view.read(cx).details_media_title(),
            Some(CLEAN_REPORTED_TITLE)
        );
        assert_eq!(
            view.read(cx).status_text(),
            None,
            "opening a search result must not emit a torrent-starting toast"
        );
        assert_eq!(
            view.read(cx).player_media_title(),
            None,
            "opening Details must not start playback"
        );
        assert_id_absent(window, "status-toast", "no status toast on open");
        assert_id_absent(window, "search-panel", "search dropdown closed");
        assert_eq!(
            element_label(window, "details-back").as_deref(),
            Some("Back to Home")
        );
        assert_eq!(
            element_label(window, "details-title").as_deref(),
            Some(CLEAN_REPORTED_TITLE),
            "Details title uses clean display title"
        );
        let meta = element_label(window, "details-meta").unwrap_or_default();
        for fact in ["Stream", "series", "S01", "1080p"] {
            assert!(
                meta.contains(fact),
                "meta pills keep fact {fact:?}, got: {meta:?}"
            );
        }
        assert!(
            !meta.contains("NoGroup") && !meta.contains("WEB-DL"),
            "meta pills stay compact facts, not raw release noise: {meta:?}"
        );
        assert_eq!(
            element_label(window, "details-empty-note").as_deref(),
            Some("No additional details available.")
        );
        result_id
    })
    .expect("update_window failed")
}
