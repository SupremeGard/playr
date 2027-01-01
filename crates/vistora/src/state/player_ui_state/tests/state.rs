use super::*;

#[test]
fn clock_is_minutes_and_seconds_under_an_hour() {
    assert_eq!(format_clock(0.0), "0:00");
    assert_eq!(format_clock(9.0), "0:09");
    assert_eq!(format_clock(59.0), "0:59");
    assert_eq!(format_clock(60.0), "1:00");
    assert_eq!(format_clock(65.0), "1:05");
    assert_eq!(format_clock(600.0), "10:00");
    assert_eq!(format_clock(3599.0), "59:59");
}

#[test]
fn clock_is_hours_minutes_and_seconds_at_an_hour() {
    assert_eq!(format_clock(3600.0), "1:00:00");
    assert_eq!(format_clock(3661.0), "1:01:01");
    assert_eq!(format_clock(36000.0), "10:00:00");
}

#[test]
fn clock_floors_sub_seconds() {
    assert_eq!(format_clock(9.9), "0:09");
    assert_eq!(format_clock(59.99), "0:59");
    assert_eq!(format_clock(3599.9), "59:59");
}

#[test]
fn subtitle_offset_steps_snaps_and_clamps() {
    use super::{format_subtitle_offset, next_subtitle_offset};
    assert_eq!(next_subtitle_offset(0.0, 0.1), 0.1);
    assert_eq!(next_subtitle_offset(0.1, 0.1), 0.2);
    assert_eq!(next_subtitle_offset(0.5, -0.1), 0.4);
    assert_eq!(next_subtitle_offset(0.0, -0.1), -0.1);
    assert_eq!(next_subtitle_offset(0.24, 0.0), 0.2);
    assert_eq!(next_subtitle_offset(0.26, 0.0), 0.3);
    assert_eq!(next_subtitle_offset(10.0, 0.1), 10.0);
    assert_eq!(next_subtitle_offset(9.95, 5.0), 10.0);
    assert_eq!(next_subtitle_offset(-10.0, -0.1), -10.0);
    assert_eq!(next_subtitle_offset(-9.95, -5.0), -10.0);
    assert_eq!(next_subtitle_offset(f64::NAN, 0.1), 0.1);
    assert_eq!(next_subtitle_offset(1.0, f64::INFINITY), 1.0);
    assert_eq!(next_subtitle_offset(-0.04, 0.0), 0.0);
    assert_eq!(format_subtitle_offset(0.0), "0.0s");
    assert_eq!(format_subtitle_offset(0.1), "+0.1s");
    assert_eq!(format_subtitle_offset(0.5), "+0.5s");
    assert_eq!(format_subtitle_offset(-1.5), "-1.5s");
    assert_eq!(format_subtitle_offset(99.0), "+10.0s");
}

#[test]
fn subtitle_size_cycles_and_defaults_are_trackless() {
    use super::next_subtitle_size;
    assert_eq!(next_subtitle_size(100), 125);
    assert_eq!(next_subtitle_size(125), 150);
    assert_eq!(next_subtitle_size(150), 100);
    assert_eq!(next_subtitle_size(0), 100);
    let state = PlayerUiState::new("Sintel");
    assert!(!state.subtitle_available);
    assert!(state.subtitles_enabled);
    assert_eq!(state.subtitle_offset_secs, 0.0);
    assert_eq!(state.subtitle_size_percent, 100);
    assert_eq!(state.subtitle_note, None);
}

#[test]
fn new_state_has_no_error_or_fallback_notes() {
    let state = PlayerUiState::new("Sintel");
    assert!(state.can_embed);
    assert_eq!(state.embed_note, None);
    assert_eq!(state.fallback_reason, None);
    assert_eq!(state.error_note, None);
    assert!(state.external_allowed);
    assert!(!state.buffering);
    assert!(!state.playing);
    let default = PlayerUiState::default();
    assert_eq!(default.fallback_reason, None);
    assert_eq!(default.error_note, None);
}

#[test]
fn latch_embed_failure_with_offer_keeps_reason_and_external_player() {
    let mut state = PlayerUiState {
        error_note: Some("temporary".to_string()),
        buffering: true,
        ..PlayerUiState::default()
    };

    state.latch_embed_failure(true, "note".to_string(), Some("reason".to_string()));

    assert!(!state.can_embed);
    assert_eq!(state.embed_note.as_deref(), Some("note"));
    assert!(state.external_allowed);
    assert_eq!(state.fallback_reason.as_deref(), Some("reason"));
    assert_eq!(state.error_note, None);
    assert!(!state.buffering);
}

