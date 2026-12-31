use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Role, TestAppContext};
use vistora::test_api::{Page, profile_service};

use crate::harness::fixture::Fixture;
use crate::harness::support::focused_snapshot;
use crate::harness::ui_helpers::{
    open_shell_window, open_shell_window_sized, scroll_until_visible,
};

fn persisted_profile(state: &std::path::Path) -> String {
    let text = std::fs::read_to_string(state.join("playr").join("vistora-settings.json"))
        .expect("read persisted settings");
    let value: serde_json::Value = serde_json::from_str(&text).expect("parse settings json");
    value
        .get("profile")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn seed_switch_profiles(fixture: &Fixture) {
    fixture.create_profile("alice", "Alice");
    fixture.create_profile("bob", "Bob");
    profile_service::set_pin(Some(fixture.state()), "bob", "2468").expect("protect bob with PIN");
}

fn visible_id(window: &gpui_kit::Window, id: &'static str) -> bool {
    window
        .find_all(id)
        .iter()
        .any(gpui_kit::test::ElementSnapshot::visible)
}

fn assert_profiles_tab_selected(window: &gpui_kit::Window) {
    let profiles = window.find_by_label("Profiles");
    assert_eq!(profiles.role(), Some(Role::Tab), "Profiles tab exists");
    assert_eq!(
        profiles.selected(),
        Some(true),
        "Switch profile lands on the Profiles tab"
    );
    let general = window.find_by_label("General");
    assert_eq!(
        general.selected(),
        Some(false),
        "General is not selected on the Profiles tab"
    );
}

#[gpui_kit::test]
fn switch_profile_menu_opens_profiles_tab_with_focus_and_closes_menu(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    seed_switch_profiles(&fixture);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        for _ in 0..2 {
            window.render_frame(cx);
            window.click("header-profile-menu", cx);
            window.render_frame(cx);
            assert!(view.read(cx).profile_menu_is_open());
            assert!(visible_id(window, "profile-menu-switch"));
            window.click("profile-menu-switch", cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).page(), Page::Settings);
            assert!(
                !view.read(cx).profile_menu_is_open(),
                "Switch profile closes the profile menu"
            );
            assert_profiles_tab_selected(window);
            assert!(visible_id(window, "profile-switch-alice"));
            assert!(visible_id(window, "profile-switch-bob"));
            let focused = focused_snapshot(window).expect("focused switch control");
            let label = focused.label().unwrap_or_default();
            assert!(
                label.starts_with("Switch to "),
                "focus lands on an existing profile switch control, got label={label:?}"
            );
            assert_eq!(
                focused.role(),
                Some(Role::Button),
                "focused profile switch control is a button"
            );
            window.render_frame(cx);
            window.click("header-nav-movies", cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).page(), Page::Explore);
        }
    })
    .expect("profile menu switch flow failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn switching_to_unprotected_profile_persists_and_loads_after_restart(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    seed_switch_profiles(&fixture);
    let state = fixture.state().to_path_buf();
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("header-profile-menu", cx);
        window.render_frame(cx);
        window.click("profile-menu-switch", cx);
        window.render_frame(cx);
        assert_profiles_tab_selected(window);
        window.click("profile-switch-alice", cx);
    })
    .expect("switch to unprotected profile failed");
    cx.run_until_parked();
    assert_eq!(
        persisted_profile(&state),
        "alice",
        "unprotected switch saves the selected profile"
    );

    let (reloaded_handle, reloaded) = open_shell_window(cx);
    cx.update(|cx| {
        assert!(
            !reloaded.read(cx).pin_gate_is_active(),
            "unprotected target boots without a PIN gate"
        );
    });
    cx.update_window(reloaded_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("header-profile-menu", cx);
        window.render_frame(cx);
        window.click("profile-menu-switch", cx);
        window.render_frame(cx);
        assert_profiles_tab_selected(window);
        assert!(
            !visible_id(window, "profile-switch-alice"),
            "Alice is current after the switch"
        );
        assert!(
            visible_id(window, "profile-switch-"),
            "Default becomes a switch target"
        );
    })
    .expect("reloaded unprotected profile flow failed");
    cx.run_until_parked();
    drop(view);
}

#[gpui_kit::test]
fn switching_to_pin_protected_profile_boots_gate_and_unlocks_with_pin(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    seed_switch_profiles(&fixture);
    let state = fixture.state().to_path_buf();
    let (handle, _view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("header-profile-menu", cx);
        window.render_frame(cx);
        window.click("profile-menu-switch", cx);
        window.render_frame(cx);
        assert_profiles_tab_selected(window);
        window.click("profile-switch-bob", cx);
    })
    .expect("switch to protected profile failed");
    cx.run_until_parked();
    assert_eq!(
        persisted_profile(&state),
        "bob",
        "protected switch saves the selected profile"
    );

    let (reloaded_handle, reloaded) = open_shell_window(cx);
    cx.update(|cx| {
        assert!(
            reloaded.read(cx).pin_gate_is_active(),
            "PIN-protected target boots behind its PIN gate"
        );
    });
    cx.update_window(reloaded_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find_all("profile-menu-switch").is_empty(),
            "the locked shell exposes no profile-switch menu"
        );
        assert!(
            window.find_all("profile-switch-bob").is_empty(),
            "the locked shell exposes no profile rows"
        );
        assert_eq!(
            window.find("pin-gate-input").focused(),
            Some(true),
            "the PIN gate field owns focus"
        );
        window.input("2468", cx);
        window.press("enter", cx);
    })
    .expect("PIN unlock failed");
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|cx| {
        let view = reloaded.read(cx);
        assert!(
            !view.pin_gate_is_active(),
            "correct PIN unlocks the newly selected profile"
        );
        assert_eq!(view.page(), Page::Home);
    });
    cx.update_window(reloaded_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("header-profile-menu", cx);
        window.render_frame(cx);
        window.click("profile-menu-switch", cx);
        window.render_frame(cx);
        assert_profiles_tab_selected(window);
        assert!(
            !visible_id(window, "profile-switch-bob"),
            "Bob is current after unlocking"
        );
        assert!(
            visible_id(window, "profile-switch-"),
            "Default is available after unlocking Bob"
        );
    })
    .expect("unlocked profile settings flow failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn switch_profile_menu_works_from_any_page_and_at_narrow_width(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    seed_switch_profiles(&fixture);
    let (handle, view) = open_shell_window_sized(cx, 390., 820.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("header-profile-menu", cx);
        window.render_frame(cx);
        window.click("profile-menu-history", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::History);
        window.click("header-profile-menu", cx);
        window.render_frame(cx);
        window.click("profile-menu-switch", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Settings);
        assert!(!view.read(cx).profile_menu_is_open());
        assert_profiles_tab_selected(window);
        let viewport = window.viewport_size();
        let profiles_tab = window.find_by_label("Profiles").bounds();
        assert!(
            profiles_tab.left() >= gpui_kit::px(0.)
                && profiles_tab.right() <= viewport.width + gpui_kit::px(0.5),
            "selected Profiles tab fits the narrow viewport: {profiles_tab:?} viewport={viewport:?}"
        );
        scroll_until_visible(
            window,
            cx,
            &gpui_kit::ElementId::from("profile-switch-alice"),
        );
        assert!(visible_id(window, "profile-switch-alice"));
    })
    .expect("narrow switch profile flow failed");
    cx.run_until_parked();
}
