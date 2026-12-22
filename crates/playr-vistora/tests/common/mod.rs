use gpui_kit::base::Root;
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle, px, size};
use playr_vistora::test_api::{VistoraView, bind_keys, theme};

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
    playr_vistora::test_api::ensure_tls_provider_for_test();
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        bind_keys(cx);
    });
}

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env mutation unsafe; these single sequential test binaries mutate env only from their test threads"
)]
pub fn set_process_env(key: &str, value: Option<&str>) {
    // SAFETY: each of these binaries runs a single sequential test that
    // performs every env read and mutation on its test thread; GPUI's
    // TestDispatcher runs scheduled app tasks cooperatively there, and
    // callers mutate env only before any view or task exists or between flows.
    unsafe {
        match value {
            Some(value) => std::env::set_var(key, value),
            None => std::env::remove_var(key),
        }
    }
}
