use super::{Instant, PinGateState, PinSubmitGate, PinVerify, Result, profile_service};

impl PinGateState {
    pub(crate) fn throttled_message(&mut self, now: std::time::Instant) -> Option<u64> {
        let retry_after = self.throttle.retry_after(now);
        if retry_after.is_zero() {
            return None;
        }
        let secs = retry_after.as_secs() + u64::from(retry_after.subsec_millis() > 0);
        self.message = Some(format!(
            "Too many incorrect attempts. Try again in {secs}s."
        ));
        Some(secs)
    }

    pub(crate) fn begin_submit(&mut self, now: Instant) -> PinSubmitGate {
        if self.corrupt || self.verifying {
            return PinSubmitGate::Busy;
        }
        if self.throttled_message(now).is_some() {
            return PinSubmitGate::Throttled;
        }
        self.begin_verifying();
        PinSubmitGate::Ready(self.slug.clone())
    }

    pub(crate) fn begin_verifying(&mut self) {
        self.verifying = true;
        self.message = None;
    }

    pub(crate) fn apply_failure_outcome(&mut self, result: &Result<PinVerify>) {
        match result {
            Ok(PinVerify::Incorrect) => {
                self.verifying = false;
                self.throttle.record_failure(Instant::now());
                self.message = Some(profile_service::PIN_INCORRECT_MESSAGE.to_string());
            }
            Ok(PinVerify::Corrupt) => {
                self.verifying = false;
                self.corrupt = true;
                self.message =
                    Some("This profile's PIN data is damaged and it stays locked.".to_string());
            }
            Err(_) => {
                self.verifying = false;
                self.message = Some(profile_service::PIN_INCORRECT_MESSAGE.to_string());
            }
            Ok(PinVerify::Correct | PinVerify::Unprotected) => {}
        }
    }
}
