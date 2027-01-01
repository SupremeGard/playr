#[cfg(feature = "vistora-tests")]
use super::*;

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_guards_and_pin_panel_op(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    assert!(!state.pin_locked(), "no gate: not locked");
    assert!(!state.boot_blocked(), "no boot error: not blocked");
    assert!(!state.writes_blocked(), "ready state writes freely");

    state.pin_gate = Some(pin_gate_fixture());
    assert!(state.pin_locked(), "a gate up means locked");
    assert!(state.writes_blocked(), "locked blocks writes");

    state.pin_gate = None;
    state.profile_boot_error = Some("blocked".to_string());
    assert!(!state.pin_locked(), "boot error alone is not a lock");
    assert!(state.boot_blocked(), "boot error means blocked");
    assert!(state.writes_blocked(), "boot-blocked blocks writes");

    let mut protected = super::Profile::new("alice");
    protected.pin_status = super::PinStatus::Protected;
    state.profiles = vec![protected, super::Profile::new("bob")];
    assert_eq!(
        state.pin_panel_op("alice"),
        super::PinPanelOp::Change,
        "a protected profile needs a change (current PIN)"
    );
    assert_eq!(
        state.pin_panel_op("bob"),
        super::PinPanelOp::Set,
        "an unprotected profile sets"
    );
    assert_eq!(
        state.pin_panel_op("ghost"),
        super::PinPanelOp::Set,
        "an unknown slug sets (the service re-guards)"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_apply_profile_list_replaces_profiles_and_ignored(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);

    state.apply_profile_list(super::profile_service::ProfileList {
        profiles: vec![super::Profile::new("alice"), super::Profile::new("")],
        ignored_entries: 2,
    });

    let slugs: Vec<&str> = state
        .profiles
        .iter()
        .map(|profile| profile.slug.as_str())
        .collect();
    assert_eq!(
        slugs,
        vec!["alice", ""],
        "apply_profile_list replaces the listed profiles"
    );
    assert_eq!(
        state.profiles_ignored, 2,
        "apply_profile_list replaces the ignored-entry count"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_storage_operation_blocks_writes_without_blocking_profile_mutations(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = profiles_state_fixture(cx);
    assert!(!state.storage_operation_in_progress);
    assert!(state.begin_storage_operation());
    assert!(state.storage_operation_in_progress);
    assert!(state.pin_panel_busy);
    assert!(state.writes_blocked());
    assert!(
        !state.begin_profile_mutation(),
        "profile mutations cannot race an in-flight storage operation"
    );
    state.finish_storage_operation();
    assert!(!state.storage_operation_in_progress);
    assert!(!state.pin_panel_busy);
    assert!(!state.writes_blocked());

    assert!(state.begin_profile_mutation());
    assert!(
        !state.storage_operation_in_progress,
        "profile mutation must not raise the storage write barrier"
    );
    assert!(
        !state.writes_blocked(),
        "profile-switch outgoing persistence stays allowed"
    );
    state.finish_profile_mutation();
    assert!(!state.pin_panel_busy);
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_begin_and_cancel_rename_transitions(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    state.profile_message = Some("stale".to_string());

    state.begin_rename("alice".to_string());

    assert_eq!(
        state.profile_rename_target.as_deref(),
        Some("alice"),
        "begin_rename sets the rename target"
    );
    assert_eq!(
        state.profile_message, None,
        "begin_rename clears the message"
    );

    state.profile_message = Some("keep".to_string());
    state.cancel_rename();

    assert_eq!(
        state.profile_rename_target, None,
        "cancel_rename clears the target"
    );
    assert_eq!(
        state.profile_message.as_deref(),
        Some("keep"),
        "cancel_rename preserves the message"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_begin_and_cancel_delete_transitions(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    state.profile_message = Some("stale".to_string());

    state.begin_delete("alice".to_string());

    assert_eq!(
        state.profile_delete_target.as_deref(),
        Some("alice"),
        "begin_delete sets the delete target"
    );
    assert_eq!(
        state.profile_message, None,
        "begin_delete clears the message"
    );

    state.profile_message = Some("keep".to_string());
    state.cancel_delete();

    assert_eq!(
        state.profile_delete_target, None,
        "cancel_delete clears the target"
    );
    assert_eq!(
        state.profile_message.as_deref(),
        Some("keep"),
        "cancel_delete preserves the message"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_begin_and_cancel_pin_transitions(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    state.profile_message = Some("stale".to_string());

    state.begin_pin("alice".to_string());

    assert_eq!(
        state.profile_pin_target.as_deref(),
        Some("alice"),
        "begin_pin sets the PIN target"
    );
    assert_eq!(state.profile_message, None, "begin_pin clears the message");

    state.profile_message = Some("keep".to_string());
    state.cancel_pin_target();

    assert_eq!(
        state.profile_pin_target, None,
        "cancel_pin_target clears the target"
    );
    assert_eq!(
        state.profile_message.as_deref(),
        Some("keep"),
        "cancel_pin_target preserves the message"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_pin_panel_busy_guard_blocks_double_submits(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    assert!(
        !state.pin_panel_busy,
        "new PIN panel has no in-flight operation"
    );
    assert!(
        state.begin_pin_panel_op(),
        "first PIN panel submit is accepted"
    );
    assert!(state.pin_panel_busy, "submit marks the panel busy");
    assert!(
        !state.begin_pin_panel_op(),
        "a second submit is refused while the first is in flight"
    );
    state.finish_pin_panel_op();
    assert!(!state.pin_panel_busy, "completion releases the busy guard");
    assert!(
        state.begin_pin_panel_op(),
        "the panel accepts a new submit after completion"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_pin_reset_confirmation_clears_on_target_switch_cancel_success_and_list_refresh(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = profiles_state_fixture(cx);
    state.profile_pin_target = Some("bob".to_string());
    state.pin_reset_armed = true;
    state.begin_pin("alice".to_string());
    assert!(
        !state.pin_reset_armed,
        "switching PIN target clears the armed reset confirmation"
    );

    state.pin_reset_armed = true;
    state.cancel_pin_target();
    assert!(
        !state.pin_reset_armed,
        "cancelling the PIN panel clears the armed reset confirmation"
    );

    state.profile_pin_target = Some("bob".to_string());
    state.pin_reset_armed = true;
    state.apply_pin_success(&super::Profile::new("bob"), "PIN updated for");
    assert!(
        !state.pin_reset_armed,
        "successful reset clears the armed confirmation"
    );

    state.pin_reset_armed = true;
    state.apply_profile_list(super::profile_service::ProfileList::default());
    assert!(
        !state.pin_reset_armed,
        "profile list refresh clears the armed confirmation"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_cycle_new_avatar_advances(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    let before = state.profile_new_avatar;

    state.cycle_new_avatar();

    assert_ne!(
        state.profile_new_avatar, before,
        "cycle_new_avatar advances the avatar"
    );
    assert_eq!(
        state.profile_new_avatar,
        before.next(),
        "cycle_new_avatar moves to the next avatar"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_complete_rename_clears_target_and_reports(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    state.profile_rename_target = Some("alice".to_string());

    state.complete_rename("alice");

    assert_eq!(
        state.profile_rename_target, None,
        "complete_rename clears the target"
    );
    assert_eq!(
        state.profile_message.as_deref(),
        Some("Renamed alice"),
        "complete_rename reports the rename"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_complete_and_refuse_delete_transitions(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    state.profile_delete_target = Some("alice".to_string());

    state.refuse_delete_mismatch("alice");

    assert_eq!(
        state.profile_message.as_deref(),
        Some("Type alice exactly to delete it"),
        "refuse_delete_mismatch reports the exact typed slug required"
    );
    assert_eq!(
        state.profile_delete_target.as_deref(),
        Some("alice"),
        "refuse_delete_mismatch leaves the delete target pending"
    );

    state.complete_delete("alice");

    assert_eq!(
        state.profile_delete_target, None,
        "complete_delete clears the target"
    );
    assert_eq!(
        state.profile_message.as_deref(),
        Some("Deleted profile alice"),
        "complete_delete reports the deletion"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_apply_pin_success_matching_slug_replaces_current(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    state.profile_pin_target = Some("alice".to_string());
    let mut updated = super::Profile::new("alice");
    updated.display_name = "Alice A.".to_string();
    updated.avatar = super::profile_service::Avatar::Ember;

    state.apply_pin_success(&updated, "PIN updated for");

    assert_eq!(
        state.current_profile, updated,
        "apply_pin_success replaces the current profile on a matching slug"
    );
    assert_eq!(
        state.profile_pin_target, None,
        "apply_pin_success clears the PIN target"
    );
    assert_eq!(
        state.profile_message.as_deref(),
        Some("PIN updated for Alice A."),
        "apply_pin_success reports success with the profile label"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_apply_pin_success_non_matching_slug_keeps_current(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    let before = state.current_profile.clone();
    state.profile_pin_target = Some("bob".to_string());
    let mut other = super::Profile::new("bob");
    other.display_name = "Bob".to_string();

    state.apply_pin_success(&other, "PIN updated for");

    assert_eq!(
        state.current_profile, before,
        "apply_pin_success keeps the current profile on a non-matching slug"
    );
    assert_eq!(
        state.profile_pin_target, None,
        "apply_pin_success clears the PIN target"
    );
    assert_eq!(
        state.profile_message.as_deref(),
        Some("PIN updated for Bob"),
        "apply_pin_success reports success with the profile label"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_take_pin_gate_takes_once_then_none(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    assert!(
        state.take_pin_gate().is_none(),
        "take_pin_gate on an absent gate returns None"
    );

    state.pin_gate = Some(pin_gate_fixture());
    let gate = state
        .take_pin_gate()
        .expect("take_pin_gate hands back the pending gate");
    assert_eq!(gate.slug, "alice", "the taken gate is the pending gate");
    assert!(
        state.pin_gate.is_none(),
        "take_pin_gate clears the pending gate"
    );
    assert!(
        state.take_pin_gate().is_none(),
        "a second take_pin_gate returns None"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profiles_fail_boot_sets_and_returns_message(cx: &mut gpui_kit::TestAppContext) {
    let mut state = profiles_state_fixture(cx);
    state.profile_boot_error = Some("stale".to_string());

    let returned = state.fail_boot("boom".to_string());

    assert_eq!(
        returned, "boom",
        "fail_boot returns the message it recorded"
    );
    assert_eq!(
        state.profile_boot_error.as_deref(),
        Some("boom"),
        "fail_boot records the message as the boot error"
    );
}
