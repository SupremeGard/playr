use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, TestAppContext};

use crate::app::VistoraView;
use crate::app_profiles::test_support::{ShellHarness, open_shell, open_shell_with};
use crate::pages::downloads::DownloadAction;
use crate::pages::settings::ProfileAction;
use crate::services::ProfileContext;
use crate::services::downloads_service::test_support::{
    BlockingOp, BlockingProbe, FakeOp, HandleProbe,
};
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

fn pump_download_runtime(harness: &ShellHarness, cx: &mut TestAppContext) {
    for _ in 0..4 {
        finish_download_jobs(harness, cx);
        let active = cx.update(|cx| harness.view.read(cx).downloads_runtime.has_active_work());
        if !active {
            return;
        }
    }
}

const TEST_MAGNET_BAD: &str = "magnet:?xt=urn:btih:bad";

fn magnet_test_entry(id: &str, status: DownloadStatus, folder: PathBuf) -> DownloadEntry {
    let mut entry = test_entry(id, status, folder);
    entry.origin = DownloadOrigin::Magnet {
        magnet: TEST_MAGNET_BAD.to_string(),
    };
    entry
}

fn completed_download_progress(path: &Path, len: u64) -> DownloadProgress {
    DownloadProgress {
        state: EngineDownloadState::Completed,
        progress_bytes: len,
        total_bytes: len,
        download_bps: 0,
        upload_bps: 0,
        uploaded_bytes: 0,
        peers: None,
        file_index: None,
        file_len: Some(len),
        file_path: Some(path.to_path_buf()),
        error: None,
    }
}

fn assert_no_active_work(view: &VistoraView, context: &str) {
    assert!(
        !view.downloads_runtime.has_active_work(),
        "{context}: runtime still has active work"
    );
    assert_eq!(
        view.downloads_runtime.active_ids(),
        Vec::<String>::new(),
        "{context}: active download ids remain"
    );
    assert_eq!(
        view.downloads_runtime.seed_ids(),
        Vec::<String>::new(),
        "{context}: active seed ids remain"
    );
    assert_eq!(
        view.downloads_runtime.share_ids(),
        Vec::<String>::new(),
        "{context}: active share ids remain"
    );
}

fn assert_blocking_events_off_ui(probe: &BlockingProbe, context: &str) {
    let violations = probe.violations();
    assert!(
        violations.is_empty(),
        "{context} recorded blocking UI violations: {violations:?}"
    );
    let ui = probe.ui_thread_id();
    let on_ui: Vec<_> = probe
        .events()
        .into_iter()
        .filter(|event| event.thread == ui)
        .map(|event| format!("{:?}@{}@{:?}", event.op, event.key, event.thread))
        .collect();
    assert!(
        on_ui.is_empty(),
        "{context} recorded blocking events on the UI thread: {on_ui:?}"
    );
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

struct CompletionDownload {
    _root: tempfile::TempDir,
    id: &'static str,
    folder: PathBuf,
    video: PathBuf,
    profile_ctx: ProfileContext,
    completion: HandleProbe,
    verify: BlockingProbe,
    blocker: HandleProbe,
}

fn setup_completion_download(
    cx: &mut TestAppContext,
    harness: &ShellHarness,
    id: &'static str,
    label: &str,
) -> CompletionDownload {
    let root = tempfile::tempdir().expect("download root");
    let (folder, video) = create_download_folder(root.path(), id);
    let video_len = std::fs::metadata(&video).expect("video metadata").len();
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let completion = HandleProbe::new(label);
    completion.set_download_progress(completed_download_progress(&video, video_len));
    let verify_key = video.display().to_string();
    let verify = BlockingProbe::new(
        &format!("{label}-verify"),
        BlockingOp::VerifiedCompletionStatus,
        &verify_key,
    );
    verify.close_gate();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(magnet_test_entry(
                id,
                DownloadStatus::Downloading {
                    progress_bytes: 0,
                    total_bytes: video_len,
                    download_bps: 0,
                    upload_bps: 0,
                    uploaded_bytes: 0,
                    peers: None,
                },
                folder.clone(),
            ));
            view.test_attach_active_download(id, completion.clone(), true);
            view.test_poll_downloads_once(cx);
        });
    });
    verify.wait_for_entered(BlockingOp::VerifiedCompletionStatus, 1);

    let blocker = HandleProbe::new(&format!("{label}-blocker"));
    blocker.close_gate();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_attach_active_download("shutdown-blocker", blocker.clone(), true);
        });
    });
    CompletionDownload {
        _root: root,
        id,
        folder,
        video,
        profile_ctx,
        completion,
        verify,
        blocker,
    }
}

