use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui_kit::{AppContext as _, TestAppContext};

use crate::app::VistoraView;
use crate::app_profiles::test_support::{ShellHarness, open_shell, open_shell_with, profile_ctx};
use crate::pages::downloads::DownloadAction;
use crate::pages::settings::ProfileAction;
use crate::services::ProfileContext;
use crate::services::downloads_service::test_support::{
    BlockingOp, BlockingProbe, FakeOp, HandleProbe,
};
use crate::services::downloads_service::{
    self, DownloadEntry, DownloadKind, DownloadOrigin, DownloadProgress, DownloadStatus,
    EngineDownloadState, SeedingPolicy, ShareProgress, ShareState, TorrentSessionMeta, VpnPolicy,
    VpnProtection,
};
use crate::services::profile::settings_service;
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

fn patch_boot_settings(root: &Path, overrides: &serde_json::Value) {
    let settings_path = root.join("playr").join("vistora-settings.json");
    let mut settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings_path).expect("read boot settings"))
            .expect("parse boot settings");
    let object = settings.as_object_mut().expect("settings object");
    for (key, value) in overrides.as_object().expect("patch object") {
        object.insert(key.clone(), value.clone());
    }
    std::fs::write(
        &settings_path,
        serde_json::to_string_pretty(&settings).expect("encode boot settings"),
    )
    .expect("write boot settings");
}

fn write_valid_stored_torrent(ctx: &ProfileContext, id: &str, video: &Path) -> (PathBuf, Vec<u8>) {
    let plan = playr::backend::download::build_share_plan(
        video,
        &playr::backend::download::ShareOptions {
            piece_length: Some(16 * 1024),
            trackers: Vec::new(),
        },
    )
    .expect("build share plan");
    let bytes = plan.torrent_bytes().to_vec();
    let state_dir = ctx.state_dir();
    std::fs::create_dir_all(&state_dir).expect("create state dir");
    let stored = state_dir.join(format!("vistora-torrent-{id}.torrent"));
    std::fs::write(&stored, &bytes).expect("write stored torrent");
    (stored, bytes)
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

fn pump_until(
    harness: &ShellHarness,
    cx: &mut TestAppContext,
    label: &str,
    mut ready: impl FnMut(&mut TestAppContext) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        cx.update(|cx| harness.view.read(cx).test_wake_download_waiters());
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{label}: not reached before deadline"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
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
    pump_until(
        &harness,
        cx,
        "quit runs after download shutdown completes",
        |cx| cx.update(|cx| harness.view.read(cx).test_quit_requests.get()) >= 1,
    );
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
    pump_until(
        &harness,
        cx,
        "profile switch restarts after download shutdown and save",
        |_| matches!(restart.try_recv(), Ok(Some(_))),
    );
    assert_no_ui_violations(&probe);
    assert_events_off_ui(&probe);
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
    pump_until(
        &harness,
        cx,
        "quit runs after download shutdown completes",
        |cx| cx.update(|cx| harness.view.read(cx).test_quit_requests.get()) >= 1,
    );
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
    pump_until(
        &harness,
        cx,
        "profile switch restarts after download shutdown and save",
        |_| matches!(restart.try_recv(), Ok(Some(_))),
    );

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
    assert_handles_off_ui(&completion, &blocker);
    drop(verify);

    let closed = harness.close_view(cx);
    let reloaded = closed.reopen(cx);
    pump_download_runtime(&reloaded, cx);
    assert_profile_switch_completion_reloaded(cx, &reloaded, &profile_ctx, id, &folder, &video);
}

#[gpui_kit::test]
fn auto_resume_on_load_requires_vpn_even_when_profile_allows_unprotected(cx: &mut TestAppContext) {
    let probe_slot: Arc<Mutex<Option<BlockingProbe>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&probe_slot);
    let harness = open_shell_with(cx, move |root| {
        patch_boot_settings(
            root,
            &serde_json::json!({ "allow_torrents_without_vpn": true }),
        );
        let playr = root.join("playr");
        std::fs::create_dir_all(&playr).expect("create playr dir");
        let folder = root.join("downloads").join("AutoResume");
        std::fs::create_dir_all(&folder).expect("create folder");
        std::fs::write(folder.join("Movie.mkv"), b"partial").expect("write partial");
        let downloads = serde_json::json!([{
            "id": "autores01",
            "title": "Auto Resume Movie",
            "origin": { "type": "magnet", "value": "magnet:?xt=urn:btih:bad" },
            "kind": "torrent",
            "season": null,
            "episode": null,
            "episode_label": null,
            "poster_path": null,
            "folder": folder.display().to_string(),
            "outcome": { "state": "pending", "progress_bytes": 1, "total_bytes": 2, "paused": false },
        }]);
        std::fs::write(
            playr.join(downloads_service::DOWNLOADS_FILE),
            serde_json::to_string(&downloads).expect("encode downloads"),
        )
        .expect("write downloads");
        let probe = BlockingProbe::new(
            "auto-resume-policy",
            BlockingOp::StartTorrent,
            &folder.display().to_string(),
        );
        probe.intercept_starts();
        *slot.lock().expect("probe slot") = Some(probe);
    });
    let probe = probe_slot
        .lock()
        .expect("probe slot")
        .clone()
        .expect("probe recorded");
    probe.wait_for_entered(BlockingOp::StartTorrent, 1);
    assert_eq!(
        probe.last_policy(),
        Some(VpnPolicy::Required),
        "auto-resume must pass Required even when the profile allows manual no-VPN torrents"
    );
    pump_download_runtime(&harness, cx);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.settings_ctl.settings.allow_torrents_without_vpn,
            "seeded profile opt-in is loaded"
        );
    });
}

