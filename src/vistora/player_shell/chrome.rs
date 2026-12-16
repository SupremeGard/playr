//! Transport-chrome show/hide animation for the player shell (issue #99).
//!
//! Split move-only from `player_shell_state.rs`; `PlayerShellState::sync_chrome`
//! drives the phase declared here.

use std::time::{Duration, Instant};

use super::PlayerShellState;

/// Duration of the transport-chrome show/hide animation.
pub(crate) const CHROME_ANIM: Duration = Duration::from_millis(220);

/// Transport-chrome animation phase. `Animating` carries the eased
/// endpoints so reversing mid-flight starts from the current
/// progress instead of snapping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ChromePhase {
    /// Fully shown (progress 1).
    Visible,
    /// Fully hidden (progress 0).
    Hidden,
    /// Animating between `from` and `to` (0.0/1.0) since `started`.
    Animating {
        /// Progress at animation start.
        from: f32,
        /// Target progress (0.0 or 1.0).
        to: f32,
        /// When the animation started.
        started: Instant,
    },
}

/// Eased chrome progress `elapsed` after an animation from `from`
/// to `to` started at `started` (easeOutQuad, clamped).
#[allow(
    clippy::cast_precision_loss,
    reason = "millisecond counts are small; precision loss is irrelevant for animation progress"
)]
pub(crate) fn chrome_anim_progress(from: f32, to: f32, started: Instant, now: Instant) -> f32 {
    let t = (now.duration_since(started).as_secs_f32() / CHROME_ANIM.as_secs_f32()).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t) * (1.0 - t);
    from + (to - from) * eased
}

impl PlayerShellState {
    /// Advance the chrome animation toward `desired` visibility and
    /// return the current progress (1 = fully shown, 0 = hidden).
    /// Reversals start from the in-flight progress, never snap.
    ///
    /// Moved verbatim from `VistoraView::sync_chrome` (#84 slice 29);
    /// fields are unqualified here, and `now` is caller-supplied.
    pub(crate) fn sync_chrome(&mut self, desired: bool, now: Instant) -> f32 {
        let target = if desired { 1.0 } else { 0.0 };
        let (current, settled) = match self.chrome_phase {
            ChromePhase::Visible => (1.0, true),
            ChromePhase::Hidden => (0.0, true),
            ChromePhase::Animating { from, to, started } => {
                let progress = chrome_anim_progress(from, to, started, now);
                let done = now.duration_since(started) >= CHROME_ANIM;
                (progress, done)
            }
        };
        if settled {
            let done = (desired && current >= 1.0) || (!desired && current <= 0.0);
            if done {
                self.chrome_phase = if desired {
                    ChromePhase::Visible
                } else {
                    ChromePhase::Hidden
                };
            } else {
                self.chrome_phase = ChromePhase::Animating {
                    from: current,
                    to: target,
                    started: now,
                };
            }
            return current;
        }
        // Mid-animation: keep heading to `target`; reverse if flipped.
        let heading_to_target = match self.chrome_phase {
            ChromePhase::Animating { to, .. } => (to - target).abs() < f32::EPSILON,
            ChromePhase::Visible | ChromePhase::Hidden => false,
        };
        if !heading_to_target {
            self.chrome_phase = ChromePhase::Animating {
                from: current,
                to: target,
                started: now,
            };
        }
        current
    }
}

#[cfg(test)]
mod tests {
    use super::super::player_shell_state_fixture;
    use super::*;
    #[test]
    fn chrome_animation_eases_between_endpoints() {
        let start = Instant::now();
        // Hide: 1 -> 0 over CHROME_ANIM (easeOutQuad: fast start).
        assert_eq!(chrome_anim_progress(1.0, 0.0, start, start), 1.0);
        assert_eq!(
            chrome_anim_progress(1.0, 0.0, start, start + CHROME_ANIM),
            0.0
        );
        assert_eq!(
            chrome_anim_progress(1.0, 0.0, start, start + CHROME_ANIM * 4),
            0.0
        );
        let mid = chrome_anim_progress(1.0, 0.0, start, start + CHROME_ANIM / 2);
        assert!((mid - 0.25).abs() < 0.01, "easeOutQuad midpoint: {mid}");
        // Show: 0 -> 1.
        assert_eq!(chrome_anim_progress(0.0, 1.0, start, start), 0.0);
        assert_eq!(
            chrome_anim_progress(0.0, 1.0, start, start + CHROME_ANIM),
            1.0
        );
        // Reversal midpoint: from mid-progress toward the other end.
        let reversed = chrome_anim_progress(0.25, 1.0, start, start + CHROME_ANIM);
        assert_eq!(reversed, 1.0);
    }

    #[test]
    fn player_ctl_sync_chrome_settled_and_animating_starts() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.chrome_phase = super::ChromePhase::Visible;
        assert_eq!(
            state.sync_chrome(true, now),
            1.0,
            "Visible + desired stays fully shown"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Visible,
            "Visible + desired stays settled Visible"
        );
        let mut state = player_shell_state_fixture();
        state.chrome_phase = super::ChromePhase::Visible;
        assert_eq!(
            state.sync_chrome(false, now),
            1.0,
            "Visible + undesired starts from fully shown"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Animating {
                from: 1.0,
                to: 0.0,
                started: now,
            },
            "Visible + undesired animates 1 -> 0 from now"
        );
        let mut state = player_shell_state_fixture();
        state.chrome_phase = super::ChromePhase::Hidden;
        assert_eq!(
            state.sync_chrome(true, now),
            0.0,
            "Hidden + desired starts from fully hidden"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Animating {
                from: 0.0,
                to: 1.0,
                started: now,
            },
            "Hidden + desired animates 0 -> 1 from now"
        );
        let mut state = player_shell_state_fixture();
        state.chrome_phase = super::ChromePhase::Hidden;
        assert_eq!(
            state.sync_chrome(false, now),
            0.0,
            "Hidden + undesired stays fully hidden"
        );
        assert_eq!(
            state.chrome_phase,
            super::ChromePhase::Hidden,
            "Hidden + undesired stays settled Hidden"
        );
    }
}
