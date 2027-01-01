use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};

use crate::harness::fixture::Fixture;
use crate::harness::support::{
    input_value, open_settings_from_menu, open_shell_window, scroll_until_visible_loose,
    select_all_shortcut, text_input_with_value,
};

use super::click_settings_tab;

#[gpui_kit::test]
fn settings_save_flow(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        click_settings_tab(window, cx, "Playback");
        window.render_frame(cx);
        let player_id = text_input_with_value(window, "vlc");
        scroll_until_visible_loose(window, cx, &player_id);
        window.click(player_id.clone(), cx);
        assert_eq!(
            window.find(player_id.clone()).focused(),
            Some(true),
            "clicking the player field should focus it"
        );
        window.press(select_all_shortcut(), cx);
        window.input("mpv", cx);
        window.render_frame(cx);
        assert_eq!(
            input_value(window, &player_id).as_deref(),
            Some("mpv"),
            "typing should replace the default player value"
        );
        let save_id = gpui_kit::ElementId::from("settings-save");
        scroll_until_visible_loose(window, cx, &save_id);
        window.click("settings-save", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        click_settings_tab(window, cx, "Playback");
        window.render_frame(cx);
        let player_id = text_input_with_value(window, "mpv");
        scroll_until_visible_loose(window, cx, &player_id);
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

#[gpui_kit::test]
fn settings_transfer_flow(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        click_settings_tab(window, cx, "Network & Safety");
        window.render_frame(cx);
        let seeding = gpui_kit::ElementId::from("settings-seeding-policy");
        scroll_until_visible_loose(window, cx, &seeding);
        window.click("settings-seeding-policy", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).downloads_seeding_policy_label(), "seed");
        let download_up = gpui_kit::ElementId::from("settings-download-limit-up");
        scroll_until_visible_loose(window, cx, &download_up);
        window.click("settings-download-limit-up", cx);
        let upload_up = gpui_kit::ElementId::from("settings-upload-limit-up");
        scroll_until_visible_loose(window, cx, &upload_up);
        window.scroll(
            gpui_kit::ElementId::from("page-scroll"),
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(-120.))),
            cx,
        );
        window.render_frame(cx);
        window.click("settings-upload-limit-up", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).downloads_transfer_limits(),
            (256 * 1024, 256 * 1024)
        );
        let upload_label = gpui_kit::ElementId::from("settings-upload-limit-value");
        assert_eq!(
            window
                .try_find(upload_label)
                .and_then(|snapshot| snapshot.label().map(str::to_owned)),
            Some("256.0 KB/s".to_string())
        );
        window.scroll(
            gpui_kit::ElementId::from("page-scroll"),
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(4000.))),
            cx,
        );
        window.render_frame(cx);
        assert!(window.find("settings-save").visible());
        window.click("settings-save", cx);
    })
    .expect("settings transfer update failed");
    cx.run_until_parked();

    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        click_settings_tab(window, cx, "Network & Safety");
        window.render_frame(cx);
        assert_eq!(view.read(cx).downloads_seeding_policy_label(), "seed");
        assert_eq!(
            view.read(cx).downloads_transfer_limits(),
            (256 * 1024, 256 * 1024)
        );
        let seeding = gpui_kit::ElementId::from("settings-seeding-policy");
        scroll_until_visible_loose(window, cx, &seeding);
        assert_eq!(
            window
                .try_find(seeding)
                .and_then(|snapshot| snapshot.label().map(str::to_owned)),
            Some("ALWAYS".to_string())
        );
        let download = gpui_kit::ElementId::from("settings-download-limit-value");
        scroll_until_visible_loose(window, cx, &download);
        assert_eq!(
            window
                .try_find(download)
                .and_then(|snapshot| snapshot.label().map(str::to_owned)),
            Some("256.0 KB/s".to_string())
        );
    })
    .expect("settings transfer reload failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn settings_capture_flow(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let folder = tempfile::tempdir().expect("capture settings tempdir");
    let shots = folder.path().join("shots").display().to_string();
    let recordings = folder.path().join("recordings").display().to_string();
    let (handle, view) = open_shell_window(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        click_settings_tab(window, cx, "Playback");
        window.render_frame(cx);
        for (id, phase) in [
            ("settings-capture-format", 0_u8),
            ("settings-capture-subtitles", 1_u8),
            ("settings-capture-buttons", 2_u8),
        ] {
            let element_id = gpui_kit::ElementId::from(id);
            scroll_until_visible_loose(window, cx, &element_id);
            window.click(id, cx);
            window.render_frame(cx);
            let capture = view.read(cx).capture_settings();
            match phase {
                0 => assert_eq!(capture.format, "JPEG", "format row cycles PNG -> JPEG"),
                1 => assert!(
                    !capture.include_subtitles,
                    "include-subtitles row toggles off"
                ),
                _ => assert!(!capture.show_buttons, "capture buttons row toggles off"),
            }
        }

        for (id, value) in [
            ("settings-capture-screenshots-folder", shots.as_str()),
            ("settings-capture-recordings-folder", recordings.as_str()),
        ] {
            let input_id = gpui_kit::ElementId::from(id);
            scroll_until_visible_loose(window, cx, &input_id);
            window.click(id, cx);
            assert_eq!(window.find(input_id.clone()).focused(), Some(true));
            window.press(select_all_shortcut(), cx);
            window.input(value, cx);
            window.render_frame(cx);
            assert_eq!(input_value(window, &input_id).as_deref(), Some(value));
        }
        let save_id = gpui_kit::ElementId::from("settings-save");
        scroll_until_visible_loose(window, cx, &save_id);
        window.click("settings-save", cx);
    })
    .expect("capture settings update failed");
    cx.run_until_parked();

    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        click_settings_tab(window, cx, "Playback");
        window.render_frame(cx);
        let capture = view.read(cx).capture_settings();
        assert_eq!(capture.format, "JPEG");
        assert!(!capture.include_subtitles);
        assert!(!capture.show_buttons);
        assert_eq!(capture.screenshots_folder.as_deref(), Some(shots.as_str()));
        assert_eq!(
            capture.recordings_folder.as_deref(),
            Some(recordings.as_str())
        );
        for (id, value) in [
            ("settings-capture-screenshots-folder", shots.as_str()),
            ("settings-capture-recordings-folder", recordings.as_str()),
        ] {
            let input_id = gpui_kit::ElementId::from(id);
            scroll_until_visible_loose(window, cx, &input_id);
            assert_eq!(input_value(window, &input_id).as_deref(), Some(value));
        }
    })
    .expect("capture settings reload failed");
    cx.run_until_parked();
}
