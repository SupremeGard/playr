use std::path::Path;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window, WindowHandle, px, size};
use vistora::test_api::{Page, VistoraView};

use crate::harness::core::{WAIT, wait_until};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_expect_page, click_id, element_bounds,
    element_label, open_shell_window, open_shell_window_sized, scroll_until_visible,
};

#[gpui_kit::test]
fn downloads_features_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let downloads_root = fixture.downloads();
    let state_root = fixture.state();
    let seeded = fixture.downloads_features();
    seed::select_profile(state_root, seed::DOWNLOADS_FEATURES_PROFILE);
    let (handle, view) = open_shell_window_sized(cx, 1440., 900.);
    cx.run_until_parked();
    assert_downloads_features_initial_state(cx, handle, &view, &seeded);
    let feature_state = seed::profile_dir(state_root, seed::DOWNLOADS_FEATURES_PROFILE);
    remove_keep_prompt_download(cx, handle, &seeded, &feature_state);
    export_torrent_refuses_overwrite(cx, handle, &view, downloads_root, &feature_state);
    remove_keep_remove01_keeps_file_and_siblings(
        cx,
        handle,
        &seeded,
        &feature_state,
        downloads_root,
    );
    delete_prompt_removes_file_and_keeps_siblings(cx, handle, &seeded, &feature_state);
    share_dialog_validates_empty_and_missing_paths(cx, handle, &view, downloads_root);
    share_flow_seeds_and_pauses_explicit_share(cx, handle, &view, &seeded, &feature_state);
    assert_no_stored_torrents_or_source_metadata_leaks(&feature_state, &seeded.share_source_folder);
    adjust_download_limits_and_seeding_policy(cx, handle, &view);
    inject_transfer_rows_and_toggle_pause_all(cx, handle, &view, downloads_root);
    assert_narrow_downloads_limits_stay_in_viewport(cx, handle);
    let _ = handle;
    drop(view);
    cx.run_until_parked();
}

fn assert_downloads_features_initial_state(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
    seeded: &seed::DownloadsFeaturesSeed,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_expect_page(window, view, cx, "header-nav-downloads", Page::Downloads);
        window.render_frame(cx);
        scroll_until_visible(window, cx, "downloads-share-open");
        assert_id_visible(window, "downloads-toolbar", "downloads toolbar");
        assert_id_visible(window, "downloads-share-open", "share button");
        assert_id_visible(window, "downloads-pause-all", "pause all button");
        assert_id_visible(window, "downloads-resume-all", "resume all button");
        assert!(
            element_label(window, "downloads-seeding-toggle")
                .is_some_and(|label| label.contains("Seeding: Ask")),
            "seeding toggle starts in safe Ask mode"
        );
        assert_id_visible(window, "downloads-limits", "limits panel");
        assert_eq!(
            element_label(window, "downloads-limit-download-label").as_deref(),
            Some("Unlimited")
        );
        assert_eq!(
            element_label(window, "downloads-limit-upload-label").as_deref(),
            Some("Unlimited")
        );
        scroll_until_visible(window, cx, "download-seed-prompt-prompt01");
        assert_id_visible(
            window,
            "download-seed-prompt-prompt01",
            "seeding preference prompt",
        );
        assert_id_visible(window, "download-seed-yes-prompt01", "seed prompt yes");
        assert_id_visible(window, "download-seed-no-prompt01", "seed prompt no");
        assert_eq!(
            element_label(window, "download-seed-no-prompt01").as_deref(),
            Some("Stop seeding")
        );
    })
    .expect("update_window failed");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "download-seed-no-prompt01");
        click_id(window, cx, "download-seed-no-prompt01");
        window.render_frame(cx);
        assert_id_absent(
            window,
            "download-seed-prompt-prompt01",
            "declining the seeding prompt clears it",
        );
    })
    .expect("update_window failed");
    assert!(
        seeded.prompt_file.is_file(),
        "declining seeding keeps the file"
    );
}