#[gpui_kit::test]
fn auto_seed_on_load_requires_vpn_even_when_profile_allows_unprotected(cx: &mut TestAppContext) {
    let probe_slot: Arc<Mutex<Option<BlockingProbe>>> = Arc::new(Mutex::new(None));
    let slot = Arc::clone(&probe_slot);
    let harness = open_shell_with(cx, move |root| {
        patch_boot_settings(
            root,
            &serde_json::json!({
                "allow_torrents_without_vpn": true,
                "seeding_policy": "seed",
            }),
        );
        let playr = root.join("playr");
        std::fs::create_dir_all(&playr).expect("create playr dir");
        let folder = root.join("downloads").join("AutoSeed");
        std::fs::create_dir_all(&folder).expect("create folder");
        let video = folder.join("Movie.mkv");
        std::fs::write(&video, vec![b'x'; 32 * 1024]).expect("write completed video");
        let ctx = profile_ctx(root);
        let (stored, _) = write_valid_stored_torrent(&ctx, "autoseed01", &video);
        let len = std::fs::metadata(&video).expect("metadata").len();
        let downloads = serde_json::json!([{
            "id": "autoseed01",
            "title": "Auto Seed Movie",
            "origin": { "type": "magnet", "value": "magnet:?xt=urn:btih:bad" },
            "kind": "torrent",
            "season": null,
            "episode": null,
            "episode_label": null,
            "poster_path": null,
            "folder": folder.display().to_string(),
            "file_len": len,
            "torrent_path": stored.display().to_string(),
            "completed_path": video.display().to_string(),
            "seeding_prompt": false,
            "outcome": { "state": "completed", "path": video.display().to_string() },
        }]);
        std::fs::write(
            playr.join(downloads_service::DOWNLOADS_FILE),
            serde_json::to_string(&downloads).expect("encode downloads"),
        )
        .expect("write downloads");
        let probe = BlockingProbe::new(
            "auto-seed-policy",
            BlockingOp::StartStoredSeed,
            &folder.display().to_string(),
        );
        probe.intercept_starts();
        *slot.lock().expect("probe slot") = Some(probe);
    });
    let probe = probe_slot
        .lock()
        .expect("probe slot")
        .clone()
        .expect("probe recorded");
    probe.wait_for_entered(BlockingOp::StartStoredSeed, 1);
    assert_eq!(
        probe.last_policy(),
        Some(VpnPolicy::Required),
        "auto-seeding on load must pass Required even with the profile opt-in"
    );
    pump_download_runtime(&harness, cx);
}

