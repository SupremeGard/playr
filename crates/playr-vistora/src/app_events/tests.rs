use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, TestAppContext, point, px};

use crate::app_profiles::test_support::{ShellHarness, open_shell};
use crate::navigation::Page;
use crate::player_backend::BackendCapabilities;
use crate::player_shell::HoldInput;
use crate::state::player_ui_state::{ChapterUi, PlayerCommand, PlayerUiState, ShuttleAction};

fn seed_player(harness: &ShellHarness, cx: &mut TestAppContext) {
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            let capabilities = BackendCapabilities::native();
            view.page = Page::Player;
            view.player_ctl.backend.test_set_capabilities(capabilities);
            view.player_ctl.player_rate = 1.25;
            view.player_ctl.ui = PlayerUiState {
                title: "Modal Film".to_string(),
                can_embed: true,
                playing: true,
                position_secs: 12.0,
                duration_secs: 600.0,
                speed: 1.25,
                chapters: vec![
                    ChapterUi {
                        start_secs: 0.0,
                        title: "Opening".to_string(),
                    },
                    ChapterUi {
                        start_secs: 300.0,
                        title: "Part Two".to_string(),
                    },
                ],
                transport_capabilities: capabilities.transport(),
                ..PlayerUiState::default()
            };
            view.sync_player_menu(cx);
            cx.notify();
        });
    });
}

fn open_goto_modal(cx: &mut TestAppContext) -> ShellHarness {
    let harness = open_shell(cx);
    seed_player(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            view.handle_player_command(PlayerCommand::OpenGoToTime, window, cx);
        });
    })
    .expect("open goto dialog");
    cx.run_until_parked();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("player-goto-input").focused(),
            Some(true),
            "opening the go-to-time dialog focuses its input"
        );
    })
    .expect("render goto dialog");
    harness
}

#[gpui_kit::test]
fn goto_time_dialog_pointer_down_keeps_input_focus(cx: &mut TestAppContext) {
    let harness = open_goto_modal(cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::SubmitGoToTime, window, cx);
        });
    })
    .expect("submit empty goto time");
    cx.run_until_parked();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("player-goto-error").is_some(),
            "empty submit renders the inline error"
        );
        assert_eq!(
            window.find("player-goto-input").focused(),
            Some(true),
            "invalid submit keeps focus in the input"
        );
        for id in ["player-goto-title", "player-goto-error"] {
            window.click(id, cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("player-goto-input").focused(),
                Some(true),
                "clicking {id} must not steal input focus"
            );
        }
        window.click_at("player-goto-dialog", point(px(4.0), px(4.0)), cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("player-goto-input").focused(),
            Some(true),
            "clicking the dialog panel must not steal input focus"
        );
        window.click("player-goto-input", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find("player-goto-input").focused(),
            Some(true),
            "clicking the input keeps it focused"
        );
    })
    .expect("pointer down dialog test");
}

#[gpui_kit::test]
fn goto_time_modal_blocks_transport_shortcuts(cx: &mut TestAppContext) {
    let harness = open_goto_modal(cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
        });
        window.render_frame(cx);
        for key in [
            "j",
            "l",
            "g",
            "pageup",
            "pagedown",
            "shift-left",
            "shift-right",
            "1",
        ] {
            window.press(key, cx);
        }
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            let state = &view.player_ctl.ui;
            assert!(state.goto_time_open, "transport keys leave the dialog open");
            assert_eq!(state.position_secs, 12.0, "transport keys do not seek");
            assert_eq!(state.speed, 1.25, "transport keys do not change speed");
            assert!(
                state.playing,
                "frame stepping does not pause behind the modal"
            );
            assert_eq!(view.player_ctl.player_rate, 1.25);
        });
        window.press("escape", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert!(
                !view.player_ctl.ui.goto_time_open,
                "Escape closes the go-to-time modal"
            );
        });
    })
    .expect("modal transport shortcut test");
}

#[gpui_kit::test]
fn goto_time_modal_blocks_speed_hold_keys(cx: &mut TestAppContext) {
    let harness = open_goto_modal(cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
        });
        window.render_frame(cx);
        for key in ["k", "space"] {
            window.key_down(key, false, cx);
            harness.view.update(cx, |view, _| {
                assert!(
                    !view.player_ctl.speed_hold.is_active(),
                    "{key} keydown must not start a speed hold behind the modal"
                );
                assert_eq!(view.player_ctl.ui.speed, 1.25);
                assert!(view.player_ctl.ui.playing);
            });
            window.key_up(key, cx);
            window.render_frame(cx);
            harness.view.update(cx, |view, _| {
                assert!(
                    !view.player_ctl.speed_hold.is_active(),
                    "{key} release must not restore or toggle behind the modal"
                );
                assert_eq!(view.player_ctl.ui.speed, 1.25);
                assert!(
                    view.player_ctl.ui.playing,
                    "{key} release must not toggle playback behind the modal"
                );
            });
        }
    })
    .expect("modal speed hold key test");
}

#[gpui_kit::test]
fn shuttle_forgets_active_speed_hold_before_changing_speed(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_player(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            let generation = view
                .player_ctl
                .speed_hold
                .press(HoldInput::Key("k".to_string()))
                .expect("idle hold press starts");
            view.engage_player_speed_hold(generation, cx);
            assert_eq!(view.player_ctl.ui.speed, 2.0);
            view.handle_player_command(PlayerCommand::Shuttle(ShuttleAction::Faster), window, cx);
        });
        window.key_up("k", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert_eq!(
                view.player_ctl.ui.speed, 4.0,
                "releasing the held key must not restore the stale pre-hold speed"
            );
            assert_eq!(view.player_ctl.player_rate, 4.0);
            assert_eq!(
                view.settings_ctl.settings.playback_speed, 4.0,
                "runtime and persisted speeds stay in sync after shuttle"
            );
            assert!(!view.player_ctl.speed_hold.is_active());
        });
    })
    .expect("shuttle speed hold regression test");
}