fn remove_keep_prompt_download(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    seeded: &seed::DownloadsFeaturesSeed,
    feature_state: &Path,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "download-remove-prompt01");
        click_id(window, cx, "download-remove-prompt01");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "downloads-remove-keep");
        assert_eq!(
            element_label(window, "downloads-remove-path-0"),
            Some(seeded.prompt_file.display().to_string()),
            "confirmation lists the exact file path"
        );
        click_id(window, cx, "downloads-remove-keep");
        window.render_frame(cx);
        assert_id_absent(window, "download-row-prompt01", "remove keep removes row");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    wait_for_path_gone(cx, &feature_state.join("vistora-torrent-prompt01.torrent"));
    assert!(seeded.prompt_file.is_file(), "remove keep retains the file");
    assert!(
        !feature_state
            .join("vistora-torrent-prompt01.torrent")
            .exists(),
        "removing a stored-torrent download cleans up its state file"
    );
}

fn export_torrent_refuses_overwrite(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
    downloads_root: &Path,
    feature_state: &Path,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "download-export-remove01");
        click_id(window, cx, "download-export-remove01");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "downloads-export-confirm");
        assert_id_visible(window, "downloads-export-dialog", "export dialog");
        let existing = downloads_root.join("existing.torrent");
        std::fs::write(&existing, b"existing").expect("write existing export");
        let export_input = view.read(cx).downloads_export_input();
        let existing_text = existing.display().to_string();
        export_input.update(cx, |state, cx| {
            state.set_value(existing_text, window, cx);
        });
        click_id(window, cx, "downloads-export-confirm");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, "downloads-export-error", "overwrite refusal error");
        let existing = downloads_root.join("existing.torrent");
        assert_eq!(
            std::fs::read(&existing).expect("read existing"),
            b"existing",
            "existing destination must not be overwritten"
        );
        let exported = downloads_root.join("exported.torrent");
        let export_input = view.read(cx).downloads_export_input();
        export_input.update(cx, |state, cx| {
            state.set_value(exported.display().to_string(), window, cx);
        });
        click_id(window, cx, "downloads-export-confirm");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(
            window,
            "downloads-export-feedback",
            "export success feedback",
        );
        let exported = downloads_root.join("exported.torrent");
        assert!(exported.is_file(), "exported torrent file was written");
        let stored = feature_state.join("vistora-torrent-remove01.torrent");
        assert_eq!(
            std::fs::read(&exported).expect("read exported"),
            std::fs::read(&stored).expect("read stored"),
            "export writes the stored torrent bytes"
        );
    })
    .expect("update_window failed");
}

fn remove_keep_remove01_keeps_file_and_siblings(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    seeded: &seed::DownloadsFeaturesSeed,
    feature_state: &Path,
    downloads_root: &Path,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "download-remove-remove01");
        click_id(window, cx, "download-remove-remove01");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "downloads-remove-keep");
        assert_eq!(
            element_label(window, "downloads-remove-path-0"),
            Some(seeded.remove_file.display().to_string())
        );
        click_id(window, cx, "downloads-remove-keep");
        window.render_frame(cx);
        assert_id_absent(window, "download-row-remove01", "remove keep removes row");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    wait_for_path_gone(cx, &feature_state.join("vistora-torrent-remove01.torrent"));
    assert!(seeded.remove_file.is_file());
    assert!(seeded.remove_unrelated.is_file());
    assert!(
        !feature_state
            .join("vistora-torrent-remove01.torrent")
            .exists(),
        "removed torrent state is deleted"
    );
    assert!(
        downloads_root.join("exported.torrent").is_file(),
        "exports survive stored-state cleanup"
    );
}

fn delete_prompt_removes_file_and_keeps_siblings(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    seeded: &seed::DownloadsFeaturesSeed,
    feature_state: &Path,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "download-remove-remove02");
        click_id(window, cx, "download-remove-remove02");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "downloads-remove-delete");
        assert_eq!(
            element_label(window, "downloads-remove-path-0"),
            Some(seeded.delete_file.display().to_string())
        );
        click_id(window, cx, "downloads-remove-delete");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_absent(window, "download-row-remove02", "delete removes row");
    })
    .expect("update_window failed");
    assert!(!seeded.delete_file.exists(), "listed file was deleted");
    assert!(
        seeded.delete_unrelated.is_file(),
        "unrelated file in the same folder is preserved"
    );
    assert!(
        seeded.delete_unrelated.parent().is_some_and(Path::is_dir),
        "parent directory is preserved"
    );
    if let Some(link) = &seeded.delete_symlink {
        assert!(
            link.symlink_metadata().is_ok(),
            "symlink in the same folder is preserved"
        );
    }
    assert!(
        !feature_state
            .join("vistora-torrent-remove02.torrent")
            .exists(),
        "deleted torrent state is removed"
    );
}

