use std::path::Path;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, ElementId, Entity, TestAppContext};
use vistora::test_api::{Page, VistoraView};

use super::explore_filters::{card_id, filters_flow};
use crate::harness::core::{
    DIRECT_MP4_URL, ShellWindow, WAIT, assert_player_failed_no_source,
    assert_player_serving_fallback, back_from_player, clear_loopback_env,
    click_retry_expect_loading, click_visible_expect_loading, deliver_failed_serve, open_shell,
    queue_serve, reset_serve, set_loopback_env, wait_for_id, wait_until,
};
use crate::harness::fixture::Fixture;
use crate::harness::mock_http::{self, MockServer};
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_enabled, assert_id_visible, click_id, element_label,
    scroll_and_click, scroll_until_visible,
};

const TRENDING_PAGE_3: &str = "trending/movie/day?page=3";
const TRENDING_PAGE_2: &str = "trending/movie/day?page=2";

#[gpui_kit::test]
fn core_explore_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.movies_library();
    let library_dir = library_dir.as_path();
    fixture.create_profile("movies-tmdb", "Movies TMDB Tester");
    let state_root = fixture.state();
    let mock = MockServer::start();
    set_loopback_env(&mock, fixture.tv_cache());
    seed::seed_core_movies_profile(state_root, "movies-tmdb", library_dir);
    install_routes(&mock);
    seed::select_profile(state_root, "movies-tmdb");
    let (handle, view) = open_shell(cx);
    wait_until(cx, WAIT, |cx| {
        cx.update(|cx| view.read(cx).home_section_counts().hero_slides >= 1)
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-nav-movies");
        assert_eq!(view.read(cx).page(), Page::Explore);
    })
    .expect("open Movies");
    let harbor = card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    wait_for_id(cx, handle, &harbor, WAIT);
    filters_flow(cx, handle, &view, library_dir);
    trending_and_play_flow(cx, handle, &view);
    load_more_and_retry_flow(cx, handle, &mock);
    source_switches_flow(cx, handle, library_dir);
    reset_serve(cx, &view);
    clear_loopback_env();
    seed::select_profile(state_root, "");
}

fn install_routes(mock: &MockServer) {
    mock.reset();
    let page1 = mock_http::tmdb_page(
        1,
        3,
        &[
            mock_http::tmdb_movie(9001, "Trending Alpha", 2024, 8.4, &[18]),
            mock_http::tmdb_movie(9002, "Trending Beta", 2021, 7.1, &[35]),
        ],
    );
    mock.route("trending/movie/day?page=1", &page1);
    let page2 = mock_http::tmdb_page(
        2,
        3,
        &[
            mock_http::tmdb_movie(9001, "Trending Alpha Duplicate", 2024, 8.4, &[18]),
            mock_http::tmdb_movie(9003, "Trending Gamma", 2020, 6.0, &[18]),
        ],
    );
    mock.route_delayed(TRENDING_PAGE_2, &page2, 120);
    mock.route(TRENDING_PAGE_3, "not json");
    mock.route("trending/tv/day?page=1", &mock_http::tmdb_page(1, 3, &[]));
    mock.route("trending/tv/day?page=2", &mock_http::tmdb_page(2, 3, &[]));
    mock.route("trending/tv/day?page=3", "not json");
    mock.route(
        "movie/popular?page=1",
        &mock_http::tmdb_page(
            1,
            1,
            &[mock_http::tmdb_movie(
                9101,
                "Popular Core",
                2019,
                7.8,
                &[18],
            )],
        ),
    );
    mock.route("tv/popular?page=1", &mock_http::tmdb_page(1, 1, &[]));
}

fn succeed_page3(mock: &MockServer) {
    let page3 = mock_http::tmdb_page(
        3,
        3,
        &[mock_http::tmdb_movie(
            9004,
            "Trending Delta",
            2018,
            7.0,
            &[18],
        )],
    );
    mock.route(TRENDING_PAGE_3, &page3);
    mock.route("trending/tv/day?page=3", &mock_http::tmdb_page(3, 3, &[]));
}