struct CancellationDownload {
    _root: tempfile::TempDir,
    id: &'static str,
    folder: PathBuf,
    video: PathBuf,
    profile_ctx: ProfileContext,
    stored: PathBuf,
    cancel: HandleProbe,
    blocker: HandleProbe,
}

fn setup_cancellation_download(
    cx: &mut TestAppContext,
    harness: &ShellHarness,
    id: &'static str,
    label: &str,
) -> CancellationDownload {
    let root = tempfile::tempdir().expect("download root");
    let (folder, video) = create_download_folder(root.path(), id);
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let stored = write_stored_torrent(&profile_ctx, id);
    let cancel = HandleProbe::new(label);
    cancel.close_gate();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            let mut entry = magnet_test_entry(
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
            view.test_attach_active_download(id, cancel.clone(), true);
        });
    });
    open_window_action(harness, cx, DownloadAction::Cancel(id.to_string()));
    cx.run_until_parked();
    cancel.wait_for_entered(FakeOp::Cancel, 1);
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
        "cancel marks the entry stopping while cleanup is in flight"
    );

    let blocker = HandleProbe::new(&format!("{label}-blocker"));
    blocker.close_gate();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_attach_active_download("shutdown-blocker", blocker.clone(), true);
        });
    });
    CancellationDownload {
        _root: root,
        id,
        folder,
        video,
        profile_ctx,
        stored,
        cancel,
        blocker,
    }
}

