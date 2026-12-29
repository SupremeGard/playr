use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::{Page, SearchState};

use crate::harness::fixture::Fixture;
use crate::harness::ui_helpers::{open_search_page_via_palette, open_shell_window};

#[gpui_kit::test]
fn search_idle_duplicate_input(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_search_page_via_palette(window, &view, cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        assert!(
            window
                .find_all("search-page-input")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "page search field should be visible on Idle Search"
        );
        assert!(
            window
                .find_all("search-input")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "header search field should stay mounted beside the page field"
        );
        window.click("search-page-input", cx);
        assert_eq!(
            window.find("search-page-input").focused(),
            Some(true),
            "clicking the page field should focus it"
        );
        window.input("https://example.com/page-input.mp4", cx);
        let input = view.read(cx).search_input();
        assert_eq!(
            input.read(cx).value(),
            "https://example.com/page-input.mp4",
            "typed text should reach the shared search input"
        );
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(matches!(
            view.read(cx).search_state(),
            SearchState::Ready { query, .. } if query == "https://example.com/page-input.mp4"
        ));
    });
}
