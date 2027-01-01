use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle};
use vistora::test_api::{Page, SearchState, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::support::{
    open_search_page_via_palette, open_shell_window, scroll_until_visible_loose,
};

#[gpui_kit::test]
fn player_command_flow(cx: &mut TestAppContext) {
    const QUERY: &str = "https://example.com/shell-player.mp4";
    let _fixture = Fixture::new(cx);

    let (handle, view) = open_shell_window(cx);

    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Home,
            "fresh shell must boot to Home, got {:?}",
            state.page()
        );
        assert!(
            !state.pin_gate_is_active(),
            "default profile must boot without the PIN gate"
        );
        assert!(
            matches!(state.search_state(), SearchState::Idle),
            "fresh search must be Idle, got {:?}",
            state.search_state()
        );
        assert!(!state.palette_is_open(), "palette must start closed");
        assert!(
            !state.notifications_is_open(),
            "notifications must start closed"
        );
        assert!(
            state.player_media_title().is_none(),
            "no player session may exist at boot"
        );
    });

    let play_id = gpui_kit::ElementId::from(format!("search-play-{QUERY}"));
    cx.update_window(handle.into(), |_, window, cx| {
        open_search_page_via_palette(window, &view, cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        window.click("search-input", cx);
        window.input(QUERY, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible_loose(window, cx, &play_id);
        window.click(play_id, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Player,
            "PLAY should present the player page"
        );
        assert!(
            !state.player_state().can_embed,
            "the headless test platform builds no native WebView, so play \
             must land on the fallback presentation, never launch externally"
        );
        assert_eq!(
            state.player_state().title,
            QUERY,
            "player title should be the played direct target"
        );
        assert_eq!(
            state.player_media_title(),
            Some(QUERY),
            "the session media should be bound to the played target"
        );
        assert!(
            !state.player_is_fullscreen(),
            "a fresh presentation must not start fullscreen"
        );
    });

    player_transport_keys_flow(cx, handle, &view);
    player_escape_gate_and_back_flow(cx, handle, &view);
}

fn player_transport_keys_flow(
    cx: &mut TestAppContext,
    handle: WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focused_endpoint_count = |window: &gpui_kit::Window| {
            window
                .elements()
                .iter()
                .filter(|e| e.focused() == Some(true))
                .count()
        };
        let mut root_focused = false;
        for _ in 0..80 {
            window.press("tab", cx);
            if window.focused(cx).is_some() && focused_endpoint_count(window) == 0 {
                root_focused = true;
                break;
            }
        }
        assert!(
            root_focused,
            "tabbing should reach the root focus handle (no snapshot endpoint focused)"
        );

        window.press("k", cx);
        assert!(
            view.read(cx).player_state().playing,
            "k should toggle play on through the shell handler"
        );
        window.press("k", cx);
        assert!(
            !view.read(cx).player_state().playing,
            "a second k should toggle play back off"
        );

        window.press("right", cx);
        window.press("right", cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            20.0,
            "two seek-forward presses should advance 20s with unknown duration"
        );
        window.press("left", cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            10.0,
            "seek-back should step back 10s"
        );

        window.press("down", cx);
        let volume = view.read(cx).player_state().volume;
        assert!(
            (volume - 0.9).abs() < 1e-6,
            "volume-down from full should land at 0.9, got {volume}"
        );
        window.press("down", cx);
        window.press("up", cx);
        let volume = view.read(cx).player_state().volume;
        assert!(
            (volume - 0.9).abs() < 1e-6,
            "down then up should return to 0.9, got {volume}"
        );

        window.press("m", cx);
        assert!(
            view.read(cx).player_state().muted,
            "m should mute through the shell handler"
        );
        window.press("m", cx);
        assert!(
            !view.read(cx).player_state().muted,
            "a second m should unmute"
        );

        window.press(",", cx);
        assert_eq!(
            view.read(cx).player_state().speed,
            1.25,
            "comma should cycle speed 1.0 -> 1.25"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn player_escape_gate_and_back_flow(
    cx: &mut TestAppContext,
    handle: WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("f", cx);
        assert!(
            view.read(cx).player_is_fullscreen(),
            "f should enter fullscreen through the shell handler"
        );
        window.press("escape", cx);
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "escape should exit fullscreen"
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Player,
            "escape must never leave the player (that is Back's job)"
        );

        window.press("n", cx);
        let status = view.read(cx).status_text().unwrap_or_default().to_string();
        assert!(
            status.contains("No next episode listed"),
            "unverified next episode should refuse via status, got: {status:?}"
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Player,
            "a refused episode navigation must stay on the player"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();

    std::thread::sleep(std::time::Duration::from_millis(700));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-back", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Search,
            "Back should return to the page playback started from"
        );
        assert!(
            state.player_media_title().is_none(),
            "Back must close/clear the player session media"
        );
        assert_eq!(
            state.player_state().title,
            "",
            "Back must reset the player presentation state"
        );
        assert!(
            !state.player_state().playing,
            "a reset player must not report playing"
        );
        assert_eq!(
            state.player_state().position_secs,
            0.0,
            "a reset player must report position 0"
        );
    });
}