fn share_dialog_validates_empty_and_missing_paths(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
    downloads_root: &Path,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "downloads-share-open");
        window.render_frame(cx);
        assert_id_visible(window, "downloads-share-dialog", "share dialog opens");
        click_id(window, cx, "downloads-share-submit");
        window.render_frame(cx);
        assert_id_visible(window, "downloads-share-error", "empty share path error");
        click_id(window, cx, "downloads-share-close");
        window.render_frame(cx);
        assert_id_absent(window, "downloads-share-dialog", "share dialog closes");
    })
    .expect("update_window failed");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "downloads-share-open");
        window.render_frame(cx);
        let share_input = view.read(cx).downloads_share_input();
        let missing = downloads_root.join("missing-source");
        share_input.update(cx, |state, cx| {
            state.set_value(missing.display().to_string(), window, cx);
        });
        click_id(window, cx, "downloads-share-submit");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let error = element_label(window, "downloads-share-error").unwrap_or_default();
        assert!(
            error.contains("does not exist") || error.contains("Couldn't share"),
            "missing share path shows an error: {error}"
        );
    })
    .expect("update_window failed");
}

fn share_flow_seeds_and_pauses_explicit_share(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
    seeded: &seed::DownloadsFeaturesSeed,
    feature_state: &Path,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        let share_input = view.read(cx).downloads_share_input();
        share_input.update(cx, |state, cx| {
            state.set_value(seeded.share_source_file.display().to_string(), window, cx);
        });
        click_id(window, cx, "downloads-share-submit");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_absent(window, "downloads-share-dialog", "share dialog closes");
        let share_ids = view.read(cx).downloads_share_ids();
        assert_eq!(share_ids.len(), 1, "share row added: {share_ids:?}");
        let id = &share_ids[0];
        scroll_until_visible(window, cx, &format!("share-copy-{id}"));
        assert_id_visible(window, &format!("share-row-{id}"), "share row");
        assert!(
            element_label(window, &format!("share-magnet-{id}"))
                .is_some_and(|label| label.starts_with("magnet:?xt=urn:btih:")),
            "share row exposes the magnet"
        );
        assert_id_visible(window, &format!("share-export-{id}"), "share export button");
        click_id(window, cx, &format!("share-copy-{id}"));
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "downloads-share-feedback").as_deref(),
            Some("Magnet copied to clipboard")
        );
        scroll_until_visible(window, cx, "downloads-seeding-toggle");
        click_id(window, cx, "downloads-seeding-toggle");
        window.render_frame(cx);
        assert_eq!(view.read(cx).downloads_seeding_policy_label(), "seed");
        assert_eq!(
            view.read(cx).downloads_share_ids().len(),
            1,
            "explicit share keeps seeding when policy becomes Always"
        );
        click_id(window, cx, "downloads-seeding-toggle");
        window.render_frame(cx);
        assert_eq!(view.read(cx).downloads_seeding_policy_label(), "stop");
        assert_eq!(
            view.read(cx).downloads_share_ids().len(),
            1,
            "explicit share keeps seeding when policy becomes Off"
        );
        click_id(window, cx, "downloads-seeding-toggle");
        window.render_frame(cx);
        assert_eq!(view.read(cx).downloads_seeding_policy_label(), "ask");
        click_id(window, cx, "downloads-pause-all");
        window.render_frame(cx);
        scroll_until_visible(window, cx, &format!("share-status-{id}"));
        let paused_label = element_label(window, &format!("share-status-{id}")).unwrap_or_default();
        assert!(
            paused_label.starts_with("Paused seeding"),
            "Pause all pauses an explicit share: {paused_label}"
        );
        click_id(window, cx, "downloads-resume-all");
    })
    .expect("update_window failed");
    std::thread::sleep(Duration::from_millis(120));
    crate::harness::support::advance_clock(cx, Duration::from_millis(250));
    cx.update_window(handle.into(), |_, window, cx| {
        let share_id = view.read(cx).downloads_share_ids()[0].clone();
        window.render_frame(cx);
        scroll_until_visible(window, cx, &format!("share-status-{share_id}"));
        let resumed_label =
            element_label(window, &format!("share-status-{share_id}")).unwrap_or_default();
        assert!(
            resumed_label.starts_with("Seeding"),
            "Resume all resumes an explicit share: {resumed_label}"
        );
        click_id(window, cx, &format!("share-stop-{share_id}"));
        window.render_frame(cx);
        assert_id_absent(
            window,
            &format!("share-row-{share_id}"),
            "share stop removes row",
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert!(
        wait_until(cx, WAIT, |_| !has_stored_torrents(feature_state)),
        "share stop removes stored torrent state"
    );
    assert!(seeded.share_source_file.is_file());
}

fn has_stored_torrents(state_dir: &Path) -> bool {
    std::fs::read_dir(state_dir)
        .expect("read feature state")
        .flatten()
        .any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("vistora-torrent-") && name.ends_with(".torrent")
        })
}

