use super::*;

#[cfg(feature = "vistora-tests")]
use gpui_kit::TestAppContext;

#[test]
fn session_watched_secs_measures_elapsed_and_never_fabricates() {
    let now = Instant::now();
    assert_eq!(watched_secs_since(None, now), 0);
    assert_eq!(
        watched_secs_since(
            Some(now.checked_sub(Duration::from_secs(90)).expect("90s ago")),
            now,
        ),
        90
    );
    assert_eq!(watched_secs_since(Some(now), now), 0);
    assert_eq!(
        watched_secs_since(Some(now + Duration::from_secs(5)), now),
        0
    );
}

#[test]
fn known_duration_secs_accepts_only_positive_finite_durations() {
    assert_eq!(known_duration_secs(3661.9), Some(3661));
    assert_eq!(known_duration_secs(0.0), None);
    assert_eq!(known_duration_secs(-5.0), None);
    assert_eq!(known_duration_secs(0.5), None);
    assert_eq!(known_duration_secs(f64::NAN), None);
    assert_eq!(known_duration_secs(f64::INFINITY), None);
}

#[test]
fn player_ctl_session_facts_none_without_media_and_snapshots_media() {
    use playr::backend::history::SubtitlePref;

    let now = Instant::now();
    let mut state = player_shell_state_fixture();
    assert!(
        state.session_facts(now).is_none(),
        "no media means no facts to record"
    );

    let mut media = MediaRef {
        title: "Dark".to_string(),
        episode_label: Some("S01E02".to_string()),
        genres: vec!["Drama".to_string(), "Sci-Fi".to_string()],
        ..MediaRef::default()
    };
    media.external_ids.tmdb = Some("1399".to_string());
    state.player_media = Some(media);
    state.player_subtitle_explicit = true;
    state.player_subtitle_lang = Some("en".to_string());
    state.player_completed = true;
    state.player_session_started_at = Some(
        now.checked_sub(Duration::from_secs(90))
            .expect("ninety seconds before now is representable"),
    );

    state.ui = PlayerUiState {
        position_secs: 65.5,
        duration_secs: 0.0,
        subtitles_enabled: true,
        ..PlayerUiState::default()
    };
    let facts = state
        .session_facts(now)
        .expect("media present yields facts");
    assert_eq!(facts.title, "Dark", "title cloned from the media");
    assert_eq!(
        facts.episode_label.as_deref(),
        Some("S01E02"),
        "episode label cloned from the media"
    );
    assert_eq!(
        facts.tmdb_id.as_deref(),
        Some("1399"),
        "tmdb id cloned from the media external ids"
    );
    assert_eq!(
        facts.genres,
        ["Drama".to_string(), "Sci-Fi".to_string()],
        "genres cloned from the media"
    );
    assert_eq!(
        facts.subtitle_pref,
        Some(SubtitlePref::Lang("en".to_string())),
        "explicit enabled subtitles with a lang record that lang"
    );
    assert_eq!(facts.position, 65, "position floors to whole seconds");
    assert_eq!(
        facts.facts,
        super::history_service::PlayFacts {
            duration_secs: None,
            completed: Some(true),
            watched_secs: 90,
        },
        "unknown duration stays absent, completion is latched, watched is elapsed"
    );
}

#[test]
fn player_ctl_session_facts_movie_records_no_episode_label_or_completion() {
    let now = Instant::now();
    let mut state = player_shell_state_fixture();
    let media = MediaRef {
        title: "Sintel".to_string(),
        genres: vec!["Fantasy".to_string()],
        ..MediaRef::default()
    };
    state.player_media = Some(media);
    state.player_session_started_at = Some(
        now.checked_sub(Duration::from_secs(45))
            .expect("45 seconds before now is representable"),
    );

    state.ui = PlayerUiState {
        position_secs: 125.5,
        duration_secs: 3661.9,
        ..PlayerUiState::default()
    };
    let facts = state
        .session_facts(now)
        .expect("media present yields facts");
    assert_eq!(facts.title, "Sintel", "movie title cloned from the media");
    assert_eq!(
        facts.episode_label, None,
        "a movie has no episode label to record"
    );
    assert_eq!(facts.tmdb_id, None, "no tmdb id on the fixture media");
    assert_eq!(facts.genres, ["Fantasy".to_string()], "genres cloned");
    assert_eq!(
        facts.subtitle_pref, None,
        "no explicit subtitle intent this session records no preference"
    );
    assert_eq!(facts.position, 125, "position floors to whole seconds");
    assert_eq!(
        facts.facts,
        super::history_service::PlayFacts {
            duration_secs: Some(3661),
            completed: None,
            watched_secs: 45,
        },
        "known duration floors, unlatched completion stays absent, watched is elapsed"
    );
}

#[test]
fn player_ctl_is_recordable_matrix() {
    let mut state = player_shell_state_fixture();
    state.ui = PlayerUiState {
        position_secs: 120.0,
        ..PlayerUiState::default()
    };
    assert!(
        !state.is_recordable(false),
        "close with neither served nor webview records nothing"
    );
    assert!(
        !state.is_recordable(true),
        "superseding without a session start records nothing"
    );

    state.served_player = Some(super::playback_service::ServeCloseHandle::none());
    state.ui.position_secs = 0.0;
    assert!(
        state.is_recordable(false),
        "close with a served session records even at position 0"
    );
    assert!(
        !state.is_recordable(true),
        "superseding a served session still needs the session start"
    );
    state.player_session_started_at = Some(Instant::now());
    assert!(
        state.is_recordable(true),
        "superseding requires (and is satisfied by) start plus served"
    );
    state.ui.position_secs = 120.0;
    assert!(
        state.is_recordable(true),
        "superseding served session with a position records"
    );

    state.served_player = None;
    assert!(
        !state.is_recordable(true),
        "superseding with a start but neither served nor webview records nothing"
    );
    assert!(
        !state.is_recordable(false),
        "close with neither served nor webview records nothing"
    );
}

