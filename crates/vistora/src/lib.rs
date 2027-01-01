//! VISTORA application shell (GPUI). See `docs/vistora-architecture.md`.
//!
//! Bootstrap order is load-bearing: `gpui_kit::init` first (it installs the
//! component theme and the `Root` machinery inside `open_window`), then the
//! VISTORA theme, then keybindings (before any menu reads the keymap).

#![deny(unsafe_code)]
#![warn(missing_docs)]
#![cfg_attr(
    all(test, target_os = "macos"),
    allow(
        linker_messages,
        reason = "ld64 warns when the vistora-tests __eh_frame exceeds its 16MB compact-unwind offset limit; DWARF unwinding still works and -no_compact_unwind breaks panics"
    )
)]
#![expect(
    clippy::needless_pass_by_value,
    reason = "vistora handlers are Rc<dyn Fn(..)> values cloned into GPUI element closures (e.g. the on_click move closures in sidebar/filter_bar), so they are taken by value into 'static captures; a borrowed &Rc would tie those closures to the shell's lifetime"
)]

const _: () = assert!(gpui_kit::GPUI_FAST, "VISTORA requires gpui-kit/gpui-fast");

mod accessors;
mod app;
mod app_boot;
mod app_downloads;
mod app_events;
mod app_handlers;
mod app_helpers;
mod app_loading;
mod app_persistence;
mod app_playback;
mod app_player;
mod app_profiles;
mod app_remux;
mod app_render;
mod components;
mod motion;
mod navigation;
mod pages;
mod persistence;
mod player_backend;
mod player_shell;
mod player_snapshot;
mod services;
mod state;
mod theme;

/// UI-integration-test surface: the only paths outside
/// this crate may name besides [`run`], and only with the
/// `vistora-tests` feature. `#[doc(hidden)]` keeps it out of the
/// published docs; the definitions stay `pub` inside their private
/// modules so these re-exports can widen them to the test crate —
/// `pub(crate)` definitions would make a `pub use` here fail with
/// E0365.
#[doc(hidden)]
#[cfg(feature = "vistora-tests")]
pub mod test_api {
    pub use super::accessors::{
        TestCaptureSettings, TestCatalogKind, TestCatalogRow, TestCatalogSeed,
        TestExploreRemoteSeed, TestExploreSource, TestHomeCounts,
    };
    pub use super::app::VistoraView;
    pub use super::navigation::{Page, bind_keys};
    pub use super::services::profile_service::{self, Avatar};
    pub use super::state::player_ui_state::{PlayerMenu, PlayerUiState};
    pub use super::state::search_state::SearchState;

    /// Theme tokens/installer for the UI test. A wrapper module
    /// around the private `theme` module instead of
    /// `pub use super::theme;`: re-exporting a private module as
    /// `pub` is E0365, while its `pub` items re-export cleanly.
    pub mod theme {
        pub use super::super::theme::{
            HERO_SCRIM, HERO_SCRIM_BOTTOM_END_ALPHA, HERO_SCRIM_LEFT_END_ALPHA,
            HERO_SCRIM_LEFT_START_ALPHA, PLAYER_BAR_SCRIM, apply, avatar_color,
        };
    }

    /// Delegate to the crate-internal installer so external tests
    /// (feature `vistora-tests` only) can install the provider,
    /// while in-crate tests use the `pub(crate)` original under
    /// every feature combination.
    pub fn ensure_tls_provider_for_test() {
        super::ensure_tls_provider_for_test();
    }

    /// Invalidate the metadata key/TTL caches (test access).
    pub fn test_invalidate_tmdb_key_cache() {
        super::services::metadata_service::invalidate_api_key_cache();
    }

    /// Reset the settings-file load counter (test access).
    pub fn test_reset_tmdb_disk_loads() {
        super::services::metadata_service::reset_api_key_disk_loads();
    }

    /// Settings-file reads performed while resolving the TMDB key (test access).
    #[must_use]
    pub fn test_tmdb_disk_loads() -> usize {
        super::services::metadata_service::api_key_disk_loads()
    }

    /// Live loopback media proxy sessions owned by the current test process
    /// after pending session reapers settle.
    #[must_use]
    pub fn test_live_range_proxy_sessions() -> usize {
        super::services::range_proxy::wait_for_live_sessions_settled()
    }