fn wait_for_path_gone(cx: &mut TestAppContext, path: &Path) {
    assert!(
        wait_until(cx, WAIT, |_| !path.exists()),
        "stored torrent state should be removed: {}",
        path.display()
    );
}

fn assert_no_stored_torrents_or_source_metadata_leaks(
    feature_state: &Path,
    share_source_folder: &Path,
) {
    let leftover_torrents: Vec<_> = std::fs::read_dir(feature_state)
        .expect("read feature state")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("vistora-torrent-") && name.ends_with(".torrent"))
        .collect();
    assert!(
        leftover_torrents.is_empty(),
        "no stored torrent state leaks after remove and share stop: {leftover_torrents:?}"
    );
    let source_entries: Vec<_> = std::fs::read_dir(share_source_folder)
        .expect("read share source")
        .flatten()
        .map(|entry| entry.file_name())
        .collect();
    assert_eq!(
        source_entries,
        vec![std::ffi::OsString::from("Shared.Clip.mkv")],
        "sharing writes no metadata or temp files into the source folder"
    );
}

fn adjust_download_limits_and_seeding_policy(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "downloads-limit-download-up");
        click_id(window, cx, "downloads-limit-download-up");
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "downloads-limit-download-label").as_deref(),
            Some("256.0 KB/s")
        );
        assert_eq!(view.read(cx).downloads_transfer_limits(), (256 * 1024, 0));
        click_id(window, cx, "downloads-limit-download-down");
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "downloads-limit-download-label").as_deref(),
            Some("Unlimited")
        );
        click_id(window, cx, "downloads-limit-upload-up");
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "downloads-limit-upload-label").as_deref(),
            Some("256.0 KB/s")
        );
        click_id(window, cx, "downloads-seeding-toggle");
        window.render_frame(cx);
        assert!(
            element_label(window, "downloads-seeding-toggle")
                .is_some_and(|label| label.contains("Seeding: Always"))
        );
        assert_eq!(view.read(cx).downloads_seeding_policy_label(), "seed");
        click_id(window, cx, "downloads-seeding-toggle");
        window.render_frame(cx);
        assert_eq!(view.read(cx).downloads_seeding_policy_label(), "stop");
        click_id(window, cx, "downloads-seeding-toggle");
        window.render_frame(cx);
        assert_eq!(view.read(cx).downloads_seeding_policy_label(), "ask");
    })
    .expect("update_window failed");
}

fn inject_transfer_rows_and_toggle_pause_all(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
    downloads_root: &Path,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.test_inject_transfer_rows(downloads_root, cx);
        });
        window.render_frame(cx);
        scroll_until_visible(window, cx, "download-status-checkrow");
        assert_eq!(
            element_label(window, "download-status-checkrow").as_deref(),
            Some("Checking… · 40% · 4.0 MB of 10.0 MB")
        );
        assert_eq!(
            element_label(window, "download-progress-checkrow").as_deref(),
            Some("40%")
        );
        scroll_until_visible(window, cx, "download-status-seedrow");
        assert_eq!(
            element_label(window, "download-status-seedrow").as_deref(),
            Some("Seeding · uploaded 5.0 MB (25%) · ↑ 512.0 KB/s · 2 peers")
        );
        assert_eq!(
            element_label(window, "download-progress-seedrow").as_deref(),
            Some("100%")
        );
        scroll_until_visible(window, cx, "downloads-pause-all");
        click_id(window, cx, "downloads-pause-all");
        click_id(window, cx, "downloads-resume-all");
        window.render_frame(cx);
        assert_id_visible(window, "downloads-pause-all", "pause all remains available");
    })
    .expect("update_window failed");
}

