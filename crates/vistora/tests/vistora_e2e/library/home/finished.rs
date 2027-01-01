use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::Page;

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_id, element_label, open_shell_window,
    scroll_until_visible,
};

#[gpui_kit::test]
fn home_finished_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.finished();
    let state_root = fixture.state();
    seed::select_profile(state_root, "finished");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        assert_id_visible(window, "home-hero", "completed history hero");
        assert_eq!(
            element_label(window, "hero-play").as_deref(),
            Some("Play"),
            "completed title has no resume position"
        );
        assert_id_visible(window, "hero-dot-0", "single hero slide");
        assert_id_absent(window, "hero-dot-1", "no extra hero slide");
        let counts = view.read(cx).home_section_counts();
        assert_eq!(counts.hero_slides, 1);
        assert_eq!(counts.continue_items, 0);
        click_id(window, cx, "hero-details");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Finished Film"));
        assert_eq!(
            element_label(window, "details-play").as_deref(),
            Some("Play"),
            "completed title starts from the beginning, not Resume at 00:06"
        );
        click_id(window, cx, "details-back");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        scroll_until_visible(window, cx, "home-empty-nothing-to-continue");
        assert_id_visible(
            window,
            "home-empty-nothing-to-continue",
            "nothing to continue empty state",
        );
        assert_eq!(
            element_label(window, "home-empty-nothing-to-continue").as_deref(),
            Some("Nothing to continue")
        );
        assert_id_absent(
            window,
            "home-empty-nothing-played",
            "history exists so nothing-played is not shown",
        );
        scroll_until_visible(window, cx, "home-empty-no-local-movies");
        assert_id_visible(
            window,
            "home-empty-no-local-movies",
            "no local movies empty state",
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
