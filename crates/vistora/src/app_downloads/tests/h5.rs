#[cfg(unix)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::MutexGuard;
use std::sync::{Arc, Condvar, Mutex};

use gpui_kit::AppContext as _;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;

use crate::app_profiles::test_support::{ShellHarness, open_shell, open_shell_with};
use crate::navigation::Page;
use crate::pages::downloads::DownloadAction;
use crate::services::ProfileContext;
use crate::services::downloads_service::test_support::{
    BlockingOp, BlockingProbe, FakeOp, HandleProbe, fake_share_handle,
    fake_share_handle_with_protection,
};
use crate::services::downloads_service::{
    self, DownloadRuntime, DownloadStatus, ShareProgress, ShareState, TorrentSessionMeta,
    VpnProtection,
};
#[cfg(unix)]
use crate::services::downloads_service::{DownloadKind, DownloadOrigin, EngineDownloadState};
#[cfg(unix)]
use crate::services::visibility_service::{Visibility, VisibilityPolicy};
use crate::services::{MediaKind, MediaRef};
use crate::state::downloads_state::{ExportDialog, ExportTarget, RemoveConfirm};
use crate::state::ui_copy::STOPPED_TORRENTS_WITHOUT_VPN;

use super::{
    assert_blocking_events_off_ui, create_download_folder, finish_download_jobs,
    open_window_action, test_entry, write_stored_torrent, write_valid_stored_torrent,
};

const MAGNET_BAD: &str = "magnet:?xt=urn:btih:bad";

#[cfg(unix)]
static LINK_ADMIN_ENV_LOCK: Mutex<()> = Mutex::new(());

#[cfg(unix)]
struct LinkAdminEnvGuard {
    _lock: MutexGuard<'static, ()>,
    previous: Option<OsString>,
}

#[cfg(unix)]
impl LinkAdminEnvGuard {
    #[expect(
        unsafe_code,
        reason = "edition 2024 makes env::set_var unsafe; LINK_ADMIN_ENV_LOCK serializes PLAYR_MODERATION_ADMIN mutation"
    )]
    fn enable() -> Self {
        let lock = LINK_ADMIN_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = std::env::var_os("PLAYR_MODERATION_ADMIN");
        // SAFETY: `lock` moves into the guard and holds LINK_ADMIN_ENV_LOCK while the test runs.
        unsafe {
            std::env::set_var("PLAYR_MODERATION_ADMIN", "1");
        }
        Self {
            _lock: lock,
            previous,
        }
    }
}

#[cfg(unix)]
impl Drop for LinkAdminEnvGuard {
    #[expect(
        unsafe_code,
        reason = "edition 2024 makes env::set_var/remove_var unsafe; LINK_ADMIN_ENV_LOCK serializes PLAYR_MODERATION_ADMIN mutation"
    )]
    fn drop(&mut self) {
        // SAFETY: the guard still holds LINK_ADMIN_ENV_LOCK until after this restore.
        unsafe {
            if let Some(value) = &self.previous {
                std::env::set_var("PLAYR_MODERATION_ADMIN", value);
            } else {
                std::env::remove_var("PLAYR_MODERATION_ADMIN");
            }
        }
    }
}

#[cfg(unix)]
fn write_fake_link_ytdlp(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;

    let path = dir.join("fake-link-yt-dlp");
    let body = r#"#!/bin/sh
saw_probe=0
for arg in "$@"; do
  if [ "$arg" = "-g" ]; then saw_probe=1; fi
done
if [ "$saw_probe" = 1 ]; then
  printf 'title:Clean Title\nhttps://cdn.example.com/media/porn/clip.mp4\n'
  exit 0
fi
template=""
expect_o=0
for arg in "$@"; do
  if [ "$expect_o" = 1 ]; then template="$arg"; expect_o=0; fi
  if [ "$arg" = "-o" ]; then expect_o=1; fi
done
dir="${template%/*}"
out="$dir/Movie.mp4"
printf 'payload' > "$out"
printf '%s\n' "$out"
"#;
    std::fs::write(&path, body).expect("write fake yt-dlp");
    let mut permissions = std::fs::metadata(&path)
        .expect("script metadata")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).expect("chmod fake yt-dlp");
    path
}

fn submit_download(harness: &ShellHarness, root: &Path, input: &str, cx: &mut TestAppContext) {
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.downloads_ctl.download_root = root.to_path_buf();
            let add_input = view.downloads_ctl.add_input.clone();
            add_input.update(cx, |state, cx| {
                state.set_value(input.to_string(), window, cx);
            });
            view.submit_download_input(window, cx);
        });
    })
    .expect("update_window failed");
}

