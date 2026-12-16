//! Seeded-preference apply for the player shell (issue #99).
//!
//! Split move-only from `player_shell_state.rs`: prefs-apply staging, the
//! stored audio-track seed, and the subtitle/speed/audio cycle controls.

use super::super::state::player_ui_state::{
    next_audio_track, next_speed, next_subtitle_offset, next_subtitle_size,
};
use super::PlayerShellState;

/// The stored audio-track preference (issue #55) to apply in a
/// session whose bridge reports `count` tracks: `Some(index)` only
/// when that index exists in the reported tracks. `None` (auto) and
/// unknown/zero counts (`-1`/0, e.g. WebKitGTK without
/// `audioTracks`, where the Audio button hides) never apply and
/// never invent a track.
pub(crate) fn seeded_audio_track(preferred: Option<usize>, count: i32) -> Option<usize> {
    let preferred = preferred?;
    let count = usize::try_from(count).ok()?;
    (preferred < count).then_some(preferred)
}

/// Outcome of consuming a pending stored audio-track seed on a
/// polled snapshot (#84): `Pending` keeps the seed armed,
/// `Applied(index)` selected that track, `Cleared` consumed the
/// seed without a usable index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AudioSeed {
    Pending,
    Applied(usize),
    Cleared,
}

impl PlayerShellState {
    /// Whether seeded prefs still await their one apply to a fresh
    /// player page (issue #84: moved from the shell's stage read).
    pub(crate) const fn prefs_apply_pending(&self) -> bool {
        self.player_prefs_apply_stage == 1
    }

    /// Mark the seeded prefs as sent (stage `1` → `2`); the first
    /// post-apply snapshot reconciles normally and clears the stage
    /// (issue #84: moved from the shell's stage write).
    pub(crate) const fn mark_prefs_applied(&mut self) {
        self.player_prefs_apply_stage = 2;
    }

    /// Clear the prefs-apply stage after a post-apply snapshot,
    /// unless that snapshot is the one the apply just preceded
    /// (issue #84: moved from the shell's stage clear).
    pub(crate) const fn clear_prefs_stage_after_snapshot(&mut self, prefs_just_applied: bool) {
        if self.player_prefs_apply_stage == 2 && !prefs_just_applied {
            self.player_prefs_apply_stage = 0;
        }
    }

    /// Consume the pending stored audio-track seed against the
    /// track count a snapshot reports (issue #84: moved from the
    /// shell's seed block). Unknown/non-positive counts keep the
    /// seed pending; a positive count clears it whether the
    /// configured index applies or is out of range.
    pub(crate) fn consume_audio_seed(
        &mut self,
        count: Option<i32>,
        configured: Option<usize>,
    ) -> AudioSeed {
        if !self.player_audio_track_seed_pending {
            return AudioSeed::Pending;
        }
        let Some(count) = count.filter(|c| *c > 0) else {
            return AudioSeed::Pending;
        };
        self.player_audio_track_seed_pending = false;
        seeded_audio_track(configured, count).map_or(AudioSeed::Cleared, AudioSeed::Applied)
    }

    /// Bridge JS applying the seeded prefs to a fresh player page
    /// (#84: the stage-1 apply moved verbatim from the shell's
    /// polled-snapshot handler). Order is load-bearing: volume,
    /// speed, subtitle size, subtitle offset, then the mute toggle
    /// (the fresh element starts unmuted, so one toggle lands it).
    /// Bridge calls are safe no-ops when no subtitle track exists.
    pub(crate) fn prefs_apply_js(&self) -> Vec<String> {
        let volume = self.ui.volume;
        let muted = self.ui.muted;
        let speed = self.ui.speed;
        let subtitle_size = self.ui.subtitle_size_percent;
        let subtitle_delay = self.ui.subtitle_offset_secs;
        let mut js = vec![
            format!("window.__vistora?.setVolume({volume:.3})"),
            format!("window.__vistora?.setSpeed({speed:.3})"),
            format!("window.__vistora?.setSubSize({subtitle_size})"),
            format!("window.__vistora?.setSubOffset({subtitle_delay:.3})"),
        ];
        if muted {
            js.push("window.__vistora?.toggleMute()".to_string());
        }
        js
    }

    /// Toggle subtitles (#84 slice 28): flip the enabled flag, mark
    /// the subtitle pref explicit, and return the new state.
    pub(crate) const fn toggle_subtitles(&mut self) -> bool {
        let enabled = !self.ui.subtitles_enabled;
        self.ui.subtitles_enabled = enabled;
        self.player_subtitle_explicit = true;
        enabled
    }

