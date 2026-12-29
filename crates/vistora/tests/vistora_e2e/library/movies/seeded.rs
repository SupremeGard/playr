use std::path::Path;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window};
use vistora::test_api::{Page, VistoraView};

use super::support::{navigate_to_movies, seed_card_id};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, element_bounds, element_label,
    open_shell_window_raw_sized, scroll_and_click, scroll_until_visible,
};

#[gpui_kit::test]
fn seeded_movies_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.movies("movies", "Movies Tester");
    let library_dir = library_dir.as_path();
    let state_root = fixture.state();
    seed::select_profile(state_root, "movies");
    let (handle, view) = open_shell_window_raw_sized(cx, 1280., 900.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        navigate_to_movies(window, &view, cx);
        assert_id_visible(window, "explore-library-loading", "library loading state");
        assert!(!view.read(cx).explore_filters_visible());
        assert_id_absent(window, "explore-all", "advanced filters default collapsed");
        assert_eq!(
            element_label(window, "explore-filters-toggle").as_deref(),
            Some("Show filters")
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_heading_and_primary_controls(window);
        assert_seeded_cards(window, cx, library_dir);
        assert_genre_and_sort(window, cx, library_dir);
        assert_advanced_filters(window, &view, cx, library_dir);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        type_search_within(window, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_search_presets_and_clear(window, &view, cx, library_dir);
        assert_card_open_flow(window, &view, cx, library_dir);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn assert_heading_and_primary_controls(window: &Window) {
    assert_id_absent(window, "explore-library-loading", "loading clears");
    let subtitle = element_label(window, "movies-subtitle").unwrap_or_default();
    assert!(
        subtitle.contains("4 titles in your library."),
        "honest library count subtitle, got: {subtitle:?}"
    );
    for id in [
        "explore-source-library",
        "explore-source-trending",
        "explore-source-popular",
        "explore-genre-all",
        "explore-genre-chip-Comedy",
        "explore-genre-chip-Drama",
        "explore-genre-chip-Sci-Fi",
        "explore-genre-chip-Thriller",
        "explore-sort",
        "explore-query",
        "explore-filters-toggle",
    ] {
        assert_id_visible(window, id, "primary Movies control");
    }
    assert_eq!(window.find("explore-source-library").checked(), Some(true));
    assert_eq!(
        element_label(window, "explore-sort").as_deref(),
        Some("Sort: Recently added")
    );
    assert_eq!(
        element_label(window, "explore-query").as_deref(),
        Some("Search within movies")
    );
}

fn assert_seeded_cards(window: &mut Window, cx: &mut App, library_dir: &Path) {
    for (file, expected) in [
        (seed::MOVIES_HARBOR_FILE, "Open Harbor Light"),
        (seed::MOVIES_COZY_FILE, "Open Cozy Film"),
        (seed::MOVIES_OLD_FILE, "Open Old Thriller"),
        (seed::MOVIES_EPISODE_FILE, "Open Signal Lost · S01E01"),
    ] {
        let card = seed_card_id(library_dir, file);
        scroll_until_visible(window, cx, &card);
        assert_id_visible(window, &card, "seeded library card");
        assert_eq!(element_label(window, &card).as_deref(), Some(expected));
    }
    let harbor = seed::media_path(library_dir, seed::MOVIES_HARBOR_FILE);
    let new_badge = format!("poster-new-{harbor}");
    scroll_until_visible(window, cx, &new_badge);
    assert_eq!(element_label(window, &new_badge).as_deref(), Some("New"));
    let cozy = seed::media_path(library_dir, seed::MOVIES_COZY_FILE);
    let cozy_badge = format!("poster-new-{cozy}");
    assert_id_visible(window, &cozy_badge, "second newest movie carries New");
    let old = seed::media_path(library_dir, seed::MOVIES_OLD_FILE);
    assert_id_absent(
        window,
        &format!("poster-new-{old}"),
        "older movies do not carry New",
    );
    let harbor_watch = format!("poster-watchlist-{harbor}");
    scroll_until_visible(window, cx, &harbor_watch);
    window.click(harbor_watch.clone(), cx);
    window.render_frame(cx);
    assert_eq!(
        element_label(window, &harbor_watch).as_deref(),
        Some("Remove from watchlist")
    );
    window.click(harbor_watch, cx);
    window.render_frame(cx);
}

fn assert_genre_and_sort(window: &mut Window, cx: &mut App, library_dir: &Path) {
    let harbor = seed_card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    let cozy = seed_card_id(library_dir, seed::MOVIES_COZY_FILE);
    let old = seed_card_id(library_dir, seed::MOVIES_OLD_FILE);
    let episode = seed_card_id(library_dir, seed::MOVIES_EPISODE_FILE);
    scroll_and_click(window, cx, "explore-genre-chip-Comedy");
    window.render_frame(cx);
    assert_eq!(
        window.find("explore-genre-chip-Comedy").checked(),
        Some(true)
    );
    assert_id_visible(window, &cozy, "Comedy genre chip keeps Cozy Film");
    assert_id_absent(
        window,
        &harbor,
        "Comedy genre chip filters out Harbor Light",
    );
    scroll_and_click(window, cx, "explore-genre-all");
    window.render_frame(cx);
    assert_id_visible(window, &harbor, "All genre chip restores the library");

    for expected in ["Sort: Year", "Sort: Quality", "Sort: Seeds", "Sort: Title"] {
        scroll_and_click(window, cx, "explore-sort");
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "explore-sort").as_deref(),
            Some(expected)
        );
    }
    let cozy_x = element_bounds(window, &cozy).origin.x;
    let harbor_x = element_bounds(window, &harbor).origin.x;
    let old_x = element_bounds(window, &old).origin.x;
    let episode_x = element_bounds(window, &episode).origin.x;
    assert!(
        cozy_x < harbor_x && harbor_x < old_x && old_x < episode_x,
        "Title sort order"
    );
    scroll_and_click(window, cx, "explore-sort");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-sort").as_deref(),
        Some("Sort: Recently added")
    );
    assert!(element_bounds(window, &harbor).origin.x < element_bounds(window, &cozy).origin.x);
}

