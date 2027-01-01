use std::time::{Duration, Instant};

use crate::motion;

use super::PlayerShellState;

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

const fn chrome_anim_duration(from: f32, to: f32) -> Duration {
    if to > from {
        motion::HUD_IN
    } else {
        motion::HUD_OUT
    }
}

pub(crate) fn chrome_anim_progress(from: f32, to: f32, started: Instant, now: Instant) -> f32 {
    let duration = chrome_anim_duration(from, to);
    let elapsed = now.saturating_duration_since(started).as_secs_f32();
    let t = (elapsed / duration.as_secs_f32()).clamp(0.0, 1.0);
    let eased = motion::ease_out(t);
    (from + (to - from) * eased).clamp(0.0, 1.0)
}

impl PlayerShellState {
    pub(crate) fn sync_chrome(&mut self, desired: bool, now: Instant) -> f32 {
        let target = if desired { 1.0 } else { 0.0 };
        let (current, settled) = match self.chrome_phase {
            ChromePhase::Visible => (1.0, true),
            ChromePhase::Hidden => (0.0, true),
            ChromePhase::Animating { from, to, started } => {
                let progress = chrome_anim_progress(from, to, started, now);
                let done = now.saturating_duration_since(started) >= chrome_anim_duration(from, to);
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

    pub(crate) const fn sync_chrome_instant(&mut self, desired: bool) -> f32 {
        if desired {
            self.chrome_phase = ChromePhase::Visible;
            self.ui.chrome_progress = 1.0;
        } else {
            self.chrome_phase = ChromePhase::Hidden;
            self.ui.chrome_progress = 0.0;
        }
        self.ui.chrome_progress
    }
}

#[cfg(test)]
mod tests {
    use super::super::player_shell_state_fixture;
    use super::*;

    #[test]
    fn chrome_animation_eases_between_endpoints() {
        let start = Instant::now();
        assert_eq!(chrome_anim_progress(0.0, 1.0, start, start), 0.0);
        let show_mid = chrome_anim_progress(0.0, 1.0, start, start + motion::HUD_IN / 2);
        assert!(
            show_mid > 0.5 && show_mid < 1.0,
            "show midpoint uses ease-out over HUD_IN: {show_mid}"
        );
        assert_eq!(
            chrome_anim_progress(0.0, 1.0, start, start + motion::HUD_IN),
            1.0
        );
        assert_eq!(
            chrome_anim_progress(0.0, 1.0, start, start + motion::HUD_IN * 4),
            1.0
        );
        assert_eq!(chrome_anim_progress(1.0, 0.0, start, start), 1.0);
        let hide_mid = chrome_anim_progress(1.0, 0.0, start, start + motion::HUD_OUT / 2);
        assert!(
            hide_mid > 0.0 && hide_mid < 0.5,
            "hide midpoint uses ease-out over HUD_OUT: {hide_mid}"
        );
        assert_eq!(
            chrome_anim_progress(1.0, 0.0, start, start + motion::HUD_OUT),
            0.0
        );
        assert_eq!(
            chrome_anim_progress(1.0, 0.0, start, start + motion::HUD_OUT * 4),
            0.0
        );
        let reversed = chrome_anim_progress(0.25, 1.0, start, start + motion::HUD_IN);
        assert_eq!(reversed, 1.0);
    }

    #[test]
    fn chrome_animation_duration_depends_on_direction() {
        assert_eq!(chrome_anim_duration(0.0, 1.0), motion::HUD_IN);
        assert_eq!(chrome_anim_duration(0.4, 0.9), motion::HUD_IN);
        assert_eq!(chrome_anim_duration(1.0, 0.0), motion::HUD_OUT);
        assert_eq!(chrome_anim_duration(0.6, 0.2), motion::HUD_OUT);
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

    #[test]
    fn player_ctl_sync_chrome_instant_snaps_without_animating() {
        let mut state = player_shell_state_fixture();
        state.chrome_phase = super::ChromePhase::Hidden;
        state.ui.chrome_progress = 0.0;
        assert_eq!(state.sync_chrome_instant(true), 1.0);
        assert_eq!(state.chrome_phase, super::ChromePhase::Visible);
        assert_eq!(state.ui.chrome_progress, 1.0);
        assert_eq!(state.sync_chrome_instant(false), 0.0);
        assert_eq!(state.chrome_phase, super::ChromePhase::Hidden);
        assert_eq!(state.ui.chrome_progress, 0.0);
    }
}
