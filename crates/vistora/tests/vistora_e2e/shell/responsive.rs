use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px, size};
use vistora::test_api::Page;

use crate::harness::fixture::Fixture;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_expect_page, open_shell_window,
};

#[gpui_kit::test]
fn narrow_resize_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    fixture.select("shell");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, "header-nav-home", "desktop nav at 1280");
        assert_id_absent(window, "bottom-nav-home", "no bottom tabs at 1280");
        if !cx.platform_info().is_mac() {
            assert_id_visible(window, "window-close", "caption controls at desktop width");
        }
    })
    .expect("update_window failed");

    cx.simulate_window_resize(handle.into(), size(px(820.), px(800.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(
            window,
            "header-nav-home",
            "desktop nav stays at tablet width",
        );
        assert_id_absent(window, "bottom-nav-home", "no bottom tabs at tablet width");
        if !cx.platform_info().is_mac() {
            assert_id_visible(
                window,
                "window-close",
                "caption controls stay at tablet width",
            );
        }
    })
    .expect("update_window failed");

    cx.simulate_window_resize(handle.into(), size(px(700.), px(800.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find_all("header-nav-home")
                .iter()
                .all(|snapshot| !snapshot.visible()),
            "desktop nav hidden at 700px"
        );
        for tab in [
            "bottom-nav-home",
            "bottom-nav-movies",
            "bottom-nav-tv-shows",
            "bottom-nav-my-list",
            "bottom-nav-downloads",
        ] {
            assert_id_visible(window, tab, "bottom tab visible at 700px");
        }
        assert_eq!(
            window.find("bottom-nav-home").checked(),
            Some(true),
            "active bottom tab is exposed to assistive tech"
        );
        assert_eq!(
            window.find("bottom-nav-movies").checked(),
            Some(false),
            "inactive bottom tab is not marked active"
        );
        click_expect_page(window, &view, cx, "bottom-nav-movies", Page::Explore);
        window.render_frame(cx);
        assert_eq!(
            window.find("bottom-nav-movies").checked(),
            Some(true),
            "new active bottom tab updates after navigation"
        );
        click_expect_page(window, &view, cx, "bottom-nav-home", Page::Home);
    })
    .expect("update_window failed");

    cx.simulate_window_resize(handle.into(), size(px(390.), px(800.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, "bottom-nav-tv-shows", "phone bottom tab");
        assert_id_visible(window, "bottom-nav-downloads", "phone downloads tab");
        assert_id_visible(window, "search-input", "phone search mounted");
        click_expect_page(window, &view, cx, "bottom-nav-tv-shows", Page::TvShows);
        click_expect_page(window, &view, cx, "bottom-nav-downloads", Page::Downloads);
        click_expect_page(window, &view, cx, "bottom-nav-home", Page::Home);
    })
    .expect("update_window failed");

    cx.simulate_window_resize(handle.into(), size(px(1280.), px(800.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, "header-nav-home", "desktop nav restored");
        assert!(
            window
                .find_all("bottom-nav-home")
                .iter()
                .all(|snapshot| !snapshot.visible()),
            "bottom tabs hidden back at 1280px"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
