use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, Window};
use vistora::test_api::{Page, TestHomeCounts};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_expect_page, element_label,
    open_shell_window_raw_sized, scroll_and_click,
};

const EMPTY_COUNTS: TestHomeCounts = TestHomeCounts {
    hero_slides: 0,
    continue_items: 0,
    recently_added_movies: 0,
    recently_added_episodes: 0,
    recommended_items: 0,
    collections: 0,
};

#[gpui_kit::test]
fn home_loading_and_empty_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.empty();
    let state_root = fixture.state();
    seed::select_profile(state_root, "empty");
    let (handle, view) = open_shell_window_raw_sized(cx, 1280., 2600.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        for (id, label) in [
            (
                "home-skeleton-continue-watching",
                "Loading Continue watching",
            ),
            (
                "home-skeleton-recently-added-movies",
                "Loading Recently added movies",
            ),
            (
                "home-skeleton-recently-added-episodes",
                "Loading Recently added episodes",
            ),
            ("home-skeleton-trending-now", "Loading Trending now"),
            ("home-skeleton-popular-tv-shows", "Loading Popular TV shows"),
        ] {
            assert_id_visible(window, id, "boot loading skeleton");
            assert_eq!(
                element_label(window, id).as_deref(),
                Some(label),
                "skeleton accessible label for {id}"
            );
        }
        assert_eq!(
            view.read(cx).home_section_counts(),
            EMPTY_COUNTS,
            "loading state derives no fabricated rows"
        );
    })
    .expect("update_window failed");

    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for id in [
            "home-skeleton-continue-watching",
            "home-skeleton-recently-added-movies",
            "home-skeleton-recently-added-episodes",
            "home-skeleton-trending-now",
            "home-skeleton-popular-tv-shows",
        ] {
            assert_id_absent(window, id, "skeleton disappears after load");
        }
        assert_id_visible(
            window,
            "home-empty-nothing-played",
            "nothing played empty state",
        );
        assert_eq!(
            element_label(window, "home-empty-nothing-played").as_deref(),
            Some("Nothing played yet")
        );
        assert_id_visible(
            window,
            "home-empty-no-local-movies",
            "no local movies empty state",
        );
        assert_eq!(
            element_label(window, "home-empty-no-local-movies").as_deref(),
            Some("No local movies found")
        );
        assert_tmdb_key_absent_notes(window);
        assert_eq!(view.read(cx).home_section_counts(), EMPTY_COUNTS);
        assert_id_absent(window, "home-hero", "empty profile has no hero");
        assert_id_absent(
            window,
            &format!("collection-card-{}", seed::COLLECTION_ID),
            "empty profile has no collections",
        );
        scroll_and_click(window, cx, "home-local-library");
        assert_eq!(
            view.read(cx).page(),
            Page::Library,
            "Local Library action uses BackToLibrary route"
        );
        click_expect_page(window, &view, cx, "header-logo", Page::Home);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn assert_tmdb_key_absent_notes(window: &Window) {
    assert_id_visible(window, "home-note-trending-now", "trending key tip");
    let trending = element_label(window, "home-note-trending-now").unwrap_or_default();
    assert!(
        trending.contains("TMDB API key"),
        "trending note should mention the missing TMDB API key, got: {trending:?}"
    );
    assert_id_visible(window, "home-note-popular-tv-shows", "popular key tip");
    let popular = element_label(window, "home-note-popular-tv-shows").unwrap_or_default();
    assert!(
        popular.contains("TMDB API key"),
        "popular note should mention the missing TMDB API key, got: {popular:?}"
    );
    assert_eq!(
        element_label(window, "rail-trending-now-heading").as_deref(),
        Some("Trending now")
    );
    assert_eq!(
        element_label(window, "rail-popular-tv-shows-heading").as_deref(),
        Some("Popular TV shows")
    );
}
