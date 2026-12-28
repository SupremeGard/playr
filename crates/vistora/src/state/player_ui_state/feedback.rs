use std::time::Duration;

pub(crate) const PLAYER_FEEDBACK_DURATION: Duration = Duration::from_secs(2);
pub(crate) const PLAYER_FEEDBACK_ANIMATION: Duration = Duration::from_millis(120);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlayerFeedback {
    pub(crate) text: String,
}

impl PlayerFeedback {
    #[must_use]
    pub(crate) fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}

#[must_use]
pub(crate) const fn feedback_duration() -> Duration {
    PLAYER_FEEDBACK_DURATION
}

#[must_use]
pub(crate) const fn feedback_animation(reduce_motion: bool) -> Option<Duration> {
    if reduce_motion {
        None
    } else {
        Some(PLAYER_FEEDBACK_ANIMATION)
    }
}

#[must_use]
pub(crate) const fn feedback_should_clear(generation: u64, current_generation: u64) -> bool {
    generation == current_generation
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feedback_times_out_clears_only_matching_generation_and_skips_motion() {
        assert_eq!(feedback_duration(), Duration::from_secs(2));
        assert_eq!(feedback_animation(false), Some(Duration::from_millis(120)));
        assert_eq!(feedback_animation(true), None);
        assert!(feedback_should_clear(3, 3));
        assert!(
            !feedback_should_clear(2, 3),
            "a stale timer must not clear newer feedback"
        );
    }
}
