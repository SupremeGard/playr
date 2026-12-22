use super::*;

#[test]
fn pin_gate_throttled_message_none_when_fresh_and_sets_message_when_throttled() {
    let mut gate = pin_gate_fixture();
    gate.message = Some("keep".to_string());
    let now = Instant::now();
    assert_eq!(
        gate.throttled_message(now),
        None,
        "a fresh gate is not throttled"
    );
    assert_eq!(
        gate.message.as_deref(),
        Some("keep"),
        "an unthrottled check leaves the message untouched"
    );

    gate.throttle.record_failure(now);
    let retry_after = gate.throttle.retry_after(now);
    let expected_secs = retry_after.as_secs() + u64::from(retry_after.subsec_millis() > 0);
    assert_eq!(
        gate.throttled_message(now),
        Some(expected_secs),
        "a throttled gate returns the seconds remaining"
    );
    assert!(
        expected_secs >= 1,
        "the throttled wait is at least one second: {expected_secs}"
    );
    let expected_message = format!("Too many incorrect attempts. Try again in {expected_secs}s.");
    assert_eq!(
        gate.message.as_deref(),
        Some(expected_message.as_str()),
        "a throttled gate states the generic wait"
    );
}

#[test]
fn pin_gate_begin_submit_busy_throttled_then_ready() {
    let now = Instant::now();
    let mut gate = pin_gate_fixture();
    gate.corrupt = true;
    assert_eq!(gate.begin_submit(now), PinSubmitGate::Busy);
    let mut gate = pin_gate_fixture();
    gate.verifying = true;
    assert_eq!(gate.begin_submit(now), PinSubmitGate::Busy);

    let mut gate = pin_gate_fixture();
    gate.throttle.record_failure(now);
    assert_eq!(gate.begin_submit(now), PinSubmitGate::Throttled);
    assert!(!gate.verifying, "a throttled submit never verifies");
    assert!(gate.message.is_some(), "the wait is stated");

    let mut gate = pin_gate_fixture();
    gate.message = Some("stale".to_string());
    assert_eq!(
        gate.begin_submit(now),
        PinSubmitGate::Ready("alice".to_string()),
        "a ready submit hands back the gated slug"
    );
    assert!(gate.verifying, "a ready submit marks verifying");
    assert_eq!(gate.message, None, "a ready submit clears stale messages");
    assert_eq!(
        gate.begin_submit(now),
        PinSubmitGate::Busy,
        "a second submit while verifying is busy"
    );
}

#[test]
fn pin_gate_begin_verifying_sets_flag_and_clears_message() {
    let mut gate = pin_gate_fixture();
    gate.message = Some("stale".to_string());

    gate.begin_verifying();

    assert!(
        gate.verifying,
        "begin_verifying marks verification in flight"
    );
    assert!(
        gate.message.is_none(),
        "begin_verifying clears the stale message"
    );
}

#[test]
fn pin_gate_apply_failure_incorrect_records_throttle_and_generic_message() {
    let mut gate = pin_gate_fixture();
    gate.verifying = true;

    gate.apply_failure_outcome(&Ok(super::PinVerify::Incorrect));

    assert!(!gate.verifying, "an incorrect PIN ends verification");
    assert_eq!(
        gate.throttle.failures(),
        1,
        "an incorrect PIN escalates the throttle once"
    );
    assert_eq!(
        gate.message.as_deref(),
        Some(super::profile_service::PIN_INCORRECT_MESSAGE),
        "an incorrect PIN shows the generic message"
    );
}

#[test]
fn pin_gate_apply_failure_corrupt_marks_corrupt_without_throttle() {
    let mut gate = pin_gate_fixture();
    gate.verifying = true;

    gate.apply_failure_outcome(&Ok(super::PinVerify::Corrupt));

    assert!(!gate.verifying, "a corrupt credential ends verification");
    assert!(gate.corrupt, "a corrupt credential locks the gate");
    assert_eq!(
        gate.message.as_deref(),
        Some("This profile's PIN data is damaged and it stays locked."),
        "a corrupt credential states the damaged message"
    );
    assert_eq!(
        gate.throttle.failures(),
        0,
        "a corrupt credential does not escalate the throttle"
    );
}

#[test]
fn pin_gate_apply_failure_err_stays_generic_without_throttle() {
    let mut gate = pin_gate_fixture();
    gate.verifying = true;

    gate.apply_failure_outcome(&Err(crate::services::error::ServiceError::External(
        "boom".to_string(),
    )));

    assert!(!gate.verifying, "an error ends verification");
    assert_eq!(
        gate.message.as_deref(),
        Some(super::profile_service::PIN_INCORRECT_MESSAGE),
        "an error stays behind the generic message"
    );
    assert_eq!(
        gate.throttle.failures(),
        0,
        "an error does not escalate the throttle"
    );
}
