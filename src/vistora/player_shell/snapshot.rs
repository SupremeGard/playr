//! Polling-snapshot reconciliation for the player shell (issue #99).
//!
//! Split move-only from `player_shell_state.rs`: `apply_player_snapshot`
//! applies one polled bridge snapshot to the UI state and returns any
//! gesture-fallback commands for the caller to execute.

use std::time::Instant;

use super::super::app::{is_audio_only_target, stall_should_flag};
use super::super::player_snapshot::{
    ErrorSurface, PlayerSnapshot, error_surface_for, fold_page_activity,
    reconcile_player_snapshot_fields, snapshot_has_no_video, snapshot_is_empty,
};
use super::super::services::playback_decision::FallbackReason;
use super::super::state::player_ui_state::PlayerCommand;
use super::PlayerShellState;

/// Mutable stall-tracking counters carried across polls, bundled so
/// [`PlayerShellState::apply_player_snapshot`] stays within the
/// argument budget.
pub(crate) struct SnapshotTracker<'a> {
    /// Consecutive empty polls.
    pub(crate) empty_polls: &'a mut u32,
    /// Whether the previous poll carried an error note.
    pub(crate) had_error_note: &'a mut bool,
}

impl PlayerShellState {
    /// Apply one polling snapshot to `self.ui` (see the error state
    /// machine documented on `VistoraView::start_player_polling`).
    /// `empty_polls`/`had_error_note` are the polling closure's stall
    /// tracking, passed in because Retry clears `error_note` from
    /// `handle_player_command` where the counter is unreachable.
    /// `fallback_offer` is the shell-computed
    /// `playback_mode.allows_fallback_offer()` latch input (#84).
    ///
    /// Returns gesture-fallback commands decoded from the `esc`/`fs`
    /// counters (see [`PlayerSnapshot::esc_seq`]) for the caller to
    /// execute via `VistoraView::handle_player_command`: this fn has no
    /// `&mut Window`, which the Fullscreen/Back arms need. A counter
    /// increase fires its command unless the IPC path already
    /// executed the same gesture within [`crate::vistora::player_snapshot::IPC_DEDUP_WINDOW`]
    /// ([`crate::vistora::player_snapshot::ipc_recent`]); the recorded counters always advance to
    /// the snapshot values, so a suppressed fire is not retried and
    /// a reload-reset decrease simply re-baselines without firing.
    ///
    /// Moved verbatim from `VistoraView` (issue #84); playback-session
    /// fields are unqualified here and the UI fields go through `self.ui`.
    pub(crate) fn apply_player_snapshot(
        &mut self,
        snapshot: &PlayerSnapshot,
        tracker: SnapshotTracker<'_>,
        sync_prefs: bool,
        fallback_offer: bool,
    ) -> Vec<PlayerCommand> {
        let SnapshotTracker {
            empty_polls,
            had_error_note,
        } = tracker;
        fold_page_activity(&mut self.last_pointer_activity, snapshot.idle_ms);
        // Diagnostic: a changed page-side lastKey proves keydowns
        // reach the WebView page (vs. swallowed before it).
        if !snapshot.last_key.is_empty() && snapshot.last_key != self.last_page_key {
            tracing::trace!(
                "page keydown lastKey={:?} esc={} fs={}",
                snapshot.last_key,
                snapshot.esc_seq,
                snapshot.fs_seq
            );
            self.last_page_key.clone_from(&snapshot.last_key);
        }
        // Gesture counters before every other section — including
        // the latched-unsupported skip below: Esc must still leave
        // (or exit fullscreen on) a latched failure page.
        let pending = self.gesture_fallback_commands(snapshot, Instant::now());
        // Retry clears `error_note`; detect the transition and
        // restart the stall count so the retry gets a full threshold
        // before re-flagging.
        if *had_error_note && self.ui.error_note.is_none() && self.ui.can_embed {
            *empty_polls = 0;
        }
        if let Some(t) = snapshot.position {
            self.ui.position_secs = t;
        }
        if let Some(d) = snapshot.duration
            && d > 0.0
        {
            self.ui.duration_secs = d;
        }
        // Page-authoritative volume/muted/ended/rate (like position/
        // duration above): page `m` mute + natural end reach the UI
        // within one poll; `ended` latches `player_completed`.
        reconcile_player_snapshot_fields(
            &mut self.ui,
            snapshot,
            &mut self.player_completed,
            &mut self.player_rate,
            sync_prefs,
        );
        // Latched unsupported failure: position/duration above are the
        // only fields still applied. Skip everything else so the
        // latched notes are not overwritten every tick.
        let latched_unsupported = !self.ui.can_embed;
        if !latched_unsupported {
            if let Some(paused) = snapshot.paused {
                self.ui.playing = !paused;
            }
            if snapshot.error_code != 0 {
                *empty_polls = 0;
                match error_surface_for(snapshot.error_code, &snapshot.error_message) {
                    ErrorSurface::Unsupported { note, reason } => {
                        // Genuine unsupported media: latch the failure
                        // page. The external offer (and button) exists
                        // only in IntegratedFallback mode.
                        self.ui
                            .latch_embed_failure(fallback_offer, note, Some(reason));
                    }
                    ErrorSurface::Temporary { note } => {
                        self.ui.error_note = Some(note);
                        self.ui.buffering = false;
                    }
                    ErrorSurface::None => {}
                }
            } else if snapshot_has_no_video(snapshot)
                && !self
                    .player_media
                    .as_ref()
                    .and_then(|media| media.play_target.as_deref())
                    .is_some_and(is_audio_only_target)
            {
                // Audio is playing but no video track was decoded
                // (the engine dropped an undecodable video track
                // without firing a media error): latch the same
                // unsupported-failure page as a decoder error. Audio
                // files legitimately have no video track and skip this.
                *empty_polls = 0;
                self.ui.latch_embed_failure(
                    fallback_offer,
                    "The integrated player is playing audio but no video                      track could be decoded."
                        .to_string(),
                    Some(FallbackReason::UnsupportedMedia.to_string()),
                );
            } else if snapshot_is_empty(
                snapshot.position,
                snapshot.duration,
                snapshot.paused,
                snapshot.buffered,
            ) {
                *empty_polls = empty_polls.saturating_add(1);
                if stall_should_flag(*empty_polls) {
                    self.ui.error_note = Some(
                        "Still loading — the integrated player hasn't \
                         received any media yet."
                            .to_string(),
                    );
                    self.ui.buffering = false;
                } else if self.ui.error_note.is_none()
                    && let (Some(t), Some(buffered)) = (snapshot.position, snapshot.buffered)
                {
                    self.ui.buffering = buffered < t + 2.0;
                }
            } else {
                // Media has arrived: reset the stall count and clear
                // any temporary-failure note.
                *empty_polls = 0;
                self.ui.error_note = None;
                if let (Some(t), Some(buffered)) = (snapshot.position, snapshot.buffered) {
                    self.ui.buffering = buffered < t + 2.0;
                }
            }
        }
        *had_error_note = self.ui.error_note.is_some();
        pending
    }
}