fn request_quit(harness: &ShellHarness, cx: &mut TestAppContext) {
    cx.update_window(harness.handle.into(), |_, _window, cx| {
        harness.view.update(cx, VistoraView::quit_vistora);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn request_profile_switch(harness: &ShellHarness, cx: &mut TestAppContext) {
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::Switch("bob".to_string()), window, cx);
        });
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn release_completion_verify(
    harness: &ShellHarness,
    cx: &mut TestAppContext,
    verify: &BlockingProbe,
    blocker: &HandleProbe,
) {
    verify.open_gate();
    verify.wait_for_completed(BlockingOp::VerifiedCompletionStatus, 1);
    blocker.wait_for_entered(FakeOp::StopPreservingFiles, 1);
    finish_download_jobs(harness, cx);
}

fn release_cancel_cleanup(
    harness: &ShellHarness,
    cx: &mut TestAppContext,
    cancel: &HandleProbe,
    blocker: &HandleProbe,
) {
    cancel.open_gate();
    cancel.wait_for_completed(FakeOp::Cancel, 1);
    blocker.wait_for_entered(FakeOp::StopPreservingFiles, 1);
    finish_download_jobs(harness, cx);
}

fn release_shutdown_blocker(
    harness: &ShellHarness,
    cx: &mut TestAppContext,
    blocker: &HandleProbe,
) {
    blocker.open_gate();
    blocker.wait_for_completed(FakeOp::StopPreservingFiles, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_shutdown());
    cx.update(|cx| harness.view.read(cx).test_wake_download_waiters());
    cx.run_until_parked();
}

fn assert_handles_off_ui(probe: &HandleProbe, blocker: &HandleProbe) {
    assert_no_ui_violations(probe);
    assert_no_ui_violations(blocker);
    assert_events_off_ui(probe);
    assert_events_off_ui(blocker);
}

fn entry_status(
    harness: &ShellHarness,
    cx: &mut TestAppContext,
    id: &str,
) -> Option<DownloadStatus> {
    cx.update(|cx| {
        harness
            .view
            .read(cx)
            .downloads_ctl
            .entry(id)
            .map(|entry| entry.status.clone())
    })
}

fn entry_is_removed(harness: &ShellHarness, cx: &mut TestAppContext, id: &str) -> bool {
    cx.update(|cx| harness.view.read(cx).downloads_ctl.entry(id).is_none())
}

fn assert_completed_entry_contract(
    entry: &DownloadEntry,
    id: &str,
    video: &PathBuf,
    status_message: &str,
    path_message: &str,
    resume_message: &str,
) {
    assert_eq!(entry.id, id);
    assert_eq!(entry.title, format!("Title {id}"));
    assert!(
        matches!(
            &entry.status,
            DownloadStatus::Completed { path } if path == video
        ),
        "{status_message}: {:?}",
        entry.status
    );
    assert_eq!(
        entry.session.completed_path.as_deref(),
        Some(video.as_path()),
        "{path_message}"
    );
    assert!(!entry.session.resume_on_load, "{resume_message}");
}

fn assert_quit_completion_reloaded(
    cx: &mut TestAppContext,
    reloaded: &ShellHarness,
    id: &str,
    folder: &Path,
    video: &PathBuf,
    profile_ctx: &ProfileContext,
) {
    let persisted = downloads_service::load(profile_ctx);
    assert_eq!(
        persisted.len(),
        1,
        "completed download must persist across reload: {persisted:?}"
    );
    assert_completed_entry_contract(
        &persisted[0],
        id,
        video,
        "persisted status is completed at the verified file path",
        "persisted completed path matches the verified file",
        "completed download must not auto-resume on reload",
    );
    assert!(video.exists(), "completed video remains on disk");
    assert!(folder.is_dir(), "completed download folder remains on disk");

    cx.update(|cx| {
        let view = reloaded.view.read(cx);
        assert_eq!(
            view.downloads_ctl.entries.len(),
            1,
            "reloaded view holds the completed download"
        );
        let entry = view.downloads_ctl.entry(id).expect("reloaded entry");
        assert_completed_entry_contract(
            entry,
            id,
            video,
            "reloaded status is completed at the verified file path",
            "reloaded completed path matches the verified file",
            "reloaded entry must not auto-resume",
        );
        assert_no_active_work(view, "reload after quit during completion");
    });
}

fn assert_profile_switch_completion_reloaded(
    cx: &mut TestAppContext,
    reloaded: &ShellHarness,
    old_ctx: &ProfileContext,
    id: &str,
    folder: &Path,
    video: &PathBuf,
) {
    let new_ctx = cx
        .update(|cx| reloaded.view.read(cx).profile_ctx().cloned())
        .expect("new profile ctx");
    assert_ne!(old_ctx, &new_ctx, "switch must target a different profile");
    assert_eq!(
        new_ctx.slug(),
        Some("bob"),
        "reload boots into switched profile"
    );

    let persisted = downloads_service::load(old_ctx);
    assert_eq!(
        persisted.len(),
        1,
        "old profile must retain the completed download across reload: {persisted:?}"
    );
    assert_completed_entry_contract(
        &persisted[0],
        id,
        video,
        "old profile persisted status is completed at the verified file path",
        "old profile persisted completed path matches the verified file",
        "old profile completed download must not auto-resume on reload",
    );
    let new_persisted = downloads_service::load(&new_ctx);
    assert!(
        new_persisted.is_empty(),
        "new profile must not inherit old profile downloads: {new_persisted:?}"
    );
    assert!(
        video.exists(),
        "completed video remains on disk after switch"
    );
    assert!(
        folder.is_dir(),
        "completed download folder remains on disk after switch"
    );

    cx.update(|cx| {
        let view = reloaded.view.read(cx);
        assert!(
            view.downloads_ctl.entries.is_empty(),
            "new profile view must not load old profile downloads: {:?}",
            view.downloads_ctl.entries
        );
        assert_eq!(view.profile_ctx(), Some(&new_ctx));
        assert_no_active_work(view, "reload after profile switch during completion");
    });
}

fn assert_cancelled_download_removed(folder: &Path, video: &Path, stored: &Path) {
    assert!(!folder.exists(), "cancelled download folder is removed");
    assert!(!video.exists(), "cancelled download video is removed");
    assert!(
        !stored.exists(),
        "cancelled stored torrent state is removed"
    );
}

fn assert_cancelled_download_stays_removed(folder: &Path, video: &Path, stored: &Path) {
    assert!(
        !folder.exists(),
        "cancelled folder stays removed after reload"
    );
    assert!(
        !video.exists(),
        "cancelled video stays removed after reload"
    );
    assert!(
        !stored.exists(),
        "cancelled stored torrent state stays removed after reload"
    );
}

fn assert_quit_cancellation_reloaded(
    cx: &mut TestAppContext,
    reloaded: &ShellHarness,
    id: &str,
    folder: &Path,
    video: &Path,
    stored: &Path,
    profile_ctx: &ProfileContext,
) {
    let persisted = downloads_service::load(profile_ctx);
    assert!(
        persisted.is_empty(),
        "cancelled download must not persist across reload: {persisted:?}"
    );
    assert_cancelled_download_stays_removed(folder, video, stored);
    cx.update(|cx| {
        let view = reloaded.view.read(cx);
        assert!(
            view.downloads_ctl.entry(id).is_none(),
            "cancelled entry must not reload"
        );
        assert!(
            view.downloads_ctl.entries.is_empty(),
            "reloaded download list must be empty: {:?}",
            view.downloads_ctl.entries
        );
        assert_no_active_work(view, "reload after quit during cancellation");
    });
}

fn assert_profile_switch_cancellation_reloaded(
    cx: &mut TestAppContext,
    reloaded: &ShellHarness,
    old_ctx: &ProfileContext,
    id: &str,
    folder: &Path,
    video: &Path,
    stored: &Path,
) {
    let new_ctx = cx
        .update(|cx| reloaded.view.read(cx).profile_ctx().cloned())
        .expect("new profile ctx");
    assert_ne!(old_ctx, &new_ctx, "switch must target a different profile");
    assert_eq!(
        new_ctx.slug(),
        Some("bob"),
        "reload boots into switched profile"
    );
    let old_persisted = downloads_service::load(old_ctx);
    assert!(
        old_persisted.is_empty(),
        "old profile must not persist the cancelled download across reload: {old_persisted:?}"
    );
    let new_persisted = downloads_service::load(&new_ctx);
    assert!(
        new_persisted.is_empty(),
        "new profile must have no downloads across reload: {new_persisted:?}"
    );
    assert_cancelled_download_stays_removed(folder, video, stored);
    cx.update(|cx| {
        let view = reloaded.view.read(cx);
        assert!(
            view.downloads_ctl.entry(id).is_none(),
            "cancelled entry must not reload in the new profile"
        );
        assert!(
            view.downloads_ctl.entries.is_empty(),
            "new profile reloaded download list must be empty: {:?}",
            view.downloads_ctl.entries
        );
        assert_eq!(view.profile_ctx(), Some(&new_ctx));
        assert_no_active_work(view, "reload after profile switch during cancellation");
    });
}

#[gpui_kit::test]
fn quit_during_completion_persists_completed_download_across_reload(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let CompletionDownload {
        _root,
        id,
        folder,
        video,
        profile_ctx,
        completion,
        verify,
        blocker,
    } = setup_completion_download(cx, &harness, "qcom0001", "quit-completion");

    request_quit(&harness, cx);
    assert_eq!(
        cx.update(|cx| harness.view.read(cx).test_quit_requests.get()),
        0,
        "quit waits for download shutdown"
    );

    release_completion_verify(&harness, cx, &verify, &blocker);
    let status_while_shutdown_parked = entry_status(&harness, cx, id);
    let quit_while_shutdown_parked = cx.update(|cx| harness.view.read(cx).test_quit_requests.get());
    assert_blocking_events_off_ui(&verify, "completion verification");

    release_shutdown_blocker(&harness, cx, &blocker);
    assert!(
        matches!(
            &status_while_shutdown_parked,
            Some(DownloadStatus::Completed { path }) if path == &video
        ),
        "completion callback must apply the verified file while shutdown is parked: {status_while_shutdown_parked:?}"
    );
    assert_eq!(
        quit_while_shutdown_parked, 0,
        "quit must stay pending while shutdown is parked"
    );
    assert_eq!(
        cx.update(|cx| harness.view.read(cx).test_quit_requests.get()),
        1,
        "quit runs after download shutdown completes"
    );
    assert_handles_off_ui(&completion, &blocker);
    drop(verify);

    let closed = harness.close_view(cx);
    let reloaded = closed.reopen(cx);
    pump_download_runtime(&reloaded, cx);
    assert_quit_completion_reloaded(cx, &reloaded, id, &folder, &video, &profile_ctx);
}

#[gpui_kit::test]
fn profile_switch_during_completion_persists_completed_download_for_old_profile_across_reload(
    cx: &mut TestAppContext,
) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let CompletionDownload {
        _root,
        id,
        folder,
        video,
        profile_ctx,
        completion,
        verify,
        blocker,
    } = setup_completion_download(cx, &harness, "pcom0001", "switch-completion");

    let mut restart = cx.expect_restart();
    request_profile_switch(&harness, cx);
    let early_restart = restart.try_recv();
    release_completion_verify(&harness, cx, &verify, &blocker);
    let status_while_shutdown_parked = entry_status(&harness, cx, id);
    let restart_while_shutdown_parked = restart.try_recv();
    assert_blocking_events_off_ui(&verify, "completion verification");

    release_shutdown_blocker(&harness, cx, &blocker);
    let restart_after_shutdown = restart.try_recv();

    assert!(
        matches!(&early_restart, Ok(None)),
        "profile switch must not restart before download shutdown: {early_restart:?}"
    );
    assert!(
        matches!(&restart_while_shutdown_parked, Ok(None)),
        "profile switch must stay parked while shutdown is blocked: {restart_while_shutdown_parked:?}"
    );
    assert!(
        matches!(&status_while_shutdown_parked, Some(DownloadStatus::Completed { path }) if path == &video),
        "completion callback must apply the verified file while shutdown is parked: {status_while_shutdown_parked:?}"
    );
    assert!(
        matches!(&restart_after_shutdown, Ok(Some(_))),
        "profile switch restarts after download shutdown and save: {restart_after_shutdown:?}"
    );
    assert_handles_off_ui(&completion, &blocker);
    drop(verify);

    let closed = harness.close_view(cx);
    let reloaded = closed.reopen(cx);
    pump_download_runtime(&reloaded, cx);
    assert_profile_switch_completion_reloaded(cx, &reloaded, &profile_ctx, id, &folder, &video);
}

