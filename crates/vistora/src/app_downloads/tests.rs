use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, TestAppContext};

use crate::app::VistoraView;
use crate::app_profiles::test_support::{ShellHarness, open_shell, open_shell_with};
use crate::pages::downloads::DownloadAction;
use crate::pages::settings::ProfileAction;
use crate::services::ProfileContext;
use crate::services::downloads_service::test_support::{FakeOp, HandleProbe};
use crate::services::downloads_service::{
    self, DownloadEntry, DownloadKind, DownloadOrigin, DownloadProgress, DownloadStatus,
    EngineDownloadState, SeedingPolicy, ShareProgress, ShareState, TorrentSessionMeta,
};
use crate::services::profile_service::{self, Avatar};

mod h5;

fn test_entry(id: &str, status: DownloadStatus, folder: PathBuf) -> DownloadEntry {
    DownloadEntry {
        id: id.to_string(),
        title: format!("Title {id}"),
        origin: DownloadOrigin::Title {
            query: "Test query".to_string(),
        },
        kind: DownloadKind::Torrent,
        season: None,
        episode: None,
        episode_label: None,
        poster_path: None,
        folder,
        status,
        session: TorrentSessionMeta::default(),
        seeding_prompt: false,
    }
}

fn create_download_folder(root: &Path, id: &str) -> (PathBuf, PathBuf) {
    let folder = root.join(format!("Movie-{id}"));
    std::fs::create_dir_all(&folder).expect("create download folder");
    let video = folder.join("Movie.mkv");
    std::fs::write(&video, b"partial video bytes").expect("write partial video");
    (folder, video)
}

fn write_stored_torrent(ctx: &ProfileContext, id: &str) -> PathBuf {
    let state_dir = ctx.state_dir();
    std::fs::create_dir_all(&state_dir).expect("create state dir");
    let path = state_dir.join(format!("vistora-torrent-{id}.torrent"));
    std::fs::write(&path, b"stored torrent bytes").expect("write stored torrent");
    path
}

fn assert_no_ui_violations(probe: &HandleProbe) {
    let violations = probe.violations();
    assert!(
        violations.is_empty(),
        "handle work ran on the UI thread: {violations:?}"
    );
}

fn assert_events_off_ui(probe: &HandleProbe) {
    let ui = probe.ui_thread_id();
    for event in probe.events() {
        assert_ne!(event.thread, ui, "{:?} ran on the UI thread", event.op);
    }
}

fn open_window_action(harness: &ShellHarness, cx: &mut TestAppContext, action: DownloadAction) {
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_download_action(action, window, cx);
        });
    })
    .expect("update_window failed");
}

fn finish_download_jobs(harness: &ShellHarness, cx: &mut TestAppContext) {
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_jobs());
    cx.update(|cx| harness.view.read(cx).test_wake_download_waiters());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn remove_delete_stops_handles_off_ui_and_cleans_state(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "del00001";
    let (folder, video) = create_download_folder(root.path(), id);
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let stored = write_stored_torrent(&profile_ctx, id);
    let probe = HandleProbe::new("delete");
    probe.close_gate();
    let token = cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            let mut entry = test_entry(
                id,
                DownloadStatus::Paused {
                    progress_bytes: 1,
                    total_bytes: 2,
                },
                folder.clone(),
            );
            entry.session.torrent_path = Some(stored.clone());
            view.downloads_ctl.insert_entry(entry);
            view.test_attach_active_download(id, probe.clone(), true);
            view.test_attach_active_seed(id, probe.clone());
            view.test_insert_pending_title(id)
        })
    });
    open_window_action(&harness, cx, DownloadAction::RequestRemove(id.to_string()));
    finish_download_jobs(&harness, cx);
    open_window_action(&harness, cx, DownloadAction::RemoveDelete(id.to_string()));
    finish_download_jobs(&harness, cx);
    assert_no_ui_violations(&probe);

    probe.wait_for_entered(FakeOp::StopPreservingFiles, 1);
    probe.open_gate();
    probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
    probe.wait_for_completed(FakeOp::Stop, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_jobs());
    cx.update(|cx| harness.view.read(cx).test_wake_download_waiters());
    cx.run_until_parked();
    assert_no_ui_violations(&probe);
    assert_events_off_ui(&probe);
    assert!(
        token.is_cancelled(),
        "pending title token must be cancelled"
    );
    assert!(!video.exists(), "listed file is deleted");
    assert!(!stored.exists(), "stored torrent state is removed");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.downloads_ctl.entry(id).is_none(), "entry is removed");
        assert!(
            view.downloads_ctl.remove_confirm.is_none(),
            "remove dialog closes"
        );
    });
}