#[test]
fn player_ctl_capture_and_take_return_page() {
    use crate::navigation::Page;

    let mut state = player_shell_state_fixture();
    state.capture_return_page(Page::Player);
    assert_eq!(
        state.player_return_page, None,
        "capturing the Player page is a no-op"
    );

    state.capture_return_page(Page::Details);
    assert_eq!(
        state.player_return_page,
        Some(Page::Details),
        "a non-Player page is captured as the return origin"
    );
    state.capture_return_page(Page::Player);
    assert_eq!(
        state.player_return_page,
        Some(Page::Details),
        "a Player capture keeps the preset origin"
    );

    assert_eq!(
        state.take_return_page(),
        Some(Page::Details),
        "take returns the captured origin"
    );
    assert_eq!(state.player_return_page, None, "take empties the slot");
    assert_eq!(state.take_return_page(), None, "a second take yields None");
}

#[test]
fn player_ctl_external_launch_begin_finish_cycle() {
    let mut state = player_shell_state_fixture();
    assert!(
        state.begin_external_launch(),
        "first begin claims the launch"
    );
    assert!(state.external_launch_in_progress, "begin sets the flag");
    assert!(
        !state.begin_external_launch(),
        "second begin while in flight is refused"
    );
    assert!(
        state.external_launch_in_progress,
        "refused begin leaves the flag set"
    );
    state.finish_external_launch();
    assert!(!state.external_launch_in_progress, "finish clears the flag");
    assert!(
        state.begin_external_launch(),
        "begin claims again after finish"
    );
    assert!(state.external_launch_in_progress, "re-begin sets the flag");
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn pending_serve_token_and_task_cancel_on_reset_supersede_present_and_drop(
    cx: &mut TestAppContext,
) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use crate::app_playback::test_serve;

    let reset_task = Arc::new(AtomicBool::new(false));
    let reset_cancel = super::playback_service::ServeCancel::new();
    let mut state = player_shell_state_fixture();
    state.serve_cancel = Some(reset_cancel.clone());
    state.serve_pending_task = Some(test_serve::pending_task(cx, &reset_task));
    cx.run_until_parked();
    state.reset_session(1.0);
    assert!(reset_cancel.is_cancelled(), "reset cancels pending serve");
    assert!(state.serve_cancel.is_none(), "reset clears serve token");
    assert!(
        state.serve_pending_task.is_none(),
        "reset clears task handle"
    );
    cx.run_until_parked();
    assert!(
        reset_task.load(Ordering::SeqCst),
        "reset cancels the stored pending serve task"
    );

    let supersede_task = Arc::new(AtomicBool::new(false));
    let supersede_cancel = super::playback_service::ServeCancel::new();
    state.serve_cancel = Some(supersede_cancel.clone());
    state.serve_pending_task = Some(test_serve::pending_task(cx, &supersede_task));
    cx.run_until_parked();
    state.supersede_previous();
    assert!(
        supersede_cancel.is_cancelled(),
        "supersede cancels pending serve"
    );
    assert!(state.serve_cancel.is_none(), "supersede clears serve token");
    assert!(
        state.serve_pending_task.is_none(),
        "supersede clears task handle"
    );
    cx.run_until_parked();
    assert!(
        supersede_task.load(Ordering::SeqCst),
        "supersede cancels the stored pending serve task"
    );

    let present_task = Arc::new(AtomicBool::new(false));
    let present_cancel = super::playback_service::ServeCancel::new();
    state.serve_cancel = Some(present_cancel.clone());
    state.serve_pending_task = Some(test_serve::pending_task(cx, &present_task));
    cx.run_until_parked();
    state.present_not_embeddable(&MediaRef::default(), 1.0);
    assert!(
        present_cancel.is_cancelled(),
        "present_not_embeddable cancels pending serve"
    );
    assert!(
        state.serve_cancel.is_none(),
        "present_not_embeddable clears serve token"
    );
    assert!(
        state.serve_pending_task.is_none(),
        "present_not_embeddable clears task handle"
    );
    cx.run_until_parked();
    assert!(
        present_task.load(Ordering::SeqCst),
        "present_not_embeddable cancels the stored pending serve task"
    );

    let drop_task = Arc::new(AtomicBool::new(false));
    let drop_cancel = super::playback_service::ServeCancel::new();
    {
        let mut state = player_shell_state_fixture();
        state.serve_cancel = Some(drop_cancel.clone());
        state.serve_pending_task = Some(test_serve::pending_task(cx, &drop_task));
        cx.run_until_parked();
        assert!(!drop_task.load(Ordering::SeqCst), "drop task stays live");
    }
    assert!(
        drop_cancel.is_cancelled(),
        "dropping state cancels serve token"
    );
    cx.run_until_parked();
    assert!(
        drop_task.load(Ordering::SeqCst),
        "dropping state cancels the stored pending serve task"
    );
}