#[gpui_kit::test]
fn manual_retry_uses_profile_allow_no_vpn_policy(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "manretry1";
    let folder = root.path().join("Manual-Retry");
    std::fs::create_dir_all(&folder).expect("create folder");
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                id,
                DownloadStatus::Failed {
                    message: "retry".to_string(),
                },
                folder.clone(),
            ));
            if let Some(entry) = view.downloads_ctl.entry_mut(id) {
                entry.origin = DownloadOrigin::Magnet {
                    magnet: TEST_MAGNET_BAD.to_string(),
                };
            }
            view.set_allow_torrents_without_vpn(true, cx);
        });
    });
    let probe = BlockingProbe::new(
        "manual-retry-policy",
        BlockingOp::StartTorrent,
        &folder.display().to_string(),
    );
    probe.intercept_starts();
    open_window_action(&harness, cx, DownloadAction::Retry(id.to_string()));
    probe.wait_for_entered(BlockingOp::StartTorrent, 1);
    assert_eq!(
        probe.last_policy(),
        Some(VpnPolicy::AllowNoVpn),
        "manual Retry uses the profile no-VPN opt-in"
    );
    finish_download_jobs(&harness, cx);
    cx.run_until_parked();
    let persisted = settings_service::load(&profile_ctx(harness.state_root()));
    assert!(persisted.allow_torrents_without_vpn);
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end opt-out test covers download, seed, share, and protected survivors"
)]
fn opt_out_stops_unprotected_downloads_seeds_and_shares_and_keeps_protected(
    cx: &mut TestAppContext,
) {
    use crate::state::ui_copy::STOPPED_TORRENTS_WITHOUT_VPN;

    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let profile_ctx = profile_ctx(harness.state_root());
    let active_unprot_folder = root.path().join("active-unprotected");
    let active_prot_folder = root.path().join("active-protected");
    let seed_unprot_folder = root.path().join("seed-unprotected");
    let seed_prot_folder = root.path().join("seed-protected");
    for folder in [
        &active_unprot_folder,
        &active_prot_folder,
        &seed_unprot_folder,
        &seed_prot_folder,
    ] {
        std::fs::create_dir_all(folder).expect("create folder");
    }
    let active_unprot_file = active_unprot_folder.join("Movie.mkv");
    std::fs::write(&active_unprot_file, b"partial").expect("write partial");
    let seed_unprot_file = seed_unprot_folder.join("Movie.mkv");
    std::fs::write(&seed_unprot_file, b"completed").expect("write completed");
    let stored_share = write_stored_torrent(&profile_ctx, "opt-share-u");

    let unprot_active = HandleProbe::new("opt-out-active-unprotected");
    let prot_active = HandleProbe::new("opt-out-active-protected");
    let unprot_seed = HandleProbe::new("opt-out-seed-unprotected");
    let prot_seed = HandleProbe::new("opt-out-seed-protected");
    let unprot_share = HandleProbe::new("opt-out-share-unprotected");
    let prot_share = HandleProbe::new("opt-out-share-protected");
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                "opt-act-u",
                DownloadStatus::Downloading {
                    progress_bytes: 1,
                    total_bytes: 2,
                    download_bps: 0,
                    upload_bps: 0,
                    uploaded_bytes: 0,
                    peers: None,
                },
                active_unprot_folder.clone(),
            ));
            view.downloads_ctl.insert_entry(test_entry(
                "opt-act-p",
                DownloadStatus::Downloading {
                    progress_bytes: 1,
                    total_bytes: 2,
                    download_bps: 0,
                    upload_bps: 0,
                    uploaded_bytes: 0,
                    peers: None,
                },
                active_prot_folder.clone(),
            ));
            let mut seed_u = test_entry(
                "opt-seed-u",
                DownloadStatus::Seeding {
                    path: seed_unprot_file.clone(),
                    total_bytes: 8,
                    uploaded_bytes: 0,
                    upload_bps: 0,
                    peers: None,
                },
                seed_unprot_folder.clone(),
            );
            seed_u.session.completed_path = Some(seed_unprot_file.clone());
            view.downloads_ctl.insert_entry(seed_u);
            let mut seed_p = test_entry(
                "opt-seed-p",
                DownloadStatus::Seeding {
                    path: seed_prot_folder.join("Movie.mkv"),
                    total_bytes: 8,
                    uploaded_bytes: 0,
                    upload_bps: 0,
                    peers: None,
                },
                seed_prot_folder.clone(),
            );
            seed_p.session.completed_path = Some(seed_prot_folder.join("Movie.mkv"));
            view.downloads_ctl.insert_entry(seed_p);
            unprot_active.set_vpn_protection(Some(VpnProtection::Unprotected));
            view.test_attach_active_download("opt-act-u", unprot_active.clone(), true);
            view.test_attach_active_download("opt-act-p", prot_active.clone(), true);
            view.test_attach_active_seed_with_protection(
                "opt-seed-u",
                unprot_seed.clone(),
                VpnProtection::Unprotected,
            );
            view.test_attach_active_seed("opt-seed-p", prot_seed.clone());
            view.test_attach_share_with_protection(
                "opt-share-u",
                unprot_share.clone(),
                "Unprotected Share",
                VpnProtection::Unprotected,
            );
            view.test_attach_share("opt-share-p", prot_share.clone(), "Protected Share");
            view.set_allow_torrents_without_vpn(true, cx);
            assert_eq!(
                view.downloads_ctl.unprotected_entries.len(),
                2,
                "unprotected entries are tracked"
            );
            assert!(
                view.downloads_ctl
                    .unprotected_shares
                    .contains("opt-share-u"),
                "unprotected share is tracked"
            );
        });
    });
    cx.run_until_parked();
    let persisted_on = settings_service::load(&profile_ctx);
    assert!(persisted_on.allow_torrents_without_vpn);

    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.set_allow_torrents_without_vpn(false, cx);
        });
    });
    for _ in 0..3 {
        finish_download_jobs(&harness, cx);
    }
    cx.run_until_parked();

    for probe in [&unprot_active, &unprot_seed, &unprot_share] {
        assert_no_ui_violations(probe);
        assert_events_off_ui(probe);
        assert_eq!(
            probe.events().len(),
            1,
            "unprotected handle stops once: {:?}",
            probe.events()
        );
    }
    assert_eq!(unprot_active.events()[0].op, FakeOp::StopPreservingFiles);
    assert_eq!(unprot_seed.events()[0].op, FakeOp::Stop);
    assert_eq!(unprot_share.events()[0].op, FakeOp::Stop);
    for probe in [&prot_active, &prot_seed, &prot_share] {
        assert!(
            probe.events().is_empty(),
            "protected handle must keep running: {:?}",
            probe.events()
        );
    }
    assert!(active_unprot_file.exists(), "partial files are preserved");
    assert!(
        seed_unprot_file.exists(),
        "completed seed files are preserved"
    );
    assert!(
        !stored_share.exists(),
        "unprotected share torrent is removed"
    );
    let persisted_off = settings_service::load(&profile_ctx);
    assert!(!persisted_off.allow_torrents_without_vpn);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.downloads_runtime.has_active("opt-act-u"));
        assert!(view.downloads_runtime.has_active("opt-act-p"));
        assert!(!view.downloads_runtime.has_seed("opt-seed-u"));
        assert!(view.downloads_runtime.has_seed("opt-seed-p"));
        assert_eq!(
            view.downloads_runtime.share_ids(),
            vec!["opt-share-p".to_string()]
        );
        assert_eq!(
            view.downloads_ctl
                .entry("opt-act-u")
                .map(|entry| &entry.status),
            Some(&DownloadStatus::Failed {
                message: STOPPED_TORRENTS_WITHOUT_VPN.to_string(),
            })
        );
        assert_eq!(
            view.downloads_ctl
                .entry("opt-seed-u")
                .map(|entry| &entry.status),
            Some(&DownloadStatus::Completed {
                path: seed_unprot_file.clone(),
            })
        );
        assert!(view.downloads_ctl.share("opt-share-u").is_none());
        assert!(view.downloads_ctl.share("opt-share-p").is_some());
        assert!(view.downloads_ctl.unprotected_entries.is_empty());
        assert!(view.downloads_ctl.unprotected_shares.is_empty());
    });
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end profile-switch test covers A teardown, B isolation, and A restore"
)]
fn profile_switch_stops_unprotected_handles_and_isolates_opt_in(cx: &mut TestAppContext) {
    let harness = open_shell_with(cx, |root| {
        profile_service::create(Some(root), "bob", "Bob", Avatar::Orbit).expect("seed bob");
    });
    let root = tempfile::tempdir().expect("download root");
    let id = "swi-policy";
    let folder = root.path().join("Switch-Policy");
    std::fs::create_dir_all(&folder).expect("create folder");
    let active_probe = HandleProbe::new("switch-unprotected-active");
    active_probe.close_gate();
    let seed_probe = HandleProbe::new("switch-unprotected-seed");
    seed_probe.close_gate();
    let share_probe = HandleProbe::new("switch-unprotected-share");
    share_probe.close_gate();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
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
            ));
            view.test_attach_active_download_with_protection(
                id,
                active_probe.clone(),
                Some(VpnProtection::Unprotected),
            );

            view.test_attach_active_seed_with_protection(
                id,
                seed_probe.clone(),
                VpnProtection::Unprotected,
            );
            view.test_attach_share_with_protection(
                "swi-share",
                share_probe.clone(),
                "Switch Share",
                VpnProtection::Unprotected,
            );
            view.set_allow_torrents_without_vpn(true, cx);
        });
    });
    cx.run_until_parked();
    let profile_a_ctx = profile_ctx(harness.state_root());
    assert!(
        settings_service::load(&profile_a_ctx).allow_torrents_without_vpn,
        "profile A opt-in is saved"
    );
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).no_vpn_indicator_visible(),
            "profile A shows the No VPN indicator while unprotected work is active"
        );
    });
    let runtime = cx.update(|cx| harness.view.read(cx).downloads_runtime.clone());
    let mut restart = cx.expect_restart();
    request_profile_switch(&harness, cx);
    active_probe.wait_for_entered(FakeOp::StopPreservingFiles, 1);
    assert!(
        matches!(restart.try_recv(), Ok(None)),
        "switch waits for A handles to stop"
    );
    active_probe.open_gate();
    active_probe.wait_for_completed(FakeOp::StopPreservingFiles, 1);
    seed_probe.wait_for_entered(FakeOp::Stop, 1);
    seed_probe.open_gate();
    seed_probe.wait_for_completed(FakeOp::Stop, 1);
    share_probe.wait_for_entered(FakeOp::Stop, 1);
    share_probe.open_gate();
    share_probe.wait_for_completed(FakeOp::Stop, 1);
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_shutdown());
    pump_until(
        &harness,
        cx,
        "profile switch restarts after stopping handles",
        |_| matches!(restart.try_recv(), Ok(Some(_))),
    );
    assert!(runtime.is_shutting_down(), "old runtime shut down");
    assert_eq!(runtime.active_ids(), Vec::<String>::new());
    assert_eq!(runtime.seed_ids(), Vec::<String>::new());
    assert_eq!(runtime.share_ids(), Vec::<String>::new());
    assert_no_ui_violations(&active_probe);
    assert_no_ui_violations(&seed_probe);
    assert_no_ui_violations(&share_probe);
    assert_events_off_ui(&active_probe);
    assert_events_off_ui(&seed_probe);
    assert_events_off_ui(&share_probe);

    let closed = harness.close_view(cx);
    let bob = closed.reopen(cx);
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| {
            bob.view
                .read(cx)
                .profile_ctx()
                .and_then(|ctx| ctx.slug().map(ToOwned::to_owned))
        }),
        Some("bob".to_string()),
        "reload boots into profile B"
    );
    cx.update(|cx| {
        let view = bob.view.read(cx);
        assert!(
            !view.settings_ctl.settings.allow_torrents_without_vpn,
            "profile B loads default-off policy"
        );
        assert!(view.downloads_ctl.unprotected_entries.is_empty());
        assert!(view.downloads_ctl.unprotected_shares.is_empty());
        assert_eq!(view.downloads_runtime.active_ids(), Vec::<String>::new());
        assert!(
            !view.no_vpn_indicator_visible(),
            "profile B clears the No VPN indicator after the profile switch"
        );
    });

    let mut back_restart = cx.expect_restart();
    cx.update_window(bob.handle.into(), |_, window, cx| {
        bob.view.update(cx, |view, cx| {
            view.handle_profile_action(ProfileAction::Switch(String::new()), window, cx);
        });
    })
    .expect("switch back to default");
    cx.run_until_parked();
    pump_until(&bob, cx, "switch back to default restarts", |_| {
        matches!(back_restart.try_recv(), Ok(Some(_)))
    });
    let closed_bob = bob.close_view(cx);
    let default_again = closed_bob.reopen(cx);
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(
            default_again
                .view
                .read(cx)
                .settings_ctl
                .settings
                .allow_torrents_without_vpn,
            "profile A keeps its opt-in setting after switching back"
        );
    });
}

