use super::super::super::services::{player_html, player_subtitle};
use super::*;

#[test]
fn player_shell_state_finish_embedded_start_applies_some_params_and_resets_marks() {
    let now = Instant::now();
    let mut state = player_shell_state_fixture();
    state.last_esc_seq = 3;
    state.last_fs_seq = 4;
    state.last_spd_seq = 5;
    state.last_nxt_seq = 6;
    state.last_prv_seq = 7;
    state.last_menu_event_id = 9;
    state.last_ipc_at = Some((1, now));
    state.last_back_at = Some(now);
    state.last_fullscreen_at = Some(now);
    state.last_cycle_speed_at = Some(now);
    state.last_episode_nav_at = Some(now);
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
    state.player_prefs_apply_stage = 2;
    state.player_rate = 9.9;
    state.player_subtitle_lang = Some("en".to_string());
    state.player_subtitle_explicit = true;
    state.player_audio_track_seed_pending = false;
    state.pending_resume_secs = None;
    state.player_session_started_at = None;

    state.finish_embedded_start(true, Some("fr".to_string()), 1.25, Some(42.0));

    assert!(
        state.player_audio_track_seed_pending,
        "audio seed pending param applied"
    );
    assert_eq!(
        state.player_subtitle_lang,
        Some("fr".to_string()),
        "subtitle lang param applied"
    );
    assert!(
        !state.player_subtitle_explicit,
        "subtitle explicit cleared for the fresh session"
    );
    assert_eq!(state.last_esc_seq, 0, "last_esc_seq re-baselined");
    assert_eq!(state.last_fs_seq, 0, "last_fs_seq re-baselined");
    assert_eq!(state.last_spd_seq, 0, "last_spd_seq re-baselined");
    assert_eq!(state.last_nxt_seq, 0, "last_nxt_seq re-baselined");
    assert_eq!(state.last_prv_seq, 0, "last_prv_seq re-baselined");
    assert_eq!(
        state.last_menu_event_id, 0,
        "last_menu_event_id re-baselined"
    );
    assert!(!state.player_completed, "completion latch cleared");
    assert!(state.up_next_pending.is_none(), "up-next pending cleared");
    assert!(
        state.player_session_started_at.is_some(),
        "session start stamped"
    );
    assert_eq!(state.player_rate, 1.25, "rate param applied");
    assert!(state.last_ipc_at.is_none(), "ipc dedup record cleared");
    assert!(state.last_back_at.is_none(), "back debounce cleared");
    assert!(
        state.last_fullscreen_at.is_none(),
        "fullscreen debounce cleared"
    );
    assert!(
        state.last_cycle_speed_at.is_none(),
        "cycle-speed debounce cleared"
    );
    assert!(
        state.last_episode_nav_at.is_none(),
        "episode-nav debounce cleared"
    );
    assert_eq!(state.player_prefs_apply_stage, 1, "prefs stage armed");
    assert_eq!(
        state.pending_resume_secs,
        Some(42.0),
        "pending resume param applied"
    );
}

