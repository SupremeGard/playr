use super::*;

#[test]
fn drag_down_seeks_immediately_and_starts_the_drag() {
    let mut active = None;
    let outcome = reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 120.0);
    assert_eq!(outcome, SeekDragOutcome::Seek(60.0));
    assert_eq!(
        active,
        Some(SeekDragState {
            down_fraction: 0.5,
            preview_fraction: None,
        })
    );
}

#[test]
fn drag_down_clamps_the_fraction_to_the_track() {
    let mut active = None;
    let outcome = reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(1.5)), 120.0);
    assert_eq!(outcome, SeekDragOutcome::Seek(120.0));
    assert_eq!(active.map(|d| d.down_fraction), Some(1.0));
    let outcome = reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(-0.5)), 120.0);
    assert_eq!(outcome, SeekDragOutcome::Seek(0.0));
    assert_eq!(active.map(|d| d.down_fraction), Some(0.0));
}

#[test]
fn drag_down_without_usable_geometry_or_duration_is_a_noop() {
    let mut active = None;
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Down(None), 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(f32::NAN)), 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 0.0),
        SeekDragOutcome::None
    );
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), f64::NAN),
        SeekDragOutcome::None
    );
    assert_eq!(active, None);
}

#[test]
fn drag_move_updates_the_preview_without_seeking() {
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
        active,
        Some(SeekDragState {
            down_fraction: 0.25,
            preview_fraction: Some(0.5),
        })
    );
}

#[test]
fn drag_move_clamps_outside_the_track() {
    let mut active = None;
    reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 120.0);
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(2.0)), 120.0),
        SeekDragOutcome::Preview(120.0)
    );
    assert_eq!(active.map(|d| d.preview_fraction), Some(Some(1.0)));
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(-1.0)), 120.0),
        SeekDragOutcome::Preview(0.0)
    );
    assert_eq!(active.map(|d| d.preview_fraction), Some(Some(0.0)));
}

#[test]
fn drag_move_without_an_active_drag_or_geometry_is_a_noop() {
    let mut active = None;
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0),
        SeekDragOutcome::None
    );
    reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
    reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Move(None), 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(active.map(|d| d.preview_fraction), Some(Some(0.5)));
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(f32::NAN)), 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(active.map(|d| d.preview_fraction), Some(Some(0.5)));
}

#[test]
fn drag_release_after_a_move_commits_once_at_the_final_fraction() {
    let mut active = None;
    reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
    reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.75)), 120.0),
        SeekDragOutcome::Seek(90.0)
    );
    assert_eq!(active, None);
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.75)), 120.0),
        SeekDragOutcome::None
    );
}

#[test]
fn drag_release_without_geometry_commits_the_last_preview() {
    let mut active = None;
    reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
    reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Up(None), 120.0),
        SeekDragOutcome::Seek(60.0)
    );
    assert_eq!(active, None);
}

#[test]
fn drag_plain_click_seeks_once_in_total() {
    let mut active = None;
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 120.0),
        SeekDragOutcome::Seek(60.0)
    );
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.5)), 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(active, None);
}

#[test]
fn drag_release_back_at_the_down_fraction_does_not_reseek() {
    let mut active = None;
    reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 120.0);
    reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.75)), 120.0);
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.5)), 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(active, None);
}

#[test]
fn drag_release_without_an_active_drag_is_a_noop() {
    let mut active = None;
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.5)), 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(active, None);
}

#[test]
fn drag_cancel_clears_the_preview_and_never_seeks() {
    let mut active = None;
    reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
    reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Cancel, 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(active, None);
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.75)), 120.0),
        SeekDragOutcome::None
    );
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.75)), 120.0),
        SeekDragOutcome::None
    );
}

#[test]
fn drag_second_down_restarts_the_drag() {
    let mut active = None;
    reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
    reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
    assert_eq!(
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.75)), 120.0),
        SeekDragOutcome::Seek(90.0)
    );
    assert_eq!(
        active,
        Some(SeekDragState {
            down_fraction: 0.75,
            preview_fraction: None,
        })
    );
}

#[test]
fn drag_display_uses_preview_for_fill_and_label() {
    let mut state = PlayerUiState::new("Sintel");
    state.position_secs = 30.0;
    state.duration_secs = 120.0;
    let drag = SeekDragState {
        down_fraction: 0.25,
        preview_fraction: Some(0.5),
    };
    assert_eq!(display_fraction(&state, Some(drag)), 0.5);
    assert_eq!(display_position_secs(&state, Some(drag)), 60.0);
    assert_eq!(
        format_clock(display_position_secs(&state, Some(drag))),
        "1:00"
    );
    assert_eq!(display_fraction(&state, None), 0.25);
    assert_eq!(display_position_secs(&state, None), 30.0);
    let pressed = SeekDragState {
        down_fraction: 0.75,
        preview_fraction: None,
    };
    assert_eq!(display_fraction(&state, Some(pressed)), 0.25);
    assert_eq!(display_position_secs(&state, Some(pressed)), 30.0);
}

#[test]
fn drag_display_falls_back_when_duration_is_unusable() {
    let mut state = PlayerUiState::new("Sintel");
    state.position_secs = 30.0;
    state.duration_secs = 0.0;
    let drag = SeekDragState {
        down_fraction: 0.25,
        preview_fraction: Some(0.5),
    };
    assert_eq!(display_fraction(&state, Some(drag)), 0.0);
    assert_eq!(display_position_secs(&state, Some(drag)), 30.0);
}
