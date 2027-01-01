use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::{Page, SearchState};

use crate::harness::fixture::Fixture;
use crate::harness::support::{
    assert_element_visible, open_search_page_via_palette, open_shell_window,
};

#[gpui_kit::test]
fn watchlist_toggle_flow(cx: &mut TestAppContext) {
    const QUERY: &str = "https://example.com/movie.mp4";
    let fixture = Fixture::new(cx);
    let state_home = fixture.state();

    let (handle, view) = open_shell_window(cx);

    let watchlist_id = gpui_kit::ElementId::from("header-nav-my-list");
    let bookmark_id = gpui_kit::ElementId::from(format!("poster-watchlist-{QUERY}"));
    cx.update_window(handle.into(), |_, window, cx| {
        open_search_page_via_palette(window, &view, cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        window.click("search-input", cx);
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "clicking the header field should focus it"
        );
        window.input(QUERY, cx);
        assert_eq!(
            view.read(cx).search_input().read(cx).value(),
            QUERY,
            "typed text should reach the search input"
        );
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(matches!(
            view.read(cx).search_state(),
            SearchState::Ready { query, .. } if query == QUERY
        ));
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_element_visible(window, &bookmark_id, "result bookmark should be visible");
        window.click(bookmark_id.clone(), cx);
        assert!(
            view.read(cx).watchlist_contains(QUERY),
            "optimistic watchlist state must update before the background write"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_watchlist_file(state_home, QUERY, true);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(watchlist_id.clone(), cx);
        assert_eq!(view.read(cx).page(), Page::Watchlist);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_element_visible(
            window,
            &bookmark_id,
            "saved title's bookmark should be visible inside its Watchlist card",
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        open_search_page_via_palette(window, &view, cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        assert_element_visible(
            window,
            &bookmark_id,
            "result bookmark should still be visible after navigating away and back",
        );
        window.click(bookmark_id.clone(), cx);
        assert!(
            !view.read(cx).watchlist_contains(QUERY),
            "optimistic removal updates the controller immediately"
        );
        window.render_frame(cx);
        window.click(watchlist_id, cx);
        assert_eq!(view.read(cx).page(), Page::Watchlist);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_watchlist_file(state_home, QUERY, false);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            !window
                .find_all(bookmark_id.clone())
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "toggled-off title's bookmark should be gone from the Watchlist page"
        );
        assert_element_visible(
            window,
            &gpui_kit::ElementId::from("watchlist-tab-all"),
            "watchlist tabs should render on the empty page",
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn assert_watchlist_file(state_home: &std::path::Path, query: &str, present: bool) {
    let path = state_home.join("playr").join("vistora-watchlist.json");
    let text = std::fs::read_to_string(&path).expect("watchlist file should be persisted");
    assert_eq!(
        text.contains(query),
        present,
        "watchlist file mismatch (present={present}): {text}"
    );
}
