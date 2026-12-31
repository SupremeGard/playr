use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window};
use vistora::test_api::{Page, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_visible, click_expect_page, click_id, element_bounds, element_label,
    focused_snapshot, open_shell_window, tab_until_focused_label,
};

#[gpui_kit::test]
fn shell_navigation_and_avatar_menus(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        desktop_nav_and_logo_flow(window, &view, cx);
        avatar_menu_destinations_flow(window, &view, cx);
        notifications_empty_flow(window, &view, cx);
        escape_restores_avatar_focus_flow(window, &view, cx);
        keyboard_menu_activation_flow(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn desktop_nav_and_logo_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    assert_eq!(view.read(cx).page(), Page::Home);
    for nav_id in [
        "header-nav-home",
        "header-nav-movies",
        "header-nav-tv-shows",
        "header-nav-my-list",
        "header-nav-downloads",
    ] {
        assert_id_visible(window, nav_id, "desktop header nav link");
    }
    assert_eq!(
        window.find("header-nav-home").checked(),
        Some(true),
        "active desktop nav destination is exposed to assistive tech"
    );
    for (id, page) in [
        ("header-nav-movies", Page::Explore),
        ("header-nav-tv-shows", Page::TvShows),
        ("header-nav-my-list", Page::Watchlist),
        ("header-nav-downloads", Page::Downloads),
        ("header-nav-home", Page::Home),
    ] {
        click_expect_page(window, view, cx, id, page);
        window.render_frame(cx);
        assert_eq!(
            window.find(id).checked(),
            Some(true),
            "{id} reflects the current page"
        );
    }
    click_expect_page(window, view, cx, "header-nav-movies", Page::Explore);
    click_expect_page(window, view, cx, "header-logo", Page::Home);
    window.render_frame(cx);
    assert!(window.find("header-logo").visible(), "logo visible");
}

fn avatar_menu_destinations_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    click_id(window, cx, "header-profile-menu");
    assert!(view.read(cx).profile_menu_is_open(), "avatar opens menu");
    click_id(window, cx, "header-profile-menu");
    assert!(
        !view.read(cx).profile_menu_is_open(),
        "second avatar click closes menu"
    );
    click_id(window, cx, "header-profile-menu");
    window.press("escape", cx);
    assert!(
        !view.read(cx).profile_menu_is_open(),
        "escape closes avatar menu"
    );
    click_id(window, cx, "header-profile-menu");
    window.render_frame(cx);
    let menu_ids = [
        "profile-menu-activity",
        "profile-menu-continue",
        "profile-menu-history",
        "profile-menu-library",
        "header-notifications",
        "profile-menu-settings",
        "profile-menu-switch",
    ];
    let tops: Vec<_> = menu_ids
        .iter()
        .map(|id| element_bounds(window, id).top())
        .collect();
    assert!(
        tops.windows(2).all(|pair| pair[0] < pair[1]),
        "profile menu keeps its exact top-to-bottom order: {tops:?}"
    );
    window.press("escape", cx);
    for (item, label, page) in [
        (
            "profile-menu-activity",
            "Activity and stats",
            Page::Statistics,
        ),
        (
            "profile-menu-continue",
            "Continue watching",
            Page::ContinueWatching,
        ),
        ("profile-menu-history", "History", Page::History),
        ("profile-menu-library", "Local library", Page::Library),
        ("profile-menu-settings", "My settings", Page::Settings),
        ("profile-menu-switch", "Switch profile", Page::Settings),
    ] {
        click_id(window, cx, "header-profile-menu");
        window.render_frame(cx);
        assert_id_visible(window, "profile-menu-panel", "profile menu panel");
        assert_id_visible(window, item, "profile menu item");
        assert_eq!(
            element_label(window, item).as_deref(),
            Some(label),
            "{item} keeps its accessible label"
        );
        click_expect_page(window, view, cx, item, page);
        assert!(
            !view.read(cx).profile_menu_is_open(),
            "navigating via {item} closes the menu"
        );
    }
}

fn notifications_empty_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    click_id(window, cx, "header-profile-menu");
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "header-notifications").as_deref(),
        Some("Notifications"),
        "notifications entry keeps its accessible label"
    );
    click_id(window, cx, "header-notifications");
    assert!(view.read(cx).notifications_is_open());
    assert!(!view.read(cx).profile_menu_is_open());
    window.render_frame(cx);
    assert_id_visible(window, "notifications-panel", "notifications panel");
    let label = element_label(window, "notifications-panel").unwrap_or_default();
    assert!(
        label.contains("No notifications yet"),
        "notifications panel exposes honest empty copy, got: {label:?}"
    );
    window.press("escape", cx);
    assert!(
        !view.read(cx).notifications_is_open(),
        "escape closes notifications panel"
    );
    assert_eq!(view.read(cx).page(), Page::Settings);
}

fn escape_restores_avatar_focus_flow(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
) {
    click_id(window, cx, "header-profile-menu");
    window.render_frame(cx);
    assert!(view.read(cx).profile_menu_is_open());
    assert_eq!(
        focused_snapshot(window).and_then(|snapshot| snapshot.label().map(str::to_owned)),
        Some("Activity and stats".to_string()),
        "opening the avatar menu moves focus to its first item"
    );
    assert!(
        tab_until_focused_label(window, cx, "Local library", 4),
        "Tab focus should reach Local library inside the open avatar menu; focused={:?}",
        focused_snapshot(window).and_then(|snapshot| snapshot.label().map(str::to_owned))
    );
    window.press("escape", cx);
    assert!(!view.read(cx).profile_menu_is_open());
    window.render_frame(cx);
    assert_eq!(
        focused_snapshot(window).and_then(|s| s.label().map(str::to_owned)),
        Some("Shell Tester profile menu".to_string()),
        "escape closing the avatar menu returns focus to its trigger"
    );

    click_id(window, cx, "header-profile-menu");
    click_id(window, cx, "header-notifications");
    window.render_frame(cx);
    assert!(view.read(cx).notifications_is_open());
    window.press("escape", cx);
    assert!(!view.read(cx).notifications_is_open());
    window.render_frame(cx);
    assert_eq!(
        focused_snapshot(window).and_then(|s| s.label().map(str::to_owned)),
        Some("Shell Tester profile menu".to_string()),
        "escape closing notifications returns focus to the avatar trigger"
    );
}

fn keyboard_menu_activation_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    click_expect_page(window, view, cx, "header-logo", Page::Home);
    view.update(cx, |view, cx| view.test_focus_avatar_trigger(window, cx));
    window.press("enter", cx);
    assert!(view.read(cx).profile_menu_is_open());
    window.render_frame(cx);
    assert_eq!(
        focused_snapshot(window).and_then(|snapshot| snapshot.label().map(str::to_owned)),
        Some("Activity and stats".to_string()),
        "keyboard opening the avatar menu focuses its first item"
    );
    assert!(
        tab_until_focused_label(window, cx, "Local library", 4),
        "Tab focus should reach the avatar menu's Local library row"
    );
    window.press("enter", cx);
    assert_eq!(
        view.read(cx).page(),
        Page::Library,
        "keyboard activation of the menu item navigates"
    );
    assert!(
        !view.read(cx).profile_menu_is_open(),
        "keyboard activation closes the menu"
    );
}
