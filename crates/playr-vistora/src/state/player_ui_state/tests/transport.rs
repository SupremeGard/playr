use super::*;

#[test]
fn playback_extras_drive_seek_mode_repeat_override_and_seek_step() {
    let mut state = PlayerUiState {
        preferences: PlayerPreferences {
            playback: PlaybackExtras {
                repeat: RepeatMode::File,
                exact_seek: true,
                seek_step_secs: 15,
            },
            ..PlayerPreferences::default()
        },
        ..PlayerUiState::new("Transport")
    };
    assert!(state.repeat_file_enabled());
    assert_eq!(state.seek_mode(), SeekMode::Exact);
    assert_eq!(state.seek_step_secs(), 15.0);
    assert!(!state.toggle_session_repeat_file());
    assert_eq!(state.effective_playback_extras().repeat, RepeatMode::Off);
    assert_eq!(
        state.preferences.playback.repeat,
        RepeatMode::File,
        "session toggle does not rewrite persisted defaults"
    );
    assert_eq!(
        state
            .session_overrides
            .playback
            .as_ref()
            .map(|playback| playback.seek_step_secs),
        Some(15)
    );
    assert!(state.toggle_session_repeat_file());
    assert_eq!(state.effective_playback_extras().repeat, RepeatMode::File);
    state.preferences.playback.exact_seek = false;
    state.session_overrides.playback = None;
    assert_eq!(state.seek_mode(), SeekMode::Keyframe);
}

#[test]
fn goto_time_dialog_submits_valid_errors_and_clears() {
    let mut state = PlayerUiState {
        duration_secs: 125.0,
        ..PlayerUiState::new("Go To")
    };
    state.open_goto_time();
    assert!(state.goto_time_open);
    state.goto_time_draft = "   ".to_string();
    assert_eq!(state.submit_goto_time(), Err(GoToTimeError::Empty));
    assert_eq!(
        state.goto_time_error.as_deref(),
        Some(GoToTimeError::Empty.message())
    );
    assert!(state.goto_time_open);
    state.goto_time_draft = "2:03".to_string();
    assert_eq!(state.submit_goto_time(), Ok(123.0));
    assert!(!state.goto_time_open);
    assert_eq!(state.goto_time_draft, "");
    assert_eq!(state.goto_time_error, None);

    state.open_goto_time();
    state.goto_time_draft = "2:06".to_string();
    assert_eq!(state.submit_goto_time(), Err(GoToTimeError::OutOfRange));
    assert!(state.goto_time_open);
    assert_eq!(
        state.goto_time_error.as_deref(),
        Some(GoToTimeError::OutOfRange.message())
    );
    state.close_goto_time();
    assert!(!state.goto_time_open);
    assert_eq!(state.goto_time_error, None);
}

#[test]
fn feedback_set_clear_and_timeout_helpers() {
    let mut state = PlayerUiState::new("Feedback");
    assert_eq!(state.feedback, None);
    state.set_feedback("Playback speed 2x");
    assert_eq!(
        state
            .feedback
            .as_ref()
            .map(|feedback| feedback.text.as_str()),
        Some("Playback speed 2x")
    );
    state.clear_feedback();
    assert_eq!(state.feedback, None);
    assert_eq!(feedback_duration(), std::time::Duration::from_secs(2));
    assert!(feedback_animation(true).is_none());
    assert!(feedback_animation(false).is_some());
    assert!(feedback_should_clear(4, 4));
    assert!(!feedback_should_clear(4, 5));
}
