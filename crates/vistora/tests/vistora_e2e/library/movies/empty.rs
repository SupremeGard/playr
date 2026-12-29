use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};

use super::support::navigate_to_movies;
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, element_label, open_shell_window, scroll_and_click,
};

#[gpui_kit::test]
fn empty_and_no_key_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.empty();
    let state_root = fixture.state();
    seed::select_profile(state_root, "empty");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        navigate_to_movies(window, &view, cx);
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("Your library is empty.")
        );
        assert_id_visible(window, "explore-library-empty", "empty library state");
        assert_eq!(
            element_label(window, "explore-library-empty").as_deref(),
            Some("Your library is empty")
        );
        assert_id_absent(window, "explore-grid", "no fake cards on empty library");
        scroll_and_click(window, cx, "explore-source-trending");
        window.render_frame(cx);
        assert_eq!(window.find("explore-source-trending").checked(), Some(true));
        assert_id_visible(window, "explore-remote-no-key", "honest TMDB no-key state");
        assert_eq!(
            element_label(window, "explore-remote-no-key").as_deref(),
            Some("TMDB is not configured")
        );
        assert_eq!(
            element_label(window, "movies-subtitle").as_deref(),
            Some("TMDB is not configured.")
        );
        scroll_and_click(window, cx, "explore-source-library");
        window.render_frame(cx);
        assert_id_visible(
            window,
            "explore-library-empty",
            "Library source restores empty state",
        );
        assert_eq!(window.find("explore-source-library").checked(), Some(true));
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