#[test]
fn player_shell_state_finish_embedded_start_applies_none_params_and_clears_old_values() {
    let now = Instant::now();
    let mut state = player_shell_state_fixture();
    state.last_esc_seq = 3;
    state.last_fs_seq = 4;
    state.last_spd_seq = 5;
    state.last_nxt_seq = 6;
    state.last_prv_seq = 7;
    state.last_menu_event_id = 9;
    state.last_ipc_at = Some((1, now));
    state.last_back_at = Some(now);
    state.last_fullscreen_at = Some(now);
    state.last_cycle_speed_at = Some(now);
    state.last_episode_nav_at = Some(now);
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
    state.player_prefs_apply_stage = 2;
    state.player_rate = 9.9;
    state.player_subtitle_lang = Some("en".to_string());
    state.player_subtitle_explicit = true;
    state.player_audio_track_seed_pending = true;
    state.pending_resume_secs = Some(99.0);
    state.player_session_started_at = None;

    state.finish_embedded_start(false, None, 2.5, None);

    assert!(
        !state.player_audio_track_seed_pending,
        "audio seed pending param applied"
    );
    assert!(
        state.player_subtitle_lang.is_none(),
        "subtitle lang param applied"
    );
    assert!(
        !state.player_subtitle_explicit,
        "subtitle explicit cleared for the fresh session"
    );
    assert_eq!(
        (
            state.last_esc_seq,
            state.last_fs_seq,
            state.last_spd_seq,
            state.last_nxt_seq,
            state.last_prv_seq,
            state.last_menu_event_id
        ),
        (0, 0, 0, 0, 0, 0),
        "gesture counters re-baselined"
    );
    assert!(!state.player_completed, "completion latch cleared");
    assert!(state.up_next_pending.is_none(), "up-next pending cleared");
    assert!(
        state.player_session_started_at.is_some(),
        "session start stamped"
    );
    assert_eq!(state.player_rate, 2.5, "rate param applied");
    assert!(state.last_ipc_at.is_none(), "ipc dedup record cleared");
    assert!(state.last_back_at.is_none(), "back debounce cleared");
    assert!(
        state.last_fullscreen_at.is_none(),
        "fullscreen debounce cleared"
    );
    assert!(
        state.last_cycle_speed_at.is_none(),
        "cycle-speed debounce cleared"
    );
    assert!(
        state.last_episode_nav_at.is_none(),
        "episode-nav debounce cleared"
    );
    assert_eq!(state.player_prefs_apply_stage, 1, "prefs stage armed");
    assert!(
        state.pending_resume_secs.is_none(),
        "pending resume param applied"
    );
}

#[test]
fn player_shell_state_cleanup_tracked_remux_deletes_file_and_clears_path() {
    let dir = super::remux_service::create_remux_dir().expect("create remux temp dir");
    let path = super::remux_service::remux_output_path(
        std::path::Path::new("/films/cleanup-test.mkv"),
        &dir,
    );
    std::fs::write(&path, b"remuxed").expect("write tracked remux output");
    assert!(path.exists(), "tracked remux output exists before cleanup");

    let mut state = player_shell_state_fixture();
    state.remuxed_player_path = Some(path.clone());
    state.progressive_monitor_task = Some(gpui_kit::Task::ready(()));
    state.cleanup_tracked_remux();

    assert!(!path.exists(), "tracked remux output deleted");
    assert!(!dir.exists(), "tracked remux session dir deleted");
    assert!(
        state.remuxed_player_path.is_none(),
        "tracked remux path cleared"
    );
    assert!(
        state.progressive_monitor_task.is_none(),
        "progressive monitor task cleared"
    );
    state.cleanup_tracked_remux();
    assert!(state.remuxed_player_path.is_none());
}

#[test]
fn player_shell_state_cleanup_tracked_remux_cancels_active_job() {
    let mut state = player_shell_state_fixture();
    let cancel = super::remux_service::RemuxCancel::new();
    state.remux_cancel = Some(cancel.clone());
    assert!(!cancel.is_cancelled(), "fresh remux token active");
    state.cleanup_tracked_remux();
    assert!(cancel.is_cancelled(), "cleanup cancels the active remux");
    assert!(state.remux_cancel.is_none(), "active token cleared");
}

