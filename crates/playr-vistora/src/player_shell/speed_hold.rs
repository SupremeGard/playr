use std::time::Duration;

pub(crate) const HOLD_DELAY: Duration = Duration::from_millis(350);
pub(crate) const HOLD_SPEED: f32 = 2.0;
pub(crate) const SPEED_HOLD_EPSILON: f32 = 0.01;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HoldInput {
    Key(String),
    Pointer,
}

impl HoldInput {
    fn is_key(&self, key: &str) -> bool {
        matches!(self, Self::Key(held) if held == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HoldRelease {
    Nothing,
    Tap,
    Restore(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HoldClick {
    Toggle,
    Restore(f32),
    Swallow,
}

#[derive(Debug, Default)]
enum HoldState {
    #[default]
    Idle,
    Pressed {
        input: HoldInput,
        generation: u64,
    },
    Holding {
        input: HoldInput,
        previous: f32,
    },
    Spent {
        input: HoldInput,
    },
}

#[derive(Debug, Default)]
pub(crate) struct SpeedHold {
    state: HoldState,
    next_generation: u64,
}

impl SpeedHold {
    pub(crate) fn press(&mut self, input: HoldInput) -> Option<u64> {
        if !matches!(self.state, HoldState::Idle) {
            return None;
        }
        self.next_generation = self.next_generation.wrapping_add(1);
        let generation = self.next_generation;
        self.state = HoldState::Pressed { input, generation };
        Some(generation)
    }

    pub(crate) fn swallow_key(&mut self, key: &str) -> bool {
        if !matches!(self.state, HoldState::Idle) {
            return false;
        }
        self.state = HoldState::Spent {
            input: HoldInput::Key(key.to_string()),
        };
        true
    }

    pub(crate) fn engage(&mut self, generation: u64, previous_speed: f32) -> bool {
        let HoldState::Pressed {
            input,
            generation: pending,
        } = &self.state
        else {
            return false;
        };
        if *pending != generation {
            return false;
        }
        let input = input.clone();
        self.state = HoldState::Holding {
            input,
            previous: previous_speed,
        };
        true
    }

    pub(crate) fn cancel_pending(&mut self, generation: u64) {
        if matches!(
            &self.state,
            HoldState::Pressed {
                generation: pending,
                ..
            } if *pending == generation
        ) {
            self.state = HoldState::Idle;
        }
    }

    pub(crate) fn release_key(&mut self, key: &str) -> HoldRelease {
        let action = match &self.state {
            HoldState::Pressed { input, .. } if input.is_key(key) => Some(HoldRelease::Tap),
            HoldState::Holding { input, previous } if input.is_key(key) => {
                Some(HoldRelease::Restore(*previous))
            }
            HoldState::Spent { input } if input.is_key(key) => Some(HoldRelease::Nothing),
            HoldState::Idle
            | HoldState::Pressed { .. }
            | HoldState::Holding { .. }
            | HoldState::Spent { .. } => None,
        };
        let Some(release) = action else {
            return HoldRelease::Nothing;
        };
        self.state = HoldState::Idle;
        release
    }

    pub(crate) fn release_click(&mut self) -> HoldClick {
        let action = match &self.state {
            HoldState::Pressed {
                input: HoldInput::Pointer,
                ..
            } => Some(HoldClick::Toggle),
            HoldState::Holding {
                input: HoldInput::Pointer,
                previous,
            } => Some(HoldClick::Restore(*previous)),
            HoldState::Spent {
                input: HoldInput::Pointer,
            } => Some(HoldClick::Swallow),
            HoldState::Idle
            | HoldState::Pressed { .. }
            | HoldState::Holding { .. }
            | HoldState::Spent { .. } => None,
        };
        let Some(click) = action else {
            return HoldClick::Toggle;
        };
        self.state = HoldState::Idle;
        click
    }

    pub(crate) fn interrupt(&mut self) -> HoldRelease {
        let previous = match &self.state {
            HoldState::Holding { previous, .. } => Some(*previous),
            HoldState::Idle | HoldState::Pressed { .. } | HoldState::Spent { .. } => None,
        };
        self.state = HoldState::Idle;
        previous.map_or(HoldRelease::Nothing, HoldRelease::Restore)
    }

    pub(crate) fn clear(&mut self) {
        self.state = HoldState::Idle;
    }

    pub(crate) fn forget(&mut self) {
        match std::mem::replace(&mut self.state, HoldState::Idle) {
            HoldState::Pressed { input, .. } | HoldState::Holding { input, .. } => {
                self.state = HoldState::Spent { input };
            }
            other @ (HoldState::Idle | HoldState::Spent { .. }) => self.state = other,
        }
    }

    pub(crate) const fn holding(&self) -> bool {
        matches!(self.state, HoldState::Holding { .. })
    }

    pub(crate) const fn is_active(&self) -> bool {
        !matches!(self.state, HoldState::Idle)
    }

    pub(crate) fn holds_key(&self, key: &str) -> bool {
        match &self.state {
            HoldState::Pressed { input, .. }
            | HoldState::Holding { input, .. }
            | HoldState::Spent { input } => input.is_key(key),
            HoldState::Idle => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> HoldInput {
        HoldInput::Key(name.to_string())
    }

    #[test]
    fn hold_constants_pin_gesture_timing_and_speed() {
        assert_eq!(HOLD_DELAY, Duration::from_millis(350));
        assert_eq!(HOLD_SPEED, 2.0);
        assert_eq!(SPEED_HOLD_EPSILON, 0.01);
    }

    #[test]
    fn key_tap_clears_and_reports_tap_before_timer() {
        let mut hold = SpeedHold::default();
        let generation = hold.press(key("k")).expect("idle press starts");
        assert!(hold.holds_key("k"));
        assert!(hold.is_active());
        assert!(!hold.holding());

        assert_eq!(hold.release_key("k"), HoldRelease::Tap);
        assert!(!hold.is_active());
        assert!(!hold.holds_key("k"));
        assert_eq!(hold.release_key("k"), HoldRelease::Nothing);
        assert!(
            !hold.engage(generation, 1.25),
            "a stale timer after the tap must not engage"
        );
        assert!(!hold.holding());
    }

    #[test]
    fn engaged_key_hold_restores_exact_previous_speed() {
        let mut hold = SpeedHold::default();
        let generation = hold.press(key("space")).expect("idle press starts");
        assert!(hold.engage(generation, 1.25));
        assert!(hold.holding());
        assert!(hold.is_active());
        assert!(!hold.engage(generation, 1.0), "second timer is ignored");

        assert_eq!(hold.release_key("space"), HoldRelease::Restore(1.25));
        assert!(!hold.holding());
        assert!(!hold.is_active());
        assert_eq!(hold.release_key("space"), HoldRelease::Nothing);
    }

    #[test]
    fn stale_timer_cannot_engage_or_cancel_a_newer_press() {
        let mut hold = SpeedHold::default();
        let first = hold.press(key("k")).expect("first press");
        assert_eq!(hold.release_key("k"), HoldRelease::Tap);
        let second = hold.press(key("k")).expect("second press");
        assert_ne!(first, second);

        assert!(!hold.engage(first, 1.0), "stale timer is ignored");
        assert!(hold.is_active(), "new press remains pending");
        hold.cancel_pending(first);
        assert!(hold.is_active(), "old cancellation leaves newer press");
        assert!(hold.engage(second, 1.5));
        assert_eq!(hold.release_key("k"), HoldRelease::Restore(1.5));
    }

    #[test]
    fn cancel_pending_only_clears_matching_generation() {
        let mut hold = SpeedHold::default();
        let first = hold.press(key("k")).expect("first press");
        hold.cancel_pending(first);
        assert!(!hold.is_active());
        assert!(!hold.engage(first, 1.0));
    }

    #[test]
    fn interrupt_restores_only_an_engaged_hold_and_clears_other_states() {
        let mut hold = SpeedHold::default();
        assert_eq!(hold.interrupt(), HoldRelease::Nothing);

        let pressed = hold.press(HoldInput::Pointer).expect("pointer press");
        assert_eq!(hold.interrupt(), HoldRelease::Nothing);
        assert!(!hold.is_active());
        assert!(
            !hold.engage(pressed, 1.0),
            "interrupted press never engages"
        );

        let engaged = hold.press(key("k")).expect("key press");
        assert!(hold.engage(engaged, 1.25));
        assert_eq!(hold.interrupt(), HoldRelease::Restore(1.25));
        assert!(!hold.holding());
        assert!(!hold.is_active());

        assert!(hold.swallow_key("space"));
        assert!(hold.is_active());
        assert_eq!(hold.interrupt(), HoldRelease::Nothing);
        assert!(!hold.is_active());
    }

    #[test]
    fn pointer_click_toggles_before_timer_and_restores_after_engagement() {
        let mut hold = SpeedHold::default();
        assert_eq!(hold.release_click(), HoldClick::Toggle);

        let quick = hold.press(HoldInput::Pointer).expect("pointer press");
        assert_eq!(hold.release_click(), HoldClick::Toggle);
        assert!(!hold.is_active());
        assert!(!hold.engage(quick, 1.0));

        let engaged = hold.press(HoldInput::Pointer).expect("pointer press");
        assert!(hold.engage(engaged, 1.5));
        assert_eq!(hold.release_click(), HoldClick::Restore(1.5));
        assert!(!hold.holding());
        assert!(!hold.is_active());
    }

    #[test]
    fn choosing_speed_during_key_hold_keeps_new_speed_on_release() {
        let mut hold = SpeedHold::default();
        let generation = hold.press(key("k")).expect("key press");
        assert!(hold.engage(generation, 1.25));
        hold.forget();
        assert!(!hold.holding());
        assert!(hold.is_active());
        assert_eq!(hold.release_key("k"), HoldRelease::Nothing);
        assert!(!hold.is_active());

        let pressed = hold.press(key("k")).expect("pressed key");
        hold.forget();
        assert!(!hold.engage(pressed, 1.25));
        assert_eq!(hold.release_key("k"), HoldRelease::Nothing);
        assert!(!hold.is_active());

        hold.forget();
        assert!(!hold.is_active(), "idle forget is unchanged");
    }

    #[test]
    fn choosing_speed_during_pointer_hold_swallows_click_and_keeps_new_speed() {
        let mut hold = SpeedHold::default();
        let generation = hold.press(HoldInput::Pointer).expect("pointer press");
        assert!(hold.engage(generation, 1.25));
        hold.forget();
        assert!(!hold.holding());
        assert!(hold.is_active());
        assert_eq!(hold.release_click(), HoldClick::Swallow);
        assert!(!hold.is_active());
    }

    #[test]
    fn key_and_pointer_states_are_isolated() {
        let mut hold = SpeedHold::default();
        let generation = hold.press(key("k")).expect("key press");
        assert_eq!(hold.release_click(), HoldClick::Toggle);
        assert!(hold.holds_key("k"), "pointer click leaves key press alone");
        assert_eq!(hold.release_key("space"), HoldRelease::Nothing);
        assert!(hold.holds_key("k"), "other key leaves key press alone");
        assert!(hold.engage(generation, 1.25));
        assert_eq!(hold.release_click(), HoldClick::Toggle);
        assert!(hold.holding(), "pointer click leaves key hold alone");
        assert_eq!(hold.release_key("k"), HoldRelease::Restore(1.25));

        let pointer = hold.press(HoldInput::Pointer).expect("pointer press");
        assert!(hold.engage(pointer, 1.5));
        assert_eq!(hold.release_key("k"), HoldRelease::Nothing);
        assert!(hold.holding(), "key release leaves pointer hold alone");
        assert_eq!(hold.release_click(), HoldClick::Restore(1.5));
    }

    #[test]
    fn swallow_key_marks_spent_only_from_idle() {
        let mut hold = SpeedHold::default();
        assert!(hold.swallow_key("space"));
        assert!(hold.holds_key("space"));
        assert!(hold.is_active());
        assert!(!hold.swallow_key("k"), "already spent while idle");
        assert_eq!(hold.press(key("k")), None);
        assert_eq!(hold.release_key("k"), HoldRelease::Nothing);
        assert!(hold.holds_key("space"));
        assert_eq!(hold.release_key("space"), HoldRelease::Nothing);
        assert!(!hold.is_active());
        assert!(hold.press(key("k")).is_some(), "idle again after keyup");
    }

    #[test]
    fn clear_resets_without_changing_generations() {
        let mut hold = SpeedHold::default();
        let first = hold.press(key("k")).expect("first press");
        hold.clear();
        assert!(!hold.is_active());
        let second = hold.press(HoldInput::Pointer).expect("second press");
        assert_ne!(first, second, "clear keeps generations monotonic");
        hold.clear();
        assert!(!hold.is_active());
        assert!(!hold.engage(second, 1.0));
    }
}
