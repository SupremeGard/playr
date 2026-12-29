use std::fs;
use std::fs::File;
use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle, px, size};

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
