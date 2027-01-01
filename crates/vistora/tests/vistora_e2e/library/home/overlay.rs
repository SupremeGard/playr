use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, ScrollDelta, TestAppContext, Window, point, px};
use vistora::test_api::VistoraView;

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    advance_clock, assert_id_visible, click_id, element_bounds, open_shell_window,
};

#[gpui_kit::test]
fn home_overlay_and_scroll_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _seeded_library = fixture.seeded();
    fixture.scroll();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.inject_catalog_rows(seed::seeded_catalog(), cx);
        });
        window.render_frame(cx);
        overlay_layout_stability_flow(window, &view, cx);
    })
    .expect("update_window failed");
    advance_clock(cx, Duration::from_secs(4));
    cx.run_until_parked();

    seed::select_profile(state_root, "scroll");
    let (handle, _view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let card_id = "poster-watchlist-Scroll Title 7";
        window.scroll(
            gpui_kit::ElementId::from("home-hero"),
            ScrollDelta::Pixels(point(px(0.), px(-300.))),
            cx,
        );
        window.render_frame(cx);
        let rail = gpui_kit::ElementId::from("home-rail-continue");
        let heading_before = element_bounds(window, "rail-continue-watching-heading");
        let card_before = element_bounds(window, card_id);

        window.scroll(rail.clone(), ScrollDelta::Lines(point(0., -3.)), cx);
        window.render_frame(cx);
        let heading_after_vertical = element_bounds(window, "rail-continue-watching-heading");
        let card_after_vertical = element_bounds(window, card_id);
        assert!(
            heading_after_vertical.top() < heading_before.top(),
            "vertical wheel over a rail scrolls the page: before={heading_before:?} after={heading_after_vertical:?}"
        );
        assert_eq!(
            card_after_vertical.origin.x, card_before.origin.x,
            "vertical wheel must not scroll the rail horizontally"
        );

        window.scroll(rail, ScrollDelta::Lines(point(-3., 0.)), cx);
        window.render_frame(cx);
        let heading_after_horizontal = element_bounds(window, "rail-continue-watching-heading");
        let card_after_horizontal = element_bounds(window, card_id);
        assert_eq!(
            heading_after_horizontal.top(),
            heading_after_vertical.top(),
            "horizontal wheel over a rail must not scroll the page"
        );
        assert!(
            card_after_horizontal.origin.x < card_after_vertical.origin.x,
            "horizontal wheel scrolls the rail sideways: before={card_after_vertical:?} after={card_after_horizontal:?}"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn overlay_layout_stability_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    let hero_play = element_bounds(window, "hero-play");
    let hero_details = element_bounds(window, "hero-details");
    let hero = element_bounds(window, "home-hero");

    click_id(window, cx, "header-profile-menu");
    assert!(view.read(cx).profile_menu_is_open());
    window.render_frame(cx);
    assert_id_visible(window, "profile-menu-panel", "profile menu overlay");
    assert_eq!(element_bounds(window, "hero-play"), hero_play);
    assert_eq!(element_bounds(window, "hero-details"), hero_details);
    assert_eq!(element_bounds(window, "home-hero"), hero);
    let avatar = element_bounds(window, "header-profile-menu");
    let menu = element_bounds(window, "profile-menu-panel");
    let viewport = window.viewport_size();
    assert!(
        menu.top() >= avatar.bottom() && (menu.right() - avatar.right()).abs() <= px(1.5),
        "profile menu anchors under the avatar: avatar={avatar:?} menu={menu:?}"
    );
    assert!(
        menu.left() >= px(0.0)
            && menu.top() >= px(0.0)
            && menu.right() <= viewport.width
            && menu.bottom() <= viewport.height,
        "profile menu stays inside the viewport: menu={menu:?} viewport={viewport:?}"
    );
    window.press("escape", cx);
    window.render_frame(cx);
    assert!(!view.read(cx).profile_menu_is_open());

    click_id(window, cx, "header-profile-menu");
    click_id(window, cx, "header-notifications");
    window.render_frame(cx);
    assert!(view.read(cx).notifications_is_open());
    assert_id_visible(window, "notifications-panel", "notifications overlay");
    assert_eq!(element_bounds(window, "hero-play"), hero_play);
    assert_eq!(element_bounds(window, "hero-details"), hero_details);
    let notifications = element_bounds(window, "notifications-panel");
    assert!(
        notifications.top() >= avatar.bottom()
            && (notifications.right() - avatar.right()).abs() <= px(1.5),
        "notifications anchor under the avatar: avatar={avatar:?} panel={notifications:?}"
    );
    assert!(
        notifications.left() >= px(0.0)
            && notifications.top() >= px(0.0)
            && notifications.right() <= viewport.width
            && notifications.bottom() <= viewport.height,
        "notifications panel stays inside the viewport: panel={notifications:?} viewport={viewport:?}"
    );
    window.press("escape", cx);
    window.render_frame(cx);

    window.press("/", cx);
    window.render_frame(cx);
    assert_id_visible(window, "search-panel", "search dropdown overlay");
    assert_eq!(element_bounds(window, "hero-play"), hero_play);
    assert_eq!(element_bounds(window, "hero-details"), hero_details);
    let input = element_bounds(window, "search-input");
    let panel = element_bounds(window, "search-panel");
    assert!(
        panel.top() >= input.bottom() && panel.top() - input.bottom() <= px(24.),
        "search dropdown sits directly under the expanded field: input={input:?} panel={panel:?}"
    );
    assert!(
        panel.left() >= px(0.0)
            && panel.top() >= px(0.0)
            && panel.right() <= viewport.width
            && panel.bottom() <= viewport.height,
        "search panel stays inside the viewport: panel={panel:?} viewport={viewport:?}"
    );
    window.press("escape", cx);
    window.render_frame(cx);

    view.update(cx, |view, cx| {
        view.toggle_watchlist_direct("overlay-layout-check", cx);
    });
    window.render_frame(cx);
    assert_id_visible(window, "status-toast", "status toast overlay");
    assert_eq!(
        element_bounds(window, "hero-play"),
        hero_play,
        "status toast must not shift page content"
    );
    let toast = element_bounds(window, "status-toast");
    assert!(
        toast.bottom() <= window.viewport_size().height && toast.left() >= px(0.),
        "status toast stays in the bottom overlay: {toast:?}"
    );
}
