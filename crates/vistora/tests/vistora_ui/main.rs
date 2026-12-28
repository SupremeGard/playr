//! VISTORA UI integration test: mounts the real shell in a headless GPUI
//! window and drives it through navigation, search-focus and a direct-URL
//! submit. Gated behind `vistora-tests` (see `Cargo.toml`); title/catalog
//! search is deliberately excluded (real network) — direct targets resolve
//! synchronously through the same classification the CLI uses.

#[path = "../common/mod.rs"]
mod common;
mod palette;
mod pin;
mod player;
mod search;
mod settings;
mod shell;
mod shortcuts;
mod support;
mod watchlist;

use gpui_kit::TestAppContext;

use palette::{
    narrow_tiled_palette_keeps_player_video_height, palette_escape_and_click,
    palette_open_filter_enter,
};
use pin::pin_gate_flow;
use player::player_command_flow;
use search::search_idle_duplicate_input;
use settings::{settings_capture_flow, settings_save_flow, settings_transfer_flow};
use shell::{
    desktop_shell_navigation_flow, inline_search_flow, narrow_shell_flow,
    sidebar_and_notifications_flow,
};
use shortcuts::shortcuts_accessibility_flow;
use support::open_shell_window;
use watchlist::watchlist_toggle_flow;

#[gpui_kit::test]
fn vistora_shell_navigation_and_direct_search(cx: &mut TestAppContext) {
    let state = tempfile::tempdir().expect("state tempdir");
    common::set_process_env("XDG_STATE_HOME", Some(&state.path().display().to_string()));
    common::set_process_env("PLAYR_LIBRARY", Some(&state.path().display().to_string()));
    common::set_process_env("PLAYR_TEST_DIRECT_REMOTE_PROBE", Some("ok"));
    common::init_app(cx);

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
    settings_capture_flow(cx);
    settings_transfer_flow(cx);

    player_command_flow(cx);

    narrow_shell_flow(cx);
    narrow_tiled_palette_keeps_player_video_height(cx);
    shortcuts_accessibility_flow(cx, state.path());
}