#[test]
fn latch_embed_failure_without_offer_drops_reason_and_external_player() {
    let mut state = PlayerUiState {
        error_note: Some("temporary".to_string()),
        buffering: true,
        ..PlayerUiState::default()
    };

    state.latch_embed_failure(false, "note".to_string(), Some("reason".to_string()));

    assert!(!state.can_embed);
    assert_eq!(state.embed_note.as_deref(), Some("note"));
    assert!(!state.external_allowed);
    assert_eq!(state.fallback_reason, None);
    assert_eq!(state.error_note, None);
    assert!(!state.buffering);
}

#[test]
fn toggle_play_flips_playing_clears_buffering_and_returns_new_state() {
    let mut state = PlayerUiState {
        playing: false,
        buffering: true,
        ..PlayerUiState::default()
    };
    assert!(state.toggle_play());
    assert!(state.playing);
    assert!(!state.buffering);
    state.buffering = true;
    assert!(!state.toggle_play());
    assert!(!state.playing);
    assert!(!state.buffering);
}

#[test]
fn seek_to_sets_position() {
    let mut state = PlayerUiState::default();
    state.seek_to(42.5);
    assert_eq!(state.position_secs, 42.5);
}

#[test]
fn apply_volume_sets_volume_and_unmutes() {
    let mut state = PlayerUiState {
        volume: 1.0,
        muted: true,
        ..PlayerUiState::default()
    };
    state.apply_volume(0.4);
    assert_eq!(state.volume, 0.4);
    assert!(!state.muted);
}

#[test]
fn toggle_mute_flips_muted() {
    let mut state = PlayerUiState::default();
    assert!(!state.muted);
    state.toggle_mute();
    assert!(state.muted);
    state.toggle_mute();
    assert!(!state.muted);
}

#[test]
fn toggle_menu_chapter_guard_and_toggle_behavior() {
    use super::{ChapterUi, PlayerMenu};
    let mut state = PlayerUiState::default();
    assert_eq!(state.active_menu, None);
    assert_eq!(PlayerUiState::new("Sintel").active_menu, None);
    state.toggle_menu(PlayerMenu::Chapters);
    assert_eq!(
        state.active_menu, None,
        "chapters menu is a no-op without chapters"
    );
    state.toggle_menu(PlayerMenu::Tracks);
    assert_eq!(state.active_menu, Some(PlayerMenu::Tracks));
    assert!(state.is_menu_open(PlayerMenu::Tracks));
    state.toggle_menu(PlayerMenu::Chapters);
    assert_eq!(
        state.active_menu,
        Some(PlayerMenu::Tracks),
        "empty chapters guard leaves the current menu untouched"
    );
    state.toggle_menu(PlayerMenu::Tracks);
    assert_eq!(state.active_menu, None);
    assert!(!state.is_menu_open(PlayerMenu::Tracks));

    state.chapters = vec![ChapterUi {
        start_secs: 0.0,
        title: "Opening".to_string(),
    }];
    state.toggle_menu(PlayerMenu::Chapters);
    assert_eq!(state.active_menu, Some(PlayerMenu::Chapters));
    assert!(state.is_menu_open(PlayerMenu::Chapters));
    state.toggle_menu(PlayerMenu::Chapters);
    assert_eq!(state.active_menu, None);
    assert!(!state.is_menu_open(PlayerMenu::Chapters));
}

#[test]
fn toggle_menu_switches_between_menus_one_at_a_time() {
    use super::{ChapterUi, PlayerMenu};
    let mut state = PlayerUiState {
        chapters: vec![ChapterUi {
            start_secs: 0.0,
            title: "Opening".to_string(),
        }],
        ..PlayerUiState::default()
    };
    state.toggle_menu(PlayerMenu::Options);
    assert_eq!(state.active_menu, Some(PlayerMenu::Options));
    assert!(state.is_menu_open(PlayerMenu::Options));
    assert!(!state.is_menu_open(PlayerMenu::Tracks));
    assert!(!state.is_menu_open(PlayerMenu::Chapters));

    for menu in [
        PlayerMenu::Tracks,
        PlayerMenu::Chapters,
        PlayerMenu::Options,
        PlayerMenu::Tracks,
    ] {
        state.toggle_menu(menu);
        assert_eq!(state.active_menu, Some(menu));
        for other in [
            PlayerMenu::Tracks,
            PlayerMenu::Options,
            PlayerMenu::Chapters,
        ] {
            assert_eq!(state.is_menu_open(other), other == menu);
        }
    }

    state.toggle_menu(PlayerMenu::Tracks);
    assert_eq!(state.active_menu, None);
}

