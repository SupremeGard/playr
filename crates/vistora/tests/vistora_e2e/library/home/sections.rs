use std::path::Path;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window};
use vistora::test_api::{Page, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_expect_page, element_label, open_shell_window,
    scroll_until_visible,
};

#[gpui_kit::test]
fn home_seeded_sections_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.seeded();
    let library_dir = library_dir.as_path();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.inject_catalog_rows(seed::seeded_catalog(), cx);
        });
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        let counts = view.read(cx).home_section_counts();
        assert_eq!(counts.hero_slides, 3, "seeded history hero slides");
        assert_eq!(counts.continue_items, 2, "seeded continue watching");
        assert_eq!(
            counts.recently_added_movies, 2,
            "seeded recent library movies"
        );
        assert_eq!(
            counts.recently_added_episodes, 1,
            "seeded recent library episodes"
        );
        assert!(
            counts.recommended_items >= 1,
            "seeded rating genre drives a recommendation, got {counts:?}"
        );
        assert_eq!(counts.collections, 1, "seeded collection");
        assert_seeded_history_and_library_rails(window, cx, library_dir);
        assert_seeded_discovery_rails(window, cx, library_dir);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.inject_catalog_rows(seed::seeded_catalog(), cx);
        });
        see_all_routes_flow(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn assert_seeded_history_and_library_rails(window: &mut Window, cx: &mut App, library_dir: &Path) {
    assert_id_visible(window, "home-hero", "hero from seeded history");
    for dot in ["hero-dot-0", "hero-dot-1", "hero-dot-2"] {
        assert_id_visible(window, dot, "hero slide dot");
    }
    assert_eq!(
        element_label(window, "hero-play").as_deref(),
        Some("Resume"),
        "in-progress seeded title shows Resume"
    );
    assert_eq!(
        element_label(window, "hero-details").as_deref(),
        Some("More info")
    );
    scroll_until_visible(window, cx, "rail-continue-watching-heading");
    assert_eq!(
        element_label(window, "rail-continue-watching-heading").as_deref(),
        Some("Continue watching")
    );
    assert_id_visible(window, "home-continue-see-all", "continue See all");
    let harbor_watch = format!("poster-watchlist-{}", seed::HARBOR_URL);
    scroll_until_visible(window, cx, &harbor_watch);
    assert_id_visible(window, &harbor_watch, "continue card bookmark");

    scroll_until_visible(window, cx, "rail-recently-added-movies-heading");
    assert_eq!(
        element_label(window, "rail-recently-added-movies-heading").as_deref(),
        Some("Recently added movies")
    );
    assert_id_visible(window, "home-recent-movies-see-all", "movies See all");
    for file in [seed::HARBOR_FILE, seed::COZY_FILE] {
        let path = seed::media_path(library_dir, file);
        let badge = format!("poster-new-{path}");
        scroll_until_visible(window, cx, &badge);
        assert_id_visible(window, &badge, "New badge on recently added movie");
        assert_eq!(element_label(window, &badge).as_deref(), Some("New"));
    }
    assert_id_absent(
        window,
        "poster-new-tmdb-movie-201",
        "trending cards carry no New badge",
    );
}

fn assert_seeded_discovery_rails(window: &mut Window, cx: &mut App, library_dir: &Path) {
    scroll_until_visible(window, cx, "rail-trending-now-heading");
    assert_eq!(
        element_label(window, "rail-trending-now-heading").as_deref(),
        Some("Trending now")
    );
    assert_eq!(
        element_label(window, "poster-rank-tmdb-movie-201").as_deref(),
        Some("1")
    );
    scroll_until_visible(window, cx, "poster-rank-tmdb-movie-201");
    assert_id_visible(window, "poster-rank-tmdb-movie-201", "ranked one");
    assert_eq!(
        element_label(window, "poster-rank-tmdb-tv-301").as_deref(),
        Some("2"),
        "trending movies/TV interleave into ranked order"
    );
    scroll_until_visible(window, cx, "rail-popular-tv-shows-heading");
    assert_eq!(
        element_label(window, "rail-popular-tv-shows-heading").as_deref(),
        Some("Popular TV shows")
    );
    assert_id_visible(window, "home-popular-tv-see-all", "popular TV See all");
    scroll_until_visible(window, cx, "poster-watchlist-tmdb-tv-401");
    assert_id_visible(window, "poster-watchlist-tmdb-tv-401", "popular TV card");

    scroll_until_visible(window, cx, "rail-recently-added-episodes-heading");
    assert_eq!(
        element_label(window, "rail-recently-added-episodes-heading").as_deref(),
        Some("Recently added episodes")
    );
    assert_id_visible(window, "home-recent-episodes-see-all", "episodes See all");
    let episode_path = seed::media_path(library_dir, seed::EPISODE_FILE);
    let episode_card = format!("episode-card-{episode_path}");
    scroll_until_visible(window, cx, &episode_card);
    assert_id_visible(window, &episode_card, "episode card from library");
    assert_eq!(
        element_label(window, &episode_card).as_deref(),
        Some("Open Signal Lost"),
        "episode card exposes its open action to assistive tech"
    );

    scroll_until_visible(window, cx, "rail-recommended-for-you-heading");
    assert_eq!(
        element_label(window, "rail-recommended-for-you-heading").as_deref(),
        Some("Recommended for you")
    );
    let pick = format!("poster-watchlist-{}", seed::COMEDY_PICK_ID);
    scroll_until_visible(window, cx, &pick);
    assert_id_visible(window, &pick, "rating-driven recommendation card");

    scroll_until_visible(window, cx, "collections-heading");
    assert_eq!(
        element_label(window, "collections-heading").as_deref(),
        Some("Collections")
    );
    let collection = format!("collection-card-{}", seed::COLLECTION_ID);
    scroll_until_visible(window, cx, &collection);
    assert_id_visible(window, &collection, "seeded collection card");
}

fn see_all_routes_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    for (id, page, active_nav) in [
        (
            "home-continue-see-all",
            Page::ContinueWatching,
            None::<&str>,
        ),
        (
            "home-recent-movies-see-all",
            Page::Explore,
            Some("header-nav-movies"),
        ),
        (
            "home-recent-episodes-see-all",
            Page::TvShows,
            Some("header-nav-tv-shows"),
        ),
        (
            "home-popular-tv-see-all",
            Page::TvShows,
            Some("header-nav-tv-shows"),
        ),
    ] {
        scroll_until_visible(window, cx, id);
        window.click(id, cx);
        assert_eq!(view.read(cx).page(), page, "See all route for {id}");
        window.render_frame(cx);
        if let Some(nav_id) = active_nav {
            assert_eq!(
                window.find(nav_id).checked(),
                Some(true),
                "See all destination {page:?} underlines {nav_id}"
            );
        }
        click_expect_page(window, view, cx, "header-logo", Page::Home);
    }
}