fn write_seed_probe_state(root: &Path) {
    let playr = root.join("playr");
    std::fs::create_dir_all(&playr).expect("create playr dir");
    let folder = root.join("downloads").join("Seed-Movie-h5seed01");
    let payload = serde_json::json!([{
        "id": "h5seed01",
        "title": "Seed Probe Movie",
        "origin": {
            "type": "magnet",
            "value": format!("magnet:?xt=urn:btih:{}", "e".repeat(40)),
        },
        "kind": "torrent",
        "season": null,
        "episode": null,
        "episode_label": null,
        "poster_path": null,
        "folder": folder.display().to_string(),
        "outcome": {
            "state": "pending",
            "progress_bytes": 0,
            "total_bytes": 0,
            "paused": true,
        },
    }]);
    std::fs::write(
        playr.join(downloads_service::DOWNLOADS_FILE),
        serde_json::to_string(&payload).expect("encode downloads json"),
    )
    .expect("write downloads json");
}

#[gpui_kit::test]
fn details_render_does_not_probe_existing_path_for_download_action(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let media = MediaRef {
        id: "h5details01".to_string(),
        title: "Bare Relative Film".to_string(),
        kind: MediaKind::Movie,
        source_label: "Catalog".to_string(),
        play_target: Some("existing-bare-film".to_string()),
        ..MediaRef::default()
    };
    let probe = BlockingProbe::new(
        "existing-path",
        BlockingOp::ExistingPathProbe,
        "existing-bare-film",
    );
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.page = Page::Details;
            view.details_ctl.selected = Some(media.clone());
            cx.notify();
        });
        window.render_frame(cx);
    })
    .expect("update_window failed");
    assert_blocking_events_off_ui(&probe, "details download action render");
    let events = probe.events();
    assert!(
        events.is_empty(),
        "details render probed the filesystem for a bare relative target: {events:?}"
    );
}

#[gpui_kit::test]
fn add_download_creates_folder_and_starts_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let prefix = root.path().display().to_string();
    let folder_probe = BlockingProbe::new("folder", BlockingOp::CreateFolder, &prefix);
    folder_probe.close_gate();
    let start_probe = BlockingProbe::new("start", BlockingOp::StartTorrent, &prefix);
    start_probe.close_gate();

    submit_download(&harness, root.path(), MAGNET_BAD, cx);
    assert_blocking_events_off_ui(&folder_probe, "folder creation");
    assert_blocking_events_off_ui(&start_probe, "engine start");

    finish_download_jobs(&harness, cx);
    folder_probe.wait_for_entered(BlockingOp::CreateFolder, 1);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let entry = view
            .downloads_ctl
            .entries
            .iter()
            .find(|entry| entry.folder.starts_with(root.path()))
            .expect("entry inserted while folder creation is in flight");
        assert_eq!(entry.status, DownloadStatus::Resolving);
    });
    folder_probe.open_gate();
    folder_probe.wait_for_completed(BlockingOp::CreateFolder, 1);
    finish_download_jobs(&harness, cx);

    start_probe.wait_for_entered(BlockingOp::StartTorrent, 1);
    start_probe.open_gate();
    start_probe.wait_for_completed(BlockingOp::StartTorrent, 1);
    finish_download_jobs(&harness, cx);

    assert_blocking_events_off_ui(&folder_probe, "folder creation");
    assert_blocking_events_off_ui(&start_probe, "engine start");
    cx.update(|cx| {
        let entry = harness
            .view
            .read(cx)
            .downloads_ctl
            .entries
            .iter()
            .find(|entry| entry.folder.starts_with(root.path()))
            .cloned()
            .expect("entry exists after start failure");
        assert!(
            matches!(entry.status, DownloadStatus::Failed { .. }),
            "invalid magnet start fails: {:?}",
            entry.status
        );
    });
}

#[gpui_kit::test]
fn load_downloads_seed_inspection_off_ui(cx: &mut TestAppContext) {
    let probe = BlockingProbe::new("seed", BlockingOp::CanSeedFromStored, "h5seed01");
    probe.close_gate();
    let harness = open_shell_with(cx, write_seed_probe_state);
    assert_blocking_events_off_ui(&probe, "stored seed inspection");
    probe.wait_for_entered(BlockingOp::CanSeedFromStored, 1);
    probe.open_gate();
    probe.wait_for_completed(BlockingOp::CanSeedFromStored, 1);
    finish_download_jobs(&harness, cx);
    assert_blocking_events_off_ui(&probe, "stored seed inspection");
    cx.update(|cx| {
        assert!(
            harness
                .view
                .read(cx)
                .downloads_ctl
                .entry("h5seed01")
                .is_some(),
            "seeded entry loads after inspection"
        );
    });
}