#[gpui_kit::test]
fn quit_during_cancellation_persists_no_entry_across_reload(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let CancellationDownload {
        _root,
        id,
        folder,
        video,
        profile_ctx,
        stored,
        cancel,
        blocker,
    } = setup_cancellation_download(cx, &harness, "qcan0001", "quit-cancel");

    request_quit(&harness, cx);
    assert_eq!(
        cx.update(|cx| harness.view.read(cx).test_quit_requests.get()),
        0,
        "quit waits for download shutdown"
    );

    release_cancel_cleanup(&harness, cx, &cancel, &blocker);
    let entry_removed_while_shutdown_parked = entry_is_removed(&harness, cx, id);
    let quit_while_shutdown_parked = cx.update(|cx| harness.view.read(cx).test_quit_requests.get());

    release_shutdown_blocker(&harness, cx, &blocker);
    assert!(
        entry_removed_while_shutdown_parked,
        "cancellation callback must remove the entry while shutdown is parked"
    );
    assert_eq!(
        quit_while_shutdown_parked, 0,
        "quit must stay pending while shutdown is parked"
    );
    assert_eq!(
        cx.update(|cx| harness.view.read(cx).test_quit_requests.get()),
        1,
        "quit runs after download shutdown completes"
    );
    assert_handles_off_ui(&cancel, &blocker);
    assert_cancelled_download_removed(&folder, &video, &stored);

    let closed = harness.close_view(cx);
    let reloaded = closed.reopen(cx);
    pump_download_runtime(&reloaded, cx);
    assert_quit_cancellation_reloaded(cx, &reloaded, id, &folder, &video, &stored, &profile_ctx);
}

