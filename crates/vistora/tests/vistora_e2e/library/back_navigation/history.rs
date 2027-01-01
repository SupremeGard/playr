use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ElementId, TestAppContext};
use vistora::test_api::{Page, SearchState};

use super::support::{
    Origin, assert_back_visible, assert_details_top, click_details_back_and_assert,
};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_visible, click_expect_page, click_id, element_bounds, open_shell_window,
    open_shell_window_sized, palette_shortcut, scroll_until_visible,
};

#[gpui_kit::test]
fn history_origin_back_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_seeded = fixture.seeded();
    let library_seeded = library_seeded.as_path();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window_sized(cx, 1280., 560.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-profile-menu");
        click_expect_page(window, &view, cx, "profile-menu-history", Page::History);
        window.render_frame(cx);
        let bottom_row = "history-play-Signal Lost";
        scroll_until_visible(window, cx, bottom_row);
        window.render_frame(cx);
        let saved_offset = view.read(cx).page_scroll_offset_y();
        assert!(
            saved_offset < 0.0,
            "History page scrolled before opening Details, offset={saved_offset}"
        );
        let bounds_before = element_bounds(window, bottom_row);
        let origin = Origin {
            page: Page::History,
            target_id: bottom_row,
            offset: saved_offset,
            bounds: bounds_before,
        };
        window.press("/", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "history header search focused before typing"
        );
        window.input("Harbor", cx);
        window.render_frame(cx);
        assert_id_visible(window, "search-panel", "history search panel open");
        let result_id = format!(
            "search-panel-result-{}",
            seed::media_path(library_seeded, seed::HARBOR_FILE)
        );
        assert_id_visible(window, &result_id, "history local search result row");
        window.click(ElementId::from(result_id), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Harbor Light"));
        assert_back_visible(window, "Back to History");
        assert_details_top(window, &view, cx);
        click_details_back_and_assert(window, &view, cx, &origin);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn search_results_back_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.create_profile("seeded", "Seeded Tester");
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window(cx);
    let query = "https://example.com/back-search.mp4";
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press(palette_shortcut(), cx);
        window.render_frame(cx);
        click_id(window, cx, "palette-item-go-search");
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        click_id(window, cx, "search-page-input");
        assert_eq!(
            window.find("search-page-input").focused(),
            Some(true),
            "search page field focused before typing"
        );
        window.input(query, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query: ready, .. } if ready == query
            ),
            "search results are ready before opening a result, got {:?}",
            view.read(cx).search_state()
        );
        let result_card = format!("poster-card-{query}");
        assert_id_visible(window, &result_card, "Search result poster card");
        let saved_offset = view.read(cx).page_scroll_offset_y();
        window.click(ElementId::from(result_card.clone()), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some(query));
        assert_back_visible(window, "Back to Search");
        assert_details_top(window, &view, cx);
        window.click("details-back", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        assert!(matches!(
            view.read(cx).search_state(),
            SearchState::Ready { query: ready, .. } if ready == query
        ));
        assert_id_visible(window, &result_card, "Search result card restored");
        assert_eq!(
            view.read(cx).page_scroll_offset_y(),
            saved_offset,
            "Search page scroll offset restored"
        );
        assert_eq!(
            view.read(cx).search_input().read(cx).value().to_string(),
            query,
            "Search query stays in the field after Back"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
