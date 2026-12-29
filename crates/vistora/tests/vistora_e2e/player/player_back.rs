use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::Page;

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_visible, assert_single_player_back, click_id, open_shell_window,
};

const PLAYER_BACK_URL: &str = "https://example.com/player-back.mp4";

#[gpui_kit::test]
fn player_back_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.input(PLAYER_BACK_URL, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(PLAYER_BACK_URL));
        assert!(
            !state.player_state().can_embed,
            "headless playback lands on the fallback Player presentation"
        );
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, "player-back", "Player has a Back control");
        assert_single_player_back(window, "fallback Player");

        window.press("f", cx);
        assert!(view.read(cx).player_is_fullscreen());
        window.render_frame(cx);
        assert_single_player_back(window, "fullscreen Player");

        window.press("escape", cx);
        assert!(!view.read(cx).player_is_fullscreen());
        assert_eq!(
            view.read(cx).page(),
            Page::Player,
            "Escape exits fullscreen only"
        );
        window.render_frame(cx);
        assert_single_player_back(window, "Player after fullscreen exit");
    })
    .expect("update_window failed");
    cx.run_until_parked();

    std::thread::sleep(Duration::from_millis(700));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_single_player_back(window, "Player before Back click");
        window.click("player-back", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Home, "Back returns to the Home origin");
        assert!(
            state.player_media_title().is_none(),
            "Back closes the player session"
        );
        assert_eq!(state.player_state().title, "", "Back resets player UI");
    });
}