fn assert_narrow_downloads_limits_stay_in_viewport(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
) {
    cx.simulate_window_resize(handle.into(), size(px(390.), px(900.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "downloads-limits");
        let limits = element_bounds(window, "downloads-limits");
        assert!(
            limits.left() >= px(0.) && limits.right() <= px(390.),
            "limits panel stays inside the narrow viewport: {limits:?}"
        );
        let limits_up = element_bounds(window, "downloads-limit-download-up");
        assert!(
            limits_up.left() >= px(0.) && limits_up.right() <= px(390.),
            "limit control stays inside the narrow viewport: {limits_up:?}"
        );
    })
    .expect("update_window failed");
}

#[gpui_kit::test]
fn downloads_restore_always_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let always_file = fixture.downloads_restore_always();
    let state_root = fixture.state();
    seed::select_profile(state_root, seed::DOWNLOADS_RESTORE_PROFILE);
    let (handle, view) = open_shell_window_sized(cx, 1440., 900.);
    cx.run_until_parked();
    let blocked = wait_until(cx, WAIT, |cx| {
        cx.update(|cx| {
            view.read(cx)
                .status_text()
                .is_some_and(|text| text.contains("Couldn't seed") && text.contains("VPN"))
        })
    });
    assert!(
        blocked,
        "auto-seeding requires a detected VPN even with profile opt-in; status: {:?}",
        cx.update(|cx| view.read(cx).status_text().map(str::to_owned))
    );
    cx.update(|cx| {
        let view = view.read(cx);
        let active_seed_ids = view.downloads_active_seed_ids();
        assert!(
            !active_seed_ids.contains(&seed::DOWNLOADS_RESTORE_ALWAYS_ID.to_string()),
            "auto-seeding requires a detected VPN; active seeds: {active_seed_ids:?}"
        );
        assert!(
            view.downloads_prompt_ids().is_empty(),
            "Always policy does not show a seeding prompt"
        );
        assert_eq!(
            view.downloads_entry_ids(),
            vec![seed::DOWNLOADS_RESTORE_ALWAYS_ID.to_string()],
            "restored completed torrent stays listed"
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(
            window,
            "header-no-vpn",
            "profile opt-in without VPN shows the no-VPN indicator",
        );
        click_expect_page(window, &view, cx, "header-nav-downloads", Page::Downloads);
        window.render_frame(cx);
        assert_eq!(
            element_label(
                window,
                &format!("download-status-{}", seed::DOWNLOADS_RESTORE_ALWAYS_ID)
            )
            .as_deref(),
            Some("Completed · Restore.Movie.mkv"),
            "blocked auto-seed keeps the restored entry Completed"
        );
    })
    .expect("update_window failed");
    let _ = handle;
    drop(view);
    cx.run_until_parked();
    assert!(
        always_file.is_file(),
        "auto-seeding leaves the file untouched"
    );
}

#[gpui_kit::test]
fn downloads_restore_ask_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let ask_file = fixture.downloads_restore_ask();
    let state_root = fixture.state();
    seed::select_profile(state_root, seed::DOWNLOADS_RESTORE_ASK_PROFILE);
    let (handle, view) = open_shell_window_sized(cx, 1440., 900.);
    cx.run_until_parked();
    let blocked = wait_until(cx, WAIT, |cx| {
        cx.update(|cx| {
            view.read(cx)
                .status_text()
                .is_some_and(|text| text.contains("Couldn't seed") && text.contains("VPN"))
        })
    });
    assert!(
        blocked,
        "persisted seeding does not auto-resume without a detected VPN; status: {:?}",
        cx.update(|cx| view.read(cx).status_text().map(str::to_owned))
    );
    cx.update(|cx| {
        let view = view.read(cx);
        let active_seed_ids = view.downloads_active_seed_ids();
        assert!(
            !active_seed_ids.contains(&seed::DOWNLOADS_RESTORE_ASK_ID.to_string()),
            "persisted seeding does not auto-resume without a detected VPN; active seeds: {active_seed_ids:?}"
        );
        assert!(
            view.downloads_prompt_ids().is_empty(),
            "a persisted Seeding entry does not ask for seeding again"
        );
        assert_eq!(
            view.downloads_entry_ids(),
            vec![seed::DOWNLOADS_RESTORE_ASK_ID.to_string()],
            "restored persisted seeding entry stays listed"
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(
            window,
            "header-no-vpn",
            "profile opt-in without VPN shows the no-VPN indicator",
        );
        click_expect_page(window, &view, cx, "header-nav-downloads", Page::Downloads);
        window.render_frame(cx);
        assert_eq!(
            element_label(
                window,
                &format!("download-status-{}", seed::DOWNLOADS_RESTORE_ASK_ID)
            )
            .as_deref(),
            Some("Completed · Restore.Movie.mkv"),
            "blocked persisted seeding keeps the restored entry Completed"
        );
    })
    .expect("update_window failed");
    let _ = handle;
    drop(view);
    cx.run_until_parked();
    assert!(
        ask_file.is_file(),
        "resumed seeding leaves the file untouched"
    );
}

