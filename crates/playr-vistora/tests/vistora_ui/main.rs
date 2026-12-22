//! VISTORA UI integration test: mounts the real shell in a headless GPUI
//! window and drives it through navigation, search-focus and a direct-URL
//! submit. Gated behind `vistora-tests` (see `Cargo.toml`); title/catalog
//! search is deliberately excluded (real network) — direct targets resolve
//! synchronously through the same classification the CLI uses.

mod palette;
mod pin;
mod player;
mod search;
mod settings;
mod shell;
mod support;
mod watchlist;

use gpui_kit::TestAppContext;
use playr_vistora::test_api::{bind_keys, theme};

use palette::{
    narrow_tiled_palette_keeps_player_video_height, palette_escape_and_click,
    palette_open_filter_enter,
};
use pin::pin_gate_flow;
use player::player_command_flow;
use search::search_idle_duplicate_input;
use settings::settings_save_flow;
use shell::{
    desktop_shell_navigation_flow, inline_search_flow, narrow_shell_flow,
    sidebar_and_notifications_flow,
};
use support::open_shell_window;
use watchlist::watchlist_toggle_flow;

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env::set_var unsafe; this binary's single sequential test sets its env vars once on the test thread"
)]
#[gpui_kit::test]
fn vistora_shell_navigation_and_direct_search(cx: &mut TestAppContext) {
    let state = tempfile::tempdir().expect("state tempdir");
    // SAFETY: this binary's single sequential test sets these vars once on
    // its test thread before GPUI initializes or any view exists; GPUI's
    // TestDispatcher then runs app tasks cooperatively on that same thread,
    // and no later env mutation occurs.
    unsafe {
        std::env::set_var("XDG_STATE_HOME", state.path());
        std::env::set_var("PLAYR_LIBRARY", state.path());
        std::env::set_var("PLAYR_TEST_DIRECT_REMOTE_PROBE", "ok");
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        bind_keys(cx);
    });

    let (handle, view) = open_shell_window(cx);

    desktop_shell_navigation_flow(cx, handle, &view);
    inline_search_flow(cx, handle, &view);
    sidebar_and_notifications_flow(cx, handle, &view);

    palette_open_filter_enter(cx, handle, &view);
    palette_escape_and_click(cx, handle, &view);

    pin_gate_flow(cx, state.path());

    search_idle_duplicate_input(cx);

    watchlist_toggle_flow(cx, state.path());
    settings_save_flow(cx);

    player_command_flow(cx);

    narrow_shell_flow(cx);
    narrow_tiled_palette_keeps_player_video_height(cx);
}