#[gpui_kit::test]
fn manual_share_submit_uses_profile_allow_no_vpn_policy(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("share source");
    let source = root.path().join("Share.mkv");
    std::fs::write(&source, vec![b'x'; 32 * 1024]).expect("write source");
    let probe = BlockingProbe::new(
        "manual-share-policy",
        BlockingOp::StartShare,
        &source.display().to_string(),
    );
    probe.intercept_starts();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            let input = view.downloads_ctl.share_input.clone();
            input.update(cx, |state, cx| {
                state.set_value(source.display().to_string(), window, cx);
            });
            view.downloads_ctl.share_dialog_open = true;
            view.submit_share(window, cx);
        });
    })
    .expect("submit share");
    probe.wait_for_entered(BlockingOp::StartShare, 1);
    assert_eq!(
        probe.last_policy(),
        Some(VpnPolicy::AllowNoVpn),
        "manual share submit uses the profile opt-in"
    );
    finish_download_jobs(&harness, cx);
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.downloads_ctl.share_busy);
        assert!(view.downloads_ctl.shares.is_empty());
    });
}

#[gpui_kit::test]
fn manual_seed_prompt_accept_uses_profile_allow_no_vpn_policy(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "manseed01";
    let folder = root.path().join("Seed-Prompt");
    std::fs::create_dir_all(&folder).expect("create folder");
    let video = folder.join("Movie.mkv");
    std::fs::write(&video, vec![b'x'; 32 * 1024]).expect("write video");
    let profile_ctx = profile_ctx(harness.state_root());
    let (stored, _) = write_valid_stored_torrent(&profile_ctx, id, &video);
    let probe = BlockingProbe::new(
        "manual-seed-policy",
        BlockingOp::StartStoredSeed,
        &folder.display().to_string(),
    );
    probe.intercept_starts();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            let mut entry = test_entry(
                id,
                DownloadStatus::Completed {
                    path: video.clone(),
                },
                folder.clone(),
            );
            entry.session.torrent_path = Some(stored);
            entry.session.completed_path = Some(video);
            entry.seeding_prompt = true;
            view.downloads_ctl.insert_entry(entry);
            view.accept_seeding_prompt(id, cx);
        });
    });
    probe.wait_for_entered(BlockingOp::StartStoredSeed, 1);
    assert_eq!(
        probe.last_policy(),
        Some(VpnPolicy::AllowNoVpn),
        "manual seed prompt acceptance uses the profile opt-in"
    );
    finish_download_jobs(&harness, cx);
}

