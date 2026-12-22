use std::time::{Duration, Instant};

use super::PlayerShellState;

pub(crate) const CHROME_ANIM: Duration = Duration::from_millis(220);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ChromePhase {
    Visible,
    Hidden,
    Animating {
        from: f32,
        to: f32,
        started: Instant,
    },
}

pub(crate) fn chrome_anim_progress(from: f32, to: f32, started: Instant, now: Instant) -> f32 {
    let t = (now.duration_since(started).as_secs_f32() / CHROME_ANIM.as_secs_f32()).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - t) * (1.0 - t);
    from + (to - from) * eased
}

impl PlayerShellState {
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
        assert_eq!(chrome_anim_progress(0.0, 1.0, start, start), 0.0);
        assert_eq!(
            chrome_anim_progress(0.0, 1.0, start, start + CHROME_ANIM),
            1.0
        );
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
