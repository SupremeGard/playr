use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, TestAppContext};

use crate::app::VistoraView;
use crate::app_helpers::StatusKind;
use crate::app_profiles::test_support::{open_shell, open_shell_with, profile_ctx};
use crate::components::states::LoadState;
use crate::navigation::Quit;
use crate::pages::settings::ProfileAction;
use crate::services::playback_service;
use crate::services::profile::settings_service;
use crate::services::profile_service::{self, Avatar};
use crate::services::{ExternalIds, MediaKind, MediaRef, history_service, watchlist_service};
use crate::state::player_ui_state::PlayerUiState;

fn live_media() -> MediaRef {
    MediaRef {
        id: "movie-live-session".to_string(),
        title: "Live Session Film".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("Live Session Film".to_string()),
        genres: vec!["Drama".to_string()],
        ..MediaRef::default()
    }
}

fn install_live_served_session(view: &mut VistoraView) {
    let started = Instant::now()
        .checked_sub(Duration::from_secs(30))
        .expect("30s before now");
    view.player_ctl.player_media = Some(live_media());
    view.player_ctl.served_player = Some(playback_service::ServeCloseHandle::none());
    view.player_ctl.backend.detach_surface();
    view.player_ctl.player_session_started_at = Some(started);
    view.player_ctl.player_completed = false;
    view.player_ctl.ui = PlayerUiState {
        title: "Live Session Film".to_string(),
        can_embed: true,
        playing: true,
        position_secs: 125.0,
        duration_secs: 3600.0,
        volume: 0.35,
        muted: true,
        ..PlayerUiState::default()
    };
}

