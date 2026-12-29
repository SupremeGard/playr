use std::ffi::OsStr;

use gpui_kit::base::Root;
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle, px, size};
use vistora::test_api::{VistoraView, bind_keys, theme};

pub fn open_shell_window_raw_sized(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (WindowHandle<Root>, Entity<VistoraView>) {
    let mut content: Option<Entity<VistoraView>> = None;
    let handle = cx.open_window(size(px(width), px(height)), |window, cx| {
        let view = cx.new(|cx| VistoraView::new(window, cx));
        content = Some(view.clone());
        Root::new(view, window, cx)
    });
    let view = content.expect("window builder ran");
    (handle, view)
}

pub fn init_app(cx: &mut TestAppContext) {
    vistora::test_api::ensure_tls_provider_for_test();
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        bind_keys(cx);
    });
}

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env mutation unsafe; every e2e test holds the fixture mutex and mutates env only from its test thread"
)]
pub fn set_process_env(key: &str, value: Option<&str>) {
    // SAFETY: every e2e test serializes through the fixture mutex, and each
    // binary has only this test target. GPUI's TestDispatcher runs scheduled
    // tasks cooperatively on the same test thread.
    unsafe {
        match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }
}

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env mutation unsafe; fixture Drop restores env while still holding the fixture mutex"
)]
pub(crate) fn restore_process_env(key: &str, value: Option<&OsStr>) {
    // SAFETY: the fixture mutex is held until after Drop restores every key,
    // and no other thread in this test binary mutates process env.
    unsafe {
        match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }
}
