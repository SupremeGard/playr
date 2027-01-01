use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window, px};
use vistora::test_api::{Page, SearchState, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    advance_clock, assert_id_absent, assert_id_visible, click_id, element_bounds,
    open_shell_window, open_shell_window_sized,
};

#[gpui_kit::test]
fn search_task_handles_bounded_and_debounce_canceled(cx: &mut TestAppContext) {
    const QUERY: &str = "https://example.com/bounded-debounce.mp4";
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        assert_eq!(window.find("search-input").focused(), Some(true));
        for ch in ["h", "a", "r", "b", "o"] {
            window.input(ch, cx);
        }
        assert_eq!(view.read(cx).search_input().read(cx).value(), "harbo");
    })
    .expect("type query");
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(
            state.test_retained_task_slots(),
            1,
            "repeated edits keep exactly the single debounce slot"
        );
        assert!(
            state.test_search_debounce_armed(),
            "the latest edit arms one debounce timer"
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        for _ in 0..5 {
            window.press("backspace", cx);
        }
    })
    .expect("clear query");
    cx.update(|cx| {
        let state = view.read(cx);
        assert!(
            !state.test_search_debounce_armed(),
            "clearing the field cancels the pending debounce timer"
        );
        assert_eq!(
            state.test_retained_task_slots(),
            0,
            "no task handle remains retained after clearing"
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.input(QUERY, cx);
    })
    .expect("type direct query");
    advance_clock(cx, Duration::from_millis(300));
    cx.update(|cx| {
        let state = view.read(cx);
        assert!(
            matches!(state.search_state(), SearchState::Ready { query, .. } if query == QUERY),
            "the latest debounced search still runs, got {:?}",
            state.search_state()
        );
        assert!(
            state.test_retained_task_slots() <= 1,
            "debounced search does not accumulate task handles"
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.input("x", cx);
    })
    .expect("arm debounce again");
    cx.update(|cx| {
        assert!(
            view.read(cx).test_search_debounce_armed(),
            "edit arms debounce before explicit submit"
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("enter", cx);
    })
    .expect("explicit submit");
    cx.update(|cx| {
        let state = view.read(cx);
        assert!(
            !state.test_search_debounce_armed(),
            "explicit Enter cancels the pending debounce timer"
        );
        assert!(
            state.test_retained_task_slots() <= 1,
            "explicit submit leaves no accumulating task handles"
        );
    });
    advance_clock(cx, Duration::from_millis(300));
}

#[gpui_kit::test]
fn search_width_and_header_controls_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        desktop_search_stability(window, &view, cx);
    })
    .expect("update_window failed");

    let (phone_handle, phone_view) = open_shell_window_sized(cx, 390., 844.);
    cx.update_window(phone_handle.into(), |_, window, cx| {
        phone_search_stability(window, &phone_view, cx);
    })
    .expect("update_window failed");

    cx.update_window(handle.into(), |_, window, cx| {
        header_control_double_click(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn desktop_search_stability(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    assert_eq!(view.read(cx).page(), Page::Home);
    let rest = element_bounds(window, "search-input");

    window.double_click("search-input", cx);
    assert_eq!(
        window.find("search-input").focused(),
        Some(true),
        "double-click focuses the header search"
    );
    window.render_frame(cx);
    assert_id_visible(window, "search-panel", "double-click opens search dropdown");
    let focused = element_bounds(window, "search-input");
    assert_eq!(
        focused, rest,
        "header search must not resize on double-click focus: rest={rest:?}, focused={focused:?}"
    );

    window.press("escape", cx);
    assert_eq!(
        window.find("search-input").focused(),
        Some(false),
        "escape blurs the header search"
    );
    window.render_frame(cx);
    assert_id_absent(window, "search-panel", "escape closes search dropdown");
    assert_eq!(
        element_bounds(window, "search-input"),
        rest,
        "header search must not resize on escape blur"
    );

    window.click("search-input", cx);
    assert_eq!(
        window.find("search-input").focused(),
        Some(true),
        "single click focuses the header search"
    );
    window.render_frame(cx);
    assert_id_visible(window, "search-panel", "single click opens search dropdown");
    assert_eq!(
        element_bounds(window, "search-input"),
        rest,
        "header search must not resize on single-click focus"
    );

    window.click("header-logo", cx);
    window.render_frame(cx);
    assert_eq!(
        window.find("search-input").focused(),
        Some(false),
        "clicking outside search blurs it"
    );
    assert_id_absent(
        window,
        "search-panel",
        "outside click closes search dropdown",
    );
    assert_eq!(
        element_bounds(window, "search-input"),
        rest,
        "header search must not resize on outside-click blur"
    );
    assert_eq!(view.read(cx).page(), Page::Home);
}

fn phone_search_stability(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    let rest = element_bounds(window, "search-input");
    assert!(
        rest.size.width >= px(150.),
        "phone header search is a usable inline field at rest: {rest:?}"
    );
    assert_id_visible(window, "header-logo", "phone logo stays visible at rest");
    assert_id_visible(
        window,
        "header-profile-menu",
        "phone avatar stays visible at rest",
    );

    window.double_click("search-input", cx);
    assert_eq!(
        window.find("search-input").focused(),
        Some(true),
        "double-click focuses the phone search"
    );
    window.render_frame(cx);
    assert_id_visible(
        window,
        "search-panel",
        "double-click opens phone search dropdown",
    );
    let focused = element_bounds(window, "search-input");
    assert_eq!(
        focused, rest,
        "phone search must not jump on focus: rest={rest:?}, focused={focused:?}"
    );
    assert_id_visible(
        window,
        "header-logo",
        "phone logo stays visible while search focused",
    );
    assert_id_visible(
        window,
        "header-profile-menu",
        "phone avatar stays visible while search focused",
    );

    window.press("escape", cx);
    assert_eq!(
        window.find("search-input").focused(),
        Some(false),
        "escape blurs the phone search"
    );
    window.render_frame(cx);
    assert_id_absent(
        window,
        "search-panel",
        "escape closes phone search dropdown",
    );
    assert_eq!(
        element_bounds(window, "search-input"),
        rest,
        "phone search must not jump on blur"
    );
    assert_eq!(view.read(cx).page(), Page::Home);
}

fn header_control_double_click(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    window.double_click("header-nav-movies", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).page(),
        Page::Explore,
        "double-clicking a nav link still activates it"
    );
    window.double_click("header-logo", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).page(),
        Page::Home,
        "double-clicking the wordmark still activates Home"
    );
    window.double_click("header-profile-menu", cx);
    window.render_frame(cx);
    assert!(
        !view.read(cx).profile_menu_is_open(),
        "double-clicking the avatar toggles open then closed (no titlebar zoom)"
    );
    window.click("header-nav-movies", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).page(),
        Page::Explore,
        "single-clicking a nav link still navigates"
    );
    window.click("header-profile-menu", cx);
    window.render_frame(cx);
    assert!(
        view.read(cx).profile_menu_is_open(),
        "single-clicking the avatar still opens the profile menu"
    );
    window.press("escape", cx);
    window.render_frame(cx);
}