#[gpui_kit::test]
fn downloads_seeded_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let downloads_root = fixture.downloads();
    let completed_file = fixture.downloads_default();
    let state_root = fixture.state();
    seed::select_profile(state_root, seed::DOWNLOADS_PROFILE);
    let (handle, view) = open_shell_window(cx);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_expect_page(window, &view, cx, "header-nav-downloads", Page::Downloads);
        window.render_frame(cx);
        assert_seeded_page(window, cx, downloads_root);
    })
    .expect("update_window failed");
    cx.simulate_window_resize(handle.into(), size(px(390.), px(900.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_narrow_grid(window);
    })
    .expect("update_window failed");
    assert!(
        completed_file.is_file(),
        "rendering downloads must not move or delete the completed file"
    );
    let _ = handle;
    drop(view);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn downloads_empty_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.empty();
    assert_empty_page(cx, fixture.state());
}

fn assert_seeded_page(window: &mut Window, cx: &mut App, downloads_root: &Path) {
    assert_id_visible(window, "downloads-title", "downloads heading");
    assert_id_visible(window, "downloads-input", "download input");
    assert_id_visible(window, "downloads-add", "download add button");
    assert_id_visible(window, "downloads-folder", "saving folder row");
    assert_eq!(
        element_label(window, "downloads-folder"),
        Some(format!("Saving to {}", downloads_root.display())),
        "the saving location is shown honestly"
    );
    assert_id_visible(window, "downloads-list", "downloads list");
    for id in [
        format!("download-row-{}", seed::DOWNLOADS_COMPLETED_ID),
        format!("download-row-{}", seed::DOWNLOADS_FAILED_ID),
        format!("download-row-{}", seed::DOWNLOADS_PAUSED_ID),
    ] {
        assert_id_visible(window, &id, "seeded download row");
    }
    assert_grid_layout(window);
    assert_completed_row(window);
    assert_failed_row(window);
    assert_paused_row(window, cx);
}

fn assert_grid_layout(window: &Window) {
    let completed = element_bounds(
        window,
        &format!("download-row-{}", seed::DOWNLOADS_COMPLETED_ID),
    );
    let failed = element_bounds(
        window,
        &format!("download-row-{}", seed::DOWNLOADS_FAILED_ID),
    );
    let paused = element_bounds(
        window,
        &format!("download-row-{}", seed::DOWNLOADS_PAUSED_ID),
    );
    assert_eq!(completed.top(), failed.top(), "download cards share a row");
    assert_eq!(
        failed.top(),
        paused.top(),
        "three cards fit one desktop row"
    );
    assert!(
        completed.left() < failed.left() && failed.left() < paused.left(),
        "cards flow left to right: {completed:?} {failed:?} {paused:?}"
    );
    assert_eq!(
        completed.size.width, failed.size.width,
        "cards share a poster width"
    );
    assert_eq!(
        failed.size.width, paused.size.width,
        "cards share a poster width"
    );
    let card_width = completed.size.width.as_f32();
    assert!(
        card_width > 150.0 && card_width < 260.0,
        "cards use poster width instead of full-width rows, got {card_width}"
    );
    assert!(
        completed.left() >= px(0.) && paused.right() <= px(1280.),
        "grid stays inside the desktop viewport: {completed:?} .. {paused:?}"
    );
}

fn assert_narrow_grid(window: &Window) {
    let completed = element_bounds(
        window,
        &format!("download-row-{}", seed::DOWNLOADS_COMPLETED_ID),
    );
    let failed = element_bounds(
        window,
        &format!("download-row-{}", seed::DOWNLOADS_FAILED_ID),
    );
    assert!(
        completed.left() >= px(0.) && completed.right() <= px(390.),
        "phone card stays inside the viewport: {completed:?}"
    );
    assert!(
        failed.left() >= px(0.) && failed.right() <= px(390.),
        "wrapped phone card stays inside the viewport: {failed:?}"
    );
    assert!(
        failed.top() > completed.top(),
        "cards wrap below one another when columns do not fit: {completed:?} {failed:?}"
    );
}

