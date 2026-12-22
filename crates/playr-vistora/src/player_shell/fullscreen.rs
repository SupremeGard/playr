use std::time::{Duration, Instant};

use super::PlayerShellState;

pub(crate) const FULLSCREEN_GRACE: Duration = Duration::from_millis(750);

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "finite positive viewport height is rounded to whole CSS pixels after validation"
)]
pub(crate) fn viewport_fill_height(active: bool, viewport_height: f32) -> u32 {
    if !active || !viewport_height.is_finite() || viewport_height <= 0.0 {
        return 0;
    }
    viewport_height.round() as u32
}

impl PlayerShellState {
    pub(crate) const fn apply_fullscreen_toggle(&mut self, value: bool, now: Instant) {
        self.player_fullscreen = value;
        self.fullscreen_set_at = Some(now);
    }

    pub(crate) const fn should_exit_fullscreen_off_page(&self, on_player_page: bool) -> bool {
        self.player_fullscreen && !on_player_page
    }

    pub(crate) fn trust_window_exit(&mut self, window_fullscreen: bool, now: Instant) -> bool {
        if self.player_fullscreen
            && !window_fullscreen
            && self
                .fullscreen_set_at
                .is_some_and(|at| now.duration_since(at) > FULLSCREEN_GRACE)
        {
            self.player_fullscreen = false;
            self.fullscreen_set_at = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::player_shell_state_fixture;
    use super::*;
    #[test]
    fn player_ctl_apply_fullscreen_toggle_sets_flag_and_instant() {
        let mut state = player_shell_state_fixture();
        let now = Instant::now();
        state.apply_fullscreen_toggle(true, now);
        assert!(state.player_fullscreen, "toggle to true sets the flag");
        assert_eq!(
            state.fullscreen_set_at,
            Some(now),
            "toggle stamps the supplied instant"
        );
        let later = now + Duration::from_secs(1);
        state.apply_fullscreen_toggle(false, later);
        assert!(!state.player_fullscreen, "toggle to false clears the flag");
        assert_eq!(
            state.fullscreen_set_at,
            Some(later),
            "toggle restamps with the supplied instant"
        );
    }

    #[test]
    fn player_ctl_should_exit_fullscreen_off_page_matrix() {
        let mut state = player_shell_state_fixture();
        assert!(
            !state.should_exit_fullscreen_off_page(false),
            "not fullscreen: no exit off-page"
        );
        assert!(
            !state.should_exit_fullscreen_off_page(true),
            "not fullscreen: no exit on-page"
        );
        state.player_fullscreen = true;
        assert!(
            state.should_exit_fullscreen_off_page(false),
            "fullscreen off-page must exit"
        );
        assert!(
            !state.should_exit_fullscreen_off_page(true),
            "fullscreen on-page stays"
        );
    }

    #[test]
    fn viewport_fill_height_rounds_active_and_rejects_invalid() {
        assert_eq!(viewport_fill_height(true, 1080.0), 1080);
        assert_eq!(viewport_fill_height(true, 900.4), 900);
        assert_eq!(viewport_fill_height(true, 900.5), 901);
        assert_eq!(viewport_fill_height(false, 1080.0), 0);
        for invalid in [0.0, -0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                viewport_fill_height(true, invalid),
                0,
                "invalid viewport height {invalid} disables fill"
            );
            assert_eq!(
                viewport_fill_height(false, invalid),
                0,
                "inactive fill stays 0 for {invalid}"
            );
        }
    }

    #[test]
    fn player_ctl_trust_window_exit_respects_grace_and_window_state() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.player_fullscreen = true;
        state.fullscreen_set_at = Some(now);
        assert!(
            !state.trust_window_exit(false, now),
            "within grace the window exit is not trusted"
        );
        assert!(state.player_fullscreen, "within grace flag unchanged");
        assert_eq!(
            state.fullscreen_set_at,
            Some(now),
            "within grace instant unchanged"
        );
        let settled_at = now
            .checked_sub(FULLSCREEN_GRACE + Duration::from_secs(1))
            .expect("grace plus one second before now is representable");
        state.fullscreen_set_at = Some(settled_at);
        assert!(
            state.trust_window_exit(false, now),
            "past grace the window exit is trusted"
        );
        assert!(
            !state.player_fullscreen,
            "trusted exit clears the fullscreen flag"
        );
        assert_eq!(
            state.fullscreen_set_at, None,
            "trusted exit clears the toggle instant"
        );
        let mut state = player_shell_state_fixture();
        state.player_fullscreen = true;
        state.fullscreen_set_at = Some(settled_at);
        assert!(
            !state.trust_window_exit(true, now),
            "window fullscreen is never overridden"
        );
        assert!(state.player_fullscreen, "window-fullscreen flag unchanged");
        assert_eq!(
            state.fullscreen_set_at,
            Some(settled_at),
            "window-fullscreen instant unchanged"
        );
        let mut state = player_shell_state_fixture();
        state.player_fullscreen = true;
        assert!(
            !state.trust_window_exit(false, now),
            "missing toggle instant never trusts the window"
        );
        assert!(state.player_fullscreen, "missing-instant flag unchanged");
        let mut state = player_shell_state_fixture();
        state.fullscreen_set_at = Some(settled_at);
        assert!(
            !state.trust_window_exit(false, now),
            "not fullscreen: window exit is not trusted"
        );
        assert_eq!(
            state.fullscreen_set_at,
            Some(settled_at),
            "not-fullscreen instant unchanged"
        );
    }
}
