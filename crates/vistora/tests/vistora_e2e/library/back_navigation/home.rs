use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px, size};
use vistora::test_api::Page;

use super::support::{
    Origin, assert_back_visible, assert_details_top, assert_origin_restored, open_from_origin,
};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    click_id, element_bounds, focused_snapshot, open_shell_window, open_shell_window_sized,
};

#[gpui_kit::test]
fn home_back_and_keyboard_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.inject_catalog_rows(seed::seeded_catalog(), cx);
        });
        window.render_frame(cx);
        let card = format!("poster-card-{}", seed::HARBOR_URL);
        let (offset, bounds) =
            open_from_origin(window, &view, cx, &card, (seed::HARBOR_URL, "Back to Home"));
        assert_eq!(
            focused_snapshot(window)
                .and_then(|snapshot| snapshot.label().map(str::to_owned))
                .as_deref(),
            Some("Back to Home"),
            "Details Back receives focus when the route opens"
        );
        window.press("enter", cx);
        window.render_frame(cx);
        let origin = Origin {
            page: Page::Home,
            target_id: &card,
            offset,
            bounds,
        };
        assert_origin_restored(window, &view, cx, &origin);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn responsive_back_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window_sized(cx, 1440., 900.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "hero-details");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_back_visible(window, "Back to Home");
        assert_details_top(window, &view, cx);
    })
    .expect("update_window failed");
    for (width, height) in [(820., 900.), (390., 844.)] {
        cx.simulate_window_resize(handle.into(), size(px(width), px(height)));
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(view.read(cx).page(), Page::Details);
            assert_back_visible(window, "Back to Home");
            let back = element_bounds(window, "details-back");
            let viewport = window.viewport_size();
            assert!(
                back.left() >= px(0.)
                    && back.right() <= viewport.width
                    && back.top() >= px(0.)
                    && back.bottom() <= viewport.height,
                "Back control inside {width}x{height}: {back:?}"
            );
        })
        .expect("update_window failed");
    }
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("details-back", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
