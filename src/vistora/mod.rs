//! VISTORA application shell (GPUI). See `docs/vistora-architecture.md`.
//!
//! Bootstrap order is load-bearing: `gpui_kit::init` first (it installs the
//! component theme and the `Root` machinery inside `open_window`), then the
//! VISTORA theme, then keybindings (before any menu reads the keymap).

mod accessors;
mod app;
mod collections_state;
mod components;
mod details_state;
mod explore_state;
mod history_state;
mod library_state;
mod navigation;
mod pages;
mod palette_state;
mod player_shell;
mod player_snapshot;
mod player_ui_state;
mod profiles_state;
mod search_state;
mod services;
mod settings_form_state;
mod theme;
mod trending_state;
mod watchlist_state;

/// UI-integration-test surface (issue #104): the only paths outside
/// this crate may name besides [`run`], and only with the
/// `vistora-tests` feature. `#[doc(hidden)]` keeps it out of the
/// published docs; the definitions stay `pub` inside their private
/// modules so these re-exports can widen them to the test crate —
/// `pub(crate)` definitions would make a `pub use` here fail with
/// E0365.
#[doc(hidden)]
#[cfg(feature = "vistora-tests")]
pub mod test_api {
    pub use super::app::VistoraView;
    pub use super::navigation::{Page, bind_keys};
    pub use super::pages::search::SearchState;
    pub use super::player_ui_state::PlayerUiState;
    pub use super::services::profile_service::{self, Avatar};

    /// Theme tokens/installer for the UI test. A wrapper module
    /// around the private `theme` module instead of
    /// `pub use super::theme;`: re-exporting a private module as
    /// `pub` is E0365, while its `pub` items re-export cleanly.
    pub mod theme {
        pub use super::super::theme::{
            CREAM_BUTTON, CREAM_BUTTON_FOREGROUND, HERO_SCRIM, HERO_SCRIM_BOTTOM_END_ALPHA,
            HERO_SCRIM_LEFT_END_ALPHA, HERO_SCRIM_LEFT_START_ALPHA, PLAYER_BAR_SCRIM, apply,
            avatar_color,
        };
    }

    /// Delegate to the crate-internal installer so external tests
    /// (feature `vistora-tests` only) can install the provider,
    /// while in-crate tests use the `pub(crate)` original under
    /// every feature combination.
    pub fn ensure_tls_provider_for_test() {
        super::ensure_tls_provider_for_test();
    }
}

use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext as _, TaskExt as _, WindowOptions, init, open_window};

/// Install the process-wide rustls crypto provider (ring).
///
/// ureq is built with `rustls-no-provider`, so any TLS call (catalog
/// search, TMDB, artwork downloads) panics without a provider installed
/// — exactly as the `playr` binary installs one in `main.rs` before
/// parsing CLI. Ring is chosen deliberately to unify with librqbit's
/// reqwest backend and avoid a second crypto stack; an already-installed
/// provider is fine to keep.
#[cfg_attr(
    not(any(test, feature = "vistora-tests")),
    allow(
        dead_code,
        reason = "used by unit tests and the vistora-tests test_api delegate"
    )
)]
pub(crate) fn ensure_tls_provider_for_test() {
    ensure_tls_provider();
}

#[expect(
    deprecated,
    reason = "ring provider chosen deliberately to unify with librqbit's reqwest and avoid a second crypto backend; PQ suites are aws-lc-only in rustls 0.23"
)]
fn ensure_tls_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// The application to launch.
///
/// On Linux the embedded player is a `wry` WebView, which can only be
/// created inside an X11 window — on a Wayland session its build fails
/// with "WebView on Linux requires an X11 window" and every integrated
/// playback attempt degrades to the external-player offer. So when an
/// X11 display is available (`DISPLAY`, typically XWayland on Wayland
/// sessions) the app starts restricted to X11 windowing; the window
/// still appears on the user's desktop, just through XWayland.
/// `PLAYR_VISTORA_WAYLAND=1` opts back into the platform default
/// (native Wayland when available; the embedded player is then
/// unavailable and playback falls back to the external offer).
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn launch_application() -> gpui_kit::Application {
    let env_set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if env_set("DISPLAY") && !env_set("PLAYR_VISTORA_WAYLAND") {
        gpui_kit::platform::linux(gpui_kit::WindowingModes::X11)
    } else {
        gpui_kit::platform::application()
    }
}

/// Install the global `tracing` subscriber on stderr (issue #72),
/// mirroring the CLI binary: quiet (`warn`) unless `PLAYR_LOG` sets a
/// filter. `try_init` makes a second call (tests, embedders) a no-op.
fn init_logging() {
    use std::io::IsTerminal as _;
    let filter = tracing_subscriber::EnvFilter::try_from_env("PLAYR_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("playr=warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(std::io::stderr().is_terminal())
        .with_writer(std::io::stderr)
        .try_init();
}

/// Launch the VISTORA window. Blocks until the app quits (the GPUI event loop).
#[expect(
    unsafe_code,
    reason = "edition 2024 makes env::set_var unsafe; it is set once on the main thread before launch, before any other thread exists"
)]
pub fn run() {
    init_logging();
    ensure_tls_provider();
    // WebKitGTK on X11/XWayland can render video as black frames with
    // working audio when its DMA-BUF renderer is active (notably on
    // NVIDIA): the decoder runs, the compositor drops the frames.
    // Disabling the DMABUF renderer (unless the user set it) forces
    // the classic paint path. Must be set before the first WebView
    // (and its web processes) are created; harmless elsewhere.
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: `run()` is entered directly from the binary's main
        // thread before the application (and any thread) is launched,
        // so no other thread can be reading the environment
        // concurrently with this single startup mutation.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let app = launch_application();
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let app = gpui_kit::platform::application();
    app
        // AllAssets (full Lucide catalog), not Assets: the component
        // bundle only embeds icons gpui-component itself draws, so app
        // icons like Home/Compass/Clapperboard rendered blank.
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            init(cx);
            theme::apply(cx);
            navigation::bind_keys(cx);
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

#[cfg(test)]
mod tests {
    use super::ensure_tls_provider;

    #[test]
    fn tls_provider_installs_and_is_idempotent() {
        ensure_tls_provider();
        ensure_tls_provider();
        assert!(
            rustls::crypto::CryptoProvider::get_default().is_some(),
            "a process-wide rustls provider must be installed before any ureq TLS call"
        );
    }
}
