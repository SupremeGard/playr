use std::fs;
use std::fs::File;
use std::path::{Path, PathBuf};

use gpui_kit::component::input::InputState;
use gpui_kit::test::{ElementSnapshot, TestWindowExt as _};
use gpui_kit::{
    App, AppContext as _, Bounds, Context, ElementId, Entity, Pixels, ScrollDelta, TestAppContext,
    Window, WindowHandle, point, px, size,
};

use super::super::app::VistoraView;
use super::super::services::{ProfileContext, StateHomeGuard};

pub(crate) struct ShellHarness {
    _guard: StateHomeGuard,
    state: tempfile::TempDir,
    pub(crate) handle: WindowHandle<gpui_kit::base::Root>,
    pub(crate) view: Entity<VistoraView>,
}

pub(crate) struct ClosedShell {
    guard: StateHomeGuard,
    state: tempfile::TempDir,
}

impl ClosedShell {
    pub(crate) fn reopen(self, cx: &mut TestAppContext) -> ShellHarness {
        let Self { guard, state } = self;
        drop(guard);
        let guard = StateHomeGuard::set(state.path());
        open_shell_window(cx, state, guard)
    }
}

impl ShellHarness {
    pub(crate) fn state_root(&self) -> &Path {
        self.state.path()
    }

    pub(crate) fn profile_dir(&self, slug: &str) -> PathBuf {
        self.state.path().join("playr").join("profiles").join(slug)
    }

    pub(crate) fn close_view(self, cx: &mut TestAppContext) -> ClosedShell {
        let Self {
            _guard: guard,
            state,
            handle,
            view,
        } = self;
        cx.update_window(handle.into(), |_, window, _| window.remove_window())
            .expect("remove window");
        drop(view);
        cx.update(|_| {});
        cx.run_until_parked();
        ClosedShell { guard, state }
    }
}

pub(crate) fn open_shell(cx: &mut TestAppContext) -> ShellHarness {
    open_shell_with(cx, |_| {})
}

pub(crate) fn profile_ctx(root: &Path) -> ProfileContext {
    ProfileContext::with_state_root(None, Some(root.to_path_buf()))
}

pub(crate) fn set_field(
    input: &Entity<InputState>,
    value: &str,
    window: &mut Window,
    cx: &mut Context<VistoraView>,
) {
    input.update(cx, |state, cx| state.set_value(value, window, cx));
}

pub(crate) fn reveal_element(window: &mut Window, cx: &mut App, id: &ElementId) {
    for _ in 0..16 {
        window.render_frame(cx);
        let snapshots = window.find_all(id.clone());
        if snapshots.iter().any(ElementSnapshot::visible) {
            return;
        }
        let target_y = snapshots
            .first()
            .map_or(px(0.), |snapshot| snapshot.bounds().origin.y);
        window.scroll(
            ElementId::from("page-scroll"),
            ScrollDelta::Pixels(point(px(0.), px(200.) - target_y)),
            cx,
        );
    }
    window.render_frame(cx);
    assert!(
        window
            .find_all(id.clone())
            .iter()
            .any(ElementSnapshot::visible),
        "element {id:?} never became visible after scrolling the page; snapshots: {:?}",
        window
            .find_all(id.clone())
            .iter()
            .map(|snapshot| format!("{:?} visible={}", snapshot.bounds(), snapshot.visible()))
            .collect::<Vec<_>>()
    );
}

pub(crate) fn click_revealed(window: &mut Window, cx: &mut App, id: &str) {
    let element_id = ElementId::from(id.to_string());
    reveal_element(window, cx, &element_id);
    window.click(id.to_string(), cx);
}

pub(crate) fn visible_bounds(window: &Window, id: &str) -> Bounds<Pixels> {
    window
        .find_all(ElementId::from(id.to_owned()))
        .into_iter()
        .find(ElementSnapshot::visible)
        .unwrap_or_else(|| panic!("{id} visible"))
        .bounds()
}

pub(crate) fn open_shell_with(cx: &mut TestAppContext, seed: impl FnOnce(&Path)) -> ShellHarness {
    open_shell_impl(cx, seed, false).0
}

pub(crate) fn open_shell_with_held_state_lock(cx: &mut TestAppContext) -> (ShellHarness, File) {
    let (harness, held) = open_shell_impl(cx, |_| {}, true);
    (harness, held.expect("raw state lock held"))
}

fn open_shell_impl(
    cx: &mut TestAppContext,
    seed: impl FnOnce(&Path),
    hold_lock: bool,
) -> (ShellHarness, Option<File>) {
    let state = tempfile::tempdir().expect("state tempdir");
    let guard = StateHomeGuard::set(state.path());
    let playr = state.path().join("playr");
    fs::create_dir_all(&playr).expect("playr state dir");
    let library = state.path().join("library");
    fs::create_dir_all(&library).expect("library tempdir");
    let settings = serde_json::json!({
        "player": "vlc",
        "library_dirs": [library.display().to_string()],
    });
    fs::write(playr.join("vistora-settings.json"), format!("{settings}\n"))
        .expect("write boot settings");
    seed(state.path());
    let held = hold_lock.then(|| {
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(playr.join("playr-state.lock"))
            .expect("open state lock file");
        lock.try_lock().expect("hold raw OS state lock");
        lock
    });
    super::super::ensure_tls_provider_for_test();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::theme::apply(cx);
        super::super::navigation::bind_keys(cx);
    });
    (open_shell_window(cx, state, guard), held)
}

fn open_shell_window(
    cx: &mut TestAppContext,
    state: tempfile::TempDir,
    guard: StateHomeGuard,
) -> ShellHarness {
    let mut content: Option<Entity<VistoraView>> = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        let view = cx.new(|cx| VistoraView::new(window, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = content.expect("window builder ran");
    cx.run_until_parked();
    ShellHarness {
        _guard: guard,
        state,
        handle,
        view,
    }
}