    /// Wait until at most `max_live` loopback media proxy sessions remain live.
    pub fn test_wait_for_live_range_proxy_sessions(max_live: usize) {
        super::services::range_proxy::wait_for_live_sessions_at_most(max_live);
    }
}

use gpui_kit::component::TitleBar;
use gpui_kit::{
    AppContext as _, TaskExt as _, TitlebarOptions, WindowBackgroundAppearance, WindowOptions,
    init, open_window,
};

/// Install the process-wide rustls crypto provider (ring).
///
/// ureq is built with `rustls-no-provider`, so any TLS call (catalog
/// search, TMDB, artwork downloads) panics without a provider installed
/// — exactly as the `playr` binary installs one in `main.rs` before
/// parsing CLI. Ring is chosen deliberately to unify with librqbit's
/// reqwest backend and avoid a second TLS provider; an already-installed
/// provider is fine to keep.
#[cfg(any(test, feature = "vistora-tests"))]
pub(crate) fn ensure_tls_provider_for_test() {
    ensure_tls_provider();
}

#[expect(
    deprecated,
    reason = "ring provider chosen deliberately to unify with librqbit's reqwest and avoid a second TLS provider; PQ suites are aws-lc-only in rustls 0.23"
)]
fn ensure_tls_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaunchWindowing {
    X11,
    PlatformDefault,
}

#[cfg(all(feature = "native-player", target_os = "linux"))]
fn native_player_available_for_boot() -> bool {
    player_backend::native_player_available()
}

#[cfg(all(
    any(target_os = "linux", target_os = "freebsd"),
    not(all(feature = "native-player", target_os = "linux"))
))]
const fn native_player_available_for_boot() -> bool {
    false
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
#[must_use]
fn launch_windowing(env: impl Fn(&str) -> Option<String>) -> LaunchWindowing {
    launch_windowing_with(env, native_player_available_for_boot)
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn launch_windowing_with(
    env: impl Fn(&str) -> Option<String>,
    native_available: impl FnOnce() -> bool,
) -> LaunchWindowing {
    let env_set = |name: &str| env(name).is_some_and(|value| !value.is_empty());
    if env_set("PLAYR_VISTORA_WAYLAND") {
        return LaunchWindowing::PlatformDefault;
    }
    let native_requested =
        player_backend::native_player_requested(env("PLAYR_VISTORA_NATIVE_PLAYER").as_deref());
    if native_requested && native_available() {
        return LaunchWindowing::PlatformDefault;
    }
    if env_set("DISPLAY") {
        LaunchWindowing::X11
    } else {
        LaunchWindowing::PlatformDefault
    }
}

#[cfg(any(target_os = "linux", target_os = "freebsd"))]
fn launch_application() -> gpui_kit::Application {
    match launch_windowing(|name| {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    }) {
        LaunchWindowing::X11 => gpui_kit::platform::linux(gpui_kit::WindowingModes::X11),
        LaunchWindowing::PlatformDefault => gpui_kit::platform::application(),
    }
}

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

#[cfg(all(feature = "native-player", target_os = "linux"))]
fn native_gpu_presentation_likely(env: impl Fn(&str) -> Option<String>) -> bool {
    let native_requested =
        player_backend::native_player_requested(env("PLAYR_VISTORA_NATIVE_PLAYER").as_deref());
    let native_available = native_requested && player_backend::native_player_available();
    native_gpu_presentation_likely_with(env, native_available)
}

#[cfg(all(feature = "native-player", target_os = "linux"))]
fn native_gpu_presentation_likely_with(
    env: impl Fn(&str) -> Option<String>,
    native_available: bool,
) -> bool {
    let native_requested =
        player_backend::native_player_requested(env("PLAYR_VISTORA_NATIVE_PLAYER").as_deref());
    if !native_requested || !native_available {
        return false;
    }
    let wayland_session = env("WAYLAND_DISPLAY").is_some_and(|value| !value.is_empty());
    if !wayland_session {
        return false;
    }
    let mode =
        player_backend::PresentationMode::parse(env("PLAYR_VISTORA_PRESENTATION").as_deref());
    mode != player_backend::PresentationMode::Software
}

#[cfg(not(all(feature = "native-player", target_os = "linux")))]
fn native_gpu_presentation_likely(_env: impl Fn(&str) -> Option<String>) -> bool {
    false
}

fn main_window_options() -> WindowOptions {
    let window_background = if native_gpu_presentation_likely(|name| {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    }) {
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Opaque
    };
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("VISTORA".into()),
            ..TitleBar::title_bar_options()
        }),
        window_background,
        app_id: Some("vistora".to_string()),
        ..TitleBar::window_options()
    }
}

