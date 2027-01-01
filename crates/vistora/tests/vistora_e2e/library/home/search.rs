use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::{Page, SearchState};

use crate::harness::core::{WAIT, wait_for_id};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_expect_page, element_bounds, element_label,
    open_shell_window,
};

#[gpui_kit::test]
fn home_search_local_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.seeded();
    let library_dir = library_dir.as_path();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let result_id = format!(
        "search-panel-result-{}",
        seed::media_path(library_dir, seed::HARBOR_FILE)
    );
    let poster_card_id = format!(
        "poster-card-{}",
        seed::media_path(library_dir, seed::HARBOR_FILE)
    );
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let hero_before = element_bounds(window, "hero-play");
        window.press("/", cx);
        window.input("Harbor", cx);
        window.render_frame(cx);
        assert_id_visible(window, "search-panel", "search dropdown");
        assert_eq!(
            element_label(window, "search-panel-label-in-your-library").as_deref(),
            Some("In your library")
        );
        assert_id_visible(window, &result_id, "instant local match row");
        assert_eq!(
            element_bounds(window, "hero-play"),
            hero_before,
            "search overlay must not shift hero content"
        );
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.update(|cx| assert_eq!(view.read(cx).page(), Page::Search));
    wait_for_id(cx, handle, &poster_card_id, WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "Harbor"
            ),
            "Enter leaves Harbor results ready on the Search page"
        );
        assert_id_visible(
            window,
            &poster_card_id,
            "Harbor poster card on the Search page",
        );
        assert_eq!(
            element_label(window, &poster_card_id).as_deref(),
            Some("Open Harbor Light")
        );
        assert_eq!(view.read(cx).details_media_title(), None);
        assert_id_absent(window, "search-panel", "Enter closes search overlay");
        assert_eq!(window.find("search-input").focused(), Some(false));

        click_expect_page(window, &view, cx, "header-logo", Page::Home);
        window.render_frame(cx);
        let search_input = view.read(cx).search_input();
        search_input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
        window.press("/", cx);
        window.input("Harbor", cx);
        window.render_frame(cx);
        assert_id_visible(window, &result_id, "instant local match row again");
        let row = gpui_kit::ElementId::from(result_id);
        window.click(row, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Harbor Light"));
        assert_id_absent(window, "search-panel", "row click closes search overlay");
        assert_eq!(window.find("search-input").focused(), Some(false));
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
