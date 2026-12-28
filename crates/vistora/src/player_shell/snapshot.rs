use std::time::Instant;

use super::super::app::{is_audio_only_target, stall_should_flag};
use super::super::player_snapshot::{
    ErrorSurface, PlayerSnapshot, error_surface_for, fold_page_activity,
    reconcile_player_snapshot_fields, snapshot_has_no_video, snapshot_is_empty,
};
use super::super::services::playback_decision::FallbackReason;
use super::super::state::player_ui_state::PlayerCommand;
use super::PlayerShellState;

pub(crate) struct SnapshotTracker<'a> {
    pub(crate) session: u64,
    pub(crate) empty_polls: &'a mut u32,
    pub(crate) had_error_note: &'a mut bool,
}

impl PlayerShellState {
    fn trace_changed_page_key(&mut self, snapshot: &PlayerSnapshot) {
        if !snapshot.last_key.is_empty() && snapshot.last_key != self.last_page_key {
            tracing::trace!(
                "page keydown lastKey={:?} esc={} fs={}",
                snapshot.last_key,
                snapshot.esc_seq,
                snapshot.fs_seq
            );
            self.last_page_key.clone_from(&snapshot.last_key);
        }
    }

    pub(crate) fn apply_player_snapshot(
        &mut self,
        snapshot: &PlayerSnapshot,
        tracker: SnapshotTracker<'_>,
        sync_prefs: bool,
        fallback_offer: bool,
    ) -> Vec<PlayerCommand> {
        let SnapshotTracker {
            session: _,
            empty_polls,
            had_error_note,
        } = tracker;
        fold_page_activity(&mut self.last_pointer_activity, snapshot.idle_ms);
        self.trace_changed_page_key(snapshot);
        let progressive_loading = self.backend.progressive_awaiting_media();
        let pending = self.gesture_fallback_commands(snapshot, Instant::now());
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
        reconcile_player_snapshot_fields(
            &mut self.ui,
            snapshot,
            &mut self.player_completed,
            &mut self.player_rate,
            sync_prefs,
        );
        if let Some(recording) = snapshot.recording.as_ref()
            && let Some(note) = self.ui.recording.apply_backend_state(Some(recording))
        {
            if note.is_error() {
                tracing::warn!(message = note.message(), "recording ended with failure");
            } else {
                tracing::info!(message = note.message(), "recording finished");
            }
            self.ui.capture_note = Some(note);
        }
        let latched_unsupported = !self.ui.can_embed;
        if !latched_unsupported {
            if let Some(paused) = snapshot.paused {
                self.ui.playing = !paused;
            }
            if snapshot.error_code != 0 {
                *empty_polls = 0;
                match error_surface_for(snapshot.error_code, &snapshot.error_message) {
                    ErrorSurface::Unsupported { note, reason } => {
                        self.ui
                            .latch_embed_failure(fallback_offer, note, Some(reason));
                    }
                    ErrorSurface::Temporary { note } => {
                        self.ui.error_note = Some(note);
                        self.ui.buffering = false;
                    }
                    ErrorSurface::None => {}
                }
            } else if !progressive_loading
                && snapshot_has_no_video(snapshot)
                && !self
                    .player_media
                    .as_ref()
                    .and_then(|media| media.play_target.as_deref())
                    .is_some_and(is_audio_only_target)
            {
                *empty_polls = 0;
                self.ui.latch_embed_failure(
                    fallback_offer,
                    "The integrated player is playing audio but no video track could be decoded."
                        .to_string(),
                    Some(FallbackReason::UnsupportedMedia.to_string()),
                );
            } else if snapshot_is_empty(snapshot.position, snapshot.duration, snapshot.buffered) {
                *empty_polls = empty_polls.saturating_add(1);
                if !progressive_loading && stall_should_flag(*empty_polls) {
                    self.ui.error_note = Some(
                        "Still loading — the integrated player hasn't \
                         received any media yet."
                            .to_string(),
                    );
                    self.ui.buffering = false;
                } else if !progressive_loading
                    && self.ui.error_note.is_none()
                    && let (Some(t), Some(buffered)) = (snapshot.position, snapshot.buffered)
                {
                    self.ui.buffering = buffered > 0.0 && buffered < t + 2.0;
                }
            } else {
                *empty_polls = 0;
                self.ui.error_note = None;
                if let (Some(t), Some(buffered)) = (snapshot.position, snapshot.buffered) {
                    self.ui.buffering = buffered > 0.0 && buffered < t + 2.0;
                }
            }
        }
        *had_error_note = self.ui.error_note.is_some();
        pending
    }
}

#[cfg(test)]
mod tests {
    use crate::player_snapshot::snapshot_fixture;
    use crate::state::player_ui_state::PlayerUiState;

