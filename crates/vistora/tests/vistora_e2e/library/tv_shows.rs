use std::path::Path;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window, px, size};
use vistora::test_api::{Page, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_id, element_bounds, element_label,
    open_shell_window, open_shell_window_raw_sized, open_shell_window_sized, scroll_until_visible,
};

#[gpui_kit::test]
fn tv_shows_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.tv();
    let library_dir = library_dir.as_path();
    let state_root = fixture.state();
    seed::select_profile(state_root, "tv");
    let (handle, view) = open_shell_window_raw_sized(cx, 1280., 900.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-nav-tv-shows");
        assert_eq!(view.read(cx).page(), Page::TvShows);
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "tv-shows-heading").as_deref(),
            Some("TV shows")
        );
        assert_id_visible(window, "tv-shows-local-loading", "local TV loading");
        assert_id_visible(
            window,
            "tv-shows-skeleton-trending-tv",
            "trending TV skeleton",
        );
        assert_id_visible(
            window,
            "tv-shows-skeleton-popular-tv-shows",
            "popular TV skeleton",
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_loaded_local_section(window, cx, library_dir);
        assert_tmdb_key_absent_notes(window, cx);
        view.update(cx, |view, cx| {
            view.inject_catalog_rows(seed::seeded_catalog(), cx);
        });
        window.render_frame(cx);
        assert_injected_tmdb_rows(window, cx);
        toggle_watchlist_on_tv_card(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn tv_shows_empty_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.empty();
    fixture.select("empty");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-nav-tv-shows");
        assert_eq!(view.read(cx).page(), Page::TvShows);
        window.render_frame(cx);
        assert_id_visible(window, "tv-shows-local-empty", "empty local TV state");
        assert_eq!(
            element_label(window, "tv-shows-local-empty").as_deref(),
            Some("No TV series in your library")
        );
        click_id(window, cx, "tv-shows-local-library");
        assert_eq!(
            view.read(cx).page(),
            Page::Library,
            "empty TV state Local Library action routes to Local Library"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn assert_loaded_local_section(window: &mut Window, cx: &mut App, library_dir: &Path) {
    for id in [
        "tv-shows-local-loading",
        "tv-shows-skeleton-trending-tv",
        "tv-shows-skeleton-popular-tv-shows",
    ] {
        assert_id_absent(window, id, "skeleton clears after load");
    }
    assert_id_visible(
        window,
        "tv-shows-series-signal-lost-heading",
        "grouped local series heading",
    );
    assert_eq!(
        element_label(window, "tv-shows-series-signal-lost-heading").as_deref(),
        Some(seed::TV_SERIES_TITLE)
    );
    let episode_card = format!(
        "poster-watchlist-{}",
        seed::media_path(library_dir, seed::TV_EPISODE_ONE)
    );
    scroll_until_visible(window, cx, &episode_card);
    assert_id_visible(window, &episode_card, "local series episode card");
    let movie_card = format!(
        "poster-watchlist-{}",
        seed::media_path(library_dir, seed::TV_MOVIE_FILE)
    );
    assert_id_absent(
        window,
        &movie_card,
        "plain local movie must not appear on TV shows",
    );
    scroll_until_visible(window, cx, "rail-recently-added-episodes-heading");
    assert_id_visible(
        window,
        "tv-shows-rail-recent-episodes",
        "recently added episodes rail",
    );
    assert_eq!(
        element_label(window, "rail-recently-added-episodes-heading").as_deref(),
        Some("Recently added episodes")
    );
}

fn assert_tmdb_key_absent_notes(window: &mut Window, cx: &mut App) {
    scroll_until_visible(window, cx, "tv-shows-note-trending-tv");
    let trending = element_label(window, "tv-shows-note-trending-tv").unwrap_or_default();
    assert!(
        trending.contains("TMDB API key"),
        "trending TV note mentions missing key, got: {trending:?}"
    );
    scroll_until_visible(window, cx, "tv-shows-note-popular-tv-shows");
    let popular = element_label(window, "tv-shows-note-popular-tv-shows").unwrap_or_default();
    assert!(
        popular.contains("TMDB API key"),
        "popular TV note mentions missing key, got: {popular:?}"
    );
}

fn assert_injected_tmdb_rows(window: &mut Window, cx: &mut App) {
    scroll_until_visible(window, cx, "rail-trending-tv-heading");
    assert_eq!(
        element_label(window, "rail-trending-tv-heading").as_deref(),
        Some("Trending TV")
    );
    scroll_until_visible(window, cx, "poster-watchlist-tmdb-tv-301");
    assert_id_visible(window, "poster-watchlist-tmdb-tv-301", "trending TV card");
    assert_id_absent(
        window,
        "poster-watchlist-tmdb-movie-201",
        "movie row never appears on TV shows",
    );
    scroll_until_visible(window, cx, "rail-popular-tv-shows-heading");
    assert_eq!(
        element_label(window, "rail-popular-tv-shows-heading").as_deref(),
        Some("Popular TV shows")
    );
    scroll_until_visible(window, cx, "poster-watchlist-tmdb-tv-401");
    assert_id_visible(window, "poster-watchlist-tmdb-tv-401", "popular TV card");
    assert_id_absent(
        window,
        "tv-shows-note-trending-tv",
        "key note disappears when rows exist",
    );
}

fn toggle_watchlist_on_tv_card(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    let bookmark = "poster-watchlist-tmdb-tv-301";
    scroll_until_visible(window, cx, bookmark);
    window.click(bookmark, cx);
    assert_eq!(view.read(cx).page(), Page::TvShows);
    assert!(view.read(cx).watchlist_contains("tmdb-tv-301"));
    window.render_frame(cx);
    assert_eq!(
        element_label(window, bookmark).as_deref(),
        Some("Remove from watchlist")
    );
    window.click(bookmark, cx);
    assert!(!view.read(cx).watchlist_contains("tmdb-tv-301"));
}

#[gpui_kit::test]
fn tv_shows_responsive_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.tv();
    let library_dir = library_dir.as_path();
    let state_root = fixture.state();
    seed::select_profile(state_root, "tv");
    let (handle, view) = open_shell_window_sized(cx, 1280., 900.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-nav-tv-shows");
        assert_eq!(view.read(cx).page(), Page::TvShows);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    let episode_one = format!(
        "poster-card-{}",
        seed::media_path(library_dir, seed::TV_EPISODE_ONE)
    );
    let episode_two = format!(
        "poster-card-{}",
        seed::media_path(library_dir, seed::TV_EPISODE_TWO)
    );
    let section_id = "tv-shows-series-signal-lost";
    let mut desktop_width = px(0.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, &episode_one);
        assert_id_visible(window, &episode_one, "desktop episode one card");
        assert_id_visible(window, &episode_two, "desktop episode two card");
        let first = element_bounds(window, &episode_one);
        let second = element_bounds(window, &episode_two);
        let section = element_bounds(window, section_id);
        desktop_width = first.size.width;
        assert_eq!(first.top(), second.top(), "desktop episodes share a row");
        assert!(
            second.left() > first.left() && second.right() <= section.right(),
            "desktop local series row stays inside its section: first={first:?} second={second:?} section={section:?}"
        );
    })
    .expect("update_window failed");
    cx.simulate_window_resize(handle.into(), size(px(820.), px(1035.)));
    let mut tablet_width = px(0.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, &episode_one);
        assert_id_visible(window, &episode_one, "tablet episode one card");
        assert_id_visible(window, &episode_two, "tablet episode two card");
        let first = element_bounds(window, &episode_one);
        let second = element_bounds(window, &episode_two);
        let section = element_bounds(window, section_id);
        tablet_width = first.size.width;
        assert_eq!(first.top(), second.top(), "tablet episodes share a row");
        assert_eq!(
            tablet_width, desktop_width,
            "tablet keeps the desktop poster width"
        );
        assert!(
            second.right() <= section.right() && second.right() <= px(820.),
            "tablet local series row stays inside its section and viewport: first={first:?} second={second:?} section={section:?}"
        );
    })
    .expect("update_window failed");
    cx.simulate_window_resize(handle.into(), size(px(390.), px(844.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, &episode_one);
        assert_id_visible(window, &episode_one, "phone episode one card");
        assert_id_visible(window, &episode_two, "phone episode two card");
        let first = element_bounds(window, &episode_one);
        let second = element_bounds(window, &episode_two);
        let section = element_bounds(window, section_id);
        let viewport = window.viewport_size();
        assert_eq!(first.top(), second.top(), "phone episodes share a row");
        assert!(
            first.left() >= section.left() + px(20.),
            "phone first card stays inside the padded section: first={first:?} section={section:?}"
        );
        assert!(
            second.right() <= section.right() - px(20.),
            "phone second card is not clipped by the section padding: first={first:?} second={second:?} section={section:?} viewport={viewport:?}"
        );
        assert!(
            first.left() >= px(0.) && second.right() <= viewport.width,
            "phone episode cards fit the viewport: first={first:?} second={second:?} viewport={viewport:?}"
        );
        assert!(
            first.size.width < tablet_width,
            "phone cards use compact width: phone={first:?} tablet={tablet_width:?}"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