#[gpui_kit::test]
fn request_remove_plans_deletion_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "h5del0001";
    let (folder, video) = create_download_folder(root.path(), id);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                id,
                DownloadStatus::Failed {
                    message: "boom".to_string(),
                },
                folder,
            ));
        });
    });
    let prefix = root.path().display().to_string();
    let plan_probe = BlockingProbe::new("plan", BlockingOp::PlanEntryDeletion, &prefix);
    plan_probe.close_gate();
    let candidates_probe =
        BlockingProbe::new("candidates", BlockingOp::DeletionCandidates, &prefix);
    candidates_probe.close_gate();

    open_window_action(&harness, cx, DownloadAction::RequestRemove(id.to_string()));
    let mut violations = plan_probe.violations();
    violations.extend(candidates_probe.violations());
    assert!(
        violations.is_empty(),
        "remove planning ran blocking work on the UI thread: {violations:?}"
    );

    candidates_probe.wait_for_entered(BlockingOp::DeletionCandidates, 1);
    candidates_probe.open_gate();
    candidates_probe.wait_for_completed(BlockingOp::DeletionCandidates, 1);
    plan_probe.wait_for_entered(BlockingOp::PlanEntryDeletion, 1);
    plan_probe.open_gate();
    plan_probe.wait_for_completed(BlockingOp::PlanEntryDeletion, 1);
    finish_download_jobs(&harness, cx);

    assert_blocking_events_off_ui(&plan_probe, "remove planning");
    assert_blocking_events_off_ui(&candidates_probe, "deletion candidates");
    cx.update(|cx| {
        let confirm = harness
            .view
            .read(cx)
            .downloads_ctl
            .remove_confirm
            .clone()
            .expect("remove confirmation opens");
        assert_eq!(confirm.entry_id, id);
        assert_eq!(confirm.paths, vec![video]);
        assert_eq!(confirm.error, None);
    });
}

#[gpui_kit::test]
fn request_remove_ignores_stale_status_while_planning(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "h5del0002";
    let (folder, _) = create_download_folder(root.path(), id);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                id,
                DownloadStatus::Failed {
                    message: "boom".to_string(),
                },
                folder,
            ));
        });
    });
    let prefix = root.path().display().to_string();
    let plan_probe = BlockingProbe::new("stale-plan", BlockingOp::PlanEntryDeletion, &prefix);
    plan_probe.close_gate();

    open_window_action(&harness, cx, DownloadAction::RequestRemove(id.to_string()));
    assert_blocking_events_off_ui(&plan_probe, "remove planning");
    plan_probe.wait_for_entered(BlockingOp::PlanEntryDeletion, 1);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            if let Some(entry) = view.downloads_ctl.entry_mut(id) {
                entry.status = DownloadStatus::Paused {
                    progress_bytes: 1,
                    total_bytes: 2,
                };
            }
        });
    });
    plan_probe.open_gate();
    plan_probe.wait_for_completed(BlockingOp::PlanEntryDeletion, 1);
    finish_download_jobs(&harness, cx);
    assert_blocking_events_off_ui(&plan_probe, "remove planning");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).downloads_ctl.remove_confirm.is_none(),
            "stale status change cancels the planned confirmation"
        );
    });
}

#[gpui_kit::test]
fn confirm_remove_delete_plans_and_executes_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "h5del0003";
    let (folder, video) = create_download_folder(root.path(), id);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                id,
                DownloadStatus::Failed {
                    message: "boom".to_string(),
                },
                folder.clone(),
            ));
            view.downloads_ctl.remove_confirm = Some(RemoveConfirm {
                entry_id: id.to_string(),
                title: format!("Title {id}"),
                paths: vec![video.clone()],
                error: None,
            });
        });
    });
    let prefix = root.path().display().to_string();
    let plan_probe = BlockingProbe::new("listed-plan", BlockingOp::PlanListedDeletion, &prefix);
    plan_probe.close_gate();
    let execute_probe = BlockingProbe::new("execute", BlockingOp::ExecuteEntryDeletion, &prefix);
    let cleanup_probe =
        BlockingProbe::new("cleanup", BlockingOp::CleanupEntryTorrentState, &prefix);

    open_window_action(&harness, cx, DownloadAction::RemoveDelete(id.to_string()));
    let mut violations = plan_probe.violations();
    violations.extend(execute_probe.violations());
    violations.extend(cleanup_probe.violations());
    assert!(
        violations.is_empty(),
        "delete confirmation ran blocking work on the UI thread: {violations:?}"
    );

    plan_probe.wait_for_entered(BlockingOp::PlanListedDeletion, 1);
    plan_probe.open_gate();
    plan_probe.wait_for_completed(BlockingOp::PlanListedDeletion, 1);
    finish_download_jobs(&harness, cx);
    finish_download_jobs(&harness, cx);

    assert_blocking_events_off_ui(&plan_probe, "listed deletion plan");
    assert_blocking_events_off_ui(&execute_probe, "deletion execution");
    assert_blocking_events_off_ui(&cleanup_probe, "torrent state cleanup");
    assert!(!video.exists(), "listed file is deleted");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).downloads_ctl.entry(id).is_none(),
            "entry is removed after deletion"
        );
    });
}