#[cfg(test)]
mod tests {
    use crate::vistora::state::player_ui_state::PlayerUiState;

    use super::super::{player_shell_state_fixture, snapshot_fixture};
    use super::*;
    #[test]
    fn player_shell_state_apply_snapshot_applies_position_and_duration_to_ui() {
        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState::default();
        let mut empty_polls = 0;
        let mut had_error_note = false;
        let snap = PlayerSnapshot {
            position: Some(12.0),
            duration: Some(100.0),
            paused: Some(false),
            buffered: Some(120.0),
            ..snapshot_fixture(None, 0, 0.0, -1)
        };

        let commands = state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                empty_polls: &mut empty_polls,
                had_error_note: &mut had_error_note,
            },
            true,
            true,
        );

        assert!(commands.is_empty(), "no gesture counters increased");
        assert_eq!(state.ui.position_secs, 12.0);
        assert_eq!(state.ui.duration_secs, 100.0);
        assert!(state.ui.playing);
        assert_eq!(empty_polls, 0);
        assert!(!had_error_note);
    }

    #[test]
    fn player_shell_state_apply_snapshot_ended_latches_completed() {
        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState {
            playing: true,
            buffering: true,
            ..PlayerUiState::default()
        };
        let mut empty_polls = 0;
        let mut had_error_note = false;
        // `paused`/`buffered` stay missing so the later branches do
        // not recompute `playing`/`buffering`: only the reconcile
        // `ended` handling can clear them here.
        let snap = PlayerSnapshot {
            duration: Some(100.0),
            ended: Some(true),
            ..snapshot_fixture(None, 0, 0.0, -1)
        };

        state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                empty_polls: &mut empty_polls,
                had_error_note: &mut had_error_note,
            },
            true,
            true,
        );

        assert!(state.player_completed, "ended latches completion");
        assert!(!state.ui.playing);
        assert!(!state.ui.buffering);
        assert!(
            state.ui.can_embed,
            "ended is completion, not a failure latch"
        );
    }

    #[test]
    fn player_shell_state_apply_snapshot_empty_increments_empty_polls() {
        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState::default();
        let mut empty_polls = 0;
        let mut had_error_note = false;
        let snap = snapshot_fixture(None, 0, 0.0, -1);

        state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                empty_polls: &mut empty_polls,
                had_error_note: &mut had_error_note,
            },
            true,
            true,
        );

        assert_eq!(empty_polls, 1);
        assert!(!had_error_note);
    }

    #[test]
    fn player_shell_state_apply_snapshot_unsupported_error_latches_embed_failure() {
        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState::default();
        let mut empty_polls = 3;
        let mut had_error_note = false;
        // HTMLMediaElement code 4 (src-not-supported): unsupported.
        let snap = snapshot_fixture(None, 4, 0.0, -1);

        state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                empty_polls: &mut empty_polls,
                had_error_note: &mut had_error_note,
            },
            true,
            true,
        );

        assert!(!state.ui.can_embed);
        assert_eq!(
            state.ui.embed_note.as_deref(),
            Some("The integrated player can't play this file.")
        );
        assert!(state.ui.external_allowed, "fallback offer was passed in");
        assert!(state.ui.fallback_reason.is_some());
        assert_eq!(state.ui.error_note, None);
        assert_eq!(empty_polls, 0);
    }
}