fn assert_status_label(window: &Window, id: &str, expected: &str) {
    let status_id = format!("download-status-{id}");
    assert_eq!(
        element_label(window, &status_id),
        Some(expected.to_string()),
        "status label for {id}"
    );
}

fn assert_completed_row(window: &Window) {
    let id = seed::DOWNLOADS_COMPLETED_ID;
    assert_eq!(
        element_label(window, &format!("download-row-{id}")),
        Some("Downloaded Film · Completed · Downloaded.Film.2024.mp4".to_string()),
        "row exposes title and status"
    );
    assert_status_label(window, id, "Completed · Downloaded.Film.2024.mp4");
    assert_eq!(
        element_label(window, &format!("download-badge-{id}")),
        Some("Completed".to_string()),
        "completed badge label"
    );
    assert_eq!(
        element_label(window, &format!("download-progress-{id}")),
        Some("100%".to_string())
    );
    assert_id_visible(
        window,
        &format!("download-play-{id}"),
        "completed download has a Play button",
    );
    assert_eq!(
        element_label(window, &format!("download-play-{id}")),
        Some("Play".to_string()),
        "completed download play button is named"
    );
    assert_id_visible(
        window,
        &format!("download-remove-{id}"),
        "completed download has a Remove button",
    );
    assert_eq!(
        element_label(window, &format!("download-remove-{id}")),
        Some("Remove".to_string()),
        "completed download remove button is named"
    );
}

fn assert_failed_row(window: &Window) {
    let id = seed::DOWNLOADS_FAILED_ID;
    assert_status_label(window, id, "Failed · VPN not detected");
    assert_eq!(
        element_label(window, &format!("download-badge-{id}")),
        Some("Failed".to_string()),
        "failed badge label"
    );
    assert_id_visible(
        window,
        &format!("download-retry-{id}"),
        "failed download has a Retry button",
    );
    assert_eq!(
        element_label(window, &format!("download-retry-{id}")),
        Some("Retry".to_string()),
        "failed download retry button is named"
    );
    assert_id_visible(
        window,
        &format!("download-remove-{id}"),
        "failed download has a Remove button",
    );
    assert_eq!(
        element_label(window, &format!("download-remove-{id}")),
        Some("Remove".to_string()),
        "failed download remove button is named"
    );
}

fn assert_paused_row(window: &mut Window, cx: &mut App) {
    let id = seed::DOWNLOADS_PAUSED_ID;
    assert_status_label(window, id, "Paused · 0%");
    assert_eq!(
        element_label(window, &format!("download-badge-{id}")),
        Some("Paused".to_string()),
        "paused badge label"
    );
    assert_eq!(
        element_label(window, &format!("download-progress-{id}")),
        Some("0%".to_string())
    );
    scroll_until_visible(window, cx, &format!("download-resume-{id}"));
    assert_id_visible(
        window,
        &format!("download-resume-{id}"),
        "paused download has a Resume button",
    );
    assert_eq!(
        element_label(window, &format!("download-resume-{id}")),
        Some("Resume".to_string()),
        "paused download resume button is named"
    );
    assert_id_visible(
        window,
        &format!("download-cancel-{id}"),
        "paused download has a Cancel button",
    );
    assert_eq!(
        element_label(window, &format!("download-cancel-{id}")),
        Some("Cancel".to_string()),
        "paused download cancel button is named"
    );
    assert_eq!(
        element_label(window, &format!("download-remove-{id}")),
        Some("Remove".to_string()),
        "paused download remove button is named"
    );
}

fn assert_empty_page(cx: &mut TestAppContext, state_root: &Path) {
    seed::select_profile(state_root, "empty");
    let (empty_handle, empty_view) = open_shell_window(cx);
    cx.run_until_parked();
    cx.update_window(empty_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_expect_page(
            window,
            &empty_view,
            cx,
            "header-nav-downloads",
            Page::Downloads,
        );
        window.render_frame(cx);
        assert_id_visible(window, "downloads-empty", "empty downloads state");
        assert_id_visible(window, "downloads-input", "empty page keeps add bar");
        assert_id_visible(window, "downloads-add", "empty page keeps add button");
    })
    .expect("update_window failed");
    let _ = empty_handle;
    drop(empty_view);
    cx.run_until_parked();
}