#[test]
fn player_shell_state_cleanup_tracked_player_html_deletes_file_and_clears_path() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let path = std::env::temp_dir().join(format!(
        "playr-player-html-cleanup-test-{}-{stamp}.html",
        std::process::id()
    ));
    std::fs::write(&path, b"<html></html>").expect("write tracked player html");
    assert!(path.exists(), "tracked player html exists before cleanup");

    let mut state = player_shell_state_fixture();
    state.tracked_player_html_path = Some(path.clone());
    let taken = state
        .take_tracked_player_html()
        .expect("tracked temp html path returned for off-thread cleanup");
    assert_eq!(
        taken, path,
        "the temp file path is handed to the background task"
    );
    assert!(
        state.tracked_player_html_path.is_none(),
        "tracked player html path cleared"
    );
    player_html::cleanup_player_html_file(&taken);
    assert!(!path.exists(), "tracked player html deleted");
    assert!(
        state.take_tracked_player_html().is_none(),
        "repeat take is a no-op"
    );
    let outside = std::path::PathBuf::from("/definitely-not-temp/player.html");
    state.tracked_player_html_path = Some(outside);
    assert!(
        state.take_tracked_player_html().is_none(),
        "only temp-dir player html files are cleanup candidates"
    );
    assert!(
        state.tracked_player_html_path.is_none(),
        "cleared even when refused"
    );
}

#[test]
fn player_shell_state_cleanup_tracked_player_subtitle_deletes_file_and_clears_path() {
    let path = player_subtitle::player_subtitle_path();
    player_subtitle::write_player_subtitle(&path, "WEBVTT\n").expect("write tracked subtitle");
    assert!(path.exists(), "tracked subtitle exists before cleanup");

    let mut state = player_shell_state_fixture();
    state.tracked_player_subtitle_path = Some(path.clone());
    let taken = state
        .take_tracked_player_subtitle()
        .expect("tracked temp subtitle path returned for off-thread cleanup");
    assert_eq!(
        taken, path,
        "the temp subtitle path is handed to the background task"
    );
    assert!(
        state.tracked_player_subtitle_path.is_none(),
        "tracked player subtitle path cleared"
    );
    player_subtitle::cleanup_player_subtitle_file(&taken);
    assert!(!path.exists(), "tracked player subtitle deleted");
    assert!(
        state.take_tracked_player_subtitle().is_none(),
        "repeat take is a no-op"
    );
    let outside = std::path::PathBuf::from("/definitely-not-temp/player.vtt");
    state.tracked_player_subtitle_path = Some(outside);
    assert!(
        state.take_tracked_player_subtitle().is_none(),
        "only temp-dir player subtitle files are cleanup candidates"
    );
    assert!(
        state.tracked_player_subtitle_path.is_none(),
        "cleared even when refused"
    );
}

