use std::path::Path;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window};
use vistora::test_api::VistoraView;

use crate::harness::core::ShellWindow;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, element_label, scroll_and_click, scroll_until_visible,
};

pub(super) fn card_id(library_dir: &Path, file: &str) -> String {
    format!("poster-card-{}", seed::media_path(library_dir, file))
}

pub(super) fn filters_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
    library_dir: &Path,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("4 titles in your library.")
        );
        scroll_and_click(window, cx, "explore-filters-toggle");
        window.render_frame(cx);
        assert!(view.read(cx).explore_filters_visible());
        quality_filter(window, cx, library_dir);
        seeds_and_rating_filter(window, cx, library_dir);
        watched_and_kind_filter(window, cx, library_dir);
        scroll_and_click(window, cx, "explore-filters-close");
        window.render_frame(cx);
        assert!(!view.read(cx).explore_filters_visible());
    })
    .expect("local filters flow");
}

fn quality_filter(window: &mut Window, cx: &mut App, library_dir: &Path) {
    let harbor = card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    let cozy = card_id(library_dir, seed::MOVIES_COZY_FILE);
    let old = card_id(library_dir, seed::MOVIES_OLD_FILE);
    let episode = card_id(library_dir, seed::MOVIES_EPISODE_FILE);
    scroll_and_click(window, cx, "explore-quality");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-quality").as_deref(),
        Some("Quality: 720p+")
    );
    for id in [&harbor, &cozy, &old] {
        scroll_until_visible(window, cx, id);
        assert_id_visible(window, id, "720p+ keeps known-quality movies");
    }
    assert_id_absent(window, &episode, "720p+ hides unknown-quality episode");
    scroll_and_click(window, cx, "explore-quality");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-quality").as_deref(),
        Some("Quality: 1080p+")
    );
    assert_id_visible(window, &harbor, "1080p+ keeps Harbor Light");
    assert_id_visible(window, &old, "1080p+ keeps Old Thriller");
    assert_id_absent(window, &cozy, "1080p+ hides 720p Cozy Film");
    assert_id_absent(window, &episode, "1080p+ hides unknown-quality episode");
    scroll_and_click(window, cx, "explore-quality");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-quality").as_deref(),
        Some("Quality: Any")
    );
    assert_id_visible(window, &cozy, "Any quality restores Cozy Film");
    assert_id_visible(window, &episode, "Any quality restores episode");
}

fn seeds_and_rating_filter(window: &mut Window, cx: &mut App, library_dir: &Path) {
    let harbor = card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    let cozy = card_id(library_dir, seed::MOVIES_COZY_FILE);
    let old = card_id(library_dir, seed::MOVIES_OLD_FILE);
    let episode = card_id(library_dir, seed::MOVIES_EPISODE_FILE);
    scroll_and_click(window, cx, "explore-seeds");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-seeds").as_deref(),
        Some("Seeds: 10+")
    );
    assert_id_visible(window, "explore-filtered-empty", "local files have 0 seeds");
    assert_eq!(
        element_label(window, "movies-subtitle").as_deref(),
        Some("0 of 4 titles in your library.")
    );
    assert_id_absent(window, &harbor, "seed floor hides local Harbor Light");
    scroll_and_click(window, cx, "explore-clear");
    window.render_frame(cx);
    assert_id_visible(window, &harbor, "Clear restores library after seeds");

    scroll_and_click(window, cx, "explore-rating");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-rating").as_deref(),
        Some("Rating: 7+")
    );
    for id in [&harbor, &cozy, &episode] {
        assert_id_visible(window, id, "7+ keeps rated titles");
    }
    assert_id_absent(window, &old, "7+ hides 6.6-rated Old Thriller");
    scroll_and_click(window, cx, "explore-rating");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-rating").as_deref(),
        Some("Rating: 8+")
    );
    assert_id_visible(window, &harbor, "8+ keeps Harbor Light");
    assert_id_visible(window, &episode, "8+ keeps Signal Lost");
    assert_id_absent(window, &cozy, "8+ hides 7.4 Cozy Film");
    assert_id_absent(window, &old, "8+ hides Old Thriller");
    scroll_and_click(window, cx, "explore-rating");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-rating").as_deref(),
        Some("Rating: Any")
    );
    assert_id_visible(window, &old, "Any rating restores Old Thriller");
}

fn watched_and_kind_filter(window: &mut Window, cx: &mut App, library_dir: &Path) {
    let harbor = card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    let cozy = card_id(library_dir, seed::MOVIES_COZY_FILE);
    let old = card_id(library_dir, seed::MOVIES_OLD_FILE);
    let episode = card_id(library_dir, seed::MOVIES_EPISODE_FILE);
    scroll_and_click(window, cx, "explore-watched");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-watched").as_deref(),
        Some("Watched: Watched")
    );
    assert_id_visible(window, &harbor, "Watched keeps completed Harbor Light");
    for id in [&cozy, &old, &episode] {
        assert_id_absent(window, id, "Watched hides unwatched title");
    }
    scroll_and_click(window, cx, "explore-watched");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-watched").as_deref(),
        Some("Watched: Unwatched")
    );
    assert_id_absent(window, &harbor, "Unwatched hides completed Harbor Light");
    for id in [&cozy, &old, &episode] {
        assert_id_visible(window, id, "Unwatched keeps incomplete title");
    }
    scroll_and_click(window, cx, "explore-watched");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "explore-watched").as_deref(),
        Some("Watched: Any")
    );
    assert_id_visible(window, &harbor, "Any watched restores Harbor Light");

    scroll_and_click(window, cx, "explore-series");
    window.render_frame(cx);
    assert_eq!(window.find("explore-series").checked(), Some(true));
    assert_id_visible(window, &episode, "Series keeps the local episode");
    for id in [&harbor, &cozy, &old] {
        assert_id_absent(window, id, "Series hides local movies");
    }
    scroll_and_click(window, cx, "explore-all");
    window.render_frame(cx);
    assert_eq!(window.find("explore-all").checked(), Some(true));
    assert_id_visible(window, &harbor, "All kinds restores Harbor Light");
}
