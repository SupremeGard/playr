//! Fullscreen trust/exit logic for the player shell (issue #99).
//!
//! Split move-only from `player_shell_state.rs`.

use std::time::{Duration, Instant};

use super::PlayerShellState;

/// Grace period after our own fullscreen toggle during which
/// `Window::is_fullscreen` may still report the pre-toggle state
/// (the X11/Wayland toggle is a request to the window manager,
/// applied asynchronously) and must not be trusted over our flag.
pub(crate) const FULLSCREEN_GRACE: Duration = Duration::from_millis(750);

impl PlayerShellState {
    /// Record our own fullscreen toggle (#84 slice 29): the flag
    /// plus its instant, which gates trusting the window's report.
    pub(crate) const fn apply_fullscreen_toggle(&mut self, value: bool, now: Instant) {
        self.player_fullscreen = value;
        self.fullscreen_set_at = Some(now);
    }

    /// Whether fullscreen must exit because the shell left the
    /// player page (#84 slice 29).
    pub(crate) const fn should_exit_fullscreen_off_page(&self, on_player_page: bool) -> bool {
        self.player_fullscreen && !on_player_page
    }

    /// Trust a window-manager fullscreen exit (#84 slice 29): when
    /// our flag says fullscreen, the window says it is not, and the
    /// toggle settled longer ago than [`FULLSCREEN_GRACE`], clear
    /// the flag and report the trust. Until the grace elapses,
    /// `is_fullscreen` may merely report the pre-toggle state.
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
    fn player_ctl_trust_window_exit_respects_grace_and_window_state() {
        let now = Instant::now();
        // Within grace (FULLSCREEN_GRACE is 750ms): the window may
        // still report the pre-toggle state, so never trust it.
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
        // Past grace and the window is not fullscreen: trust it.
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
        // Past grace but the window still reports fullscreen: no trust.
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
        // No toggle instant recorded: nothing to trust against.
        let mut state = player_shell_state_fixture();
        state.player_fullscreen = true;
        assert!(
            !state.trust_window_exit(false, now),
            "missing toggle instant never trusts the window"
        );
        assert!(state.player_fullscreen, "missing-instant flag unchanged");
        // Not fullscreen at all: no trust, whatever the window says.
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
