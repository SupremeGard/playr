//! VISTORA application shell (GPUI). See `docs/vistora-architecture.md`.
//!
//! Bootstrap order is load-bearing: `gpui_kit::init` first (it installs the
//! component theme and the `Root` machinery inside `open_window`), then the
//! VISTORA theme, then keybindings (before any menu reads the keymap).

pub mod app;
pub mod components;
pub mod navigation;
pub mod pages;
pub mod services;
pub mod theme;

use gpui_kit::component::TitleBar;
use gpui_kit::{application, init, open_window, AppContext as _, TaskExt as _, WindowOptions};

use services::AppServices;

/// Launch the VISTORA window. Blocks until the app quits (the GPUI event loop).
pub fn run() {
    application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            init(cx);
            theme::apply(cx);
            navigation::bind_keys(cx);
            cx.set_global(AppServices::default());
            open_window(
                WindowOptions {
                    ..TitleBar::window_options()
                },
                cx,
                |window, cx| cx.new(|cx| app::VistoraView::new(window, cx)),
            )
            .detach_and_log_err(cx);
        });
}
