use std::cell::Cell;

use super::super::super::services::StateHomeGuard;
use super::super::super::services::error::ServiceError;
use super::super::super::services::search_recents;
use super::*;

fn profile_with_status(slug: &str, pin_status: PinStatus) -> Profile {
    let mut profile = Profile::new(slug);
    profile.pin_status = pin_status;
    profile
}

fn profile_list_fixture() -> ProfileList {
    ProfileList {
        profiles: vec![Profile::new("alice"), Profile::new("")],
        ignored_entries: 2,
    }
}

fn alice_settings() -> UserSettings {
    UserSettings {
        profile: "alice".to_string(),
        player: "alice-player-sentinel".to_string(),
        ..UserSettings::default()
    }
}

fn pin_gate_fixture() -> PinGateState {
    PinGateState {
        slug: "alice".to_string(),
        label: "Alice".to_string(),
        corrupt: false,
        throttle: PinThrottle::new(),
        message: None,
        verifying: false,
    }
}

#[cfg(feature = "vistora-tests")]
fn profiles_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::ProfilesState {
    use gpui_kit::AppContext as _;

    struct FixtureView;
    impl gpui_kit::Render for FixtureView {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            gpui_kit::div()
        }
    }

    let mut created = None;
    let _handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
        |window, cx| {
            let view = cx.new(|_| FixtureView);
            created = Some((
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
                cx.new(|cx| super::InputState::new(window, cx)),
            ));
            gpui_kit::base::Root::new(view, window, cx)
        },
    );
    let (
        profile_new_slug,
        profile_new_name,
        profile_rename_input,
        profile_delete_input,
        pin_gate_input,
        profile_pin_current,
        profile_pin_new,
        profile_pin_confirm,
    ) = created.expect("window builder ran");
    super::ProfilesState {
        current_profile: super::Profile::new("alice"),
        profiles: vec![super::Profile::new("stale")],
        profiles_ignored: 99,
        profile_new_avatar: super::Avatar::default(),
        profile_new_slug,
        profile_new_name,
        profile_rename_input,
        profile_delete_input,
        profile_rename_target: None,
        profile_delete_target: None,
        profile_message: None,
        profile_boot_error: None,
        profile_ctx: None,
        state_root: None,
        _state_lock: None,
        pin_gate: None,
        pin_gate_input,
        profile_pin_current,
        profile_pin_new,
        profile_pin_confirm,
        profile_pin_target: None,
        pin_reset_armed: false,
        pin_panel_busy: false,
        storage_operation_in_progress: false,
        visibility: super::visibility_service::VisibilityPolicy::new(
            super::visibility_service::Visibility::Enforce,
        ),
    }
}

mod boot;
mod pin;
mod state;
