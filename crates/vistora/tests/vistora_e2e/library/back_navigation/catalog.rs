use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ElementId, TestAppContext};
use vistora::test_api::Page;

use super::support::{
    Origin, assert_back_visible, assert_details_top, click_details_back_and_assert,
    open_from_origin, scroll_page_down,
};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_visible, click_expect_page, click_id, element_bounds, element_label,
    open_shell_window_sized, scroll_and_click,
};

#[gpui_kit::test]
fn movies_back_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_movies = fixture.movies_library();
    let library_movies = library_movies.as_path();
    fixture.create_profile("movies-kb", "Movies Keyboard Tester");
    let state_root = fixture.state();
    seed::seed_movies_profile(state_root, "movies-kb", library_movies);
    seed::select_profile(state_root, "movies-kb");
    let (handle, view) = open_shell_window_sized(cx, 1280., 520.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_expect_page(window, &view, cx, "header-nav-movies", Page::Explore);
        window.render_frame(cx);
        scroll_and_click(window, cx, "explore-genre-chip-Comedy");
        window.render_frame(cx);
        assert_eq!(
            window.find("explore-genre-chip-Comedy").checked(),
            Some(true)
        );
        let cozy = format!(
            "poster-card-{}",
            seed::media_path(library_movies, seed::MOVIES_COZY_FILE)
        );
        scroll_page_down(window, cx, "movies-heading", 60.);
        assert_id_visible(window, &cozy, "filtered Movies card visible after scroll");
        let offset = view.read(cx).page_scroll_offset_y();
        assert!(
            offset < 0.0,
            "Movies page scrolled before opening the filtered card, offset={offset}"
        );
        let bounds = element_bounds(window, &cozy);
        window.click(ElementId::from(cozy.clone()), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Cozy Film"));
        assert_back_visible(window, "Back to Movies");
        assert_details_top(window, &view, cx);
        let origin = Origin {
            page: Page::Explore,
            target_id: &cozy,
            offset,
            bounds,
        };
        click_details_back_and_assert(window, &view, cx, &origin);
        assert_eq!(
            window.find("explore-genre-chip-Comedy").checked(),
            Some(true),
            "Movies genre filter stays applied after Back"
        );
        assert_eq!(
            element_label(window, "movies-heading").as_deref(),
            Some("Movies")
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn tv_shows_back_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.tv();
    let state_root = fixture.state();
    seed::select_profile(state_root, "tv");
    let (handle, view) = open_shell_window_sized(cx, 1280., 600.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_expect_page(window, &view, cx, "header-nav-tv-shows", Page::TvShows);
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.inject_catalog_rows(seed::seeded_catalog(), cx);
        });
        window.render_frame(cx);
        let card = "poster-card-tmdb-tv-301";
        let (offset, bounds) =
            open_from_origin(window, &view, cx, card, ("Series One", "Back to TV shows"));
        let origin = Origin {
            page: Page::TvShows,
            target_id: card,
            offset,
            bounds,
        };
        click_details_back_and_assert(window, &view, cx, &origin);
        assert_id_visible(window, card, "TV shows injected catalog row restored");
        assert_eq!(
            element_label(window, "tv-shows-heading").as_deref(),
            Some("TV shows")
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn watchlist_back_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_movies = fixture.movies_library();
    let library_movies = library_movies.as_path();
    fixture.create_profile("movies-layout", "Movies Layout Tester");
    let state_root = fixture.state();
    seed::seed_watchlist_profile(state_root, "movies-layout", library_movies);
    seed::select_profile(state_root, "movies-layout");
    let (handle, view) = open_shell_window_sized(cx, 1280., 600.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_expect_page(window, &view, cx, "header-nav-my-list", Page::Watchlist);
        window.render_frame(cx);
        click_id(window, cx, "watchlist-tab-recent");
        window.render_frame(cx);
        assert_eq!(view.read(cx).watchlist_tab_name(), "Recently added");
        let last = "poster-card-Saved Film 1";
        let (offset, bounds) =
            open_from_origin(window, &view, cx, last, ("Saved Film 1", "Back to My list"));
        let origin = Origin {
            page: Page::Watchlist,
            target_id: last,
            offset,
            bounds,
        };
        click_details_back_and_assert(window, &view, cx, &origin);
        assert_eq!(
            view.read(cx).watchlist_tab_name(),
            "Recently added",
            "Watchlist tab stays selected after Back"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn continue_watching_back_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window_sized(cx, 1280., 520.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-profile-menu");
        click_expect_page(
            window,
            &view,
            cx,
            "profile-menu-continue",
            Page::ContinueWatching,
        );
        window.render_frame(cx);
        let details_action = "continue-featured-details";
        scroll_page_down(window, cx, details_action, 60.);
        assert_id_visible(window, details_action, "featured Details action visible");
        let offset = view.read(cx).page_scroll_offset_y();
        assert!(
            offset < 0.0,
            "Continue Watching page scrolled before opening Details, offset={offset}"
        );
        let bounds = element_bounds(window, details_action);
        window.click(details_action, cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some(seed::HARBOR_URL));
        assert_back_visible(window, "Back to Continue Watching");
        assert_details_top(window, &view, cx);
        let origin = Origin {
            page: Page::ContinueWatching,
            target_id: details_action,
            offset,
            bounds,
        };
        click_details_back_and_assert(window, &view, cx, &origin);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