#[gpui_kit::test]
fn seeding_policy_seed_auto_start_requires_vpn(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "autopol01";
    let folder = root.path().join("Auto-Policy-Seed");
    std::fs::create_dir_all(&folder).expect("create folder");
    let video = folder.join("Movie.mkv");
    std::fs::write(&video, vec![b'x'; 32 * 1024]).expect("write video");
    let profile_ctx = profile_ctx(harness.state_root());
    let (stored, _) = write_valid_stored_torrent(&profile_ctx, id, &video);
    let probe = BlockingProbe::new(
        "auto-policy-seed",
        BlockingOp::StartStoredSeed,
        &folder.display().to_string(),
    );
    probe.intercept_starts();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.settings_ctl.settings.seeding_policy = SeedingPolicy::Seed;
            let mut entry = test_entry(
                id,
                DownloadStatus::Completed {
                    path: video.clone(),
                },
                folder.clone(),
            );
            entry.session.torrent_path = Some(stored);
            entry.session.completed_path = Some(video);
            view.downloads_ctl.insert_entry(entry);
            view.apply_seeding_policy(cx);
        });
    });
    probe.wait_for_entered(BlockingOp::StartStoredSeed, 1);
    assert_eq!(
        probe.last_policy(),
        Some(VpnPolicy::Required),
        "seeding policy Always loop must require VPN even with profile opt-in"
    );
    finish_download_jobs(&harness, cx);
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one test seeds active, seed, and share failure fixtures to assert no auto-restart"
)]
fn vpn_loss_failures_surface_and_do_not_restart_unprotected(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let active_id = "vpnloss-a";
    let seed_id = "vpnloss-s";
    let active_folder = root.path().join("VPN-Loss-Active");
    let seed_folder = root.path().join("VPN-Loss-Seed");
    std::fs::create_dir_all(&active_folder).expect("create active folder");
    std::fs::create_dir_all(&seed_folder).expect("create seed folder");
    let seed_file = seed_folder.join("Movie.mkv");
    std::fs::write(&seed_file, vec![b'x'; 32 * 1024]).expect("write seed file");

    let active_probe = HandleProbe::new("vpn-loss-active");
    active_probe.set_vpn_protection(Some(VpnProtection::Unprotected));
    active_probe.set_download_progress(DownloadProgress {
        state: EngineDownloadState::Failed,
        progress_bytes: 4,
        total_bytes: 10,
        download_bps: 0,
        upload_bps: 0,
        uploaded_bytes: 0,
        peers: None,
        file_index: None,
        file_len: None,
        file_path: None,
        error: Some("VPN interface went away".to_string()),
    });
    let seed_probe = HandleProbe::new("vpn-loss-seed");
    seed_probe.set_vpn_protection(Some(VpnProtection::Unprotected));
    seed_probe.set_share_progress(ShareProgress {
        state: ShareState::Failed,
        total_bytes: 10,
        verified_bytes: 10,
        uploaded_bytes: 0,
        upload_bps: 0,
        peers: None,
        error: Some("VPN interface went away".to_string()),
    });
    let share_probe = HandleProbe::new("vpn-loss-share");
    share_probe.set_vpn_protection(Some(VpnProtection::Unprotected));
    share_probe.set_share_progress(ShareProgress {
        state: ShareState::Failed,
        total_bytes: 10,
        verified_bytes: 10,
        uploaded_bytes: 0,
        upload_bps: 0,
        peers: None,
        error: Some("VPN interface went away".to_string()),
    });
    let start_probe = BlockingProbe::new(
        "vpn-loss-restart-guard",
        BlockingOp::StartTorrent,
        &active_folder.display().to_string(),
    );
    start_probe.intercept_starts();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            let mut active = test_entry(
                active_id,
                DownloadStatus::Downloading {
                    progress_bytes: 4,
                    total_bytes: 10,
                    download_bps: 0,
                    upload_bps: 0,
                    uploaded_bytes: 0,
                    peers: None,
                },
                active_folder,
            );
            active.origin = DownloadOrigin::Magnet {
                magnet: TEST_MAGNET_BAD.to_string(),
            };
            view.downloads_ctl.insert_entry(active);
            let mut seed = test_entry(
                seed_id,
                DownloadStatus::Seeding {
                    path: seed_file.clone(),
                    total_bytes: 10,
                    uploaded_bytes: 0,
                    upload_bps: 0,
                    peers: None,
                },
                seed_folder,
            );
            seed.session.completed_path = Some(seed_file);
            view.downloads_ctl.insert_entry(seed);
            view.test_attach_active_download(active_id, active_probe.clone(), true);
            view.test_attach_active_seed(seed_id, seed_probe.clone());
            view.test_attach_share_with_protection(
                "vpnloss-share",
                share_probe.clone(),
                "VPN Loss Share",
                VpnProtection::Unprotected,
            );
            view.test_poll_downloads_once(cx);
        });
    });
    cx.run_until_parked();
    assert!(
        start_probe.events().is_empty(),
        "VPN loss must not auto-restart unprotected downloads"
    );
    assert_eq!(
        active_probe.events().len(),
        1,
        "failed active handle is released off UI"
    );
    assert_eq!(active_probe.events()[0].op, FakeOp::Drop);
    assert_eq!(seed_probe.events().len(), 1);
    assert_eq!(seed_probe.events()[0].op, FakeOp::Drop);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(matches!(
            view.downloads_ctl.entry(active_id).map(|entry| &entry.status),
            Some(DownloadStatus::Failed { message }) if message.contains("VPN interface went away")
        ));
        assert!(matches!(
            view.downloads_ctl.entry(seed_id).map(|entry| &entry.status),
            Some(DownloadStatus::Failed { message }) if message.contains("VPN interface went away")
        ));
        assert_eq!(
            view.downloads_ctl
                .share("vpnloss-share")
                .map(|share| &share.progress.state),
            Some(&ShareState::Failed)
        );
        assert!(view.downloads_ctl.unprotected_entries.is_empty());
        assert!(view.downloads_ctl.unprotected_shares.is_empty());
        assert!(!view.downloads_runtime.has_active(active_id));
        assert!(!view.downloads_runtime.has_seed(seed_id));
    });
}