    use super::super::player_shell_state_fixture;
    use super::*;
    #[test]
    fn player_shell_state_apply_snapshot_reconciles_recording_state_and_note() {
        use crate::state::player_ui_state::{
            BackendRecordingOutcome, BackendRecordingOutcomeStatus, BackendRecordingState,
        };

        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState {
            capture_capabilities: crate::state::player_ui_state::CaptureCapabilities::all(),
            ..PlayerUiState::default()
        };
        let path = std::path::PathBuf::from("/tmp/Vistora Recording.mkv");
        let active = BackendRecordingState {
            active: true,
            path: Some(path.display().to_string()),
            outcome: None,
        };
        state.ui.recording.begin_start(path.clone());
        assert!(state.ui.recording.start_succeeded(Instant::now()));
        let mut empty_polls = 0;
        let mut had_error_note = false;
        let mut apply = |state: &mut crate::player_shell::PlayerShellState,
                         recording: BackendRecordingState| {
            let snapshot = PlayerSnapshot {
                recording: Some(recording),
                ..snapshot_fixture(Some(5.0), 0, 1280.0, 1)
            };
            state.apply_player_snapshot(
                &snapshot,
                SnapshotTracker {
                    session: 0,
                    empty_polls: &mut empty_polls,
                    had_error_note: &mut had_error_note,
                },
                true,
                true,
            );
        };
        apply(&mut state, active);
        assert!(
            state.ui.recording.is_recording(),
            "backend active confirms the recording"
        );
        let saved = BackendRecordingOutcome::saved(1, &path);
        apply(
            &mut state,
            BackendRecordingState {
                active: false,
                path: None,
                outcome: Some(saved),
            },
        );
        assert!(
            !state.ui.recording.is_active(),
            "terminal backend outcome ends the recording"
        );
        assert_eq!(
            state
                .ui
                .capture_note
                .as_ref()
                .map(crate::state::player_ui_state::CaptureNote::message),
            Some("Recording saved to Vistora Recording.mkv")
        );
        assert!(
            !state
                .ui
                .capture_note
                .as_ref()
                .is_some_and(crate::state::player_ui_state::CaptureNote::is_error)
        );

        state.ui.recording.begin_start(path.clone());
        assert!(state.ui.recording.start_succeeded(Instant::now()));
        apply(
            &mut state,
            BackendRecordingState {
                active: true,
                path: Some(path.display().to_string()),
                outcome: None,
            },
        );
        let failed = BackendRecordingOutcome {
            seq: 2,
            status: BackendRecordingOutcomeStatus::Failed,
            path: path.display().to_string(),
            note: Some("recording contained no playable media".to_string()),
        };
        state.ui.capture_note = None;
        apply(
            &mut state,
            BackendRecordingState {
                active: false,
                path: None,
                outcome: Some(failed),
            },
        );
        let note = state.ui.capture_note.as_ref().expect("failure note");
        assert!(note.is_error());
        assert_eq!(
            note.message(),
            "Couldn’t save recording: recording contained no playable media"
        );
    }