    /// Shift the subtitle offset by `delta` (#84 slice 28): clamp via
    /// [`next_subtitle_offset`], mark the pref explicit, and return
    /// the new offset.
    pub(crate) fn adjust_subtitle_offset(&mut self, delta: f64) -> f64 {
        let next = next_subtitle_offset(self.ui.subtitle_offset_secs, delta);
        self.ui.subtitle_offset_secs = next;
        self.player_subtitle_explicit = true;
        next
    }

    /// Cycle the subtitle size (#84 slice 28): advance via
    /// [`next_subtitle_size`], mark the pref explicit, and return
    /// the new size percent.
    pub(crate) const fn cycle_subtitle_size(&mut self) -> u32 {
        let next = next_subtitle_size(self.ui.subtitle_size_percent);
        self.ui.subtitle_size_percent = next;
        self.player_subtitle_explicit = true;
        next
    }

    /// Cycle playback speed (#84 slice 28): advance via
    /// [`next_speed`], mirror it into [`Self::player_rate`], and
    /// return the new speed.
    pub(crate) fn cycle_speed(&mut self) -> f32 {
        let next = next_speed(self.ui.speed);
        self.ui.speed = next;
        self.player_rate = next;
        next
    }

    /// Cycle to the next audio track (#84 slice 28): `None` when
    /// there is nothing to cycle; otherwise record the new active
    /// track, supersede any pending seed, and return its index.
    pub(crate) fn cycle_audio_track(&mut self) -> Option<usize> {
        let index = next_audio_track(self.ui.audio_track_count, self.ui.audio_active)?;
        self.ui.audio_active = Some(index);
        self.player_audio_track_seed_pending = false;
        Some(index)
    }
}

