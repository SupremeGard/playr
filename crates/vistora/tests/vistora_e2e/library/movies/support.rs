use std::path::Path;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, Entity, Window};
use vistora::test_api::{Page, VistoraView};

use crate::harness::seed;
use crate::harness::support::{click_id, element_label};

pub(super) fn navigate_to_movies(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    click_id(window, cx, "header-nav-movies");
    assert_eq!(view.read(cx).page(), Page::Explore);
    window.render_frame(cx);
    assert_eq!(window.find("header-nav-movies").checked(), Some(true));
    assert_eq!(
        element_label(window, "movies-heading").as_deref(),
        Some("Movies")
    );
}

pub(super) fn seed_card_id(library_dir: &Path, file: &str) -> String {
    format!("poster-card-{}", seed::media_path(library_dir, file))
}