#[test]
fn player_shell_state_present_not_embeddable_applies_sequence_and_bumps_generation_once() {
    let now = Instant::now();
    let mut state = player_shell_state_fixture();
    state.serve_generation = 5;
    state.player_poll_task = Some(gpui_kit::Task::ready(()));
    state.player_polling = true;
    state.player_ipc_task = Some(gpui_kit::Task::ready(()));
    let serve_cancel = super::playback_service::ServeCancel::new();
    state.serve_cancel = Some(serve_cancel.clone());
    state.serve_pending_task = Some(gpui_kit::Task::ready(()));
    state.player_media = Some(MediaRef::default());
    state.player_completed = true;
    state.up_next_pending = Some(super::UpNextPending::new(MediaRef::default(), 5, now, 10));
    state.player_session_started_at = Some(now);
    state.player_rate = 9.9;
    state.player_subtitle_lang = Some("en".to_string());
    state.player_subtitle_explicit = true;
    state.player_prefs_apply_stage = 2;
    state.autoplay_consumed_generation = Some(5);
    state.last_esc_seq = 3;
    state.last_menu_event_id = 8;
    let speed_generation = state
        .speed_hold
        .press(super::HoldInput::Key("k".to_string()))
        .expect("speed hold press");
    assert!(state.speed_hold.engage(speed_generation, 1.5));
    let (served, served_closed) = super::playback_service::ServeCloseHandle::tracked_for_test();
    state.served_player = Some(served);
    state.served_live_stats = Some(std::sync::Arc::new(std::sync::Mutex::new(None)));

    let media = MediaRef {
        title: "Not Embeddable".to_string(),
        ..MediaRef::default()
    };
    state.present_not_embeddable(&media, 1.25);

    assert_eq!(served_closed.try_recv(), Ok(()), "served handle closed");
    assert!(state.served_player.is_none(), "served player cleared");
    assert!(state.served_live_stats.is_none(), "live stats cleared");
    assert_eq!(state.serve_generation, 6, "generation bumps exactly once");
    assert!(!state.player_polling, "polling cleared");
    assert!(state.player_poll_task.is_none(), "poll task cleared");
    assert!(state.player_ipc_task.is_none(), "ipc task cleared");
    assert!(serve_cancel.is_cancelled(), "pending serve token cancelled");
    assert!(state.serve_cancel.is_none(), "serve cancel token cleared");
    assert!(
        state.serve_pending_task.is_none(),
        "pending serve task cleared"
    );
    assert!(!state.backend.is_mounted(), "webview cleared");
    let presented = state
        .player_media
        .as_ref()
        .expect("presented media is stored");
    assert_eq!(
        presented.title, "Not Embeddable",
        "presented media title kept"
    );
    assert!(!state.player_completed, "completed cleared");
    assert!(state.up_next_pending.is_none(), "up-next pending cleared");
    assert!(
        state.player_session_started_at.is_none(),
        "session start cleared"
    );
    assert_eq!(state.player_rate, 1.25, "rate param applied");
    assert!(
        state.player_subtitle_lang.is_none(),
        "subtitle lang cleared"
    );
    assert!(!state.player_subtitle_explicit, "subtitle explicit cleared");
    assert!(!state.speed_hold.is_active(), "speed hold cleared");
    assert_eq!(state.player_prefs_apply_stage, 2, "prefs stage untouched");
    assert_eq!(
        state.autoplay_consumed_generation,
        Some(5),
        "autoplay marker untouched"
    );
    assert_eq!(state.last_esc_seq, 3, "gesture baseline untouched");
    assert_eq!(state.last_menu_event_id, 8, "menu event baseline untouched");
}

#[test]
fn player_shell_state_cleanup_paths_drop_source_proxy() {
    let mut cleaned = player_shell_state_fixture();
    cleaned.source_proxy = Some(
        crate::services::range_proxy::RangeProxySession::start(1024)
            .expect("start cleanup proxy fixture"),
    );
    cleaned.cleanup_tracked_remux();
    assert!(cleaned.source_proxy.is_none(), "cleanup drops source proxy");

    let mut superseded = player_shell_state_fixture();
    superseded.source_proxy = Some(
        crate::services::range_proxy::RangeProxySession::start(1024)
            .expect("start supersede proxy fixture"),
    );
    let _ = superseded.supersede_previous();
    assert!(
        superseded.source_proxy.is_none(),
        "supersede drops source proxy"
    );

    let mut presented = player_shell_state_fixture();
    presented.source_proxy = Some(
        crate::services::range_proxy::RangeProxySession::start(1024)
            .expect("start not-embeddable proxy fixture"),
    );
    presented.present_not_embeddable(&MediaRef::default(), 1.0);
    assert!(
        presented.source_proxy.is_none(),
        "not-embeddable presentation drops source proxy"
    );
}

#[test]
fn install_source_proxy_replaces_existing_session() {
    let mut state = player_shell_state_fixture();
    state.install_source_proxy(
        crate::services::range_proxy::RangeProxySession::start(1024)
            .expect("start old proxy fixture"),
    );
    assert!(state.source_proxy.is_some());
    state.install_source_proxy(
        crate::services::range_proxy::RangeProxySession::start(1024)
            .expect("start new proxy fixture"),
    );
    assert!(state.source_proxy.is_some());
}

#[test]
fn serve_generation_current_only_when_unchanged() {
    assert!(serve_generation_is_current(0, 0));
    assert!(serve_generation_is_current(7, 7));
    assert!(serve_generation_is_current(u64::MAX, u64::MAX));
    assert!(!serve_generation_is_current(7, 8));
    assert!(!serve_generation_is_current(8, 7));
    assert!(!serve_generation_is_current(0, u64::MAX));
}