/// Launch the VISTORA window. Blocks until the app quits (the GPUI event loop).
#[cfg_attr(
    any(target_os = "linux", target_os = "freebsd"),
    expect(
        unsafe_code,
        reason = "edition 2024 makes env::set_var unsafe; it is set once on the main thread before launch, before any other thread exists"
    )
)]
pub fn run() {
    init_logging();
    ensure_tls_provider();
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: `run` is called once from `main` on the main thread before GPUI launches
        // and before this binary spawns any threads, so no other thread accesses the environment.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let app = launch_application();
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let app = gpui_kit::platform::application();
    app.with_assets(gpui_kit::assets::AllAssets).run(|cx| {
        init(cx);
        theme::apply(cx);
        navigation::bind_keys(cx);
        open_window(main_window_options(), cx, |window, cx| {
            cx.new(|cx| app::VistoraView::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
}

#[cfg(test)]
mod tests {
    use super::{ensure_tls_provider, main_window_options};

    #[test]
    fn tls_provider_installs_and_is_idempotent() {
        ensure_tls_provider();
        ensure_tls_provider();
        assert!(
            rustls::crypto::CryptoProvider::get_default().is_some(),
            "a process-wide rustls provider must be installed before any ureq TLS call"
        );
    }

    #[test]
    fn main_window_options_sets_title_and_app_id() {
        let options = main_window_options();
        let titlebar = options
            .titlebar
            .expect("main window must have titlebar options");
        assert_eq!(
            titlebar.title.as_deref(),
            Some("VISTORA"),
            "window title must match the desktop entry Name"
        );
        assert_eq!(
            options.app_id.as_deref(),
            Some("vistora"),
            "window app_id must match the desktop entry StartupWMClass"
        );
    }
}

#[cfg(all(test, feature = "native-player", target_os = "linux"))]
mod native_gpu_window_tests {
    use super::native_gpu_presentation_likely_with;

    fn env_with(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect();
        move |name| {
            vars.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        }
    }

    #[test]
    fn native_gpu_window_is_likely_for_wayland_native_default_and_opt_in() {
        assert!(native_gpu_presentation_likely_with(
            env_with(&[("WAYLAND_DISPLAY", "wayland-1")]),
            true
        ));
        let base = [
            ("PLAYR_VISTORA_NATIVE_PLAYER", "1"),
            ("WAYLAND_DISPLAY", "wayland-1"),
        ];
        assert!(native_gpu_presentation_likely_with(env_with(&base), true));
        assert!(native_gpu_presentation_likely_with(
            env_with(&[
                ("PLAYR_VISTORA_NATIVE_PLAYER", ""),
                ("WAYLAND_DISPLAY", "wayland-1"),
            ]),
            true
        ));
        assert!(native_gpu_presentation_likely_with(
            env_with(&[
                ("PLAYR_VISTORA_NATIVE_PLAYER", "1"),
                ("WAYLAND_DISPLAY", "wayland-1"),
                ("PLAYR_VISTORA_PRESENTATION", "gpu"),
            ]),
            true
        ));
        assert!(
            !native_gpu_presentation_likely_with(env_with(&base), false),
            "a missing native library keeps the window opaque for WebView fallback"
        );
    }

    #[test]
    fn native_gpu_window_is_not_likely_with_opt_out_software_or_missing_wayland() {
        for value in ["0", "false", "no", "off", "on", "2"] {
            assert!(
                !native_gpu_presentation_likely_with(
                    env_with(&[
                        ("PLAYR_VISTORA_NATIVE_PLAYER", value),
                        ("WAYLAND_DISPLAY", "wayland-1"),
                    ]),
                    true
                ),
                "PLAYR_VISTORA_NATIVE_PLAYER={value:?}"
            );
        }
        assert!(!native_gpu_presentation_likely_with(
            env_with(&[
                ("PLAYR_VISTORA_NATIVE_PLAYER", "1"),
                ("WAYLAND_DISPLAY", "wayland-1"),
                ("PLAYR_VISTORA_PRESENTATION", "software"),
            ]),
            true
        ));
        assert!(!native_gpu_presentation_likely_with(
            env_with(&[
                ("PLAYR_VISTORA_NATIVE_PLAYER", "1"),
                ("WAYLAND_DISPLAY", ""),
            ]),
            true
        ));
        assert!(!native_gpu_presentation_likely_with(env_with(&[]), true));
        assert!(!native_gpu_presentation_likely_with(
            env_with(&[("WAYLAND_DISPLAY", "wayland-1")]),
            false
        ));
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "freebsd")))]
mod launch_windowing_tests {
    use super::{LaunchWindowing, launch_windowing, launch_windowing_with};

    const PLAYER_ENV: &str = "PLAYR_VISTORA_NATIVE_PLAYER";

    fn env_with(vars: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let vars: Vec<(String, String)> = vars
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect();
        move |name| {
            vars.iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        }
    }

    const fn native_default_enabled() -> bool {
        cfg!(feature = "native-player") && cfg!(target_os = "linux")
    }

    #[test]
    fn webview_fallback_with_display_uses_x11() {
        assert_eq!(
            launch_windowing_with(env_with(&[("DISPLAY", ":0")]), || false),
            LaunchWindowing::X11
        );
        assert_eq!(
            launch_windowing(env_with(&[("DISPLAY", ":0"), (PLAYER_ENV, "0")])),
            LaunchWindowing::X11
        );
    }

    #[test]
    fn explicit_wayland_opt_in_uses_platform_default() {
        assert_eq!(
            launch_windowing(env_with(&[
                ("DISPLAY", ":0"),
                ("PLAYR_VISTORA_WAYLAND", "1")
            ])),
            LaunchWindowing::PlatformDefault
        );
    }

    #[test]
    fn empty_wayland_opt_in_is_ignored() {
        assert_eq!(
            launch_windowing_with(
                env_with(&[("DISPLAY", ":0"), ("PLAYR_VISTORA_WAYLAND", "")]),
                || false
            ),
            LaunchWindowing::X11
        );
    }

    #[test]
    fn default_native_player_selection_follows_feature_and_availability() {
        let expected = if native_default_enabled() {
            LaunchWindowing::PlatformDefault
        } else {
            LaunchWindowing::X11
        };
        assert_eq!(
            launch_windowing_with(env_with(&[("DISPLAY", ":0")]), || true),
            expected
        );
        assert_eq!(
            launch_windowing_with(env_with(&[("DISPLAY", ":0")]), || false),
            LaunchWindowing::X11
        );
        for value in ["", "   "] {
            assert_eq!(
                launch_windowing_with(env_with(&[("DISPLAY", ":0"), (PLAYER_ENV, value)]), || true),
                expected,
                "empty PLAYR_VISTORA_NATIVE_PLAYER={value:?} uses the default"
            );
        }
    }

    #[test]
    fn truthy_native_player_flag_uses_platform_default_only_when_library_is_available() {
        for value in ["1", "true", "yes", "TRUE", "Yes", " 1 ", "  yes  "] {
            assert_eq!(
                launch_windowing_with(env_with(&[("DISPLAY", ":0"), (PLAYER_ENV, value)]), || true),
                LaunchWindowing::PlatformDefault,
                "available native library with PLAYR_VISTORA_NATIVE_PLAYER={value:?}"
            );
            assert_eq!(
                launch_windowing_with(env_with(&[("DISPLAY", ":0"), (PLAYER_ENV, value)]), || {
                    false
                }),
                LaunchWindowing::X11,
                "missing native library keeps X11 for WebView fallback with PLAYR_VISTORA_NATIVE_PLAYER={value:?}"
            );
        }
    }

    #[test]
    fn falsy_or_unknown_native_player_flag_keeps_x11_when_native_available() {
        for value in ["0", "false", "FALSE", "no", "NO", "off", "on", "2", "maybe"] {
            assert_eq!(
                launch_windowing_with(env_with(&[("DISPLAY", ":0"), (PLAYER_ENV, value)]), || true),
                LaunchWindowing::X11,
                "PLAYR_VISTORA_NATIVE_PLAYER={value:?}"
            );
        }
    }

    #[test]
    fn missing_display_uses_platform_default() {
        assert_eq!(
            launch_windowing_with(env_with(&[]), || true),
            LaunchWindowing::PlatformDefault
        );
        assert_eq!(
            launch_windowing_with(env_with(&[("DISPLAY", "")]), || false),
            LaunchWindowing::PlatformDefault
        );
    }
}
