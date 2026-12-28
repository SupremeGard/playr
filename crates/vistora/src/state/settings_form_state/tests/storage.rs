#[cfg(feature = "vistora-tests")]
use super::*;

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_storage_begin_confirm_sets_confirm_and_clears_message(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = settings_form_state_fixture(cx);
    state.storage_message = Some("stale".to_string());

    state.begin_confirm(StorageConfirm::ClearArtwork);

    assert_eq!(
        state.storage_confirm,
        Some(StorageConfirm::ClearArtwork),
        "begin_confirm records the pending confirmation"
    );
    assert!(
        state.storage_message.is_none(),
        "begin_confirm clears the stale message"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_storage_cancel_confirm_clears_confirm_and_keeps_message(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = settings_form_state_fixture(cx);
    state.storage_confirm = Some(StorageConfirm::ClearArtwork);
    state.storage_message = Some("keep".to_string());

    state.cancel_confirm();

    assert!(
        state.storage_confirm.is_none(),
        "cancel_confirm clears the pending confirmation"
    );
    assert_eq!(
        state.storage_message.as_deref(),
        Some("keep"),
        "cancel_confirm leaves the message untouched"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_storage_begin_storage_op_clears_confirm_and_sets_working_message(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = settings_form_state_fixture(cx);
    state.storage_confirm = Some(StorageConfirm::ClearArtwork);
    state.storage_message = Some("stale".to_string());

    state.begin_storage_op();

    assert!(
        state.storage_confirm.is_none(),
        "begin_storage_op clears the pending confirmation"
    );
    assert_eq!(
        state.storage_message.as_deref(),
        Some("Working…"),
        "begin_storage_op posts the working message"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_storage_apply_storage_result_ok_sets_message_and_true(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = settings_form_state_fixture(cx);

    let succeeded = state.apply_storage_result(&Ok("done".to_string()));

    assert!(succeeded, "an Ok result reports success");
    assert_eq!(
        state.storage_message.as_deref(),
        Some("done"),
        "an Ok result posts its message"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_storage_apply_storage_result_err_sets_failure_message_and_false(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = settings_form_state_fixture(cx);

    let succeeded = state.apply_storage_result(&Err(
        crate::services::error::ServiceError::External("boom".to_string()),
    ));

    assert!(!succeeded, "an Err result reports failure");
    assert_eq!(
        state.storage_message.as_deref(),
        Some("Storage operation failed: boom"),
        "an Err result posts the failure line"
    );
}