#[gpui_kit::test]
fn remove_delete_without_handles_still_cancels_pending_title(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "del00002";
    let (folder, video) = create_download_folder(root.path(), id);
    let token = cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                id,
                DownloadStatus::Failed {
                    message: "boom".to_string(),
                },
                folder.clone(),
            ));
            view.test_insert_pending_title(id)
        })
    });
    open_window_action(&harness, cx, DownloadAction::RequestRemove(id.to_string()));
    finish_download_jobs(&harness, cx);
    open_window_action(&harness, cx, DownloadAction::RemoveDelete(id.to_string()));
    finish_download_jobs(&harness, cx);
    finish_download_jobs(&harness, cx);
    assert!(
        token.is_cancelled(),
        "remove delete must cancel pending title tokens"
    );
    assert!(!video.exists(), "listed file is deleted");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).downloads_ctl.entry(id).is_none(),
            "entry is removed"
        );
    });
}

#[gpui_kit::test]
fn cancel_stops_and_joins_off_ui_and_removes_state(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "can00001";
    let (folder, _) = create_download_folder(root.path(), id);
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let stored = write_stored_torrent(&profile_ctx, id);
    let probe = HandleProbe::new("cancel");
    probe.close_gate();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            let mut entry = test_entry(
                id,
                DownloadStatus::Downloading {
                    progress_bytes: 1,
                    total_bytes: 2,
                    download_bps: 0,
                    upload_bps: 0,
                    uploaded_bytes: 0,
                    peers: None,
                },
                folder.clone(),
            );
            entry.session.torrent_path = Some(stored.clone());
            view.downloads_ctl.insert_entry(entry);
            view.test_attach_active_download(id, probe.clone(), true);
        });
    });
    open_window_action(&harness, cx, DownloadAction::Cancel(id.to_string()));
    cx.run_until_parked();
    assert_no_ui_violations(&probe);

    probe.wait_for_entered(FakeOp::Cancel, 1);
    assert!(
        cx.update(|cx| matches!(
            harness
                .view
                .read(cx)
                .downloads_ctl
                .entry(id)
                .map(|entry| &entry.status),
            Some(DownloadStatus::Cancelling)
        )),
        "cancel marks the entry stopping while worker joins"
    );
    probe.open_gate();
    probe.wait_for_completed(FakeOp::Cancel, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_jobs());
    cx.update(|cx| harness.view.read(cx).test_wake_download_waiters());
    cx.run_until_parked();
    assert_no_ui_violations(&probe);
    assert_events_off_ui(&probe);
    assert!(!folder.exists(), "partial folder is removed");
    assert!(!stored.exists(), "stored torrent state is removed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).downloads_ctl.entry(id).is_none(),
            "entry is removed after cancellation"
        );
    });
}

#[gpui_kit::test]
fn remove_keep_stops_preserving_off_ui_and_cancels_pending_title(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "keep0001";
    let (folder, video) = create_download_folder(root.path(), id);
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let stored = write_stored_torrent(&profile_ctx, id);
    let probe = HandleProbe::new("keep");
    probe.close_gate();
    let token = cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            let mut entry = test_entry(
                id,
                DownloadStatus::Paused {
                    progress_bytes: 1,
                    total_bytes: 2,
                },
                folder.clone(),
            );
            entry.session.torrent_path = Some(stored.clone());
            view.downloads_ctl.insert_entry(entry);
            view.test_attach_active_download(id, probe.clone(), true);
            view.test_attach_active_seed(id, probe.clone());
            view.test_insert_pending_title(id)
        })
    });
    open_window_action(&harness, cx, DownloadAction::RemoveKeep(id.to_string()));
    cx.run_until_parked();
    assert_no_ui_violations(&probe);

    probe.wait_for_entered(FakeOp::StopPreservingFiles, 1);
    probe.open_gate();
    probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
    probe.wait_for_completed(FakeOp::Stop, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_jobs());
    cx.run_until_parked();
    assert_no_ui_violations(&probe);
    assert_events_off_ui(&probe);
    assert!(
        token.is_cancelled(),
        "pending title token must be cancelled"
    );
    assert!(video.exists(), "remove keep preserves downloaded files");
    assert!(!stored.exists(), "stored torrent state is removed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).downloads_ctl.entry(id).is_none(),
            "entry is removed"
        );
    });
}

