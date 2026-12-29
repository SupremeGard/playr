use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use vistora::test_api::{Page, VistoraView};

use crate::harness::support::{
    assert_id_enabled, assert_id_visible, element_label, scroll_until_visible,
};

pub(super) fn wait_for_episodes(cx: &mut TestAppContext, view: &Entity<VistoraView>) {
    for _ in 0..200 {
        cx.run_until_parked();
        if cx.update(|cx| view.read(cx).details_episodes_finished()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("mock TVMaze episode lookup did not finish");
}

pub(super) fn assert_episodes_and_actions(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
    result_id: &str,
) {
    wait_for_episodes(cx, view);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "details-episode-1-1");
        assert_id_visible(window, "details-episode-1-1", "episode 1 row rendered");
        assert_eq!(
            element_label(window, "details-episode-1-1").as_deref(),
            Some("S01E01 Premiere")
        );
        assert_id_visible(window, "details-episode-1-2", "episode 2 row rendered");
        assert_eq!(
            element_label(window, "details-episode-1-2").as_deref(),
            Some("S01E02 The Model Home")
        );
        assert_id_visible(
            window,
            "details-next-episode",
            "Play next episode action remains available",
        );
        assert_id_enabled(
            window,
            "details-next-episode",
            "searched series Play next episode is enabled",
        );
        assert_eq!(
            element_label(window, "details-next-episode").as_deref(),
            Some("Play next episode")
        );
        scroll_until_visible(window, cx, "details-watchlist");
        window.click("details-watchlist", cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert!(view.read(cx).watchlist_contains(result_id));
        window.render_frame(cx);
        window.click("details-watchlist", cx);
        assert!(!view.read(cx).watchlist_contains(result_id));
        scroll_until_visible(window, cx, "details-back");
        window.click("details-back", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        assert_id_visible(window, "home-hero", "Home restored on Back");
    })
    .expect("update_window failed");
}