#[gpui_kit::test]
fn allow_no_vpn_toggle_respects_writes_block_and_save_settings_preserves_it(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.profiles_ctl.storage_operation_in_progress = true;
            view.set_allow_torrents_without_vpn(true, cx);
            assert!(
                !view.settings_ctl.settings.allow_torrents_without_vpn,
                "blocked writes leave the setting unchanged"
            );
            view.profiles_ctl.storage_operation_in_progress = false;
            view.set_allow_torrents_without_vpn(true, cx);
            assert!(view.settings_ctl.settings.allow_torrents_without_vpn);
            view.save_settings(cx);
        });
    });
    cx.run_until_parked();
    cx.run_until_parked();
    let persisted = settings_service::load(&profile_ctx(harness.state_root()));
    assert!(
        persisted.allow_torrents_without_vpn,
        "save_settings preserves the immediate-save opt-in"
    );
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
    pump_until(
        &harness,
        cx,
        "quit runs after download shutdown completes",
        |cx| cx.update(|cx| harness.view.read(cx).test_quit_requests.get()) >= 1,
    );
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
    pump_until(
        &harness,
        cx,
        "profile switch restarts after download shutdown and save",
        |_| matches!(restart.try_recv(), Ok(Some(_))),
    );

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

#[gpui_kit::test]
fn attach_test_hooks_track_only_unprotected_torrents_and_shares(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let unprotected = HandleProbe::new("hook-unprotected");
    unprotected.set_vpn_protection(Some(VpnProtection::Unprotected));
    let protected = HandleProbe::new("hook-protected");
    protected.set_vpn_protection(Some(VpnProtection::Protected {
        interface: "tun0".to_string(),
    }));
    let unknown = HandleProbe::new("hook-unknown");
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_attach_active_download("act-u", unprotected.clone(), true);
            view.test_attach_active_download("act-p", protected.clone(), true);
            view.test_attach_active_download("act-unknown", unknown.clone(), true);
            view.test_attach_active_download("act-non-torrent", unprotected.clone(), false);
            view.test_attach_active_download_with_protection(
                "act-with-u",
                unprotected.clone(),
                Some(VpnProtection::Unprotected),
            );
            view.test_attach_active_download_with_protection(
                "act-with-p",
                protected.clone(),
                Some(VpnProtection::Protected {
                    interface: "tun0".to_string(),
                }),
            );
            view.test_attach_active_download_with_protection(
                "act-with-none",
                unknown.clone(),
                None,
            );

            view.test_attach_active_seed("seed-u", unprotected.clone());
            view.test_attach_active_seed("seed-p", protected.clone());
            view.test_attach_active_seed("seed-unknown", unknown.clone());
            view.test_attach_active_seed_with_protection(
                "seed-with-u",
                unprotected.clone(),
                VpnProtection::Unprotected,
            );
            view.test_attach_active_seed_with_protection(
                "seed-with-p",
                protected.clone(),
                VpnProtection::Protected {
                    interface: "tun0".to_string(),
                },
            );

            view.test_attach_share("share-default", protected.clone(), "Default Share");
            view.test_attach_share_with_protection(
                "share-u",
                unprotected.clone(),
                "Unprotected Share",
                VpnProtection::Unprotected,
            );
            view.test_attach_share_with_protection(
                "share-p",
                protected.clone(),
                "Protected Share",
                VpnProtection::Protected {
                    interface: "tun0".to_string(),
                },
            );

            let entries = &view.downloads_ctl.unprotected_entries;
            assert_eq!(entries.len(), 4, "unprotected entries: {entries:?}");
            for id in ["act-u", "act-with-u", "seed-u", "seed-with-u"] {
                assert!(entries.contains(id), "missing unprotected entry {id}");
            }
            let shares = &view.downloads_ctl.unprotected_shares;
            assert_eq!(shares.len(), 1, "unprotected shares: {shares:?}");
            assert!(shares.contains("share-u"));
            assert!(view.downloads_ctl.share("share-u").is_some());
        });
    });
}