#[gpui_kit::test]
fn export_dialog_default_path_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "h5exp0001";
    let folder = root.path().join(format!("Title-{id}"));
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                id,
                DownloadStatus::Failed {
                    message: "boom".to_string(),
                },
                folder,
            ));
        });
    });
    let prefix = root.path().display().to_string();
    let probe = BlockingProbe::new("default-export", BlockingOp::DefaultExportPath, &prefix);
    probe.close_gate();

    open_window_action(&harness, cx, DownloadAction::ExportTorrent(id.to_string()));
    assert_blocking_events_off_ui(&probe, "default export path");
    probe.wait_for_entered(BlockingOp::DefaultExportPath, 1);
    probe.open_gate();
    probe.wait_for_completed(BlockingOp::DefaultExportPath, 1);
    finish_download_jobs(&harness, cx);

    assert_blocking_events_off_ui(&probe, "default export path");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let dialog = view
            .downloads_ctl
            .export_dialog
            .as_ref()
            .expect("export dialog opens");
        assert_eq!(dialog.target, ExportTarget::Entry(id.to_string()));
        let expected = root.path().join(format!("Title-{id}.torrent"));
        assert_eq!(
            view.downloads_ctl.export_input.read(cx).value(),
            expected.display().to_string()
        );
    });
}

#[gpui_kit::test]
fn confirm_export_reads_and_writes_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "h5exp0002";
    let (folder, video) = create_download_folder(root.path(), id);
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let (stored, bytes) = write_valid_stored_torrent(&profile_ctx, id, &video);
    let destination = root.path().join("exported.torrent");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            let mut entry = test_entry(
                id,
                DownloadStatus::Completed {
                    path: video.clone(),
                },
                folder,
            );
            entry.session = TorrentSessionMeta {
                torrent_path: Some(stored),
                completed_path: Some(video),
                ..TorrentSessionMeta::default()
            };
            view.downloads_ctl.insert_entry(entry);
            view.downloads_ctl.export_dialog = Some(ExportDialog {
                target: ExportTarget::Entry(id.to_string()),
                title: format!("Title {id}"),
                error: None,
            });
            let input = view.downloads_ctl.export_input.clone();
            input.update(cx, |state, cx| {
                state.set_value(destination.display().to_string(), window, cx);
            });
        });
    })
    .expect("update_window failed");
    let prefix = root.path().display().to_string();
    let read_probe = BlockingProbe::new("entry-bytes", BlockingOp::EntryTorrentBytes, &prefix);
    read_probe.close_gate();
    let write_probe = BlockingProbe::new("export-write", BlockingOp::ExportTorrentFile, &prefix);
    write_probe.close_gate();

    open_window_action(&harness, cx, DownloadAction::ConfirmExport);
    let mut violations = read_probe.violations();
    violations.extend(write_probe.violations());
    assert!(
        violations.is_empty(),
        "torrent export ran blocking work on the UI thread: {violations:?}"
    );

    read_probe.wait_for_entered(BlockingOp::EntryTorrentBytes, 1);
    read_probe.open_gate();
    read_probe.wait_for_completed(BlockingOp::EntryTorrentBytes, 1);
    write_probe.wait_for_entered(BlockingOp::ExportTorrentFile, 1);
    write_probe.open_gate();
    write_probe.wait_for_completed(BlockingOp::ExportTorrentFile, 1);
    finish_download_jobs(&harness, cx);

    assert_blocking_events_off_ui(&read_probe, "entry torrent bytes");
    assert_blocking_events_off_ui(&write_probe, "export write");
    assert_eq!(std::fs::read(&destination).expect("exported bytes"), bytes);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.downloads_ctl.export_dialog.is_none());
        assert_eq!(
            view.downloads_ctl.export_feedback,
            Some(format!("Exported .torrent to {}", destination.display()))
        );
    });
}

#[gpui_kit::test]
fn persist_downloads_queues_latest_snapshot_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let state_dir = profile_ctx.state_dir();
    let state_prefix = state_dir.display().to_string();
    let probe = BlockingProbe::new("save-downloads", BlockingOp::SaveDownloads, &state_prefix);

    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.downloads_ctl.insert_entry(test_entry(
                "h5persist1",
                DownloadStatus::Failed {
                    message: "first".to_string(),
                },
                root.path().join("first"),
            ));
            view.persist_downloads(cx);
        });
    });
    assert_blocking_events_off_ui(&probe, "downloads persistence");
    let events = probe.events();
    assert!(
        events.is_empty(),
        "persist_downloads must queue the write instead of saving synchronously: {events:?}"
    );
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            if let Some(entry) = view.downloads_ctl.entry_mut("h5persist1") {
                entry.title = "Latest Snapshot".to_string();
            }
            view.persist_downloads(cx);
        });
    });
    assert_blocking_events_off_ui(&probe, "downloads persistence");
    drop(probe);
    cx.run_until_parked();
    cx.run_until_parked();

    let loaded = downloads_service::load(&profile_ctx);
    assert_eq!(loaded.len(), 1, "latest downloads snapshot persisted");
    assert_eq!(loaded[0].id, "h5persist1");
    assert_eq!(loaded[0].title, "Latest Snapshot");
}

