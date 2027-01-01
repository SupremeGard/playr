use super::*;

#[test]
fn speed_cycle_table_wraps_and_restarts_on_unknown() {
    use super::next_speed;
    assert_eq!(next_speed(1.0), 1.25);
    assert_eq!(next_speed(1.25), 1.5);
    assert_eq!(next_speed(1.5), 2.0);
    assert_eq!(next_speed(2.0), 4.0);
    assert_eq!(next_speed(4.0), 8.0);
    assert_eq!(next_speed(8.0), 16.0);
    assert_eq!(next_speed(16.0), 0.25);
    assert_eq!(next_speed(0.25), 0.5);
    assert_eq!(next_speed(0.5), 0.75);
    assert_eq!(next_speed(0.75), 1.0);
    assert_eq!(next_speed(1.75), 1.0);
    assert_eq!(next_speed(0.0), 1.0);
    assert_eq!(next_speed(f32::NAN), 1.0);
}

#[test]
fn speed_label_and_clamp() {
    use super::{clamp_speed, format_speed_label};
    assert_eq!(format_speed_label(1.0), "1x");
    assert_eq!(format_speed_label(1.25), "1.25x");
    assert_eq!(format_speed_label(1.5), "1.5x");
    assert_eq!(format_speed_label(2.0), "2x");
    assert_eq!(format_speed_label(8.0), "8x");
    assert_eq!(format_speed_label(16.0), "16x");
    assert_eq!(format_speed_label(0.5), "0.5x");
    assert_eq!(clamp_speed(0.1), 0.25);
    assert_eq!(clamp_speed(9.0), 9.0);
    assert_eq!(clamp_speed(99.0), 16.0);
    assert_eq!(clamp_speed(1.25), 1.25);
    assert_eq!(clamp_speed(f32::NAN), 1.0);
}

#[test]
fn audio_track_cycle_and_label_hide_when_single_or_unknown() {
    use super::{format_audio_track_label, next_audio_track};
    assert_eq!(next_audio_track(2, Some(0)), Some(1));
    assert_eq!(next_audio_track(2, Some(1)), Some(0));
    assert_eq!(next_audio_track(3, Some(2)), Some(0));
    assert_eq!(next_audio_track(2, None), Some(0));
    assert_eq!(next_audio_track(2, Some(9)), Some(0));
    assert_eq!(next_audio_track(1, Some(0)), None);
    assert_eq!(next_audio_track(0, None), None);
    assert_eq!(next_audio_track(-1, None), None);
    assert_eq!(format_audio_track_label(2, Some(0)).as_deref(), Some("1/2"));
    assert_eq!(format_audio_track_label(2, Some(1)).as_deref(), Some("2/2"));
    assert_eq!(format_audio_track_label(3, None).as_deref(), Some("?/3"));
    assert_eq!(format_audio_track_label(1, Some(0)), None);
    assert_eq!(format_audio_track_label(-1, None), None);
    assert_eq!(format_audio_track_label(0, None), None);
}

#[test]
fn new_state_defaults_for_speed_audio_and_episode_nav() {
    let state = PlayerUiState::new("Sintel");
    assert_eq!(state.speed, 1.0);
    assert_eq!(state.audio_track_count, -1);
    assert_eq!(state.audio_active, None);
    assert!(!state.has_next_episode);
    assert!(!state.has_prev_episode);
    assert_eq!(state.episode_label, None);
    let default = PlayerUiState::default();
    assert_eq!(default.speed, 1.0);
    assert_eq!(default.audio_track_count, -1);
    assert!(!default.has_next_episode);
    assert!(!default.has_prev_episode);
    assert_eq!(default.episode_label, None);
}

#[test]
fn up_next_card_defaults_absent_and_labels_the_countdown() {
    use super::{PlayerCommand, UpNextCard, up_next_label};
    let state = PlayerUiState::new("Sintel");
    assert_eq!(state.up_next, None);
    assert_ne!(PlayerCommand::CancelUpNext, PlayerCommand::PlayUpNextNow);
    let card = UpNextCard {
        title: "Dark".to_string(),
        episode_label: Some("S01E03".to_string()),
        remaining_secs: 10,
    };
    assert_eq!(up_next_label(&card), "Up next: Dark · S01E03 — 10s");
    let bare = UpNextCard {
        title: "Dark".to_string(),
        episode_label: None,
        remaining_secs: 0,
    };
    assert_eq!(up_next_label(&bare), "Up next: Dark — 0s");
}

