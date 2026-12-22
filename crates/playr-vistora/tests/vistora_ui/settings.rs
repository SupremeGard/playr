use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};

use crate::support::{
    input_value, open_settings_from_menu, open_shell_window, scroll_until_visible,
    text_input_with_value,
};

pub(super) fn settings_save_flow(cx: &mut TestAppContext) {
    let (handle, view) = open_shell_window(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        window.render_frame(cx);
        let player_id = text_input_with_value(window, "vlc");
        scroll_until_visible(window, cx, &player_id);
        window.click(player_id.clone(), cx);
        assert_eq!(
            window.find(player_id.clone()).focused(),
            Some(true),
            "clicking the player field should focus it"
        );
        window.press("ctrl-a", cx);
        window.input("mpv", cx);
        window.render_frame(cx);
        assert_eq!(
            input_value(window, &player_id).as_deref(),
            Some("mpv"),
            "typing should replace the default player value"
        );
        let save_id = gpui_kit::ElementId::from("settings-save");
        scroll_until_visible(window, cx, &save_id);
        window.click("settings-save", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        window.render_frame(cx);
        let player_id = text_input_with_value(window, "mpv");
        scroll_until_visible(window, cx, &player_id);
        window.render_frame(cx);
        assert!(
            window.find(player_id.clone()).visible(),
            "reloaded player field should be visible after scrolling to it"
        );
        assert_eq!(
            input_value(window, &player_id).as_deref(),
            Some("mpv"),
            "saved player value should persist into a fresh window"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