#[gpui_kit::test]
fn stop_share_removes_stored_torrent_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let id = "h5share01";
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let stored = write_stored_torrent(&profile_ctx, id);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_attach_share(id, HandleProbe::new("share-cleanup"), "Shared Film");
        });
    });
    let probe = BlockingProbe::new("share-remove", BlockingOp::RemoveStoredTorrentForId, id);

    open_window_action(&harness, cx, DownloadAction::StopShare(id.to_string()));
    assert_blocking_events_off_ui(&probe, "share stored torrent removal");
    finish_download_jobs(&harness, cx);

    assert_blocking_events_off_ui(&probe, "share stored torrent removal");
    assert!(!stored.exists(), "share stored torrent state is removed");
}

#[gpui_kit::test]
fn start_engine_runs_once_and_cancel_discards_late_handle_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "h5start01";
    let (folder, _) = create_download_folder(root.path(), id);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            let mut entry = test_entry(
                id,
                DownloadStatus::Failed {
                    message: "retry".to_string(),
                },
                folder.clone(),
            );
            entry.origin = crate::state::downloads_state::DownloadOrigin::Magnet {
                magnet: MAGNET_BAD.to_string(),
            };
            view.downloads_ctl.insert_entry(entry);
        });
    });
    let prefix = root.path().display().to_string();
    let probe = BlockingProbe::new("start-once", BlockingOp::StartTorrent, &prefix);
    probe.close_gate();

    open_window_action(&harness, cx, DownloadAction::Retry(id.to_string()));
    assert_blocking_events_off_ui(&probe, "engine start");
    probe.wait_for_entered(BlockingOp::StartTorrent, 1);
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            assert!(
                view.start_download_engine(id, cx),
                "duplicate start request is accepted without spawning another job"
            );
        });
    });
    open_window_action(&harness, cx, DownloadAction::Cancel(id.to_string()));
    assert_blocking_events_off_ui(&probe, "engine start");
    probe.open_gate();
    probe.wait_for_completed(BlockingOp::StartTorrent, 1);
    finish_download_jobs(&harness, cx);
    finish_download_jobs(&harness, cx);

    assert_blocking_events_off_ui(&probe, "engine start");
    let events = probe.events();
    assert_eq!(
        events.len(),
        1,
        "only one engine start may run for an id: {events:?}"
    );
    assert!(!folder.exists(), "cancel removed the download folder");
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).downloads_ctl.entry(id).is_none(),
            "cancel removes the entry after cleanup"
        );
    });
}

#[cfg(unix)]
#[gpui_kit::test]
fn link_download_forwards_visibility_allow_adult(cx: &mut TestAppContext) {
    let _env = LinkAdminEnvGuard::enable();
    let root = tempfile::tempdir().expect("root");
    let bin = write_fake_link_ytdlp(root.path());
    let folder = root.path().join("download");
    let harness = open_shell(cx);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.ytdlp_bin = Some(bin.to_string_lossy().into_owned());
            view.profiles_ctl.visibility = VisibilityPolicy::new(Visibility::Allow);
        });
    });
    let job = cx.update(|cx| {
        let view = harness.view.read(cx);
        let mut entry = test_entry(
            "h5link01",
            DownloadStatus::Failed {
                message: "retry".to_string(),
            },
            folder.clone(),
        );
        entry.origin = DownloadOrigin::Link {
            url: "https://example.com/watch?v=1".to_string(),
        };
        entry.kind = DownloadKind::Link;
        view.build_engine_start_job(
            &entry,
            crate::services::settings_service::TorrentStartIntent::Manual,
        )
        .expect("link start job")
        .1
    });
    let handle = job().expect("start link download");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let progress = loop {
        let progress = handle.progress();
        if matches!(
            progress.state,
            EngineDownloadState::Completed
                | EngineDownloadState::Failed
                | EngineDownloadState::Cancelled
        ) {
            break progress;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for link download: {progress:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert_eq!(
        progress.state,
        EngineDownloadState::Completed,
        "visibility allow_adult must reach link download moderation: {progress:?}"
    );
    assert_eq!(
        std::fs::read(folder.join("Movie.mp4")).expect("read output"),
        b"payload"
    );
}

#[gpui_kit::test]
fn persist_downloads_failure_reports_status(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let blocked_path = profile_ctx
        .state_dir()
        .join(downloads_service::DOWNLOADS_FILE);
    std::fs::create_dir_all(&blocked_path).expect("block downloads file with a directory");
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.downloads_ctl.insert_entry(test_entry(
                "h5fail01",
                DownloadStatus::Failed {
                    message: "boom".to_string(),
                },
                root.path().join("folder"),
            ));
            view.persist_downloads(cx);
        });
    });
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|cx| {
        let status = harness
            .view
            .read(cx)
            .status
            .clone()
            .expect("downloads persistence failure reports status");
        assert!(
            status.text.starts_with("Couldn't save downloads: "),
            "unexpected persistence failure status: {}",
            status.text
        );
    });
}

struct ShareStartGate {
    state: Mutex<ShareGateState>,
    ready: Condvar,
}

struct ShareGateState {
    entered: bool,
    released: bool,
}

