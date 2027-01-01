//! Pure sleep-timer choices, deadline state machine, and boundary rules.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub(crate) const SLEEP_TIMER_MINUTE_CHOICES: [u32; 6] = [15, 30, 45, 60, 90, 120];
const SECONDS_PER_MINUTE: u64 = 60;
const COUNTDOWN_WAKE_CAP: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SleepTimerAction {
    #[default]
    Pause,
    Quit,
}

impl SleepTimerAction {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::Quit => "Quit",
        }
    }

    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::Pause => Self::Quit,
            Self::Quit => Self::Pause,
        }
    }

    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Pause => "pause",
            Self::Quit => "quit",
        }
    }

    #[must_use]
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("pause") {
            Some(Self::Pause)
        } else if trimmed.eq_ignore_ascii_case("quit") {
            Some(Self::Quit)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SleepTimerChoice {
    Minutes(u32),
    EndOfVideo,
    EndOfEpisodeSequence,
}

impl SleepTimerChoice {
    #[must_use]
    pub(crate) fn sanitized(self) -> Option<Self> {
        match self {
            Self::Minutes(minutes) if SLEEP_TIMER_MINUTE_CHOICES.contains(&minutes) => Some(self),
            Self::Minutes(_) => None,
            Self::EndOfVideo | Self::EndOfEpisodeSequence => Some(self),
        }
    }

    #[must_use]
    pub(crate) fn duration(self) -> Option<Duration> {
        match self.sanitized() {
            Some(Self::Minutes(minutes)) => {
                Some(Duration::from_secs(u64::from(minutes) * SECONDS_PER_MINUTE))
            }
            _ => None,
        }
    }

    #[must_use]
    pub(crate) fn display_label(self) -> String {
        match self {
            Self::Minutes(minutes) => format!("{minutes} minutes"),
            Self::EndOfVideo => "End of video".to_string(),
            Self::EndOfEpisodeSequence => "End of episode sequence".to_string(),
        }
    }

    #[must_use]
    pub(crate) fn slug(self) -> String {
        match self {
            Self::Minutes(minutes) => minutes.to_string(),
            Self::EndOfVideo => "end-of-video".to_string(),
            Self::EndOfEpisodeSequence => "end-of-episode-sequence".to_string(),
        }
    }

    #[must_use]
    pub(crate) fn aria_label(self) -> String {
        format!("Sleep timer {}", self.display_label())
    }
}

/// One active timer: either a wall-clock deadline or an event-only
/// choice evaluated when playback reaches its boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ActiveSleepTimer {
    pub(crate) choice: SleepTimerChoice,
    pub(crate) action: SleepTimerAction,
    pub(crate) deadline: Option<Instant>,
}

impl ActiveSleepTimer {
    #[must_use]
    pub(crate) fn start(
        choice: SleepTimerChoice,
        action: SleepTimerAction,
        now: Instant,
    ) -> Option<Self> {
        let choice = choice.sanitized()?;
        let deadline = match choice.duration() {
            Some(duration) => Some(now.checked_add(duration)?),
            None => None,
        };
        Some(Self {
            choice,
            action,
            deadline,
        })
    }

    #[must_use]
    pub(crate) const fn is_event_only(&self) -> bool {
        self.deadline.is_none()
    }

    /// Whole seconds left, rounded up while any sub-second part remains.
    #[must_use]
    pub(crate) fn remaining_secs(&self, now: Instant) -> Option<u32> {
        let deadline = self.deadline?;
        let remaining = deadline.saturating_duration_since(now);
        let seconds = remaining.as_secs();
        let rounded = if remaining.subsec_nanos() == 0 {
            seconds
        } else {
            seconds.saturating_add(1)
        };
        Some(u32::try_from(rounded).unwrap_or(u32::MAX))
    }