#[test]
fn close_menus_reports_whether_one_was_open() {
    use super::PlayerMenu;
    let mut state = PlayerUiState::default();
    assert!(!state.close_menus());
    assert_eq!(state.active_menu, None);
    state.toggle_menu(PlayerMenu::Tracks);
    assert!(state.close_menus());
    assert_eq!(state.active_menu, None);
    assert!(!state.close_menus());
}

#[test]
fn set_loop_marker_accepts_valid_and_rejects_invalid_ranges() {
    let mut state = PlayerUiState {
        position_secs: 15.0,
        duration_secs: 120.0,
        ..PlayerUiState::default()
    };
    assert_eq!(state.set_loop_marker(false), (Some(15.0), None));
    assert_eq!(state.loop_a, Some(15.0));
    assert_eq!(state.loop_b, None);
    state.position_secs = 20.0;
    assert_eq!(state.set_loop_marker(true), (Some(15.0), Some(20.0)));
    assert_eq!(state.loop_a, Some(15.0));
    assert_eq!(state.loop_b, Some(20.0));
    state.position_secs = 10.0;
    assert_eq!(state.set_loop_marker(true), (Some(15.0), Some(20.0)));
    assert_eq!(state.loop_a, Some(15.0));
    assert_eq!(state.loop_b, Some(20.0));
    state.position_secs = 25.0;
    assert_eq!(state.set_loop_marker(false), (Some(15.0), Some(20.0)));
    assert_eq!(state.loop_a, Some(15.0));
    assert_eq!(state.loop_b, Some(20.0));
}

#[test]
fn clear_loop_clears_both_markers() {
    let mut state = PlayerUiState {
        loop_a: Some(10.0),
        loop_b: Some(20.0),
        ..PlayerUiState::default()
    };
    state.clear_loop();
    assert_eq!(state.loop_a, None);
    assert_eq!(state.loop_b, None);
}

#[test]
fn clear_error_for_retry_clears_note_and_sets_buffering() {
    let mut state = PlayerUiState {
        error_note: Some("temporary".to_string()),
        buffering: false,
        ..PlayerUiState::default()
    };
    state.clear_error_for_retry();
    assert_eq!(state.error_note, None);
    assert!(state.buffering);
}

#[test]
fn seek_fraction_maps_the_middle_of_the_track() {
    assert_eq!(seek_fraction(50.0, 0.0, 100.0), Some(0.5));
    assert_eq!(seek_fraction(25.0, 0.0, 100.0), Some(0.25));
    assert_eq!(seek_fraction(0.0, 0.0, 100.0), Some(0.0));
    assert_eq!(seek_fraction(100.0, 0.0, 100.0), Some(1.0));
    assert_eq!(seek_fraction(35.0, 10.0, 100.0), Some(0.25));
}

#[test]
fn seek_fraction_clamps_outside_the_track() {
    assert_eq!(seek_fraction(-10.0, 0.0, 100.0), Some(0.0));
    assert_eq!(seek_fraction(5.0, 10.0, 100.0), Some(0.0));
    assert_eq!(seek_fraction(150.0, 0.0, 100.0), Some(1.0));
    assert_eq!(seek_fraction(210.0, 10.0, 100.0), Some(1.0));
}

#[test]
fn seek_fraction_rejects_unusable_geometry() {
    assert_eq!(seek_fraction(50.0, 0.0, 0.0), None);
    assert_eq!(seek_fraction(50.0, 0.0, -100.0), None);
    assert_eq!(seek_fraction(f32::NAN, 0.0, 100.0), None);
    assert_eq!(seek_fraction(50.0, f32::NAN, 100.0), None);
    assert_eq!(seek_fraction(50.0, 0.0, f32::NAN), None);
    assert_eq!(seek_fraction(f32::INFINITY, 0.0, 100.0), None);
    assert_eq!(seek_fraction(50.0, 0.0, f32::INFINITY), None);
}

#[test]
fn seek_target_for_fraction_scales_and_clamps() {
    assert_eq!(seek_target_for_fraction(0.0, 120.0), Some(0.0));
    assert_eq!(seek_target_for_fraction(0.5, 120.0), Some(60.0));
    assert_eq!(seek_target_for_fraction(0.25, 120.0), Some(30.0));
    assert_eq!(seek_target_for_fraction(1.0, 120.0), Some(120.0));
    assert_eq!(seek_target_for_fraction(1.5, 120.0), Some(120.0));
    assert_eq!(seek_target_for_fraction(-0.5, 120.0), Some(0.0));
}