impl ShareStartGate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ShareGateState {
                entered: false,
                released: false,
            }),
            ready: Condvar::new(),
        })
    }

    fn block_until_released(&self) {
        let mut state = self.state.lock().expect("share gate lock poisoned");
        state.entered = true;
        self.ready.notify_all();
        while !state.released {
            state = self.ready.wait(state).expect("share gate lock poisoned");
        }
        drop(state);
    }

    fn wait_entered(&self) {
        let mut state = self.state.lock().expect("share gate lock poisoned");
        while !state.entered {
            state = self.ready.wait(state).expect("share gate lock poisoned");
        }
        drop(state);
    }

    fn release(&self) {
        let mut state = self.state.lock().expect("share gate lock poisoned");
        state.released = true;
        self.ready.notify_all();
        drop(state);
    }
}

fn write_share_source(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("share source dir");
    let path = dir.path().join(name);
    std::fs::write(&path, vec![b'x'; 32 * 1024]).expect("write share source");
    (dir, path)
}

const fn test_share_progress() -> ShareProgress {
    ShareProgress {
        state: ShareState::Seeding,
        total_bytes: 64,
        verified_bytes: 64,
        uploaded_bytes: 8,
        upload_bps: 4,
        peers: Some(2),
        error: None,
    }
}

fn stored_share_torrents(ctx: &ProfileContext) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(ctx.state_dir()) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("vistora-torrent-") && name.ends_with(".torrent")
                })
        })
        .collect();
    paths.sort();
    paths
}

fn submit_share_source(harness: &ShellHarness, source: &Path, cx: &mut TestAppContext) {
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let input = view.downloads_ctl.share_input.clone();
            input.update(cx, |state, cx| {
                state.set_value(source.display().to_string(), window, cx);
            });
            view.downloads_ctl.share_dialog_open = true;
            view.submit_share(window, cx);
        });
    })
    .expect("update_window failed");
}

fn assert_closed_share_cleanup(
    probe: &HandleProbe,
    runtime: &DownloadRuntime,
    ctx: &ProfileContext,
) {
    let violations = probe.violations();
    let events = probe.events();
    let ui = probe.ui_thread_id();
    let on_ui: Vec<_> = events
        .iter()
        .filter(|event| event.thread == ui)
        .map(|event| format!("{:?}", event.op))
        .collect();
    let shares = runtime.share_ids();
    let leftover = stored_share_torrents(ctx);
    let mut problems = Vec::new();
    if !violations.is_empty() {
        problems.push(format!("UI-thread handle violation: {violations:?}"));
    }
    if !on_ui.is_empty() {
        problems.push(format!("handle ops on UI thread: {on_ui:?}"));
    }
    if !events
        .iter()
        .any(|event| matches!(event.op, FakeOp::Stop | FakeOp::Drop))
    {
        problems.push(format!(
            "share handle was not stopped or dropped: {events:?}"
        ));
    }
    if !shares.is_empty() {
        problems.push(format!("runtime still owns shares: {shares:?}"));
    }
    if !leftover.is_empty() {
        problems.push(format!("stored torrents leaked: {leftover:?}"));
    }
    assert!(problems.is_empty(), "{}", problems.join("; "));
}

#[gpui_kit::test]
fn closed_view_share_start_cleans_up_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let (_source_dir, source) = write_share_source("Closed Share.mkv");
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let runtime = cx.update(|cx| harness.view.read(cx).downloads_runtime.clone());
    let probe = HandleProbe::new("closed-share");
    probe.set_share_progress(test_share_progress());
    let gate = ShareStartGate::new();
    let hook_gate = Arc::clone(&gate);
    let hook_probe = probe.clone();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_set_share_start(Box::new(move || {
                let handle = fake_share_handle(hook_probe);
                hook_gate.block_until_released();
                handle
            }));
        });
    });

    submit_share_source(&harness, &source, cx);
    assert!(
        cx.update(|cx| harness.view.read(cx).downloads_ctl.share_busy),
        "submit marks share busy while the start is in flight"
    );
    gate.wait_entered();
    let _closed = harness.close_view(cx);
    assert!(
        runtime.is_shutting_down(),
        "dropping the view requests runtime shutdown"
    );
    gate.release();
    runtime.test_wait_for_jobs();
    runtime.test_wait_for_shutdown();
    runtime.test_wake_pending();
    cx.run_until_parked();
    assert_closed_share_cleanup(&probe, &runtime, &profile_ctx);
}

#[gpui_kit::test]
fn closed_view_share_after_adoption_cleans_up_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let (_source_dir, source) = write_share_source("Adopted Share.mkv");
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let runtime = cx.update(|cx| harness.view.read(cx).downloads_runtime.clone());
    let probe = HandleProbe::new("adopted-share");
    probe.set_share_progress(test_share_progress());
    let hook_probe = probe.clone();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_set_share_start(Box::new(move || fake_share_handle(hook_probe)));
        });
    });

    submit_share_source(&harness, &source, cx);
    runtime.test_wait_for_jobs();
    let _closed = harness.close_view(cx);
    assert!(
        runtime.is_shutting_down(),
        "dropping the view requests runtime shutdown"
    );
    runtime.test_wait_for_shutdown();
    runtime.test_wake_pending();
    cx.run_until_parked();
    runtime.test_wait_for_jobs();
    assert_closed_share_cleanup(&probe, &runtime, &profile_ctx);
}

