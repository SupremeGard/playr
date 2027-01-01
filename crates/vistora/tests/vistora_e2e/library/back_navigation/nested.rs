use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ElementId, TestAppContext, px, size};
use vistora::test_api::{Page, TestCatalogKind, TestCatalogRow};

use super::support::{assert_back_visible, assert_details_top, scroll_page_down};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_visible, click_expect_page, click_id, element_bounds, element_label,
    open_shell_window_sized, scroll_until_visible,
};

#[gpui_kit::test]
fn nested_details_back_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_seeded = fixture.seeded();
    let library_seeded = library_seeded.as_path();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window_sized(cx, 1280., 620.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "hero-dot-1");
        window.render_frame(cx);
        assert_eq!(window.find("hero-dot-1").checked(), Some(true));
        click_id(window, cx, "hero-details");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(
            view.read(cx).details_media_title(),
            Some(seed::SECOND_SLIDE_TITLE)
        );
        assert_back_visible(window, "Back to Home");
    })
    .expect("update_window failed");
    cx.simulate_window_resize(handle.into(), size(px(1280.), px(420.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let bottom = "details-collection-create";
        scroll_until_visible(window, cx, bottom);
        window.render_frame(cx);
        let detail_scroll = view.read(cx).page_scroll_offset_y();
        assert!(
            detail_scroll < 0.0,
            "Details page scrolled before nested Details, offset={detail_scroll}"
        );
        let detail_bounds = element_bounds(window, bottom);
        window.press("/", cx);
        window.render_frame(cx);
        window.input("Harbor", cx);
        window.render_frame(cx);
        let result_id = format!(
            "search-panel-result-{}",
            seed::media_path(library_seeded, seed::HARBOR_FILE)
        );
        assert_id_visible(window, &result_id, "details local search result row");
        window.click(ElementId::from(result_id), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Harbor Light"));
        assert_back_visible(window, "Back to details for Second Slide");
        assert_details_top(window, &view, cx);
        window.click("details-back", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(
            view.read(cx).details_media_title(),
            Some(seed::SECOND_SLIDE_TITLE),
            "Back restores the prior Details selection"
        );
        let restored = view.read(cx).page_scroll_offset_y();
        assert!(
            (restored - detail_scroll).abs() <= 0.5,
            "nested Details Back restores scroll: expected {detail_scroll}, got {restored}"
        );
        assert_eq!(element_bounds(window, bottom), detail_bounds);
        scroll_until_visible(window, cx, "details-back");
        window.render_frame(cx);
        assert_back_visible(window, "Back to Home");
        window.click("details-back", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        assert_eq!(
            element_label(window, "hero-details").as_deref(),
            Some("More info")
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn collection_back_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window_sized(cx, 1280., 560.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let mut catalog = seed::seeded_catalog();
        catalog.popular_movies.push(
            TestCatalogRow::new("tmdb-movie-101", "Liked Comedy", TestCatalogKind::Movie)
                .with_year(2020)
                .with_genres(&["Comedy"]),
        );
        view.update(cx, |view, cx| view.inject_catalog_rows(catalog, cx));
        window.render_frame(cx);
        let card = format!("collection-card-{}", seed::COLLECTION_ID);
        scroll_until_visible(window, cx, &card);
        window.render_frame(cx);
        let saved_offset = view.read(cx).page_scroll_offset_y();
        assert!(
            saved_offset < 0.0,
            "Home page scrolled to collection card, offset={saved_offset}"
        );
        let bounds_before = element_bounds(window, &card);
        window.click(ElementId::from(card.clone()), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Collection);
        assert_id_visible(window, "collection-back", "Collection Back control");
        assert_eq!(
            element_label(window, "collection-back").as_deref(),
            Some("Back to Home")
        );
        let member = "poster-card-tmdb-movie-101";
        assert_id_visible(window, member, "resolved collection member card");
        window.click(member, cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Liked Comedy"));
        assert_back_visible(window, "Back to Collection");
        window.click("details-back", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Collection);
        assert_id_visible(window, member, "collection member restored");
        assert_eq!(
            element_label(window, "collection-back").as_deref(),
            Some("Back to Home")
        );
        window.click("collection-back", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        let restored = view.read(cx).page_scroll_offset_y();
        assert!(
            (restored - saved_offset).abs() <= 0.5,
            "Collection Back restores Home scroll: expected {saved_offset}, got {restored}"
        );
        assert_eq!(element_bounds(window, &card), bounds_before);

        click_id(window, cx, "header-profile-menu");
        click_expect_page(window, &view, cx, "profile-menu-library", Page::Library);
        window.render_frame(cx);
        scroll_page_down(window, cx, &card, 80.);
        assert_id_visible(
            window,
            &card,
            "Library collection card visible after scroll",
        );
        let lib_saved = view.read(cx).page_scroll_offset_y();
        assert!(
            lib_saved < 0.0,
            "Library page scrolled to collection card, offset={lib_saved}"
        );
        let lib_bounds = element_bounds(window, &card);
        window.click(ElementId::from(card.clone()), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Collection);
        assert_eq!(
            element_label(window, "collection-back").as_deref(),
            Some("Back to Local library")
        );
        window.click("collection-back", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Library);
        let lib_restored = view.read(cx).page_scroll_offset_y();
        assert!(
            (lib_restored - lib_saved).abs() <= 0.5,
            "Collection Back restores Library scroll: expected {lib_saved}, got {lib_restored}"
        );
        assert_eq!(element_bounds(window, &card), lib_bounds);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