    #[test]
    fn player_shell_state_apply_snapshot_updates_tracks_chapters_and_media_info() {
        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState::default();
        let mut empty_polls = 0;
        let mut had_error_note = false;
        let snap = crate::player_snapshot::parse_player_snapshot(&serde_json::json!({
            "t": 12.0,
            "d": 100.0,
            "paused": false,
            "tracks": [{
                "id": 1, "kind": "audio", "title": "Commentary",
                "language": "eng", "codec": "ac3", "selected": true
            }],
            "chapters": [
                { "start_secs": 0.0, "title": "Opening" },
                { "start_secs": 50.0, "title": "Finale" }
            ],
            "media": { "container": "matroska", "video_codec": "h264" }
        }));

        let commands = state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                session: 0,
                empty_polls: &mut empty_polls,
                had_error_note: &mut had_error_note,
            },
            true,
            true,
        );

        assert_eq!(commands.len(), 0);
        assert_eq!(state.ui.tracks.len(), 1);
        assert_eq!(state.ui.tracks[0].codec.as_deref(), Some("ac3"));
        assert_eq!(state.ui.chapters.len(), 2);
        assert_eq!(state.ui.chapters[1].title, "Finale");
        assert_eq!(state.ui.media_info.container.as_deref(), Some("matroska"));
    }

    #[test]
    fn player_shell_state_apply_snapshot_updates_media_info_live_and_on_file_switch() {
        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState {
            media_info_available: true,
            ..PlayerUiState::default()
        };
        let mut empty_polls = 0;
        let mut had_error_note = false;
        let apply = |state: &mut crate::player_shell::PlayerShellState,
                     snapshot: &PlayerSnapshot,
                     empty_polls: &mut u32,
                     had_error_note: &mut bool| {
            state.apply_player_snapshot(
                snapshot,
                SnapshotTracker {
                    session: 0,
                    empty_polls,
                    had_error_note,
                },
                true,
                true,
            );
        };
        let first = crate::player_snapshot::parse_player_snapshot(&serde_json::json!({
            "st": 1,
            "t": 5.0,
            "d": 60.0,
            "media": {
                "container": "matroska,webm",
                "video_codec": "hevc",
                "audio_codec": "eac3",
                "dropped_frames": 0,
                "buffered_secs": 12.0,
            }
        }));
        apply(&mut state, &first, &mut empty_polls, &mut had_error_note);
        assert_eq!(
            state.ui.media_info.container.as_deref(),
            Some("matroska,webm")
        );
        assert_eq!(state.ui.media_info.dropped_frames, Some(0));

        let switching = crate::player_snapshot::parse_player_snapshot(&serde_json::json!({
            "st": 2,
            "t": 0.0,
            "d": 90.0,
            "media": {
                "container": "mp4",
                "video_codec": "h264",
                "audio_codec": "aac",
                "av_sync_secs": 0.005,
            }
        }));
        apply(
            &mut state,
            &switching,
            &mut empty_polls,
            &mut had_error_note,
        );
        assert_eq!(state.ui.media_info.container.as_deref(), Some("mp4"));
        assert_eq!(state.ui.media_info.video_codec.as_deref(), Some("h264"));
        assert_eq!(state.ui.media_info.audio_codec.as_deref(), Some("aac"));
        assert_eq!(state.ui.media_info.dropped_frames, None);
        assert_eq!(state.ui.media_info.buffered_secs, None);
        assert_eq!(state.ui.media_info.av_sync_secs, Some(0.005));

        let cleared = state.reset_session(1.0);
        assert!(cleared.is_none());
        assert_eq!(
            state.ui.media_info,
            crate::state::player_ui_state::MediaInfo::default()
        );
        assert!(!state.ui.media_info_available);
    }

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
                session: 0,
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
        let snap = PlayerSnapshot {
            duration: Some(100.0),
            ended: Some(true),
            ..snapshot_fixture(None, 0, 0.0, -1)
        };

        state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                session: 0,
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
    fn player_shell_state_apply_snapshot_live_stream_clears_buffering_without_ranges() {
        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState {
            buffering: true,
            ..PlayerUiState::default()
        };
        let mut empty_polls = 0;
        let mut had_error_note = false;
        let snap = PlayerSnapshot {
            position: Some(0.6),
            duration: Some(0.0),
            paused: Some(false),
            buffered: Some(0.0),
            ..snapshot_fixture(None, 0, 3840.0, 1)
        };

        state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                session: 0,
                empty_polls: &mut empty_polls,
                had_error_note: &mut had_error_note,
            },
            true,
            true,
        );

        assert!(state.ui.playing, "live stream is advancing");
        assert!(
            !state.ui.buffering,
            "chunked live stream has no seekable buffered ranges; playing must clear spinner"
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
                session: 0,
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
    fn player_shell_state_apply_snapshot_no_video_latches_exact_audio_only_copy() {
        use crate::services::MediaRef;
        use crate::services::playback_decision::FallbackReason;

        let apply_no_video = |play_target: &str, error_code: i64, fallback_offer: bool| {
            let mut state = player_shell_state_fixture();
            state.ui = PlayerUiState::default();
            state.player_media = Some(MediaRef {
                play_target: Some(play_target.to_string()),
                ..MediaRef::default()
            });
            let mut empty_polls = 0;
            let mut had_error_note = false;
            let snap = snapshot_fixture(Some(3.0), error_code, 0.0, 0);
            state.apply_player_snapshot(
                &snap,
                SnapshotTracker {
                    session: 0,
                    empty_polls: &mut empty_polls,
                    had_error_note: &mut had_error_note,
                },
                true,
                fallback_offer,
            );
            (state, empty_polls, had_error_note)
        };
        let expected_note =
            "The integrated player is playing audio but no video track could be decoded.";
        let expected_reason = FallbackReason::UnsupportedMedia.to_string();

        let (latched, empty_polls, had_error_note) =
            apply_no_video("https://example.com/movie.mkv", 0, true);
        assert!(!latched.ui.can_embed, "no-video media latches unsupported");
        assert_eq!(
            latched.ui.embed_note.as_deref(),
            Some(expected_note),
            "latched copy uses exact single-space user copy"
        );
        assert_eq!(
            latched.ui.fallback_reason.as_deref(),
            Some(expected_reason.as_str()),
            "unsupported reason matches the fallback reason"
        );
        assert!(latched.ui.external_allowed, "fallback offer was passed in");
        assert_eq!(latched.ui.error_note, None);
        assert_eq!(empty_polls, 0);
        assert!(!had_error_note);

        let (no_offer, _, _) = apply_no_video("https://example.com/movie.mkv", 0, false);
        assert!(!no_offer.ui.can_embed);
        assert_eq!(no_offer.ui.embed_note.as_deref(), Some(expected_note));
        assert!(!no_offer.ui.external_allowed);
        assert_eq!(no_offer.ui.fallback_reason, None);

        let (audio_only, empty_polls, had_error_note) =
            apply_no_video("https://example.com/song.flac", 0, true);
        assert!(
            audio_only.ui.can_embed,
            "audio-only target stays exempt from the no-video latch"
        );
        assert_eq!(audio_only.ui.embed_note, None);
        assert_eq!(audio_only.ui.error_note, None);
        assert_eq!(audio_only.ui.fallback_reason, None);
        assert_eq!(empty_polls, 0);
        assert!(!had_error_note);

        let (temporary, empty_polls, had_error_note) =
            apply_no_video("https://example.com/movie.mkv", 2, true);
        assert!(
            temporary.ui.can_embed,
            "temporary error does not latch unsupported failure"
        );
        assert_eq!(temporary.ui.embed_note, None);
        assert_eq!(
            temporary.ui.error_note.as_deref(),
            Some("The stream is having trouble loading\u{2026}"),
            "temporary error copy is unchanged"
        );
        assert_eq!(temporary.ui.fallback_reason, None);
        assert!(!temporary.ui.buffering);
        assert_eq!(empty_polls, 0);
        assert!(had_error_note, "temporary error note is reported");
    }

    #[test]
    fn player_shell_state_apply_snapshot_unsupported_error_latches_embed_failure() {
        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState::default();
        let mut empty_polls = 3;
        let mut had_error_note = false;
        let snap = snapshot_fixture(None, 4, 0.0, -1);

        state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                session: 0,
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

    fn progressive_timeline() -> crate::services::remux_service::progressive::ProgressiveTimeline {
        use crate::services::remux_service::hardware::GpuBackend;
        use crate::services::remux_service::progressive::{
            ProgressiveOptions, ProgressivePlan, ProgressiveTimeline,
        };
        use crate::services::remux_service::{RemuxInput, StreamMetadata};

        ProgressiveTimeline::new(
            RemuxInput::Local(std::path::PathBuf::from("/films/progressive.mkv")),
            ProgressivePlan::CopyH264,
            ProgressiveOptions::default(),
            GpuBackend::Cpu,
            StreamMetadata::default(),
        )
    }

    #[test]
    fn player_shell_state_zero_paused_false_counts_empty_and_reaches_stall_error() {
        use crate::app_helpers::STALL_POLL_THRESHOLD;

        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState {
            buffering: true,
            ..PlayerUiState::default()
        };
        let mut empty_polls = STALL_POLL_THRESHOLD - 1;
        let mut had_error_note = false;
        let snap = PlayerSnapshot {
            position: Some(0.0),
            duration: Some(0.0),
            paused: Some(false),
            buffered: Some(0.0),
            ..snapshot_fixture(None, 0, 0.0, -1)
        };

        state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                session: 0,
                empty_polls: &mut empty_polls,
                had_error_note: &mut had_error_note,
            },
            true,
            true,
        );

        assert_eq!(empty_polls, STALL_POLL_THRESHOLD);
        let note = state.ui.error_note.as_deref().expect("stall error note");
        assert!(note.contains("Still loading"), "{note}");
        assert!(!state.ui.buffering, "stall error stops buffering");
        assert!(had_error_note);
    }

    #[test]
    fn player_shell_state_progressive_loading_suppresses_stall_error() {
        use crate::app_helpers::STALL_POLL_THRESHOLD;

        let mut state = player_shell_state_fixture();
        state.ui = PlayerUiState {
            buffering: true,
            ..PlayerUiState::default()
        };
        state
            .backend
            .install_progressive_timeline(progressive_timeline());
        assert!(state.backend.progressive_awaiting_media());
        let mut empty_polls = STALL_POLL_THRESHOLD - 1;
        let mut had_error_note = false;
        let snap = PlayerSnapshot {
            position: Some(0.0),
            duration: Some(0.0),
            paused: Some(false),
            buffered: Some(0.0),
            ..snapshot_fixture(None, 0, 0.0, -1)
        };

        state.apply_player_snapshot(
            &snap,
            SnapshotTracker {
                session: 0,
                empty_polls: &mut empty_polls,
                had_error_note: &mut had_error_note,
            },
            true,
            true,
        );

        assert_eq!(empty_polls, STALL_POLL_THRESHOLD);
        assert_eq!(state.ui.error_note, None);
        assert!(state.ui.buffering, "progressive startup owns buffering");
        assert!(!had_error_note);
    }
}
