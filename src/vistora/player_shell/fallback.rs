//! Polling/IPC fallback handling for the player shell (issue #99).
//!
//! Split move-only from `player_shell_state.rs`: gesture-counter fallback
//! decoding, the `OpenExternal` fallback-position stash, and the pending
//! resume-seek take.

use std::time::Instant;

use super::super::player_snapshot::{
    IPC_KIND_BACK, IPC_KIND_FULLSCREEN, IPC_KIND_NEXT_EPISODE, IPC_KIND_PREV_EPISODE,
    IPC_KIND_SPEED_CYCLE, PlayerSnapshot, command_should_fire,
};
use super::super::state::player_ui_state::PlayerCommand;
use super::PlayerShellState;

impl PlayerShellState {
    /// Decode `esc`/`fs` counter increases into fallback commands
    /// (the page may have eaten the keydown or the IPC post may
    /// have no-opped, so an increased counter is the reliable
    /// signal). A counter whose IPC execution is still recent
    /// ([`crate::vistora::player_snapshot::ipc_recent`]) is suppressed; the recorded counters
    /// always advance to the snapshot values, so a suppressed
    /// fire is not retried and a reload-reset decrease simply
    /// re-baselines without firing.
    ///
    /// Moved verbatim from `VistoraView` (issue #84); fields are
    /// unqualified here.
    pub(crate) fn gesture_fallback_commands(
        &mut self,
        snapshot: &PlayerSnapshot,
        now: Instant,
    ) -> Vec<PlayerCommand> {
        let mut pending: Vec<PlayerCommand> = Vec::new();
        if command_should_fire(self.last_esc_seq, snapshot.esc_seq)
            && !self.ipc_recent(IPC_KIND_BACK, now)
        {
            pending.push(PlayerCommand::Escape);
        }
        self.last_esc_seq = snapshot.esc_seq;
        if command_should_fire(self.last_fs_seq, snapshot.fs_seq)
            && !self.ipc_recent(IPC_KIND_FULLSCREEN, now)
        {
            pending.push(PlayerCommand::Fullscreen);
        }
        self.last_fs_seq = snapshot.fs_seq;
        // Issue #67 host-owned shortcut gestures, identical
        // discipline: increase fires once unless the IPC fast path
        // already executed this kind within the dedup window; the
        // baselines always advance (suppressed fires never retry,
        // reload resets re-baseline silently). Volume ↑/↓ and digit
        // seeks are page-local in the bridge and have no counters —
        // they reconcile via the `vol`/`t` snapshot fields instead.
        if command_should_fire(self.last_spd_seq, snapshot.spd_seq)
            && !self.ipc_recent(IPC_KIND_SPEED_CYCLE, now)
        {
            pending.push(PlayerCommand::CycleSpeed);
        }
        self.last_spd_seq = snapshot.spd_seq;
        if command_should_fire(self.last_nxt_seq, snapshot.nxt_seq)
            && !self.ipc_recent(IPC_KIND_NEXT_EPISODE, now)
        {
            pending.push(PlayerCommand::NextEpisode);
        }
        self.last_nxt_seq = snapshot.nxt_seq;
        if command_should_fire(self.last_prv_seq, snapshot.prv_seq)
            && !self.ipc_recent(IPC_KIND_PREV_EPISODE, now)
        {
            pending.push(PlayerCommand::PrevEpisode);
        }
        self.last_prv_seq = snapshot.prv_seq;
        pending
    }

    /// Stash the `OpenExternal` fallback position (#84 slice 29):
    /// only when there is media to launch, so the one-shot value
    /// cannot leak into a later fresh play; positions `<= 1.0`
    /// capture nothing.
    pub(crate) fn stash_fallback_position(&mut self, has_media: bool, pos: f64) {
        if has_media {
            self.pending_fallback_position = (pos > 1.0).then_some(pos);
        }
    }