#[cfg(test)]
mod tests {
    use super::super::PlayerUiState;
    use super::super::player_shell_state_fixture;
    use super::*;
    #[test]
    fn player_ctl_toggle_subtitles_flips_and_marks_explicit() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            subtitles_enabled: true,
            ..PlayerUiState::default()
        };
        assert!(!ctl.toggle_subtitles());
        assert!(!ctl.ui.subtitles_enabled);
        assert!(ctl.player_subtitle_explicit);
        assert!(ctl.toggle_subtitles());
        assert!(ctl.ui.subtitles_enabled);
        assert!(ctl.player_subtitle_explicit);
    }

    #[test]
    fn player_ctl_adjust_subtitle_offset_clamps_via_oracle_and_marks_explicit() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            subtitle_offset_secs: 9.5,
            ..PlayerUiState::default()
        };
        let expected = super::next_subtitle_offset(9.5, 5.0);
        assert_eq!(ctl.adjust_subtitle_offset(5.0), expected);
        assert_eq!(ctl.ui.subtitle_offset_secs, expected);
        assert_eq!(ctl.ui.subtitle_offset_secs, 10.0);
        assert!(ctl.player_subtitle_explicit);
    }

    #[test]
    fn player_ctl_cycle_subtitle_size_advances_and_marks_explicit() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            subtitle_size_percent: 100,
            ..PlayerUiState::default()
        };
        assert_eq!(ctl.cycle_subtitle_size(), 125);
        assert_eq!(ctl.ui.subtitle_size_percent, 125);
        assert!(ctl.player_subtitle_explicit);
    }

    #[test]
    fn player_ctl_cycle_speed_sets_ui_and_ctl_rate_equal() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            speed: 1.0,
            ..PlayerUiState::default()
        };
        let next = ctl.cycle_speed();
        assert_eq!(next, 1.25);
        assert_eq!(ctl.ui.speed, next);
        assert_eq!(ctl.player_rate, next);
    }

    #[test]
    fn player_ctl_cycle_audio_track_noop_without_tracks_and_advances_with_them() {
        let mut ctl = player_shell_state_fixture();
        ctl.player_audio_track_seed_pending = true;
        ctl.ui = PlayerUiState {
            audio_track_count: -1,
            audio_active: None,
            ..PlayerUiState::default()
        };
        assert_eq!(ctl.cycle_audio_track(), None);
        assert_eq!(ctl.ui.audio_active, None);
        assert!(ctl.player_audio_track_seed_pending);
        ctl.ui.audio_track_count = 0;
        assert_eq!(ctl.cycle_audio_track(), None);
        assert_eq!(ctl.ui.audio_active, None);
        assert!(ctl.player_audio_track_seed_pending);
        ctl.ui.audio_track_count = 3;
        ctl.ui.audio_active = Some(0);
        assert_eq!(ctl.cycle_audio_track(), Some(1));
        assert_eq!(ctl.ui.audio_active, Some(1));
        assert!(!ctl.player_audio_track_seed_pending);
    }

    #[test]
    fn player_shell_state_prefs_stage_helpers_follow_stage_transitions() {
        let mut state = player_shell_state_fixture();
        assert!(!state.prefs_apply_pending(), "stage 0: nothing pending");
        assert_eq!(state.player_prefs_apply_stage, 0);

        state.player_prefs_apply_stage = 1;
        assert!(state.prefs_apply_pending());

        state.mark_prefs_applied();
        assert_eq!(state.player_prefs_apply_stage, 2);
        assert!(!state.prefs_apply_pending());

        state.clear_prefs_stage_after_snapshot(true);
        assert_eq!(
            state.player_prefs_apply_stage, 2,
            "just-applied keeps stage"
        );

        state.clear_prefs_stage_after_snapshot(false);
        assert_eq!(
            state.player_prefs_apply_stage, 0,
            "next snapshot clears stage"
        );
    }

    #[test]
    fn player_shell_state_consume_audio_seed_pending_applied_and_cleared() {
        // Not pending: nothing to consume, even with a usable count.
        let mut state = player_shell_state_fixture();
        assert_eq!(
            state.consume_audio_seed(Some(3), Some(1)),
            super::AudioSeed::Pending
        );

        // Unknown/non-positive counts keep the seed pending.
        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(None, Some(1)),
            super::AudioSeed::Pending
        );
        assert!(state.player_audio_track_seed_pending);
        assert_eq!(
            state.consume_audio_seed(Some(-1), Some(1)),
            super::AudioSeed::Pending
        );
        assert!(
            state.player_audio_track_seed_pending,
            "unknown count keeps the seed pending"
        );

        // Positive count with an in-range configured index applies.
        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(Some(3), Some(1)),
            super::AudioSeed::Applied(1)
        );
        assert!(!state.player_audio_track_seed_pending);

        // Positive count with an out-of-range (or unset) index clears.
        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(Some(3), Some(5)),
            super::AudioSeed::Cleared
        );
        assert!(!state.player_audio_track_seed_pending);

        let mut state = player_shell_state_fixture();
        state.player_audio_track_seed_pending = true;
        assert_eq!(
            state.consume_audio_seed(Some(3), None),
            super::AudioSeed::Cleared
        );
        assert!(!state.player_audio_track_seed_pending);
    }

    #[test]
    fn player_ctl_prefs_apply_js_formats_seeded_prefs_in_order() {
        let mut ctl = player_shell_state_fixture();
        ctl.ui = PlayerUiState {
            volume: 0.8,
            muted: false,
            speed: 1.5,
            subtitle_size_percent: 125,
            subtitle_offset_secs: 0.5,
            ..PlayerUiState::default()
        };
        assert_eq!(
            ctl.prefs_apply_js(),
            vec![
                "window.__vistora?.setVolume(0.800)".to_string(),
                "window.__vistora?.setSpeed(1.500)".to_string(),
                "window.__vistora?.setSubSize(125)".to_string(),
                "window.__vistora?.setSubOffset(0.500)".to_string(),
            ],
            "unmuted seeded prefs apply without a mute toggle"
        );

        ctl.ui.muted = true;
        let js = ctl.prefs_apply_js();
        assert_eq!(js.len(), 5, "muted adds exactly one toggle");
        assert_eq!(
            js.last().map(String::as_str),
            Some("window.__vistora?.toggleMute()"),
            "the mute toggle lands last (fresh page starts unmuted)"
        );
    }

    #[test]
    fn seeded_audio_track_applies_only_when_reported_track_exists() {
        // Issue #55: None = auto/first; never invent a track.
        assert_eq!(seeded_audio_track(Some(1), 3), Some(1));
        assert_eq!(seeded_audio_track(Some(0), 1), Some(0));
        assert_eq!(seeded_audio_track(Some(5), 3), None);
        assert_eq!(seeded_audio_track(None, 3), None);
        // Unknown count (-1, WebKitGTK without audioTracks) or zero:
        // the stored preference simply does not apply (hidden button).
        assert_eq!(seeded_audio_track(Some(0), -1), None);
        assert_eq!(seeded_audio_track(Some(0), 0), None);
        assert_eq!(seeded_audio_track(Some(0), -2), None);
    }
}