#[test]
fn seek_target_for_fraction_rejects_unusable_input() {
    assert_eq!(seek_target_for_fraction(0.5, 0.0), None);
    assert_eq!(seek_target_for_fraction(0.5, -10.0), None);
    assert_eq!(seek_target_for_fraction(0.5, f64::NAN), None);
    assert_eq!(seek_target_for_fraction(0.5, f64::INFINITY), None);
    assert_eq!(seek_target_for_fraction(f32::NAN, 120.0), None);
    assert_eq!(seek_target_for_fraction(f32::INFINITY, 120.0), None);
}

#[test]
fn default_state_is_unseekable_and_otherwise_unchanged() {
    let state = PlayerUiState::default();
    assert_eq!(state.title, "");
    assert_eq!(state.position_secs, 0.0);
    assert_eq!(state.duration_secs, 0.0);
    assert_eq!(state.volume, 1.0);
    assert!(!state.muted);
    assert_eq!(state.chrome_progress, 1.0);
    assert_eq!(state.preferences, PlayerPreferences::default());
    assert_eq!(state.session_overrides, PlayerSessionOverrides::default());
    assert_eq!(state.tracks, Vec::new());
    assert_eq!(state.media_info, MediaInfo::default());
    assert_eq!(seek_target_for_fraction(0.5, state.duration_secs), None);
}

#[test]
fn fresh_player_state_has_no_seek_drag_and_reset_clears_it() {
    assert_eq!(PlayerUiState::new("Sintel").seek_drag, None);
    let mut state = PlayerUiState::default();
    assert_eq!(state.seek_drag, None);
    state.seek_drag = Some(SeekDragState {
        down_fraction: 0.5,
        preview_fraction: Some(0.75),
    });
    state = PlayerUiState::default();
    assert_eq!(state.seek_drag, None);
}

#[test]
fn two_titles_cannot_share_drag_state() {
    let mut a = PlayerUiState::new("Film A");
    let mut b = PlayerUiState::new("Film B");
    let outcome = reduce_seek_drag(&mut a.seek_drag, SeekDragEvent::Down(Some(0.5)), 120.0);
    assert_eq!(outcome, SeekDragOutcome::Seek(60.0));
    assert!(a.seek_drag.is_some());
    assert_eq!(b.seek_drag, None);
    let a_drag = a.seek_drag;
    assert_eq!(
        reduce_seek_drag(&mut b.seek_drag, SeekDragEvent::Move(Some(0.75)), 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(b.seek_drag, None);
    assert_eq!(a.seek_drag, a_drag);
}

#[test]
fn capture_availability_tracks_capabilities_setting_and_active_recording() {
    let mut state = PlayerUiState::new("Capture Availability");
    assert!(!state.screenshot_controls_available());
    assert!(!state.clipboard_controls_available());
    assert!(!state.recording_controls_available());

    state.capture_capabilities = CaptureCapabilities::all();
    assert!(state.screenshot_controls_available());
    assert!(state.clipboard_controls_available());
    assert!(state.recording_controls_available());

    state.preferences.capture.show_buttons = false;
    assert!(!state.screenshot_controls_available());
    assert!(!state.clipboard_controls_available());
    assert!(
        !state.recording_controls_available(),
        "idle recording controls follow show-buttons visibility"
    );

    state
        .recording
        .begin_start(std::path::PathBuf::from("/tmp/active.mkv"));
    assert!(
        state.recording_controls_available(),
        "active recording keeps its stop control even when show-buttons is off"
    );
    assert!(!state.screenshot_controls_available());
    assert!(!state.clipboard_controls_available());
    assert!(state.recording.start_succeeded(std::time::Instant::now()));
    assert!(state.recording_controls_available());
    state.recording.begin_stop();
    assert!(state.recording_controls_available());
    assert!(!state.recording.can_toggle());
    state.recording.stop_failed();
    assert!(
        !state.recording_controls_available(),
        "after stopping, recording controls hide again"
    );

    state.preferences.capture.show_buttons = true;
    assert!(state.screenshot_controls_available());
    state.can_embed = false;
    assert!(!state.screenshot_controls_available());
    assert!(!state.clipboard_controls_available());
    assert!(!state.recording_controls_available());
}