fn trending_and_play_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_and_click(window, cx, "explore-source-trending");
        window.render_frame(cx);
        assert_eq!(window.find("explore-source-trending").checked(), Some(true));
    })
    .expect("select Trending");
    wait_for_id(cx, handle, "poster-card-tmdb-movie-9001", WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("2 trending titles loaded from TMDB.")
        );
        assert_eq!(
            element_label(window, "poster-card-tmdb-movie-9001").as_deref(),
            Some("Open Trending Alpha")
        );
        scroll_until_visible(window, cx, "poster-card-tmdb-movie-9002");
        assert_id_visible(window, "poster-card-tmdb-movie-9002", "page-1 Beta row");
        assert_id_absent(
            window,
            "poster-play-tmdb-movie-9001",
            "metadata-only remote card has no quick play",
        );
        scroll_and_click(window, cx, "poster-card-tmdb-movie-9001");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Trending Alpha"));
        assert_eq!(view.read(cx).status_text(), None);
        assert_eq!(view.read(cx).player_media_title(), None);
        assert_id_absent(window, "status-toast", "opening remote card emits no toast");
        assert_id_visible(window, "details-play", "metadata movie Play visible");
        assert_id_enabled(window, "details-play", "metadata movie Play enabled");
        assert_eq!(
            element_label(window, "details-source-note").as_deref(),
            Some("No confirmed source yet — Play will search for a matching source.")
        );
    })
    .expect("remote card opens Details");

    queue_serve(cx, view, "pending", "");
    click_visible_expect_loading(cx, handle, view, "details-play", "Trending Alpha");
    deliver_failed_serve(cx, view, "Trending Alpha");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_player_failed_no_source(window, view, cx, "Trending Alpha");
    })
    .expect("failed metadata movie serve");

    queue_serve(cx, view, "serving", DIRECT_MP4_URL);
    click_retry_expect_loading(cx, handle, view, "Trending Alpha");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_player_serving_fallback(window, view, cx, "Trending Alpha");
    })
    .expect("serving movie outcome");
    back_from_player(cx, handle, view, Page::Details, "movie Back to Details");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).details_media_title(), Some("Trending Alpha"));
        click_id(window, cx, "details-back");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Explore);
        assert_eq!(window.find("explore-source-trending").checked(), Some(true));
    })
    .expect("Details Back to Explore");
    wait_for_id(cx, handle, "poster-card-tmdb-movie-9001", WAIT);
}

fn load_more_and_retry_flow(cx: &mut TestAppContext, handle: ShellWindow, mock: &MockServer) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "explore-load-more");
        assert_eq!(
            element_label(window, "explore-load-more").as_deref(),
            Some("Load more")
        );
        window.click("explore-load-more", cx);
        window.render_frame(cx);
        assert_id_visible(window, "explore-remote-loading-more", "loading more shown");
    })
    .expect("click Load more");
    wait_for_id(cx, handle, "poster-card-tmdb-movie-9003", WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("3 trending titles loaded from TMDB.")
        );
        assert_eq!(
            window
                .find_all(ElementId::from("poster-card-tmdb-movie-9001".to_owned()))
                .len(),
            1,
            "page-2 duplicate does not append a second card"
        );
        scroll_until_visible(window, cx, "poster-card-tmdb-movie-9003");
        assert_id_visible(window, "poster-card-tmdb-movie-9003", "page-2 Gamma row");
    })
    .expect("assert page-2 append");
    fail_then_retry_page3(cx, handle, mock);
}

