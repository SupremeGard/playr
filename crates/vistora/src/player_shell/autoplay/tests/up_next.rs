use super::*;

#[test]
fn player_shell_state_clear_autoplay_marker_only_when_not_completed() {
    let mut state = player_shell_state_fixture();
    state.autoplay_consumed_generation = Some(7);
    state.clear_autoplay_marker_if_not_completed();
    assert_eq!(state.autoplay_consumed_generation, None);

    let mut state = player_shell_state_fixture();
    state.player_completed = true;
    state.autoplay_consumed_generation = Some(7);
    state.clear_autoplay_marker_if_not_completed();
    assert_eq!(
        state.autoplay_consumed_generation,
        Some(7),
        "completed latch keeps the consumed marker"
    );
}

#[test]
fn player_shell_state_arm_up_next_play_now_clears_completed_pending_and_card() {
    use super::UpNextArm;
    let mut state = player_shell_state_fixture();
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(
        autoplay_series_ref(Some("S01E02")),
        0,
        Instant::now(),
        5,
    ));
    state.ui = player_ui_with_up_next_card("S01E02");
    let media = autoplay_series_ref(Some("S01E03"));
    assert!(
        media.play_target.is_some(),
        "fixture media carries a playable source"
    );
    let outcome = state.arm_up_next(&media, 0, true, 0);
    assert_eq!(outcome, UpNextArm::PlayNow);
    assert!(!state.player_completed, "play-now consumes the latch");
    assert!(state.up_next_pending.is_none(), "pending cleared");
    assert!(state.ui.up_next.is_none(), "card cleared");
}

#[test]
fn player_shell_state_arm_up_next_countdown_arms_pending_and_card() {
    use super::UpNextArm;
    let mut state = player_shell_state_fixture();
    state.player_completed = true;
    state.ui = PlayerUiState::default();
    let media = autoplay_series_ref(Some("S01E03"));
    let outcome = state.arm_up_next(&media, 7, true, 5);
    assert_eq!(outcome, UpNextArm::Countdown);
    assert!(
        state.player_completed,
        "latch stays set while counting down"
    );
    let pending = state
        .up_next_pending
        .as_ref()
        .expect("countdown arms a pending play");
    assert_eq!(pending.generation, 7, "pending keeps the armed generation");
    assert_eq!(pending.media, media, "pending keeps the armed media");
    let card = state.ui.up_next.as_ref().expect("countdown shows the card");
    assert_eq!(card.title, "Dark");
    assert_eq!(card.episode_label.as_deref(), Some("S01E03"));
    assert_eq!(card.remaining_secs, 5);
}

#[test]
fn player_shell_state_arm_up_next_none_leaves_state_untouched() {
    use super::UpNextArm;
    let mut state = player_shell_state_fixture();
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(
        autoplay_series_ref(Some("S01E02")),
        3,
        Instant::now(),
        5,
    ));
    state.ui = player_ui_with_up_next_card("S01E02");
    let card_before = state.ui.up_next.clone();
    let media = autoplay_series_ref(Some("S01E03"));
    let outcome = state.arm_up_next(&media, 3, false, 5);
    assert_eq!(outcome, UpNextArm::None);
    assert!(
        state.player_completed,
        "autoplay-off arm must not consume the latch"
    );
    let pending = state
        .up_next_pending
        .as_ref()
        .expect("autoplay-off arm keeps the existing pending");
    assert_eq!(pending.generation, 3);
    assert_eq!(pending.media.episode_label.as_deref(), Some("S01E02"));
    assert_eq!(
        state.ui.up_next, card_before,
        "autoplay-off arm keeps the card"
    );
}

#[test]
fn player_shell_state_tick_up_next_remaining_updates_card_and_keeps_pending() {
    let now = Instant::now();
    let mut state = player_shell_state_fixture();
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(
        autoplay_series_ref(Some("S01E03")),
        0,
        now,
        5,
    ));
    state.ui = player_ui_with_up_next_card("S01E03");
    assert_eq!(state.tick_up_next(now + Duration::from_secs(1)), None);
    assert!(
        state.up_next_pending.is_some(),
        "still counting, pending kept"
    );
    assert_eq!(
        state
            .ui
            .up_next
            .as_ref()
            .expect("card kept while counting")
            .remaining_secs,
        4,
        "1s elapsed of 5s (ceiling-rounded)"
    );
    assert!(
        state.player_completed,
        "latch stays set while counting down"
    );
}

#[test]
fn player_shell_state_tick_up_next_cancel_clears_stale_pending_and_card() {
    let now = Instant::now();
    let mut state = player_shell_state_fixture();
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(
        autoplay_series_ref(Some("S01E03")),
        0,
        now,
        5,
    ));
    state.ui = player_ui_with_up_next_card("S01E03");
    state.serve_generation = 1;
    assert_eq!(state.tick_up_next(now), None);
    assert!(state.up_next_pending.is_none(), "stale pending dropped");
    assert!(state.ui.up_next.is_none(), "stale card dropped");
}

#[test]
fn player_shell_state_tick_up_next_fire_returns_media_and_clears() {
    let now = Instant::now();
    let mut state = player_shell_state_fixture();
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(
        autoplay_series_ref(Some("S01E03")),
        0,
        now,
        5,
    ));
    state.ui = player_ui_with_up_next_card("S01E03");
    let fired = state
        .tick_up_next(now + Duration::from_secs(10))
        .expect("deadline passed, armed play fires");
    assert_eq!(fired, autoplay_series_ref(Some("S01E03")));
    assert!(state.up_next_pending.is_none(), "fired pending taken");
    assert!(state.ui.up_next.is_none(), "fired card cleared");
    assert!(!state.player_completed, "fire consumes the latch");
}

#[test]
fn player_shell_state_fire_up_next_stale_generation_drops_without_playing() {
    let mut state = player_shell_state_fixture();
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(
        autoplay_series_ref(Some("S01E03")),
        8,
        Instant::now(),
        5,
    ));
    state.ui = player_ui_with_up_next_card("S01E03");
    assert_eq!(state.fire_up_next(), None);
    assert!(state.up_next_pending.is_none(), "stale pending taken");
    assert!(state.ui.up_next.is_none(), "stale card cleared");
    assert!(
        state.player_completed,
        "stale fire leaves the completion latch unchanged"
    );
}
