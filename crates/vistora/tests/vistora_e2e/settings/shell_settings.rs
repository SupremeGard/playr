use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px};
use vistora::test_api::Page;

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    advance_clock, assert_id_absent, assert_id_visible, click_expect_page, click_id,
    element_bounds, open_shell_window, scroll_until_visible,
};

#[gpui_kit::test]
fn tmdb_key_snapshot_avoids_disk_reads(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);
    cx.update(|_| {
        vistora::test_api::test_invalidate_tmdb_key_cache();
        vistora::test_api::test_reset_tmdb_disk_loads();
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render Home");
    assert_eq!(
        vistora::test_api::test_tmdb_disk_loads(),
        0,
        "render must not load settings from disk to resolve the TMDB key"
    );
    cx.update(|cx| {
        assert!(
            !view.read(cx).test_has_tmdb_key(),
            "profile without a key renders as unconfigured"
        );
    });
    cx.update(|_| {
        vistora::test_api::test_invalidate_tmdb_key_cache();
        vistora::test_api::test_reset_tmdb_disk_loads();
    });
    cx.update(|cx| {
        view.update(
            cx,
            vistora::test_api::VistoraView::test_trigger_explore_load_more,
        );
    });
    assert_eq!(
        vistora::test_api::test_tmdb_disk_loads(),
        0,
        "event handler must not load settings from disk to resolve the TMDB key"
    );
}

#[gpui_kit::test]
fn settings_status_toast_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-profile-menu");
        click_expect_page(window, &view, cx, "profile-menu-settings", Page::Settings);
        window.render_frame(cx);
        scroll_until_visible(window, cx, "settings-save");
        let save_before = element_bounds(window, "settings-save");
        click_id(window, cx, "settings-save");
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).status_text(),
            Some("Settings saved"),
            "saving settings raises the confirmation"
        );
        assert_id_visible(window, "status-toast", "status toast visible");
        assert_eq!(
            element_bounds(window, "settings-save"),
            save_before,
            "status overlay must not shift page content"
        );
        let toast = element_bounds(window, "status-toast");
        let viewport = window.viewport_size();
        assert!(
            toast.bottom() <= viewport.height
                && toast.left() >= px(0.)
                && toast.right() <= viewport.width,
            "status toast stays inside the bottom-center overlay: {toast:?}"
        );
    })
    .expect("update_window failed");
    advance_clock(cx, Duration::from_millis(1500));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).status_text(),
            Some("Settings saved"),
            "toast still visible before 3s"
        );
        view.update(cx, |view, cx| {
            view.save_settings_direct(cx);
            assert_eq!(
                view.status_text(),
                Some("Settings saved"),
                "a new status replaces the old one"
            );
        });
    });
    advance_clock(cx, Duration::from_millis(1600));
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).status_text(),
            Some("Settings saved"),
            "the new status restarted the 3s timer"
        );
    });
    advance_clock(cx, Duration::from_millis(1500));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).status_text(),
            None,
            "status confirmation auto-dismisses after 3s"
        );
        assert_id_absent(window, "status-toast", "status toast unmounted");
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