fn assert_recorded_once(root: &std::path::Path) {
    let ctx = profile_ctx(root);
    let history = history_service::list_recent(&ctx);
    assert_eq!(
        history.len(),
        1,
        "live session records exactly one history row"
    );
    let row = &history[0];
    assert_eq!(row.title, "Live Session Film");
    assert_eq!(
        row.position_secs,
        Some(125),
        "current position is persisted"
    );
    assert_eq!(row.duration_secs, Some(3600));
    assert_eq!(row.play_count, 1, "the session is recorded once");
    assert!(
        row.watched_secs >= 30,
        "session elapsed time is recorded: {}",
        row.watched_secs
    );
    let settings = settings_service::load(&ctx);
    assert!(
        (settings.player_volume - 0.35).abs() < 1e-6,
        "volume persists: {}",
        settings.player_volume
    );
    assert!(settings.player_muted, "muted persists");
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn quit_records_live_session_facts_and_volume_once(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            install_live_served_session(view);
            let quit = Quit;
            view.on_quit(&quit, window, cx);
            view.on_quit(&quit, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_recorded_once(&root);
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn quit_records_torrent_identity_resume_alongside_history(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let infohash = "b".repeat(40);
    let media = MediaRef {
        title: "Re-downloaded Film".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("/tmp/new-folder/Movie.mkv".to_string()),
        external_ids: ExternalIds {
            infohash: Some(infohash.clone()),
            ..Default::default()
        },
        torrent_file_index: Some(4),
        available: true,
        ..MediaRef::default()
    };
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            install_live_served_session(view);
            view.player_ctl.player_media = Some(media);
            let quit = Quit;
            view.on_quit(&quit, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let ctx = profile_ctx(&root);
    let history = history_service::list_recent(&ctx);
    assert_eq!(history.len(), 1, "history play recorded once");
    assert_eq!(history[0].title, "Re-downloaded Film");
    assert_eq!(history[0].position_secs, Some(125));
    let key = history_service::TorrentResumeKey::new(&infohash, 4).expect("torrent key");
    let persisted = history_service::load_viewing_resume(&ctx);
    assert_eq!(
        history_service::resolve_viewing_resume(&persisted, Some(&key), || None),
        Some(125),
        "torrent-identity resume survives persistence"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let moved = MediaRef {
            title: "New Folder Title".to_string(),
            play_target: Some("/another/download/folder/Movie.mkv".to_string()),
            external_ids: ExternalIds {
                infohash: Some(infohash.to_uppercase()),
                ..Default::default()
            },
            torrent_file_index: Some(4),
            ..MediaRef::default()
        };
        assert_eq!(
            view.history_ctl.resume_position_for_media(&moved),
            Some(125),
            "re-downloaded file in a new folder restores the viewing position"
        );
    });
}

fn install_pending_or_failed_serve(view: &mut VistoraView) {
    view.player_ctl.player_media = Some(live_media());
    view.player_ctl.served_player = None;
    view.player_ctl.backend.detach_surface();
    view.player_ctl.player_session_started_at = None;
    view.player_ctl.ui.position_secs = 125.0;
    view.player_ctl.ui.error_note = Some("serve failed".to_string());
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn quit_with_pending_or_failed_serve_records_nothing(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            install_pending_or_failed_serve(view);
            let quit = Quit;
            view.on_quit(&quit, window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    let ctx = profile_ctx(&root);
    assert!(
        history_service::list_recent(&ctx).is_empty(),
        "pending/failed serve must not record history"
    );
    assert!(
        !ctx.history_path().exists(),
        "pending/failed serve must not create the history file"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profile_switch_with_pending_or_failed_serve_records_nothing(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_alice);
    let root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            install_pending_or_failed_serve(view);
            view.handle_profile_action(ProfileAction::Switch("alice".to_string()), window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    let ctx = profile_ctx(&root);
    assert!(
        history_service::list_recent(&ctx).is_empty(),
        "pending/failed serve must not record history on switch"
    );
    assert!(
        !ctx.history_path().exists(),
        "pending/failed serve must not create history on switch"
    );
    assert_eq!(
        settings_service::load_for_boot(Some(&root))
            .expect("boot after switch")
            .profile,
        "alice"
    );
}

fn seed_alice(root: &std::path::Path) {
    profile_service::create(Some(root), "alice", "Alice", Avatar::Orbit).expect("seed alice");
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn watchlist_write_failure_reports_error_status(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let watchlist_path = harness
        .state_root()
        .join("playr")
        .join("vistora-watchlist.json");
    std::fs::create_dir_all(&watchlist_path).expect("block watchlist file with directory");
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.toggle_watchlist(&live_media(), cx);
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let status = harness
            .view
            .read(cx)
            .status
            .clone()
            .expect("watchlist failure reports a status");
        assert_eq!(status.kind, StatusKind::Error);
        let detail = status
            .text
            .strip_prefix("Couldn’t update watchlist: ")
            .expect("watchlist failure uses the persistence error prefix");
        assert!(!detail.is_empty(), "watchlist failure includes detail");
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn hidden_watchlist_toggle_is_refused_without_persisting_or_false_status(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let hidden = MediaRef {
        title: "Hot.Porn.Stars.XXX.2023 1080p".to_string(),
        ..live_media()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.toggle_watchlist(&hidden, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.watchlist_ctl.watchlist, Vec::new());
        assert!(
            view.status
                .as_ref()
                .is_none_or(|status| !status.text.contains("Removed")),
            "hidden add must not report removal"
        );
    });
    let ctx = profile_ctx(&root);
    assert_eq!(watchlist_service::list(&ctx), Vec::new());
    assert!(!root.join("playr").join("vistora-watchlist.json").exists());
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn record_history_play_persists_and_reloads_history(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.record_history_play(history_service::HistoryEntry::movie("Fresh Play", 100), cx);
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.history_ctl.history_state, LoadState::Ready);
        assert_eq!(view.history_ctl.history.len(), 1);
        assert_eq!(view.history_ctl.history[0].title, "Fresh Play");
    });
    let persisted = history_service::list_recent(&profile_ctx(&root));
    assert_eq!(persisted.len(), 1, "history play persisted");
    assert_eq!(persisted[0].title, "Fresh Play");
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn profile_switch_records_live_session_facts_and_volume_once(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, seed_alice);
    let root = harness.state_root().to_path_buf();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            install_live_served_session(view);
            let switch = ProfileAction::Switch("alice".to_string());
            view.handle_profile_action(switch.clone(), window, cx);
            view.handle_profile_action(switch, window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "switch claims the shared busy guard before flushing"
        );
    });
    cx.run_until_parked();
    assert_recorded_once(&root);
    let boot = settings_service::load_for_boot(Some(&root)).expect("boot after switch");
    assert_eq!(boot.profile, "alice");
    cx.update(|cx| {
        assert!(
            !harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "switch completion releases the guard in the test platform"
        );
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn rapid_profile_switch_spawns_one_task_and_releases_after_failure(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    profile_service::create(Some(&root), "alice", "Alice", Avatar::Orbit).expect("seed alice");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let switch = ProfileAction::Switch("alice".to_string());
            view.handle_profile_action(switch.clone(), window, cx);
            view.handle_profile_action(switch, window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "first switch claims the busy guard"
        );
    });
    let (foreground, _) = cx.dispatcher.scheduler().pending_task_counts();
    assert_eq!(
        foreground, 1,
        "rapid switch clicks must spawn exactly one background switch"
    );
    cx.run_until_parked();
    assert_eq!(
        settings_service::load_for_boot(Some(&root))
            .expect("boot")
            .profile,
        "alice"
    );

    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::Switch("ghost".to_string()), window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "failing switch still claims then releases the guard"
        );
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.profiles_ctl.pin_panel_busy,
            "switch failure releases the guard for retry"
        );
        assert!(
            view.profiles_ctl
                .profile_message
                .as_deref()
                .is_some_and(|message| message.contains("ghost")),
            "switch failure message is surfaced: {:?}",
            view.profiles_ctl.profile_message
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::Switch("alice".to_string()), window, cx);
        });
    })
    .expect("update_window failed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).profiles_ctl.pin_panel_busy,
            "retry switch is accepted after failure released the guard"
        );
    });
    cx.run_until_parked();
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn failed_auto_resume_persists_failed_status_across_reloads(cx: &mut TestAppContext) {
    use crate::services::downloads_service::{self, DownloadStatus};

    let stale_folder = std::sync::Arc::new(std::sync::Mutex::new(None));
    let stale_for_seed = std::sync::Arc::clone(&stale_folder);
    let harness = open_shell_with(cx, move |root| {
        let playr = root.join("playr");
        let stale = root.join("stale-folder");
        std::fs::create_dir_all(&stale).expect("stale folder");
        std::fs::write(stale.join("Movie.mkv"), b"partial").expect("write partial");
        let missing = root.join("missing-folder");
        *stale_for_seed.lock().expect("stale folder lock") = Some(stale.clone());
        let downloads = serde_json::json!([
            {
                "id": "stale001",
                "title": "Stale Magnet",
                "origin": {"type": "magnet", "value": "magnet:?xt=urn:btih:bad"},
                "kind": "torrent",
                "season": null,
                "episode": null,
                "episode_label": null,
                "poster_path": null,
                "folder": stale.display().to_string(),
                "infohash": "0123456789abcdef0123456789abcdef01234567",
                "file_index": 0,
                "file_len": 16,
                "outcome": {
                    "state": "pending",
                    "progress_bytes": 4,
                    "total_bytes": 16,
                    "paused": false,
                },
            },
            {
                "id": "stale002",
                "title": "Missing Folder Magnet",
                "origin": {"type": "magnet", "value": "magnet:?xt=urn:btih:bad"},
                "kind": "torrent",
                "season": null,
                "episode": null,
                "episode_label": null,
                "poster_path": null,
                "folder": missing.display().to_string(),
                "outcome": {
                    "state": "pending",
                    "progress_bytes": 0,
                    "total_bytes": 0,
                    "paused": false,
                },
            },
        ]);
        std::fs::write(
            playr.join("vistora-downloads.json"),
            serde_json::to_string(&downloads).expect("downloads json"),
        )
        .expect("write downloads");
    });
    let root = harness.state_root().to_path_buf();
    cx.run_until_parked();
    cx.run_until_parked();

    let ctx = profile_ctx(&root);
    let loaded = downloads_service::load(&ctx);
    assert_eq!(loaded.len(), 2);
    assert!(
        matches!(
            &loaded[0].status,
            DownloadStatus::Failed { message } if message.contains("magnet")
        ),
        "invalid magnet auto-resume failure must persist: {:?}",
        loaded[0].status
    );
    assert!(
        matches!(
            &loaded[1].status,
            DownloadStatus::Failed { message } if message.contains("folder missing")
        ),
        "missing folder auto-resume failure must persist: {:?}",
        loaded[1].status
    );
    assert!(
        loaded.iter().all(|entry| !entry.session.resume_on_load),
        "failed entries must not retry on the next launch"
    );
    if let Some(stale) = stale_folder.lock().expect("stale folder lock").clone() {
        assert!(
            stale.join("Movie.mkv").is_file(),
            "failed auto-resume must not delete existing partial data"
        );
    }
    let reloaded = downloads_service::load(&ctx);
    assert!(reloaded.iter().all(|entry| {
        matches!(entry.status, DownloadStatus::Failed { .. }) && !entry.session.resume_on_load
    }));
}
