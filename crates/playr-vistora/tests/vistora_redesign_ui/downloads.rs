use std::path::Path;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, TestAppContext, Window};
use playr_vistora::test_api::Page;

use crate::seed;
use crate::support::{
    assert_id_visible, click_expect_page, element_label, open_shell_window, scroll_until_visible,
    set_process_env,
};

pub fn downloads_flow(cx: &mut TestAppContext, state_root: &Path) {
    let downloads_root = tempfile::tempdir().expect("downloads root tempdir");
    let completed_file = seed::seed_downloads_profile(state_root, downloads_root.path());
    set_process_env(
        "PLAYR_VISTORA_DOWNLOAD_DIR",
        Some(&downloads_root.path().display().to_string()),
    );
    seed::select_profile(state_root, seed::DOWNLOADS_PROFILE);
    let (handle, view) = open_shell_window(cx);
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_expect_page(window, &view, cx, "header-nav-downloads", Page::Downloads);
        window.render_frame(cx);
        assert_seeded_page(window, cx, downloads_root.path());
    })
    .expect("update_window failed");
    assert!(
        completed_file.is_file(),
        "rendering downloads must not move or delete the completed file"
    );
    let _ = handle;
    drop(view);
    cx.run_until_parked();
    assert_empty_page(cx, state_root);
    set_process_env("PLAYR_VISTORA_DOWNLOAD_DIR", None);
    drop(downloads_root);
    cx.run_until_parked();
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
    assert_completed_row(window);
    assert_failed_row(window);
    assert_paused_row(window, cx);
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
        element_label(window, &format!("download-progress-{id}")),
        Some("100%".to_string())
    );
    assert_id_visible(
        window,
        &format!("download-play-{id}"),
        "completed download has a Play button",
    );
    assert_id_visible(
        window,
        &format!("download-remove-{id}"),
        "completed download has a Remove button",
    );
}

fn assert_failed_row(window: &Window) {
    let id = seed::DOWNLOADS_FAILED_ID;
    assert_status_label(window, id, "Failed · VPN is not connected");
    assert_id_visible(
        window,
        &format!("download-retry-{id}"),
        "failed download has a Retry button",
    );
    assert_id_visible(
        window,
        &format!("download-remove-{id}"),
        "failed download has a Remove button",
    );
}

fn assert_paused_row(window: &mut Window, cx: &mut App) {
    let id = seed::DOWNLOADS_PAUSED_ID;
    assert_status_label(window, id, "Paused · 0%");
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
    assert_id_visible(
        window,
        &format!("download-cancel-{id}"),
        "paused download has a Cancel button",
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