#[test]
fn seek_controls_enabled_requires_embed_and_known_duration() {
    use super::{duration_known, seek_controls_enabled};
    let mut state = PlayerUiState::new("Sintel");
    assert!(!seek_controls_enabled(&state), "unknown duration");
    assert!(!duration_known(0.0));
    assert!(!duration_known(f64::NAN));
    assert!(!duration_known(f64::INFINITY));
    assert!(!duration_known(-5.0));
    assert!(duration_known(0.5));
    state.duration_secs = 120.0;
    assert!(seek_controls_enabled(&state));
    state.can_embed = false;
    assert!(!seek_controls_enabled(&state), "not embeddable");
    state.can_embed = true;
    state.duration_secs = f64::NAN;
    assert!(!seek_controls_enabled(&state));
    state.duration_secs = f64::INFINITY;
    assert!(!seek_controls_enabled(&state));
}

#[test]
fn mini_seek_drag_reuses_the_full_player_reducer() {
    let mut active = None;
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0),
        SeekDragOutcome::Seek(30.0)
    );
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0),
        SeekDragOutcome::Preview(60.0)
    );
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.75)), 120.0),
        SeekDragOutcome::Seek(90.0)
    );
    assert_eq!(active, None);
}

#[test]
fn extra_shortcut_volume_and_digit_seek_math() {
    use super::{digit_seek_fraction, percent_seek_target, volume_after_step};
    assert!((volume_after_step(0.5, 0.1) - 0.6).abs() < 1e-6);
    assert!((volume_after_step(0.5, -0.1) - 0.4).abs() < 1e-6);
    assert_eq!(volume_after_step(0.95, 0.1), 1.0);
    assert_eq!(volume_after_step(0.05, -0.1), 0.0);
    assert_eq!(volume_after_step(f32::NAN, 0.1), 0.1);
    assert_eq!(volume_after_step(0.5, f32::INFINITY), 0.5);
    assert_eq!(digit_seek_fraction(1), Some(0.1));
    assert_eq!(digit_seek_fraction(5), Some(0.5));
    assert_eq!(digit_seek_fraction(9), Some(0.9));
    assert_eq!(digit_seek_fraction(0), None);
    assert_eq!(digit_seek_fraction(10), None);
    assert_eq!(percent_seek_target(5, 120.0), Some(60.0));
    assert!((percent_seek_target(1, 120.0).unwrap() - 12.0).abs() < 1e-4);
    assert!((percent_seek_target(9, 120.0).unwrap() - 108.0).abs() < 1e-4);
    assert_eq!(percent_seek_target(5, 0.0), None);
    assert_eq!(percent_seek_target(5, f64::NAN), None);
    assert_eq!(percent_seek_target(5, f64::INFINITY), None);
    assert_eq!(percent_seek_target(0, 120.0), None);
}

#[test]
fn chapter_prev_next_navigation_math() {
    use super::{ChapterUi, next_chapter_target, prev_chapter_target};
    let chapters = vec![
        ChapterUi {
            start_secs: 0.0,
            title: "Opening".to_string(),
        },
        ChapterUi {
            start_secs: 600.0,
            title: "Main".to_string(),
        },
        ChapterUi {
            start_secs: 1200.0,
            title: "Finale".to_string(),
        },
    ];
    assert_eq!(prev_chapter_target(&chapters, 650.0), Some(600.0));
    assert_eq!(prev_chapter_target(&chapters, 602.0), Some(0.0));
    assert_eq!(prev_chapter_target(&chapters, 600.0), Some(0.0));
    assert_eq!(prev_chapter_target(&chapters, 2.0), Some(0.0));
    assert_eq!(prev_chapter_target(&chapters, 0.0), Some(0.0));
    assert_eq!(prev_chapter_target(&chapters, 1300.0), Some(1200.0));
    assert_eq!(next_chapter_target(&chapters, 0.0), Some(600.0));
    assert_eq!(next_chapter_target(&chapters, 599.0), Some(600.0));
    assert_eq!(next_chapter_target(&chapters, 600.0), Some(1200.0));
    assert_eq!(next_chapter_target(&chapters, 1200.0), None);
    assert_eq!(next_chapter_target(&chapters, 1300.0), None);
    assert_eq!(prev_chapter_target(&[], 10.0), None);
    assert_eq!(next_chapter_target(&[], 10.0), None);
    let offset = vec![ChapterUi {
        start_secs: 10.0,
        title: "Late".to_string(),
    }];
    assert_eq!(prev_chapter_target(&offset, 5.0), Some(10.0));
    assert_eq!(next_chapter_target(&offset, 5.0), Some(10.0));
    let state = PlayerUiState::new("Sintel");
    assert_eq!(state.chapters, Vec::<ChapterUi>::new());
    assert_eq!(state.active_menu, None);
}

