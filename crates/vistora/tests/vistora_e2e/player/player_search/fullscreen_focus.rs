use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window};
use vistora::test_api::{Page, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{assert_id_absent, assert_id_visible, click_id, open_shell_window};

const FULLSCREEN_URL: &str = "https://example.com/fullscreen-focus.mp4";

#[gpui_kit::test]
fn fullscreen_from_header_control_keeps_root_keys_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.input(FULLSCREEN_URL, cx);
        window.press("enter", cx);
    })
    .expect("enter Player failed");
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Player);

        view.update(cx, |view, cx| view.test_focus_avatar_trigger(window, cx));
        window.render_frame(cx);
        assert_eq!(
            window.find("header-profile-menu").focused(),
            Some(true),
            "avatar header control owns focus before fullscreen"
        );

        assert_fullscreen_round_trip(window, &view, cx);
        assert_slash_then_escape(window, &view, cx, "after fullscreen");

        view.update(cx, |view, cx| {
            view.test_focus_stale_details_back(window, cx);
        });
        window.render_frame(cx);
        assert!(
            view.read(cx).test_root_focused(window, cx),
            "an unmounted focused control must fall back to shell-root focus"
        );
        assert_slash_then_escape(window, &view, cx, "after stale focus recovery");
    })
    .expect("fullscreen focus flow failed");
    cx.run_until_parked();
}

fn assert_fullscreen_round_trip(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.press("f", cx);
    window.render_frame(cx);
    assert!(view.read(cx).player_is_fullscreen(), "f enters fullscreen");
    assert!(
        view.read(cx).test_root_focused(window, cx),
        "entering fullscreen must claim shell-root focus from the unmounted header control"
    );
    assert_eq!(
        view.read(cx).test_root_key_context(window, cx),
        "VistoraPlayer"
    );

    let muted_before = view.read(cx).player_state().muted;
    window.press("m", cx);
    assert_ne!(
        view.read(cx).player_state().muted,
        muted_before,
        "transport keys work from reclaimed root focus in fullscreen"
    );

    window.press("escape", cx);
    window.render_frame(cx);
    assert!(
        !view.read(cx).player_is_fullscreen(),
        "Escape exits fullscreen from reclaimed root focus"
    );
    assert_eq!(view.read(cx).page(), Page::Player);
    assert!(
        view.read(cx).test_root_focused(window, cx),
        "leaving fullscreen keeps shell-root focus"
    );
    assert_eq!(
        view.read(cx).test_root_key_context(window, cx),
        "VistoraPlayer"
    );
}

fn assert_slash_then_escape(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    context: &str,
) {
    window.press("/", cx);
    window.render_frame(cx);
    assert_eq!(
        window.find("search-input").focused(),
        Some(true),
        "slash focuses header search {context}"
    );
    assert_id_visible(
        window,
        "search-panel",
        &format!("slash opens the Player layout-row panel {context}"),
    );
    window.press("escape", cx);
    window.render_frame(cx);
    assert_id_absent(
        window,
        "search-panel",
        &format!("Escape closes Player search {context}"),
    );
    assert_eq!(view.read(cx).page(), Page::Player);
}