fn fail_then_retry_page3(cx: &mut TestAppContext, handle: ShellWindow, mock: &MockServer) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_and_click(window, cx, "explore-load-more");
        window.render_frame(cx);
    })
    .expect("click Load more page 3 failure");
    wait_for_id(cx, handle, "explore-remote-next-error", WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let note = element_label(window, "explore-remote-next-error").unwrap_or_default();
        assert!(
            note.contains("Couldn’t load the next page"),
            "next-page failure note: {note:?}"
        );
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("3 trending titles loaded from TMDB."),
            "failure preserves loaded rows"
        );
        assert_eq!(
            mock.count(TRENDING_PAGE_3),
            1,
            "page-3 failure request ran once"
        );
        scroll_until_visible(window, cx, "poster-card-tmdb-movie-9003");
        assert_id_visible(
            window,
            "poster-card-tmdb-movie-9003",
            "loaded row preserved",
        );
        scroll_until_visible(window, cx, "explore-load-more");
        assert_eq!(
            element_label(window, "explore-load-more").as_deref(),
            Some("Retry")
        );
    })
    .expect("assert page-3 error preserved rows");
    succeed_page3(mock);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_and_click(window, cx, "explore-load-more");
        window.render_frame(cx);
    })
    .expect("click Retry page 3");
    wait_for_id(cx, handle, "poster-card-tmdb-movie-9004", WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("4 trending titles loaded from TMDB.")
        );
        assert_id_absent(
            window,
            "explore-remote-next-error",
            "Retry clears error note",
        );
        assert_eq!(
            window
                .find_all(ElementId::from("poster-card-tmdb-movie-9001".to_owned()))
                .len(),
            1,
            "retried page still dedupes"
        );
        scroll_until_visible(window, cx, "poster-card-tmdb-movie-9004");
        assert_id_visible(window, "poster-card-tmdb-movie-9004", "page-3 Delta row");
        scroll_until_visible(window, cx, "explore-remote-end");
        assert_eq!(
            element_label(window, "explore-remote-end").as_deref(),
            Some("End of list — page 3 of 3.")
        );
        assert_id_absent(window, "explore-load-more", "end of list removes Load more");
        assert_eq!(
            mock.count(TRENDING_PAGE_3),
            2,
            "Retry refetched page 3 after failure"
        );
    })
    .expect("assert page-3 retry success");
}

fn source_switches_flow(cx: &mut TestAppContext, handle: ShellWindow, library_dir: &Path) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "explore-source-popular");
        window.click("explore-source-popular", cx);
        window.render_frame(cx);
        assert_eq!(window.find("explore-source-popular").checked(), Some(true));
    })
    .expect("select Popular");
    wait_for_id(cx, handle, "poster-card-tmdb-movie-9101", WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("1 popular title loaded from TMDB.")
        );
        assert_eq!(
            element_label(window, "explore-sort").as_deref(),
            Some("Sort: Popular order")
        );
        scroll_until_visible(window, cx, "poster-card-tmdb-movie-9101");
        assert_id_visible(window, "poster-card-tmdb-movie-9101", "popular row");
        assert_id_absent(
            window,
            "poster-card-tmdb-movie-9001",
            "trending row cleared",
        );
        scroll_until_visible(window, cx, "explore-source-library");
        window.click("explore-source-library", cx);
        window.render_frame(cx);
        assert_eq!(window.find("explore-source-library").checked(), Some(true));
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("4 titles in your library.")
        );
        assert_eq!(
            element_label(window, "explore-sort").as_deref(),
            Some("Sort: Recently added")
        );
        assert_id_absent(window, "poster-card-tmdb-movie-9101", "remote row cleared");
        let harbor = card_id(library_dir, seed::MOVIES_HARBOR_FILE);
        scroll_until_visible(window, cx, &harbor);
        assert_id_visible(window, &harbor, "Library source restores local grid");
        scroll_until_visible(window, cx, "explore-source-trending");
        window.click("explore-source-trending", cx);
        window.render_frame(cx);
    })
    .expect("Popular/Library switches");
    wait_for_id(cx, handle, "poster-card-tmdb-movie-9001", WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("explore-source-trending").checked(), Some(true));
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("2 trending titles loaded from TMDB."),
            "Trending switch resets accumulated pages to page 1"
        );
        assert_id_absent(
            window,
            "poster-card-tmdb-movie-9004",
            "paged rows beyond page 1 reset on source switch",
        );
    })
    .expect("assert Trending reset");
}