#[gpui_kit::test]
fn open_view_share_start_populates_row_and_stored_torrent(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let (_source_dir, source) = write_share_source("Open Share.mkv");
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let runtime = cx.update(|cx| harness.view.read(cx).downloads_runtime.clone());
    let progress = test_share_progress();
    let probe = HandleProbe::new("open-share");
    probe.set_share_progress(progress.clone());
    let hook_probe = probe.clone();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_set_share_start(Box::new(move || fake_share_handle(hook_probe)));
        });
    });

    submit_share_source(&harness, &source, cx);
    finish_download_jobs(&harness, cx);

    assert!(
        probe.violations().is_empty(),
        "open share must not touch the handle on UI: {:?}",
        probe.violations()
    );
    let view_snapshot = cx.update(|cx| {
        let view = harness.view.read(cx);
        let state = &view.downloads_ctl;
        (
            state.share_busy,
            state.share_dialog_open,
            state.share_error.clone(),
            state.share_feedback.clone(),
            state.shares.len(),
            state.poll_task.is_some(),
        )
    });
    assert!(!view_snapshot.0, "share busy clears on success");
    assert!(!view_snapshot.1, "share dialog closes on success");
    assert_eq!(view_snapshot.2, None, "share error stays clear");
    assert_eq!(
        view_snapshot.3.as_deref(),
        Some("Sharing Open Share.mkv · copy the magnet to share it")
    );
    assert_eq!(view_snapshot.4, 1, "share row is added");
    assert!(view_snapshot.5, "download poll starts for active share");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        let share = &view.downloads_ctl.shares[0];
        assert_eq!(share.name, "Open Share.mkv");
        assert_eq!(share.source, source);
        assert_eq!(share.infohash.len(), 40);
        assert!(
            share
                .infohash
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        );
        assert_eq!(
            share.magnet,
            format!("magnet:?xt=urn:btih:{}&dn=Open%20Share.mkv", share.infohash)
        );
        assert_eq!(share.progress, progress);
        assert_eq!(runtime.share_ids(), vec![share.id.clone()]);
    });
    let stored = stored_share_torrents(&profile_ctx);
    assert_eq!(stored.len(), 1, "stored share torrent is written");
    let share_id = cx.update(|cx| harness.view.read(cx).downloads_ctl.shares[0].id.clone());
    assert!(
        stored[0].file_name().is_some_and(|name| {
            name.to_str()
                .is_some_and(|name| name == format!("vistora-torrent-{share_id}.torrent"))
        }),
        "stored torrent is named for the share: {stored:?}"
    );
    cx.update(|cx| harness.view.read(cx).test_wait_for_download_shutdown());
    assert!(
        probe.violations().is_empty(),
        "share shutdown stops off UI: {:?}",
        probe.violations()
    );
}

#[gpui_kit::test]
fn pending_unprotected_share_completing_after_opt_out_is_stopped(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let (_source_dir, source) = write_share_source("Pending Share.mkv");
    let profile_ctx = cx
        .update(|cx| harness.view.read(cx).profile_ctx().cloned())
        .expect("profile ctx");
    let runtime = cx.update(|cx| harness.view.read(cx).downloads_runtime.clone());
    let probe = HandleProbe::new("pending-share-opt-out");
    probe.set_share_progress(test_share_progress());
    let gate = ShareStartGate::new();
    let hook_gate = Arc::clone(&gate);
    let hook_probe = probe.clone();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.test_set_share_start(Box::new(move || {
                let handle =
                    fake_share_handle_with_protection(hook_probe, VpnProtection::Unprotected);
                hook_gate.block_until_released();
                handle
            }));
        });
    });
    submit_share_source(&harness, &source, cx);
    gate.wait_entered();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.set_allow_torrents_without_vpn(false, cx);
        });
    });
    gate.release();
    for _ in 0..4 {
        finish_download_jobs(&harness, cx);
    }
    assert!(
        probe.violations().is_empty(),
        "pending share stop runs off UI: {:?}",
        probe.violations()
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            runtime.share_ids().is_empty(),
            "pending share handle is stopped"
        );
        assert!(
            view.downloads_ctl.shares.is_empty(),
            "stopped pending share is not added to the list"
        );
        assert_eq!(
            view.downloads_ctl.share_error.as_deref(),
            Some(STOPPED_TORRENTS_WITHOUT_VPN)
        );
        assert!(view.downloads_ctl.unprotected_shares.is_empty());
    });
    assert!(
        stored_share_torrents(&profile_ctx).is_empty(),
        "pending share torrent state is cleaned up"
    );
}

