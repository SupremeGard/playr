use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};

use crate::app_profiles::test_support::open_shell;
use crate::navigation::Page;
use crate::player_backend::BackendCapabilities;
use crate::state::player_ui_state::{
    MediaInfo, PlayerCommand, PlayerMenu, PlayerMenuKind, PlayerUiState,
};

#[gpui_kit::test]
fn info_command_opens_panel_updates_rows_and_escape_closes_it(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.player_ctl
                .backend
                .test_set_capabilities(BackendCapabilities::native());
            view.page = Page::Player;
            view.player_ctl.ui = PlayerUiState {
                title: "Info Film".to_string(),
                can_embed: true,
                media_info_available: true,
                media_info: MediaInfo {
                    container: Some("mp4".to_string()),
                    video_codec: Some("h264".to_string()),
                    dropped_frames: Some(1),
                    ..MediaInfo::default()
                },
                ..PlayerUiState::default()
            };
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
        });
        window.render_frame(cx);
        window.press("i", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            assert_eq!(
                view.player_ctl.ui.active_menu,
                Some(PlayerMenu::Info),
                "I shortcut opens the info panel through the player action handler"
            );
            let model = view
                .player_ctl
                .ui
                .active_menu_model()
                .expect("info menu model");
            assert_eq!(model.kind, PlayerMenuKind::Info);
            let info = model.info.expect("info rows");
            assert_eq!(info.groups[0].rows[0].value, "mp4");
            assert!(
                info.groups
                    .iter()
                    .flat_map(|group| group.rows.iter())
                    .any(|row| row.id == "dropped_frames" && row.value == "1 output")
            );

            view.player_ctl.ui.media_info = MediaInfo {
                container: Some("matroska".to_string()),
                video_codec: Some("hevc".to_string()),
                ..MediaInfo::default()
            };
            let model = view
                .player_ctl
                .ui
                .active_menu_model()
                .expect("updated info menu model");
            let info = model.info.expect("updated info rows");
            assert_eq!(info.groups[0].rows[0].value, "matroska");
            assert!(
                info.groups
                    .iter()
                    .flat_map(|group| group.rows.iter())
                    .all(|row| row.id != "dropped_frames"),
                "fields removed by a new snapshot are omitted while the menu stays open"
            );
            cx.notify();
        });
        window.render_frame(cx);
        window.press("escape", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert_eq!(
                view.player_ctl.ui.active_menu, None,
                "Escape closes the open info panel"
            );
        });
    })
    .expect("info shortcut window");
}

#[gpui_kit::test]
fn info_command_is_a_noop_with_webview_capabilities(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.player_ctl
                .backend
                .test_set_capabilities(BackendCapabilities::webview());
            view.page = Page::Player;
            view.player_ctl.ui = PlayerUiState {
                title: "WebView Film".to_string(),
                can_embed: true,
                ..PlayerUiState::default()
            };
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            assert!(!view.player_ctl.ui.media_info_available);
            view.handle_player_command(PlayerCommand::ToggleInfo, window, cx);
            assert_eq!(
                view.player_ctl.ui.active_menu, None,
                "WebView fallback does not open the native info panel"
            );
            view.player_ctl.ui.toggle_menu(PlayerMenu::Tracks);
            view.handle_player_command(PlayerCommand::ToggleInfo, window, cx);
            assert_eq!(
                view.player_ctl.ui.active_menu,
                Some(PlayerMenu::Tracks),
                "unavailable info leaves the active WebView menu unchanged"
            );
        });
    })
    .expect("webview fallback window");
}
