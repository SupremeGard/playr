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

/// Install the process-wide rustls crypto provider (ring).
///
/// ureq is built with `rustls-no-provider`, so any TLS call (catalog
/// search, TMDB, artwork downloads) panics without a provider installed
/// — exactly as the `playr` binary installs one in `main.rs` before
/// parsing CLI. Ring is chosen deliberately to unify with librqbit's
/// reqwest backend and avoid a second crypto stack; an already-installed
/// provider is fine to keep.
#[doc(hidden)]
pub fn ensure_tls_provider_for_test() {
    ensure_tls_provider();
}

#[allow(
    deprecated,
    reason = "ring provider chosen deliberately to unify with librqbit's reqwest and avoid a second crypto backend; PQ suites are aws-lc-only in rustls 0.23"
)]
fn ensure_tls_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Launch the VISTORA window. Blocks until the app quits (the GPUI event loop).
pub fn run() {
    ensure_tls_provider();
    application()
        // AllAssets (full Lucide catalog), not Assets: the component
        // bundle only embeds icons gpui-component itself draws, so app
        // icons like Home/Compass/Clapperboard rendered blank.
        .with_assets(gpui_kit::assets::AllAssets)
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