    /// Take the pending history resume position once the bridge
    /// reports a positive duration: seekable (comfortably before
    /// the end) returns it, near-end drops it, and an unknown
    /// duration keeps it pending (issue #84: moved from the shell;
    /// the duration check precedes the clear, the near-end check
    /// follows it, matching the original order).
    pub(crate) fn take_resume_seek(&mut self, duration: Option<f64>) -> Option<f64> {
        let pos = self.pending_resume_secs?;
        let duration = duration.filter(|d| *d > 0.0)?;
        self.pending_resume_secs = None;
        (pos < duration - 5.0).then_some(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{player_shell_state_fixture, snapshot_fixture};
    use super::*;
    #[test]
    fn player_ctl_stash_fallback_position_only_with_media_and_past_one_second() {
        let mut state = player_shell_state_fixture();
        state.pending_fallback_position = Some(5.0);
        state.stash_fallback_position(false, 42.0);
        assert_eq!(
            state.pending_fallback_position,
            Some(5.0),
            "no media preserves the preset fallback position"
        );
        state.stash_fallback_position(true, 1.0);
        assert_eq!(
            state.pending_fallback_position, None,
            "position at 1.0s captures nothing"
        );
        state.pending_fallback_position = Some(5.0);
        state.stash_fallback_position(true, 0.5);
        assert_eq!(
            state.pending_fallback_position, None,
            "position below 1.0s captures nothing"
        );
        state.stash_fallback_position(true, 42.0);
        assert_eq!(
            state.pending_fallback_position,
            Some(42.0),
            "position past 1.0s is stashed verbatim"
        );
    }

    #[test]
    fn player_shell_state_gesture_fallback_fires_on_esc_increase_and_advances_baseline() {
        let mut state = player_shell_state_fixture();
        let snap = PlayerSnapshot {
            esc_seq: 1,
            ..snapshot_fixture(None, 0, 0.0, -1)
        };

        let commands = state.gesture_fallback_commands(&snap, Instant::now());

        assert_eq!(commands, vec![PlayerCommand::Escape]);
        assert_eq!(state.last_esc_seq, 1, "baseline advanced to the snapshot");
    }

    #[test]
    fn player_shell_state_gesture_fallback_suppresses_recent_ipc_but_advances_baseline() {
        let mut state = player_shell_state_fixture();
        state.last_ipc_at = Some((IPC_KIND_BACK, Instant::now()));
        let snap = PlayerSnapshot {
            esc_seq: 2,
            ..snapshot_fixture(None, 0, 0.0, -1)
        };

        let commands = state.gesture_fallback_commands(&snap, Instant::now());

        assert!(
            commands.is_empty(),
            "the IPC fast path already executed this gesture"
        );
        assert_eq!(state.last_esc_seq, 2, "suppressed fires never retry");
    }

    #[test]
    fn player_shell_state_gesture_fallback_no_increase_fires_nothing() {
        let mut state = player_shell_state_fixture();
        let snap = snapshot_fixture(None, 0, 0.0, -1);

        let commands = state.gesture_fallback_commands(&snap, Instant::now());

        assert!(commands.is_empty(), "no gesture counter increased");
        assert_eq!(state.last_esc_seq, 0);
    }

    #[test]
    fn player_shell_state_take_resume_seek_waits_for_duration_and_drops_near_end() {
        // No pending resume: nothing to take.
        let mut state = player_shell_state_fixture();
        assert_eq!(state.take_resume_seek(Some(100.0)), None);

        // Duration unknown/non-positive: keep the pending position.
        let mut state = player_shell_state_fixture();
        state.pending_resume_secs = Some(30.0);
        assert_eq!(state.take_resume_seek(None), None);
        assert_eq!(state.pending_resume_secs, Some(30.0));
        assert_eq!(state.take_resume_seek(Some(0.0)), None);
        assert_eq!(state.pending_resume_secs, Some(30.0));

        // Seekable: returns the position and clears it.
        assert_eq!(state.take_resume_seek(Some(100.0)), Some(30.0));
        assert_eq!(state.pending_resume_secs, None);

        // Near the end: clears without seeking.
        let mut state = player_shell_state_fixture();
        state.pending_resume_secs = Some(96.0);
        assert_eq!(state.take_resume_seek(Some(100.0)), None);
        assert_eq!(state.pending_resume_secs, None);
    }
}
