use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::{Page, SearchState};

use crate::harness::fixture::Fixture;
use crate::harness::support::{
    assert_element_visible, click_expect_page, click_id, open_settings_from_menu,
    open_shell_window, open_shell_window_sized,
};

#[gpui_kit::test]
fn desktop_shell_navigation_flow(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        let old_sidebar_settings = gpui_kit::ElementId::NamedChild(
            std::sync::Arc::new(gpui_kit::ElementId::from("settings")),
            "0".into(),
        );
        assert!(
            window
                .find_all(old_sidebar_settings)
                .iter()
                .all(|snapshot| !snapshot.visible()),
            "the old desktop sidebar must not render"
        );
        for nav_id in [
            "header-nav-home",
            "header-nav-movies",
            "header-nav-tv-shows",
            "header-nav-my-list",
            "header-nav-downloads",
        ] {
            assert_element_visible(window, &nav_id.into(), "desktop header nav link");
        }
        for (id, page) in [
            ("header-nav-movies", Page::Explore),
            ("header-nav-tv-shows", Page::TvShows),
            ("header-nav-my-list", Page::Watchlist),
            ("header-nav-downloads", Page::Downloads),
            ("header-nav-home", Page::Home),
        ] {
            click_expect_page(window, &view, cx, id, page);
        }
        click_id(window, cx, "header-profile-menu");
        assert!(view.read(cx).profile_menu_is_open(), "avatar opens menu");
        window.render_frame(cx);
        assert_element_visible(window, &"profile-menu-panel".into(), "profile menu panel");
        click_expect_page(window, &view, cx, "profile-menu-settings", Page::Settings);
        assert!(
            !view.read(cx).profile_menu_is_open(),
            "navigating closes the profile menu"
        );
        click_expect_page(window, &view, cx, "settings-frame-history", Page::History);
        click_id(window, cx, "header-profile-menu");
        click_expect_page(window, &view, cx, "profile-menu-settings", Page::Settings);
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn header_search_flow(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
    })
    .expect("open Settings before header search");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("search-input", cx);
        assert_eq!(window.find("search-input").focused(), Some(true));
        window.render_frame(cx);
        assert_element_visible(window, &"search-panel".into(), "search dropdown");
        window.press("enter", cx);
        assert_eq!(view.read(cx).page(), Page::Settings);
        window.press("escape", cx);
        assert_eq!(window.find("search-input").focused(), Some(false));
        window.render_frame(cx);
        assert!(
            window.find_all("search-panel").is_empty(),
            "escape closes dropdown"
        );
        window.press("/", cx);
        assert_eq!(window.find("search-input").focused(), Some(true));
        window.press("escape", cx);
        window.render_frame(cx);
        window.click("search-input", cx);
        window.render_frame(cx);
        window.input("https://example.com/movie.mp4", cx);
        window.render_frame(cx);
        assert_element_visible(window, &"search-panel-play-link".into(), "play link");
        assert_eq!(
            view.read(cx).search_input().read(cx).value(),
            "https://example.com/movie.mp4"
        );
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player, "direct link plays top result");
        assert!(matches!(
            state.search_state(),
            SearchState::Ready { query, .. } if query == "https://example.com/movie.mp4"
        ));
        assert_eq!(
            state.player_media_title(),
            Some("https://example.com/movie.mp4")
        );
    });
}

#[gpui_kit::test]
fn narrow_shell_flow(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window_sized(cx, 390., 800.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        assert!(
            window
                .find_all("header-nav-home")
                .iter()
                .all(|snapshot| !snapshot.visible()),
            "desktop header nav links must be hidden at 390px"
        );
        for tab_id in [
            "bottom-nav-home",
            "bottom-nav-movies",
            "bottom-nav-tv-shows",
            "bottom-nav-my-list",
            "bottom-nav-downloads",
        ] {
            assert_element_visible(window, &tab_id.into(), "narrow bottom tab visible");
        }
        assert_element_visible(window, &"search-input".into(), "narrow search mounted");
        click_expect_page(window, &view, cx, "bottom-nav-movies", Page::Explore);
        click_expect_page(window, &view, cx, "bottom-nav-tv-shows", Page::TvShows);
        click_expect_page(window, &view, cx, "bottom-nav-home", Page::Home);
        click_id(window, cx, "header-profile-menu");
        assert!(view.read(cx).profile_menu_is_open());
        window.render_frame(cx);
        assert_element_visible(window, &"profile-menu-panel".into(), "narrow avatar menu");
        window.press("escape", cx);
        assert!(!view.read(cx).profile_menu_is_open());
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn sidebar_and_notifications_flow(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        if view.read(cx).page() != Page::Home {
            click_id(window, cx, "header-nav-home");
        }
        assert_eq!(view.read(cx).page(), Page::Home);

        click_id(window, cx, "header-profile-menu");
        assert!(view.read(cx).profile_menu_is_open());
        window.press("escape", cx);
        assert!(
            !view.read(cx).profile_menu_is_open(),
            "escape should close the avatar menu"
        );

        click_id(window, cx, "header-profile-menu");
        click_id(window, cx, "header-notifications");
        assert!(
            view.read(cx).notifications_is_open(),
            "menu item should open the notifications panel"
        );
        assert!(
            !view.read(cx).profile_menu_is_open(),
            "opening notifications should close the avatar menu"
        );
        window.render_frame(cx);
        assert_element_visible(
            window,
            &gpui_kit::ElementId::from("notifications-panel"),
            "notifications panel should be visible while open",
        );
        window.press("escape", cx);
        assert!(
            !view.read(cx).notifications_is_open(),
            "escape should close the notifications panel"
        );
    })
    .expect("update_window failed");
}