fn assert_advanced_filters(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    library_dir: &Path,
) {
    scroll_and_click(window, cx, "explore-filters-toggle");
    window.render_frame(cx);
    assert!(view.read(cx).explore_filters_visible());
    assert_eq!(
        element_label(window, "explore-filters-toggle").as_deref(),
        Some("Hide filters")
    );
    for id in [
        "explore-all",
        "explore-movies",
        "explore-series",
        "explore-quality",
        "explore-year",
        "explore-seeds",
        "explore-genre",
        "explore-rating",
        "explore-watched",
        "explore-missing-metadata",
        "explore-missing-artwork",
        "explore-local-only",
        "explore-available-only",
        "explore-preset-name",
        "explore-preset-save",
        "explore-clear",
    ] {
        assert_id_visible(window, id, "advanced filter control");
    }
    let harbor = seed_card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    let old = seed_card_id(library_dir, seed::MOVIES_OLD_FILE);
    let episode = seed_card_id(library_dir, seed::MOVIES_EPISODE_FILE);
    scroll_and_click(window, cx, "explore-movies");
    window.render_frame(cx);
    assert_eq!(window.find("explore-movies").checked(), Some(true));
    assert_id_visible(window, &harbor, "Kind=Movies keeps movies");
    assert_id_absent(window, &episode, "Kind=Movies hides the episode");
    scroll_and_click(window, cx, "explore-all");
    window.render_frame(cx);
    assert_id_visible(window, &episode, "Kind=All restores the episode");

    scroll_and_click(window, cx, "explore-year");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-year").as_deref(),
        Some("Year: 2020s")
    );
    assert_id_visible(window, &harbor, "2020s keeps 2024 movie");
    assert_id_absent(window, &old, "2020s hides 2015 movie");
    scroll_and_click(window, cx, "explore-year");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-year").as_deref(),
        Some("Year: 2010s")
    );
    assert_id_visible(window, &old, "2010s keeps 2015 movie");
    scroll_and_click(window, cx, "explore-year");
    window.render_frame(cx);
    assert_id_visible(window, "explore-filtered-empty", "pre-2010 filters all out");
    scroll_and_click(window, cx, "explore-clear");
    window.render_frame(cx);
    assert_id_visible(window, &harbor, "Clear filters restores the grid");

    scroll_and_click(window, cx, "explore-local-only");
    window.render_frame(cx);
    assert_eq!(window.find("explore-local-only").checked(), Some(true));
    assert_id_visible(window, &harbor, "Local only keeps local movies");
    scroll_and_click(window, cx, "explore-missing-artwork");
    window.render_frame(cx);
    assert_id_visible(
        window,
        "explore-filtered-empty",
        "missing artwork excludes poster cards",
    );
    scroll_and_click(window, cx, "explore-clear");
    window.render_frame(cx);
    scroll_and_click(window, cx, "explore-filters-toggle");
    window.render_frame(cx);
    assert!(!view.read(cx).explore_filters_visible());
    assert_id_absent(window, "explore-all", "advanced filters collapse again");
}