#[gpui_kit::test]
fn profile_switch_during_cancellation_persists_no_entry_for_old_profile_across_reload(
    cx: &mut TestAppContext,
) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let CancellationDownload {
        _root,
        id,
        folder,
        video,
        profile_ctx,
        stored,
        cancel,
        blocker,
    } = setup_cancellation_download(cx, &harness, "pcan0001", "switch-cancel");

    let mut restart = cx.expect_restart();
    request_profile_switch(&harness, cx);
    let early_restart = restart.try_recv();
    release_cancel_cleanup(&harness, cx, &cancel, &blocker);
    let entry_removed_while_shutdown_parked = entry_is_removed(&harness, cx, id);
    let restart_while_shutdown_parked = restart.try_recv();

    release_shutdown_blocker(&harness, cx, &blocker);
    let restart_after_shutdown = restart.try_recv();

    assert!(
        matches!(&early_restart, Ok(None)),
        "profile switch must not restart before download shutdown: {early_restart:?}"
    );
    assert!(
        matches!(&restart_while_shutdown_parked, Ok(None)),
        "profile switch must stay parked while shutdown is blocked: {restart_while_shutdown_parked:?}"
    );
    assert!(
        entry_removed_while_shutdown_parked,
        "cancellation callback must remove the entry while shutdown is parked"
    );
    assert!(
        matches!(&restart_after_shutdown, Ok(Some(_))),
        "profile switch restarts after download shutdown and save: {restart_after_shutdown:?}"
    );
    assert_handles_off_ui(&cancel, &blocker);
    assert_cancelled_download_removed(&folder, &video, &stored);

    let closed = harness.close_view(cx);
    let reloaded = closed.reopen(cx);
    pump_download_runtime(&reloaded, cx);
    assert_profile_switch_cancellation_reloaded(
        cx,
        &reloaded,
        &profile_ctx,
        id,
        &folder,
        &video,
        &stored,
    );
}
