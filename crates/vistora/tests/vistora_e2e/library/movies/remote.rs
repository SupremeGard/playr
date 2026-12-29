use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window};
use vistora::test_api::{
    TestCatalogKind, TestCatalogRow, TestExploreRemoteSeed, TestExploreSource, VistoraView,
};

use super::support::navigate_to_movies;
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, element_label, open_shell_window, scroll_and_click,
    scroll_until_visible,
};

const fn remote_seed(
    source: TestExploreSource,
    rows: Vec<TestCatalogRow>,
    page: u32,
    total_pages: u32,
    loading: bool,
) -> TestExploreRemoteSeed {
    TestExploreRemoteSeed {
        source,
        rows,
        page,
        total_pages,
        loading,
        error: None,
    }
}

fn remote_error_seed(
    source: TestExploreSource,
    rows: Vec<TestCatalogRow>,
    page: u32,
    total_pages: u32,
    error: &str,
) -> TestExploreRemoteSeed {
    TestExploreRemoteSeed {
        source,
        rows,
        page,
        total_pages,
        loading: false,
        error: Some(error.to_string()),
    }
}

fn remote_row(id: &str, title: &str, year: i64, rating: f64, genres: &[&str]) -> TestCatalogRow {
    TestCatalogRow::new(id, title, TestCatalogKind::Movie)
        .with_year(year)
        .with_rating(rating)
        .with_genres(genres)
}

#[gpui_kit::test]
fn remote_states_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.movies_tmdb();
    let state_root = fixture.state();
    seed::select_profile(state_root, "movies-tmdb");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        navigate_to_movies(window, &view, cx);
        remote_early_states(window, &view, cx);
        remote_loaded_and_pagination_states(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn remote_early_states(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    view.update(cx, |view, cx| {
        view.inject_explore_remote(
            remote_seed(TestExploreSource::Trending, Vec::new(), 0, 1, true),
            cx,
        );
    });
    window.render_frame(cx);
    assert_id_visible(window, "explore-remote-loading", "remote loading state");
    assert_eq!(window.find("explore-source-trending").checked(), Some(true));
    assert!(
        element_label(window, "movies-subtitle")
            .unwrap_or_default()
            .contains("Loading trending titles")
    );
    view.update(cx, |view, cx| {
        view.inject_explore_remote(
            remote_seed(TestExploreSource::Trending, Vec::new(), 0, 0, false),
            cx,
        );
    });
    window.render_frame(cx);
    assert_id_visible(window, "explore-remote-empty", "remote empty state");
    assert!(
        element_label(window, "movies-subtitle")
            .unwrap_or_default()
            .contains("No trending titles loaded yet.")
    );
    view.update(cx, |view, cx| {
        view.inject_explore_remote(
            remote_error_seed(TestExploreSource::Popular, Vec::new(), 0, 0, "offline"),
            cx,
        );
    });
    window.render_frame(cx);
    assert_id_visible(window, "explore-remote-error", "remote error state");
    assert_eq!(window.find("explore-source-popular").checked(), Some(true));
    assert_eq!(
        element_label(window, "movies-subtitle").as_deref(),
        Some("TMDB could not be reached.")
    );
}

fn remote_rows_fixture() -> Vec<TestCatalogRow> {
    vec![
        remote_row(
            "tmdb-movie-701",
            "Remote Drama",
            2024,
            8.4,
            &["Drama", "Thriller"],
        ),
        remote_row("tmdb-movie-702", "Remote Comedy", 2021, 7.1, &["Comedy"]),
    ]
}

fn remote_loaded_and_pagination_states(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
) {
    let rows = remote_rows_fixture();
    view.update(cx, |view, cx| {
        view.inject_explore_remote(
            remote_seed(TestExploreSource::Trending, rows.clone(), 1, 2, false),
            cx,
        );
    });
    window.render_frame(cx);
    assert_id_visible(window, "explore-remote-note", "remote filtering note");
    assert_eq!(
        element_label(window, "movies-subtitle").as_deref(),
        Some("2 trending titles loaded from TMDB.")
    );
    assert_id_visible(window, "poster-card-tmdb-movie-701", "injected remote card");
    assert_id_absent(
        window,
        "poster-play-tmdb-movie-701",
        "metadata-only TMDB card offers no quick play",
    );
    assert_id_absent(
        window,
        "poster-new-tmdb-movie-701",
        "remote cards carry no New badge",
    );
    scroll_and_click(window, cx, "explore-genre-chip-Comedy");
    window.render_frame(cx);
    assert_id_visible(
        window,
        "poster-card-tmdb-movie-702",
        "Comedy filter keeps remote comedy",
    );
    assert_id_absent(
        window,
        "poster-card-tmdb-movie-701",
        "Comedy filter hides remote drama",
    );
    scroll_and_click(window, cx, "explore-genre-all");
    window.render_frame(cx);
    scroll_until_visible(window, cx, "explore-load-more");
    assert_eq!(
        element_label(window, "explore-load-more").as_deref(),
        Some("Load more")
    );
    view.update(cx, |view, cx| {
        view.inject_explore_remote(
            remote_seed(TestExploreSource::Trending, rows.clone(), 1, 1, false),
            cx,
        );
    });
    window.render_frame(cx);
    assert_id_absent(window, "explore-load-more", "single page has no Load more");
    assert_id_visible(window, "explore-remote-end", "end-of-list note");
    view.update(cx, |view, cx| {
        view.inject_explore_remote(
            remote_error_seed(TestExploreSource::Popular, rows, 1, 2, "offline"),
            cx,
        );
    });
    window.render_frame(cx);
    assert_id_visible(window, "explore-remote-next-error", "next-page error note");
    scroll_until_visible(window, cx, "explore-load-more");
    assert_eq!(
        element_label(window, "explore-load-more").as_deref(),
        Some("Retry")
    );
}