    #[must_use]
    pub(crate) fn due(&self, now: Instant) -> bool {
        self.deadline.is_some_and(|deadline| now >= deadline)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SleepTimerTick {
    Idle,
    EventOnly,
    Remaining(u32),
    Due,
}

#[must_use]
pub(crate) fn sleep_timer_tick(active: Option<&ActiveSleepTimer>, now: Instant) -> SleepTimerTick {
    let Some(active) = active else {
        return SleepTimerTick::Idle;
    };
    if active.is_event_only() {
        return SleepTimerTick::EventOnly;
    }
    if active.due(now) {
        return SleepTimerTick::Due;
    }
    SleepTimerTick::Remaining(active.remaining_secs(now).unwrap_or(0))
}

/// Delay until the next countdown repaint or the deadline itself.
/// While hidden, only the deadline wake is scheduled. Event choices
/// schedule no timer at all.
#[must_use]
pub(crate) fn sleep_timer_wake_delay(
    active: &ActiveSleepTimer,
    now: Instant,
    countdown_visible: bool,
) -> Option<Duration> {
    let deadline = active.deadline?;
    let remaining = deadline.saturating_duration_since(now);
    Some(if countdown_visible {
        remaining.min(COUNTDOWN_WAKE_CAP)
    } else {
        remaining
    })
}

/// Playback state at a completion boundary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SleepTimerBoundaryState {
    pub(crate) has_next_episode: bool,
    pub(crate) autoplay_enabled: bool,
    pub(crate) up_next_pending: bool,
}

impl SleepTimerBoundaryState {
    #[must_use]
    pub(crate) const fn continues(self) -> bool {
        self.up_next_pending || (self.has_next_episode && self.autoplay_enabled)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SleepTimerBoundaryOutcome {
    Idle,
    Keep,
    Fire { action: SleepTimerAction },
}

#[must_use]
pub(crate) const fn sleep_timer_at_boundary(
    active: Option<&ActiveSleepTimer>,
    boundary: SleepTimerBoundaryState,
) -> SleepTimerBoundaryOutcome {
    let Some(active) = active else {
        return SleepTimerBoundaryOutcome::Idle;
    };
    match active.choice {
        SleepTimerChoice::Minutes(_) => SleepTimerBoundaryOutcome::Keep,
        SleepTimerChoice::EndOfVideo => SleepTimerBoundaryOutcome::Fire {
            action: active.action,
        },
        SleepTimerChoice::EndOfEpisodeSequence => {
            if boundary.continues() {
                SleepTimerBoundaryOutcome::Keep
            } else {
                SleepTimerBoundaryOutcome::Fire {
                    action: active.action,
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SleepTimerEffect {
    Pause { was_playing: bool },
    Quit,
}

/// Pause never toggles playback: an already-paused player stays paused.
#[must_use]
pub(crate) const fn sleep_timer_effect(
    action: SleepTimerAction,
    playing: bool,
) -> SleepTimerEffect {
    match action {
        SleepTimerAction::Pause => SleepTimerEffect::Pause {
            was_playing: playing,
        },
        SleepTimerAction::Quit => SleepTimerEffect::Quit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Duration = Duration::from_secs(1_000);

    fn at(offset: Duration) -> Instant {
        Instant::now() + offset
    }

    #[test]
    fn choices_actions_labels_and_bounds() {
        assert_eq!(SLEEP_TIMER_MINUTE_CHOICES, [15, 30, 45, 60, 90, 120]);
        for minutes in SLEEP_TIMER_MINUTE_CHOICES {
            assert_eq!(
                SleepTimerChoice::Minutes(minutes).sanitized(),
                Some(SleepTimerChoice::Minutes(minutes)),
                "every listed minute choice is accepted"
            );
        }
        assert_eq!(
            SleepTimerChoice::Minutes(15).duration(),
            Some(Duration::from_mins(15))
        );
        assert_eq!(
            SleepTimerChoice::Minutes(120).duration(),
            Some(Duration::from_hours(2))
        );
        for invalid in [0, 7, 10, 20, 121, u32::MAX] {
            assert_eq!(
                SleepTimerChoice::Minutes(invalid).sanitized(),
                None,
                "unsupported minute choice {invalid}"
            );
            assert_eq!(SleepTimerChoice::Minutes(invalid).duration(), None);
        }
        for choice in [
            SleepTimerChoice::EndOfVideo,
            SleepTimerChoice::EndOfEpisodeSequence,
        ] {
            assert_eq!(choice.sanitized(), Some(choice));
            assert_eq!(choice.duration(), None);
        }
        assert_eq!(SleepTimerChoice::Minutes(30).display_label(), "30 minutes");
        assert_eq!(SleepTimerChoice::EndOfVideo.display_label(), "End of video");
        assert_eq!(
            SleepTimerChoice::EndOfEpisodeSequence.display_label(),
            "End of episode sequence"
        );
        assert_eq!(SleepTimerChoice::Minutes(30).slug(), "30");
        assert_eq!(SleepTimerChoice::EndOfVideo.slug(), "end-of-video");
        assert_eq!(
            SleepTimerChoice::EndOfEpisodeSequence.slug(),
            "end-of-episode-sequence"
        );
        assert_eq!(
            SleepTimerChoice::Minutes(60).aria_label(),
            "Sleep timer 60 minutes"
        );
        assert_eq!(SleepTimerAction::Pause.next(), SleepTimerAction::Quit);
        assert_eq!(SleepTimerAction::Quit.next(), SleepTimerAction::Pause);
        assert_eq!(SleepTimerAction::Pause.label(), "Pause");
        assert_eq!(SleepTimerAction::Quit.label(), "Quit");
        assert_eq!(SleepTimerAction::Pause.as_str(), "pause");
        assert_eq!(SleepTimerAction::Quit.as_str(), "quit");
        assert_eq!(
            SleepTimerAction::parse(" PAUSE "),
            Some(SleepTimerAction::Pause)
        );
        assert_eq!(
            SleepTimerAction::parse("quit"),
            Some(SleepTimerAction::Quit)
        );
        assert_eq!(SleepTimerAction::parse("stop"), None);
    }

    #[test]
    fn deadline_ticks_round_up_and_fire_at_due() {
        let now = at(NOW);
        let active =
            ActiveSleepTimer::start(SleepTimerChoice::Minutes(15), SleepTimerAction::Pause, now)
                .expect("valid timer");
        assert!(!active.is_event_only());
        assert_eq!(active.remaining_secs(now), Some(900));
        assert_eq!(
            sleep_timer_tick(Some(&active), now),
            SleepTimerTick::Remaining(900)
        );
        let nearly = now + Duration::from_millis(899_500);
        assert_eq!(
            sleep_timer_tick(Some(&active), nearly),
            SleepTimerTick::Remaining(1),
            "partial seconds round up"
        );
        let exact = now + Duration::from_mins(15);
        assert_eq!(sleep_timer_tick(Some(&active), exact), SleepTimerTick::Due);
        assert_eq!(
            sleep_timer_tick(Some(&active), exact + Duration::from_secs(5)),
            SleepTimerTick::Due
        );
        assert_eq!(
            sleep_timer_tick(None, now),
            SleepTimerTick::Idle,
            "cleared timer is idle"
        );
    }

    #[test]
    fn wake_delay_caps_visible_countdown_ticks_and_hidden_wakes_at_deadline() {
        let now = at(NOW);
        let active =
            ActiveSleepTimer::start(SleepTimerChoice::Minutes(15), SleepTimerAction::Quit, now)
                .expect("valid timer");
        assert_eq!(
            sleep_timer_wake_delay(&active, now, true),
            Some(Duration::from_secs(1)),
            "visible countdown repaints at most once per second"
        );
        assert_eq!(
            sleep_timer_wake_delay(&active, now + Duration::from_millis(899_600), true),
            Some(Duration::from_millis(400))
        );
        assert_eq!(
            sleep_timer_wake_delay(&active, now, false),
            Some(Duration::from_mins(15)),
            "hidden countdown wakes only at the deadline"
        );
        assert_eq!(
            sleep_timer_wake_delay(&active, now + Duration::from_millis(899_600), false),
            Some(Duration::from_millis(400)),
            "hidden countdown still wakes at the remaining deadline"
        );
        for countdown_visible in [true, false] {
            assert_eq!(
                sleep_timer_wake_delay(&active, now + Duration::from_mins(15), countdown_visible),
                Some(Duration::ZERO),
                "at or past the deadline the wake delay is zero"
            );
            assert_eq!(
                sleep_timer_wake_delay(&active, now + Duration::from_mins(16), countdown_visible),
                Some(Duration::ZERO)
            );
        }
        let event =
            ActiveSleepTimer::start(SleepTimerChoice::EndOfVideo, SleepTimerAction::Pause, now)
                .expect("event timer");
        assert!(event.is_event_only());
        assert_eq!(sleep_timer_wake_delay(&event, now, true), None);
        assert_eq!(sleep_timer_wake_delay(&event, now, false), None);
        assert_eq!(
            sleep_timer_tick(Some(&event), now + Duration::from_secs(10_000)),
            SleepTimerTick::EventOnly
        );
    }

    #[test]
    fn rearming_replaces_the_single_timer_and_rejects_invalid_choices() {
        let now = at(NOW);
        assert!(
            ActiveSleepTimer::start(SleepTimerChoice::Minutes(7), SleepTimerAction::Pause, now)
                .is_none(),
            "unsupported minute choices are refused"
        );
        let first =
            ActiveSleepTimer::start(SleepTimerChoice::Minutes(15), SleepTimerAction::Pause, now)
                .expect("first timer");
        let second = ActiveSleepTimer::start(
            SleepTimerChoice::EndOfVideo,
            SleepTimerAction::Quit,
            now + Duration::from_secs(30),
        )
        .expect("replacement timer");
        assert_eq!(second.choice, SleepTimerChoice::EndOfVideo);
        assert_eq!(second.action, SleepTimerAction::Quit);
        assert_ne!(
            sleep_timer_tick(Some(&first), now + Duration::from_secs(30)),
            SleepTimerTick::Idle
        );
        assert_eq!(
            sleep_timer_tick(Some(&second), now + Duration::from_secs(30)),
            SleepTimerTick::EventOnly
        );
    }

    #[test]
    fn pause_and_quit_effects_cover_already_paused_playback() {
        assert_eq!(
            sleep_timer_effect(SleepTimerAction::Pause, true),
            SleepTimerEffect::Pause { was_playing: true }
        );
        assert_eq!(
            sleep_timer_effect(SleepTimerAction::Pause, false),
            SleepTimerEffect::Pause { was_playing: false },
            "pause while already paused does not toggle playback"
        );
        assert_eq!(
            sleep_timer_effect(SleepTimerAction::Quit, true),
            SleepTimerEffect::Quit
        );
        assert_eq!(
            sleep_timer_effect(SleepTimerAction::Quit, false),
            SleepTimerEffect::Quit
        );
    }

    #[test]
    fn boundary_matrix_covers_each_choice_and_action() {
        let now = at(NOW);
        assert_eq!(
            sleep_timer_at_boundary(None, SleepTimerBoundaryState::default()),
            SleepTimerBoundaryOutcome::Idle,
            "no armed timer stays idle at a boundary"
        );

        for action in [SleepTimerAction::Pause, SleepTimerAction::Quit] {
            let end_of_video =
                ActiveSleepTimer::start(SleepTimerChoice::EndOfVideo, action, now).expect("timer");
            for boundary in [
                SleepTimerBoundaryState::default(),
                SleepTimerBoundaryState {
                    has_next_episode: true,
                    autoplay_enabled: true,
                    up_next_pending: false,
                },
                SleepTimerBoundaryState {
                    up_next_pending: true,
                    ..SleepTimerBoundaryState::default()
                },
            ] {
                assert_eq!(
                    sleep_timer_at_boundary(Some(&end_of_video), boundary),
                    SleepTimerBoundaryOutcome::Fire { action },
                    "end-of-video fires regardless of continuation state"
                );
            }

            let end_of_sequence =
                ActiveSleepTimer::start(SleepTimerChoice::EndOfEpisodeSequence, action, now)
                    .expect("timer");
            for continuing in [
                SleepTimerBoundaryState {
                    has_next_episode: true,
                    autoplay_enabled: true,
                    ..SleepTimerBoundaryState::default()
                },
                SleepTimerBoundaryState {
                    up_next_pending: true,
                    ..SleepTimerBoundaryState::default()
                },
            ] {
                assert_eq!(
                    sleep_timer_at_boundary(Some(&end_of_sequence), continuing),
                    SleepTimerBoundaryOutcome::Keep,
                    "episode-sequence timer waits while playback continues: {continuing:?}"
                );
            }
            for stopping in [
                SleepTimerBoundaryState::default(),
                SleepTimerBoundaryState {
                    has_next_episode: true,
                    autoplay_enabled: false,
                    ..SleepTimerBoundaryState::default()
                },
                SleepTimerBoundaryState {
                    autoplay_enabled: true,
                    ..SleepTimerBoundaryState::default()
                },
            ] {
                assert_eq!(
                    sleep_timer_at_boundary(Some(&end_of_sequence), stopping),
                    SleepTimerBoundaryOutcome::Fire { action },
                    "episode-sequence timer acts when the sequence stops: {stopping:?}"
                );
            }

            let minutes =
                ActiveSleepTimer::start(SleepTimerChoice::Minutes(15), action, now).expect("timer");
            assert_eq!(
                sleep_timer_at_boundary(Some(&minutes), SleepTimerBoundaryState::default()),
                SleepTimerBoundaryOutcome::Keep,
                "a clock deadline is independent of completion boundaries"
            );
        }
    }
}
