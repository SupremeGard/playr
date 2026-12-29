use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px, size};

use super::support::{navigate_to_movies, seed_card_id};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, element_bounds, open_shell_window_sized,
    scroll_until_visible,
};

#[gpui_kit::test]
fn responsive_layout_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.movies("movies-layout", "Movies Layout Tester");
    let library_dir = library_dir.as_path();
    let state_root = fixture.state();
    seed::select_profile(state_root, "movies-layout");
    let (handle, view) = open_shell_window_sized(cx, 1440., 900.);
    let mut desktop_height = 0.0_f32;
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        navigate_to_movies(window, &view, cx);
        assert_id_visible(window, "header-nav-movies", "desktop header nav");
        let desktop_heading = element_bounds(window, "movies-heading");
        desktop_height = desktop_heading.size.height.as_f32();
        assert!(desktop_height > 40., "large desktop heading");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.simulate_window_resize(handle.into(), size(px(820.), px(1035.)));
    let harbor = seed_card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, "header-nav-movies", "tablet header nav");
        assert_id_absent(window, "bottom-nav-movies", "no phone tabs at tablet width");
        scroll_until_visible(window, cx, &harbor);
        let tablet_harbor = element_bounds(window, &harbor);
        assert!(
            tablet_harbor.right() <= px(820.) && tablet_harbor.left() >= px(20.),
            "tablet card stays inside padded content: {tablet_harbor:?}"
        );
    })
    .expect("update_window failed");
    cx.simulate_window_resize(handle.into(), size(px(390.), px(844.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, "bottom-nav-movies", "phone bottom tab");
        assert_id_visible(window, "movies-heading", "phone heading");
        let phone_heading = element_bounds(window, "movies-heading");
        assert!(
            phone_heading.size.height.as_f32() < desktop_height,
            "phone title scale is smaller: desktop={desktop_height} phone={phone_heading:?}"
        );
        assert!(phone_heading.left() >= px(12.) && phone_heading.right() <= px(390.));
        let sort = element_bounds(window, "explore-sort");
        assert!(
            sort.right() <= px(390.),
            "sort control stays inside phone width: {sort:?}"
        );
        scroll_until_visible(window, cx, &harbor);
        let phone_harbor = element_bounds(window, &harbor);
        let cozy = seed_card_id(library_dir, seed::MOVIES_COZY_FILE);
        scroll_until_visible(window, cx, &cozy);
        let phone_cozy = element_bounds(window, &cozy);
        assert!(
            phone_harbor.right() <= px(390.) && phone_cozy.right() <= px(390.),
            "phone cards fit inside the viewport"
        );
        assert_eq!(
            phone_harbor.top(),
            phone_cozy.top(),
            "first two cards share a row"
        );
        assert!(
            phone_cozy.left() > phone_harbor.left(),
            "phone grid has two columns"
        );
        let old = seed_card_id(library_dir, seed::MOVIES_OLD_FILE);
        scroll_until_visible(window, cx, &old);
        let phone_old = element_bounds(window, &old);
        assert_eq!(
            phone_old.left(),
            phone_harbor.left(),
            "third phone card wraps to the first column"
        );
        assert!(phone_old.right() <= px(390.));
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