#[test]
fn ab_loop_crossing_detection() {
    use super::ab_loop_target;
    assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 19.9), None);
    assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 10.0), None);
    assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 20.0), Some(10.0));
    assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 25.0), Some(10.0));
    assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 5.0), None);
    assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 0.0), None);
    assert_eq!(ab_loop_target(None, Some(20.0), 25.0), None);
    assert_eq!(ab_loop_target(Some(10.0), None, 25.0), None);
    assert_eq!(ab_loop_target(None, None, 25.0), None);
    assert_eq!(ab_loop_target(Some(20.0), Some(10.0), 25.0), None);
    assert_eq!(ab_loop_target(Some(10.0), Some(10.0), 10.0), None);
    assert_eq!(ab_loop_target(Some(10.0), Some(20.0), f64::NAN), None);
    assert_eq!(ab_loop_target(Some(f64::NAN), Some(20.0), 25.0), None);
}

#[test]
fn ab_marker_setting_rejects_invalid_ranges() {
    use super::ab_marker_after_set;
    assert_eq!(
        ab_marker_after_set(None, None, 15.0, 120.0, false),
        (Some(15.0), None)
    );
    assert_eq!(
        ab_marker_after_set(None, None, 130.0, 120.0, false),
        (Some(120.0), None)
    );
    assert_eq!(
        ab_marker_after_set(None, None, -5.0, 120.0, false),
        (None, None)
    );
    assert_eq!(
        ab_marker_after_set(None, None, f64::NAN, 120.0, false),
        (None, None)
    );
    assert_eq!(
        ab_marker_after_set(None, None, 15.0, 0.0, false),
        (Some(15.0), None)
    );
    assert_eq!(
        ab_marker_after_set(Some(10.0), None, 20.0, 120.0, true),
        (Some(10.0), Some(20.0))
    );
    assert_eq!(
        ab_marker_after_set(Some(10.0), None, 10.0, 120.0, true),
        (Some(10.0), None)
    );
    assert_eq!(
        ab_marker_after_set(Some(10.0), None, 5.0, 120.0, true),
        (Some(10.0), None)
    );
    assert_eq!(
        ab_marker_after_set(None, None, 20.0, 120.0, true),
        (None, Some(20.0))
    );
    assert_eq!(
        ab_marker_after_set(None, Some(20.0), 15.0, 120.0, false),
        (Some(15.0), Some(20.0))
    );
    assert_eq!(
        ab_marker_after_set(None, Some(20.0), 20.0, 120.0, false),
        (None, Some(20.0))
    );
    assert_eq!(
        ab_marker_after_set(None, Some(20.0), 25.0, 120.0, false),
        (None, Some(20.0))
    );
    assert_eq!(
        ab_marker_after_set(Some(10.0), Some(20.0), 12.0, 120.0, false),
        (Some(12.0), Some(20.0))
    );
    assert_eq!(
        ab_marker_after_set(Some(10.0), Some(20.0), 18.0, 120.0, true),
        (Some(10.0), Some(18.0))
    );
}

#[test]
fn seek_preview_text_formats_time_and_optional_chapter() {
    use super::{ChapterUi, seek_preview_text};
    let state = PlayerUiState {
        chapters: vec![
            ChapterUi {
                start_secs: 0.0,
                title: "Opening".to_string(),
            },
            ChapterUi {
                start_secs: 120.0,
                title: "  Act Two  ".to_string(),
            },
        ],
        ..PlayerUiState::default()
    };
    assert_eq!(seek_preview_text(&state, 150.0, true), "2:30 · Act Two");
    assert_eq!(seek_preview_text(&state, 150.0, false), "2:30");
    assert_eq!(seek_preview_text(&state, 30.0, true), "0:30 · Opening");
    assert_eq!(
        seek_preview_text(&PlayerUiState::default(), f64::NAN, true),
        "0:00"
    );
}

#[test]
fn clock_clamps_unusable_input_to_zero() {
    assert_eq!(format_clock(-1.0), "0:00");
    assert_eq!(format_clock(f64::NAN), "0:00");
    assert_eq!(format_clock(f64::INFINITY), "0:00");
    assert_eq!(format_clock(f64::NEG_INFINITY), "0:00");
}
