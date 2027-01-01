use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};

use super::support::navigate_to_movies;
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_visible, open_shell_window, tab_focus_labels, tab_until_focused_label,
};

#[gpui_kit::test]
fn keyboard_focus_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.movies("movies-kb", "Movies Keyboard Tester");
    let state_root = fixture.state();
    seed::select_profile(state_root, "movies-kb");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        navigate_to_movies(window, &view, cx);
        let labels = tab_focus_labels(window, cx, 160);
        for expected in [
            "Show filters",
            "Search within movies",
            "Sort: Recently added",
        ] {
            assert!(
                labels.iter().any(|label| label == expected),
                "Tab focus reaches {expected}, saw: {labels:?}"
            );
        }
        assert!(
            labels.iter().any(|label| label == "Open Harbor Light"),
            "Tab focus reaches a Movies card, saw: {labels:?}"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        navigate_to_movies(window, &view, cx);
        assert!(
            tab_until_focused_label(window, cx, "Show filters", 160),
            "Tab focus reaches the Filters toggle"
        );
        window.press("enter", cx);
        window.render_frame(cx);
        assert!(view.read(cx).explore_filters_visible());
        assert_id_visible(window, "explore-all", "keyboard opens advanced filters");
        assert!(
            tab_until_focused_label(window, cx, "Comedy", 160),
            "Tab focus reaches genre chips"
        );
        window.press("enter", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("explore-genre-chip-Comedy").checked(),
            Some(true)
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