#[gpui_kit::test]
fn poll_terminal_removal_drops_handle_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "pol00001";
    let (folder, _) = create_download_folder(root.path(), id);
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let stored = write_stored_torrent(&profile_ctx, id);
    let probe = HandleProbe::new("poll");
    probe.close_gate();
    probe.set_download_progress(DownloadProgress {
        state: EngineDownloadState::Cancelled,
        progress_bytes: 0,
        total_bytes: 0,
        download_bps: 0,
        upload_bps: 0,
        uploaded_bytes: 0,
        peers: None,
        file_index: None,
        file_len: None,
        file_path: None,
        error: None,
    });
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            let mut entry = test_entry(
                id,
                DownloadStatus::Downloading {
                    progress_bytes: 0,
                    total_bytes: 0,
                    download_bps: 0,
                    upload_bps: 0,
                    uploaded_bytes: 0,
                    peers: None,
                },
                folder.clone(),
            );
            entry.session.torrent_path = Some(stored.clone());
            view.downloads_ctl.insert_entry(entry);
            view.test_attach_active_download(id, probe.clone(), true);
            view.test_poll_downloads_once(cx);
        });
    });
    cx.run_until_parked();
    assert_no_ui_violations(&probe);

    probe.wait_for_entered(FakeOp::Drop, 1);
    probe.open_gate();
    probe.wait_for_completed(FakeOp::Drop, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_jobs());
    cx.run_until_parked();
    assert_no_ui_violations(&probe);
    assert_events_off_ui(&probe);
    assert!(!folder.exists(), "cancelled download folder is removed");
    assert!(!stored.exists(), "stored torrent state is removed");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).downloads_ctl.entry(id).is_none(),
            "cancelled entry is removed"
        );
    });
}

#[gpui_kit::test]
fn share_stop_joins_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let id = "shr00001";
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let stored = write_stored_torrent(&profile_ctx, id);
    let probe = HandleProbe::new("share");
    probe.close_gate();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_attach_share(id, probe.clone(), "Shared Film");
        });
    });
    open_window_action(&harness, cx, DownloadAction::StopShare(id.to_string()));
    cx.run_until_parked();
    assert_no_ui_violations(&probe);

    probe.wait_for_entered(FakeOp::Stop, 1);
    probe.open_gate();
    probe.wait_for_completed(FakeOp::Stop, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_jobs());
    cx.run_until_parked();
    assert_no_ui_violations(&probe);
    assert_events_off_ui(&probe);
    assert!(!stored.exists(), "share torrent state is removed");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.downloads_ctl.share(id).is_none(), "share is removed");
        assert_eq!(
            view.downloads_ctl.share_feedback.as_deref(),
            Some("Stopped sharing Shared Film")
        );
    });
}

#[gpui_kit::test]
fn seeding_policy_off_stops_stored_seed_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "seed0001";
    let (folder, video) = create_download_folder(root.path(), id);
    let probe = HandleProbe::new("seed");
    probe.close_gate();
    probe.set_share_progress(ShareProgress {
        state: ShareState::Seeding,
        total_bytes: 10,
        verified_bytes: 10,
        uploaded_bytes: 0,
        upload_bps: 0,
        peers: None,
        error: None,
    });
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            let mut entry = test_entry(
                id,
                DownloadStatus::Seeding {
                    path: video.clone(),
                    total_bytes: 10,
                    uploaded_bytes: 0,
                    upload_bps: 0,
                    peers: None,
                },
                folder.clone(),
            );
            entry.session.completed_path = Some(video.clone());
            view.downloads_ctl.insert_entry(entry);
            view.settings_ctl.settings.seeding_policy = SeedingPolicy::Stop;
            view.test_attach_active_seed(id, probe.clone());
            view.apply_seeding_policy(cx);
        });
    });
    cx.run_until_parked();
    assert_no_ui_violations(&probe);

    probe.wait_for_entered(FakeOp::Stop, 1);
    probe.open_gate();
    probe.wait_for_completed(FakeOp::Stop, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_jobs());
    cx.run_until_parked();
    assert_no_ui_violations(&probe);
    assert_events_off_ui(&probe);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            matches!(
                view.downloads_ctl.entry(id).map(|entry| &entry.status),
                Some(DownloadStatus::Completed { path }) if path == &video
            ),
            "stopping seeding marks the entry completed"
        );
        assert_eq!(view.downloads_active_seed_ids(), Vec::<String>::new());
    });
}

