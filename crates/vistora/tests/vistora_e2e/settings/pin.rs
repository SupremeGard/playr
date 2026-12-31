use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext};
use vistora::test_api::profile_service::{self, Avatar};
use vistora::test_api::{Page, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::support::{assert_element_visible, open_shell_window};

#[gpui_kit::test]
fn pin_gate_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let state_home = fixture.state();

    profile_service::create(Some(state_home), "alice", "Alice", Avatar::Orbit)
        .expect("create alice");
    profile_service::set_pin(Some(state_home), "alice", "2468").expect("set alice PIN");
    profile_service::set_default(Some(state_home), "alice").expect("select alice");

    let (handle, view) = open_shell_window(cx);
    let header_home_id = gpui_kit::ElementId::from("header-nav-home");
    let profile_menu_id = gpui_kit::ElementId::from("header-profile-menu");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            view.read(cx).pin_gate_is_active(),
            "PIN-protected profile must boot behind the gate"
        );
        assert_eq!(
            window.find("pin-gate-input").focused(),
            Some(true),
            "gate PIN field should take focus"
        );
        for id in [&header_home_id, &profile_menu_id] {
            assert!(
                window
                    .find_all(id.clone())
                    .iter()
                    .all(|snapshot| !snapshot.visible()),
                "no shell navigation may be visible behind the gate"
            );
        }

        assert_locked_profile_persists_nothing(cx, &view, state_home);

        window.input("0000", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view_state = view.read(cx);
        assert!(view_state.pin_gate_is_active(), "wrong PIN stays gated");
        assert_eq!(view_state.pin_gate_message(), Some("Incorrect PIN"));
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.input("2468", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view_state = view.read(cx);
        assert!(
            view_state.pin_gate_is_active(),
            "throttled attempt stays gated"
        );
        let message = view_state.pin_gate_message().expect("throttle message");
        assert!(message.contains("Try again in"), "got: {message}");
    });

    std::thread::sleep(std::time::Duration::from_millis(1100));
    cx.update_window(handle.into(), |_, window, cx| {
        window.input("2468", cx);
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view_state = view.read(cx);
        assert!(
            !view_state.pin_gate_is_active(),
            "correct PIN must unlock the gate"
        );
        assert_eq!(view_state.page(), Page::Home);
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_element_visible(
            window,
            &header_home_id,
            "header navigation returns after unlock",
        );
        assert_element_visible(
            window,
            &profile_menu_id,
            "profile menu trigger returns after unlock",
        );
    })
    .expect("update_window failed");

    profile_service::set_default(Some(state_home), "").expect("back to default profile");
}

fn assert_locked_profile_persists_nothing(
    cx: &mut gpui_kit::App,
    view: &Entity<VistoraView>,
    state_home: &std::path::Path,
) {
    view.update(cx, |view, cx| {
        view.toggle_watchlist_direct("blocked-movie", cx);
        view.rate_media_direct("blocked-movie", true, cx);
        view.save_settings_direct(cx);
    });
    assert!(
        !view.read(cx).watchlist_contains("blocked-movie"),
        "locked-profile toggle leaves controller state untouched"
    );
    assert_eq!(
        view.read(cx).queued_persist_count(),
        0,
        "locked-profile actions schedule no writes"
    );
    let alice_dir = state_home.join("playr").join("profiles").join("alice");
    for file in [
        "vistora-watchlist.json",
        "vistora-ratings.json",
        "vistora-settings.json",
    ] {
        assert!(
            !alice_dir.join(file).exists(),
            "locked profile must persist nothing: {file}"
        );
    }
}
