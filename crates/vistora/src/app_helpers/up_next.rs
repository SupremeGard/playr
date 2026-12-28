use std::time::{Duration, Instant};

use super::super::player_shell::serve_generation_is_current;
use super::super::services::MediaRef;
use super::super::services::settings_service;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpNextDecision {
    None,
    PlayNow,
    Countdown,
}

#[must_use]
pub(crate) const fn up_next_arm_action(
    would_autoplay: bool,
    countdown_secs: u32,
) -> UpNextDecision {
    if !would_autoplay {
        return UpNextDecision::None;
    }
    if settings_service::sanitize_autoplay_countdown_secs(countdown_secs) == 0 {
        UpNextDecision::PlayNow
    } else {
        UpNextDecision::Countdown
    }
}

#[derive(Clone, Debug)]
pub(crate) struct UpNextPending {
    pub(crate) media: MediaRef,
    pub(crate) generation: u64,
    deadline: Instant,
}

impl UpNextPending {
    pub(crate) fn new(media: MediaRef, generation: u64, now: Instant, countdown_secs: u32) -> Self {
        Self {
            media,
            generation,
            deadline: now + Duration::from_secs(u64::from(countdown_secs)),
        }
    }

    pub(crate) fn remaining_secs(&self, now: Instant) -> u32 {
        let Some(remaining) = self.deadline.checked_duration_since(now) else {
            return 0;
        };
        let secs = u32::try_from(remaining.as_secs()).unwrap_or(u32::MAX);
        if remaining.subsec_nanos() > 0 {
            secs.saturating_add(1)
        } else {
            secs
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpNextTick {
    None,
    Cancel,
    Fire,
    Remaining(u32),
}

#[must_use]
pub(crate) fn up_next_tick(
    pending: Option<&UpNextPending>,
    current_generation: u64,
    completed: bool,
    now: Instant,
) -> UpNextTick {
    let Some(pending) = pending else {
        return UpNextTick::None;
    };
    if !serve_generation_is_current(pending.generation, current_generation) || !completed {
        return UpNextTick::Cancel;
    }
    if now >= pending.deadline {
        return UpNextTick::Fire;
    }
    UpNextTick::Remaining(pending.remaining_secs(now))
}

#[must_use]
pub(crate) const fn up_next_should_play_now(
    pending: &UpNextPending,
    current_generation: u64,
) -> bool {
    serve_generation_is_current(pending.generation, current_generation)
}