#[gpui_kit::test]
fn quit_awaits_download_shutdown_and_saves_entries(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "quit0001";
    let (folder, _) = create_download_folder(root.path(), id);
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let probe = HandleProbe::new("quit");
    probe.close_gate();
    let token = cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                id,
                DownloadStatus::Failed {
                    message: "saved on quit".to_string(),
                },
                folder.clone(),
            ));
            view.test_attach_active_download(id, probe.clone(), true);
            view.test_insert_pending_title(id)
        })
    });
    cx.update_window(harness.handle.into(), |_, _window, cx| {
        harness.view.update(cx, VistoraView::quit_vistora);
    })
    .expect("update_window failed");
    let quit_before_shutdown = cx.update(|cx| harness.view.read(cx).test_quit_requests.get());
    assert_eq!(
        quit_before_shutdown, 0,
        "quit must wait for download workers before requesting app exit"
    );

    cx.run_until_parked();
    probe.wait_for_entered(FakeOp::StopPreservingFiles, 1);
    assert!(
        token.is_cancelled(),
        "shutdown cancels pending title tokens"
    );
    assert_eq!(
        cx.update(|cx| harness.view.read(cx).test_quit_requests.get()),
        0,
        "quit stays pending while shutdown joins workers"
    );
    probe.open_gate();
    probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_shutdown());
    cx.update(|cx| harness.view.read(cx).test_wake_download_waiters());
    cx.run_until_parked();
    assert_no_ui_violations(&probe);
    assert_events_off_ui(&probe);
    assert_eq!(
        cx.update(|cx| harness.view.read(cx).test_quit_requests.get()),
        1,
        "quit runs after download shutdown completes"
    );
    let loaded = downloads_service::load(&profile_ctx);
    assert_eq!(
        loaded.len(),
        1,
        "latest download entries persisted before quit"
    );
    assert_eq!(loaded[0].id, id);
    assert_eq!(loaded[0].title, format!("Title {id}"));
}

#[gpui_kit::test]
fn profile_switch_awaits_download_shutdown_and_saves_before_restart(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let root = tempfile::tempdir().expect("download root");
    let id = "swi00001";
    let (folder, _) = create_download_folder(root.path(), id);
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let probe = HandleProbe::new("switch");
    probe.close_gate();
    let token = cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                id,
                DownloadStatus::Failed {
                    message: "saved before switch".to_string(),
                },
                folder.clone(),
            ));
            view.test_attach_active_download(id, probe.clone(), true);
            view.test_insert_pending_title(id)
        })
    });
    assert!(
        cx.update(|cx| harness.view.read(cx).downloads_runtime.has_active(id)),
        "fake active handle attached"
    );
    let mut restart = cx.expect_restart();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::Switch("bob".to_string()), window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
    let early = restart.try_recv();
    assert!(
        matches!(&early, Ok(None)),
        "profile switch must not restart before download shutdown completes: {early:?}"
    );

    probe.wait_for_entered(FakeOp::StopPreservingFiles, 1);
    assert!(
        token.is_cancelled(),
        "profile switch shutdown cancels pending title tokens"
    );
    probe.open_gate();
    probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_shutdown());
    cx.update(|cx| harness.view.read(cx).test_wake_download_waiters());
    cx.run_until_parked();
    assert_no_ui_violations(&probe);
    assert_events_off_ui(&probe);
    assert!(
        matches!(restart.try_recv(), Ok(Some(_))),
        "profile switch restarts after download shutdown and save"
    );
    let loaded = downloads_service::load(&profile_ctx);
    assert_eq!(loaded.len(), 1, "old-profile downloads saved before switch");
    assert_eq!(loaded[0].id, id);
}