#[gpui_kit::test]
fn unprotected_share_start_is_stopped_when_opt_out_is_off(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let (_source_dir, source) = write_share_source("Stopped Share.mkv");
    let probe = HandleProbe::new("share-start-unprotected-off");
    probe.set_share_progress(test_share_progress());
    let hook_probe = probe.clone();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            assert!(!view.settings_ctl.settings.allow_torrents_without_vpn);
            view.test_set_share_start(Box::new(move || {
                fake_share_handle_with_protection(hook_probe, VpnProtection::Unprotected)
            }));
        });
    });

    submit_share_source(&harness, &source, cx);
    finish_download_jobs(&harness, cx);

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.downloads_ctl.share_busy);
        assert_eq!(
            view.downloads_ctl.share_error.as_deref(),
            Some(STOPPED_TORRENTS_WITHOUT_VPN)
        );
        assert!(view.downloads_ctl.shares.is_empty());
        assert!(view.downloads_ctl.unprotected_shares.is_empty());
        assert_eq!(view.downloads_runtime.share_ids(), Vec::<String>::new());
    });
    let ctx = cx.update(|cx| harness.view.read(cx).profile_ctx().cloned());
    assert!(
        stored_share_torrents(&ctx.expect("profile ctx")).is_empty(),
        "stopped share start must not leave stored torrent state"
    );
}

#[gpui_kit::test]
fn unprotected_share_start_is_allowed_and_tracked_when_opt_out_is_on(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let (_source_dir, source) = write_share_source("Allowed Share.mkv");
    let probe = HandleProbe::new("share-start-unprotected-on");
    probe.set_share_progress(test_share_progress());
    let hook_probe = probe.clone();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.set_allow_torrents_without_vpn(true, cx);
            view.test_set_share_start(Box::new(move || {
                fake_share_handle_with_protection(hook_probe, VpnProtection::Unprotected)
            }));
        });
    });

    submit_share_source(&harness, &source, cx);
    finish_download_jobs(&harness, cx);

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.downloads_ctl.share_busy);
        assert_eq!(view.downloads_ctl.share_error, None);
        assert_eq!(view.downloads_ctl.shares.len(), 1);
        let id = view.downloads_ctl.shares[0].id.clone();
        assert!(view.downloads_ctl.unprotected_shares.contains(&id));
        assert_eq!(view.downloads_runtime.share_ids(), vec![id]);
    });
}

#[gpui_kit::test]
fn protected_share_start_is_allowed_without_opt_in_and_not_tracked_as_unprotected(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    let (_source_dir, source) = write_share_source("Protected Share.mkv");
    let probe = HandleProbe::new("share-start-protected");
    probe.set_share_progress(test_share_progress());
    let hook_probe = probe.clone();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            assert!(!view.settings_ctl.settings.allow_torrents_without_vpn);
            view.test_set_share_start(Box::new(move || {
                fake_share_handle_with_protection(
                    hook_probe,
                    VpnProtection::Protected {
                        interface: "tun0".to_string(),
                    },
                )
            }));
        });
    });

    submit_share_source(&harness, &source, cx);
    finish_download_jobs(&harness, cx);

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.downloads_ctl.share_busy);
        assert_eq!(view.downloads_ctl.share_error, None);
        assert_eq!(view.downloads_ctl.shares.len(), 1);
        let id = view.downloads_ctl.shares[0].id.clone();
        assert!(!view.downloads_ctl.unprotected_shares.contains(&id));
        assert!(view.downloads_ctl.unprotected_shares.is_empty());
        assert_eq!(view.downloads_runtime.share_ids(), vec![id]);
    });
}

#[gpui_kit::test]
fn play_download_verifies_completion_off_ui(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let id = "h5play001";
    let missing = root.path().join("missing.mkv");
    let folder = root.path().join(format!("Title-{id}"));
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(test_entry(
                id,
                DownloadStatus::Completed {
                    path: missing.clone(),
                },
                folder,
            ));
        });
    });
    let prefix = root.path().display().to_string();
    let probe = BlockingProbe::new("play-verify", BlockingOp::VerifiedCompletionStatus, &prefix);
    probe.close_gate();

    open_window_action(&harness, cx, DownloadAction::Play(id.to_string()));
    assert_blocking_events_off_ui(&probe, "play completion verification");
    probe.wait_for_entered(BlockingOp::VerifiedCompletionStatus, 1);
    probe.open_gate();
    probe.wait_for_completed(BlockingOp::VerifiedCompletionStatus, 1);
    finish_download_jobs(&harness, cx);

    assert_blocking_events_off_ui(&probe, "play completion verification");
    cx.update(|cx| {
        let status = harness
            .view
            .read(cx)
            .downloads_ctl
            .entry(id)
            .map(|entry| entry.status.clone())
            .expect("entry remains");
        assert!(
            matches!(&status, DownloadStatus::Failed { message } if message == "File missing"),
            "missing completed file is reported: {status:?}"
        );
    });
}