fn type_search_within(window: &mut Window, cx: &mut App) {
    scroll_and_click(window, cx, "explore-query");
    window.render_frame(cx);
    assert_eq!(window.find("explore-query").focused(), Some(true));
    window.input("Harbor", cx);
    window.render_frame(cx);
}

fn assert_search_presets_and_clear(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    library_dir: &Path,
) {
    let harbor = seed_card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    let cozy = seed_card_id(library_dir, seed::MOVIES_COZY_FILE);
    assert_eq!(
        view.read(cx).explore_query_field_value(cx),
        "Harbor",
        "search-within field receives typed text"
    );
    assert_eq!(
        view.read(cx).explore_query_text(),
        "Harbor",
        "search-within input mirrors into the filter set"
    );
    scroll_until_visible(window, cx, &harbor);
    assert_id_visible(window, &harbor, "search-within keeps Harbor Light");
    assert_id_absent(window, &cozy, "search-within hides Cozy Film");

    scroll_and_click(window, cx, "explore-filters-toggle");
    window.render_frame(cx);
    scroll_and_click(window, cx, "explore-clear");
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).explore_query_text(),
        "",
        "Clear filters empties the search-within filter"
    );
    scroll_until_visible(window, cx, &harbor);
    assert_id_visible(window, &harbor, "Clear resets search-within");
    assert_id_visible(window, &cozy, "Clear restores all cards");
    assert_eq!(
        element_label(window, "explore-sort").as_deref(),
        Some("Sort: Recently added")
    );

    scroll_and_click(window, cx, "explore-genre-chip-Comedy");
    window.render_frame(cx);
    assert!(
        !view.read(cx).explore_filters_visible(),
        "clicking a toolbar chip outside dismisses the popover"
    );
    scroll_and_click(window, cx, "explore-filters-toggle");
    window.render_frame(cx);
    scroll_and_click(window, cx, "explore-preset-name");
    window.input("Comedy night", cx);
    window.render_frame(cx);
    scroll_and_click(window, cx, "explore-preset-save");
    window.render_frame(cx);
    assert_id_visible(window, "explore-preset-0", "saved preset chip");
    assert_eq!(
        element_label(window, "explore-preset-0").as_deref(),
        Some("Comedy night")
    );
    scroll_and_click(window, cx, "explore-genre-all");
    window.render_frame(cx);
    assert_id_visible(window, &harbor, "All genre restores Harbor Light");
    assert!(!view.read(cx).explore_filters_visible());
    scroll_and_click(window, cx, "explore-filters-toggle");
    window.render_frame(cx);
    scroll_and_click(window, cx, "explore-preset-0");
    window.render_frame(cx);
    assert_id_visible(window, &cozy, "preset reapplies Comedy filter");
    assert_id_absent(window, &harbor, "preset excludes non-Comedy");
    scroll_and_click(window, cx, "explore-preset-delete-0");
    window.render_frame(cx);
    assert_id_absent(window, "explore-preset-0", "deleted preset chip removed");
    assert!(view.read(cx).explore_filters_visible());
}

fn assert_card_open_flow(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    library_dir: &Path,
) {
    scroll_and_click(window, cx, "explore-clear");
    window.render_frame(cx);
    let harbor = seed_card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    scroll_and_click(window, cx, &harbor);
    assert_eq!(view.read(cx).page(), Page::Details);
    assert_eq!(view.read(cx).details_media_title(), Some("Harbor Light"));
}
