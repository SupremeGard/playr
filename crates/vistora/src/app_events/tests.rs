use std::time::{Duration, Instant};

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::test::{ElementSnapshot, TestEventExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, Bounds, Context, ElementId, Pixels, TestAppContext, Window, point, px,
};

use crate::app::VistoraView;
use crate::app_helpers::UpNextPending;
use crate::app_profiles::test_support::{ShellHarness, open_shell};
use crate::navigation::Page;
use crate::player_backend::BackendCapabilities;
use crate::player_shell::HoldInput;
use crate::services::media_controls::{MediaMetadata, MediaPlaybackStatus, MediaRemoteCommand};
use crate::services::profile_service::PinThrottle;
use crate::services::{MediaKind, MediaRef};
use crate::state::player_ui_state::{
    ActiveSleepTimer, ChapterUi, PlayerCommand, PlayerMenu, PlayerUiState, ShuttleAction,
    SleepTimerAction, SleepTimerChoice, SleepTimerUi, bookmark_source_key,
};
use crate::state::profiles_state::PinGateState;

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

#[gpui_kit::test]
fn space_and_k_preserve_speed_hold_tap_semantics(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_player(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
        });
        window.render_frame(cx);

        window.key_down("space", false, cx);
        harness.view.update(cx, |view, _| {
            assert!(
                view.player_ctl.speed_hold.is_active(),
                "Space hold arms the speed hold"
            );
            assert!(view.player_ctl.ui.playing);
        });
        window.key_up("space", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert!(!view.player_ctl.speed_hold.is_active());
            assert!(!view.player_ctl.ui.playing, "Space tap toggles playback");
        });

        window.press("space", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert!(
                view.player_ctl.ui.playing,
                "Space tap resumes from a paused player"
            );
        });

        window.key_down("k", false, cx);
        harness.view.update(cx, |view, _| {
            assert!(
                view.player_ctl.speed_hold.is_active(),
                "K hold arms the speed hold"
            );
        });
        window.key_up("k", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert!(!view.player_ctl.speed_hold.is_active());
            assert_eq!(
                view.player_ctl.ui.speed, 1.0,
                "native K tap runs ShuttleReset to 1x"
            );
            assert!(
                !view.player_ctl.ui.playing,
                "native ShuttleReset toggles playback"
            );
        });
    })
    .expect("space and k speed hold semantics");
}

#[gpui_kit::test]
fn escape_routes_only_unmodified_in_allowed_player_context(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_player(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            view.handle_player_command(PlayerCommand::ToggleOptions, window, cx);
        });
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert_eq!(view.player_ctl.ui.active_menu, Some(PlayerMenu::Options));
        });

        for key in ["shift-escape", "ctrl-escape", "alt-escape"] {
            window.press(key, cx);
            window.render_frame(cx);
            harness.view.update(cx, |view, _| {
                assert_eq!(
                    view.player_ctl.ui.active_menu,
                    Some(PlayerMenu::Options),
                    "{key} must be ignored"
                );
                assert_eq!(view.page, Page::Player);
            });
        }

        harness.view.update(cx, |view, cx| {
            view.avatar_focus.focus(window, cx);
        });
        window.render_frame(cx);
        window.press("escape", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert_eq!(
                view.player_ctl.ui.active_menu,
                Some(PlayerMenu::Options),
                "Escape away from the player root does not route"
            );
            assert_eq!(view.page, Page::Player);
        });

        harness
            .view
            .update(cx, |view, cx| view.focus.focus(window, cx));
        window.render_frame(cx);
        window.press("escape", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert_eq!(
                view.player_ctl.ui.active_menu, None,
                "unmodified Escape in the allowed player context closes the menu"
            );
            assert_eq!(view.page, Page::Player);
        });
    })
    .expect("escape context test");
}

fn visible_bounds(window: &Window, id: &'static str, label: &str) -> Bounds<Pixels> {
    let element_id = ElementId::from(id);
    window
        .find_all(element_id.clone())
        .into_iter()
        .find(ElementSnapshot::visible)
        .unwrap_or_else(|| panic!("{label}: missing visible {id}"))
        .bounds()
}

fn assert_within_viewport(window: &Window, id: &'static str, label: &str) -> Bounds<Pixels> {
    let bounds = visible_bounds(window, id, label);
    let viewport = window.viewport_size();
    assert!(
        bounds.left() >= px(-0.5)
            && bounds.right() <= viewport.width + px(0.5)
            && bounds.top() >= px(-0.5)
            && bounds.bottom() <= viewport.height + px(0.5),
        "{label}: {id} bounds {bounds:?} exceed viewport {viewport:?}"
    );
    bounds
}

fn set_text_scale(harness: &ShellHarness, cx: &mut TestAppContext, percent: u32) {
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.settings_ctl.settings.accessibility.text_scale_percent = percent;
            view.apply_accessibility_settings(cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
}

fn assert_header_fits_at_text_scale(cx: &mut TestAppContext, percent: u32) {
    let harness = open_shell(cx);
    set_text_scale(&harness, cx, percent);
    let captions_allowed = cx.update(|cx| !cx.platform_info().is_mac());
    let label = format!("{percent}% text scale");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            (cx.theme().font_size.as_f32()
                - (16.0_f32 * f32::from(u8::try_from(percent).expect("scale fits u8")) / 100.0))
                .abs()
                < 0.05,
            "{label}: theme text scale applied, font_size={:?}",
            cx.theme().font_size
        );
        let mut ids = Vec::new();
        if captions_allowed {
            ids.extend(["window-minimize", "window-zoom", "window-close"]);
        }
        ids.extend([
            "header-profile-menu",
            "header-logo",
            "header-nav-home",
            "header-nav-movies",
            "header-nav-tv-shows",
            "header-nav-my-list",
            "header-nav-downloads",
            "search-input",
        ]);
        for id in ids {
            assert_within_viewport(window, id, &label);
        }
        if captions_allowed {
            let close = assert_within_viewport(window, "window-close", &label);
            assert!(
                close.size.width >= px(43.5) && close.size.height >= px(43.5),
                "{label}: close hit target must be at least 44x44 px, got {:?}",
                close.size
            );
            assert_ne!(
                window.find(ElementId::from("window-close")).disabled(),
                Some(true),
                "{label}: close control must be enabled"
            );
        }
        let page_scroll = assert_within_viewport(window, "page-scroll", &label);
        assert!(
            page_scroll.left() >= px(0.) && page_scroll.right() <= window.viewport_size().width,
            "{label}: content region must not overflow horizontally: {page_scroll:?}"
        );
    })
    .expect("header geometry frame");
    if captions_allowed {
        cx.update_window(harness.handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(ElementId::from("window-close"), cx);
        })
        .expect("click close");
        cx.run_until_parked();
        assert!(
            cx.windows().is_empty(),
            "{label}: clicking the close control closes the window: {:?}",
            cx.windows()
        );
    }
    drop(harness);
}

#[gpui_kit::test]
fn header_fits_viewport_and_close_is_clickable_at_130_percent_text_scale(cx: &mut TestAppContext) {
    assert_header_fits_at_text_scale(cx, 130);
}

#[gpui_kit::test]
fn header_fits_viewport_and_close_is_clickable_at_150_percent_text_scale(cx: &mut TestAppContext) {
    assert_header_fits_at_text_scale(cx, 150);
}

const HEADER_NAV_LINKS: [(&str, Page); 5] = [
    ("header-nav-home", Page::Home),
    ("header-nav-movies", Page::Explore),
    ("header-nav-tv-shows", Page::TvShows),
    ("header-nav-my-list", Page::Watchlist),
    ("header-nav-downloads", Page::Downloads),
];

fn assert_header_wordmark_unclipped(window: &Window, label: &str) {
    let logo = visible_bounds(window, "header-logo", label);
    let row = visible_bounds(window, "header-wordmark", label);
    let bar = visible_bounds(window, "header-wordmark-bar", label);
    let text = visible_bounds(window, "header-wordmark-text", label);
    assert!(
        (row.left() - logo.left()).abs() <= px(0.5)
            && (row.right() - logo.right()).abs() <= px(0.5),
        "{label}: wordmark auto-sizes to its content: logo={logo:?}, row={row:?}"
    );
    for (name, part) in [("bar", bar), ("text", text)] {
        assert!(
            part.left() >= logo.left() - px(0.5)
                && part.right() <= logo.right() + px(0.5)
                && part.top() >= logo.top() - px(0.5)
                && part.bottom() <= logo.bottom() + px(0.5),
            "{label}: wordmark {name} must stay inside the logo: logo={logo:?}, {name}={part:?}"
        );
    }
    assert!(
        bar.size.width >= px(2.5),
        "{label}: wordmark accent bar must be visible: {bar:?}"
    );
}

fn assert_header_nav_links_within_nav(window: &Window, label: &str) {
    let nav = visible_bounds(window, "header-nav", label);
    for (id, _) in HEADER_NAV_LINKS {
        let bounds = visible_bounds(window, id, label);
        assert!(
            bounds.left() >= nav.left() - px(0.5)
                && bounds.right() <= nav.right() + px(0.5)
                && bounds.top() >= nav.top() - px(0.5)
                && bounds.bottom() <= nav.bottom() + px(0.5),
            "{label}: {id} must stay inside header nav bounds: nav={nav:?}, item={bounds:?}"
        );
    }
}

fn assert_header_nav_fits_and_clicks(
    harness: &ShellHarness,
    window: &mut Window,
    cx: &mut gpui_kit::App,
    label: &str,
) {
    assert_header_nav_links_within_nav(window, label);
    let baseline_sizes: [gpui_kit::Size<Pixels>; HEADER_NAV_LINKS.len()] =
        std::array::from_fn(|index| visible_bounds(window, HEADER_NAV_LINKS[index].0, label).size);
    for (id, page) in HEADER_NAV_LINKS {
        let bounds = visible_bounds(window, id, label);
        assert!(
            bounds.size.width >= px(43.5) && bounds.size.height >= px(43.5),
            "{label}: {id} hit target must be at least 44x44 px, got {:?}",
            bounds.size
        );
        window.click(ElementId::from(id), cx);
        window.render_frame(cx);
        assert_eq!(
            harness.view.read(cx).page(),
            page,
            "{label}: clicking {id} navigates"
        );
        assert_header_nav_links_within_nav(window, label);
        for (index, (other_id, _)) in HEADER_NAV_LINKS.iter().enumerate() {
            let size = visible_bounds(window, other_id, label).size;
            assert!(
                (size.width - baseline_sizes[index].width).abs() <= px(0.5)
                    && (size.height - baseline_sizes[index].height).abs() <= px(0.5),
                "{label}: active tab changed {other_id} width/height: before={:?}, after={size:?}",
                baseline_sizes[index]
            );
        }
    }
}

fn set_header_no_vpn(harness: &ShellHarness, cx: &mut TestAppContext, no_vpn: bool) {
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.unprotected_entries.clear();
            if no_vpn {
                view.downloads_ctl
                    .unprotected_entries
                    .insert("header-layout-test".to_string());
            }
        });
    });
}

#[gpui_kit::test]
fn header_wordmark_auto_sizes_and_desktop_nav_links_fit(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    for width in [1280.0_f32, 1440.0, 1904.0] {
        cx.simulate_window_resize(harness.handle.into(), gpui_kit::size(px(width), px(800.)));
        for no_vpn in [false, true] {
            set_header_no_vpn(&harness, cx, no_vpn);
            cx.update_window(harness.handle.into(), |_, window, cx| {
                window.render_frame(cx);
                window.render_frame(cx);
                let label = format!(
                    "{width}px {}",
                    if no_vpn {
                        "with No VPN badge"
                    } else {
                        "without No VPN badge"
                    }
                );
                assert_header_wordmark_unclipped(window, &label);
                assert_header_nav_fits_and_clicks(&harness, window, cx, &label);
            })
            .expect("desktop header geometry");
        }
    }
}

#[gpui_kit::test]
fn header_nav_links_stay_fit_and_clickable_at_text_scales(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let cases = [
        (1280.0_f32, 130_u32, false),
        (1280.0, 130, true),
        (1280.0, 150, false),
        (1280.0, 150, true),
        (1440.0, 150, true),
        (1904.0, 150, true),
    ];
    for (width, percent, no_vpn) in cases {
        cx.simulate_window_resize(harness.handle.into(), gpui_kit::size(px(width), px(800.)));
        set_text_scale(&harness, cx, percent);
        set_header_no_vpn(&harness, cx, no_vpn);
        cx.update_window(harness.handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let label = format!(
                "{width}px at {percent}% text scale {}",
                if no_vpn {
                    "with No VPN badge"
                } else {
                    "without No VPN badge"
                }
            );
            assert_header_wordmark_unclipped(window, &label);
            assert_header_nav_fits_and_clicks(&harness, window, cx, &label);
        })
        .expect("scaled header geometry");
    }
    set_text_scale(&harness, cx, 100);
}

#[gpui_kit::test]
fn header_nav_links_fit_and_click_at_compact_desktop_widths(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let cases = [
        (960.0_f32, true),
        (940.0, true),
        (900.0, true),
        (820.0, false),
        (820.0, true),
    ];
    for (width, no_vpn) in cases {
        cx.simulate_window_resize(harness.handle.into(), gpui_kit::size(px(width), px(800.)));
        set_header_no_vpn(&harness, cx, no_vpn);
        cx.update_window(harness.handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let label = format!(
                "{width}px compact {}",
                if no_vpn {
                    "with No VPN badge"
                } else {
                    "without No VPN badge"
                }
            );
            assert_header_wordmark_unclipped(window, &label);
            assert_header_nav_fits_and_clicks(&harness, window, cx, &label);
            let mut ids = vec!["header-search-field", "search-input", "header-profile-menu"];
            if !cx.platform_info().is_mac() {
                ids.extend(["window-minimize", "window-zoom", "window-close"]);
            }
            for id in ids {
                assert_within_viewport(window, id, &label);
            }
        })
        .expect("compact desktop header geometry");
    }
}

#[gpui_kit::test]
fn header_with_badge_falls_back_to_bottom_tabs_when_desktop_nav_cannot_fit(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    let fallback_width = cx.update(|cx| {
        if cx.platform_info().is_mac() {
            750.
        } else {
            780.
        }
    });
    cx.simulate_window_resize(
        harness.handle.into(),
        gpui_kit::size(px(fallback_width), px(800.)),
    );
    set_header_no_vpn(&harness, cx, true);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let label = format!("{fallback_width}px with No VPN badge fallback");
        assert!(
            window
                .find_all(ElementId::from("header-nav-home"))
                .iter()
                .all(|snapshot| !snapshot.visible()),
            "{label}: desktop header nav is replaced instead of clipped"
        );
        for tab in [
            "bottom-nav-home",
            "bottom-nav-movies",
            "bottom-nav-tv-shows",
            "bottom-nav-my-list",
            "bottom-nav-downloads",
        ] {
            assert!(
                window.find(ElementId::from(tab)).visible(),
                "{label}: {tab} stays visible"
            );
            assert_within_viewport(window, tab, &label);
        }
        visible_bounds(window, "header-no-vpn", &label);
    })
    .expect("fallback header geometry");
}

#[gpui_kit::test]
fn header_compact_search_scale_and_overlays_align(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let cases = [
        (940.0_f32, 100_u32, true),
        (1000.0, 125, true),
        (1280.0, 130, true),
    ];
    for (width, percent, no_vpn) in cases {
        cx.simulate_window_resize(harness.handle.into(), gpui_kit::size(px(width), px(800.)));
        set_text_scale(&harness, cx, percent);
        set_header_no_vpn(&harness, cx, no_vpn);
        cx.update_window(harness.handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let label = format!("{width}px at {percent}% compact header");
            assert_header_wordmark_unclipped(window, &label);
            assert_header_nav_fits_and_clicks(&harness, window, cx, &label);
            window.click(ElementId::from("search-input"), cx);
            window.render_frame(cx);
            let field = visible_bounds(window, "header-search-field", &label);
            let panel = visible_bounds(window, "search-panel", &label);
            assert!(
                (panel.right() - field.right()).abs() <= px(1.0),
                "{label}: search panel right aligns with field: panel={panel:?}, field={field:?}"
            );
            assert!(
                panel.size.width >= px(175.0),
                "{label}: search panel stays usable when field compacts: panel={panel:?}"
            );
            window.press("escape", cx);
            window.render_frame(cx);
            window.click(ElementId::from("header-profile-menu"), cx);
            window.render_frame(cx);
            let avatar = visible_bounds(window, "header-profile-menu", &label);
            let menu = visible_bounds(window, "profile-menu-panel", &label);
            assert!(
                (menu.right() - avatar.right()).abs() <= px(1.0),
                "{label}: profile menu right aligns with avatar: menu={menu:?}, avatar={avatar:?}"
            );
            window.press("escape", cx);
            window.render_frame(cx);
        })
        .expect("compact search scale alignment");
    }
    set_text_scale(&harness, cx, 100);
}

fn seed_bookmark_player(harness: &ShellHarness, cx: &mut TestAppContext, target: &str) {
    let target = target.to_string();
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            let capabilities = BackendCapabilities::native();
            let shell = capabilities.shell();
            view.page = Page::Player;
            view.player_ctl.backend.test_set_capabilities(capabilities);
            view.player_ctl.player_media = Some(MediaRef {
                id: "bookmark-film".to_string(),
                title: "Bookmark Film".to_string(),
                play_target: Some(target),
                ..MediaRef::default()
            });
            view.player_ctl.ui = PlayerUiState {
                title: "Bookmark Film".to_string(),
                can_embed: true,
                playing: true,
                position_secs: 12.5,
                duration_secs: 600.0,
                chapters: vec![ChapterUi {
                    start_secs: 0.0,
                    title: "Opening".to_string(),
                }],
                sleep_timer_available: shell.sleep_timer,
                bookmarks_available: shell.bookmarks,
                bookmark_source_available: true,
                ..PlayerUiState::default()
            };
            view.sync_player_menu(cx);
            cx.notify();
        });
    });
}

#[gpui_kit::test]
fn shift_b_adds_dedupes_persists_and_removes_bookmarks(cx: &mut TestAppContext) {
    let target = "/library/Bookmark.Film.mkv";
    let harness = open_shell(cx);
    seed_bookmark_player(&harness, cx, target);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
        });
        window.render_frame(cx);
        window.press("shift-b", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert_eq!(view.player_ctl.ui.bookmarks.len(), 1);
            assert_eq!(view.player_ctl.ui.bookmarks[0].label, "Opening");
            assert_eq!(view.player_ctl.ui.bookmarks[0].position_secs, 12.5);
            let key = bookmark_source_key(Some(target)).expect("canonical key");
            assert_eq!(
                view.settings_ctl.settings.bookmarks.for_source(&key).len(),
                1,
                "bookmark is stored in player settings for the source"
            );
            assert!(
                view.player_ctl
                    .ui
                    .bookmark_note
                    .as_deref()
                    .is_some_and(|note| note.contains("Bookmark saved")),
                "status note confirms the save"
            );
        });
        window.press("shift-b", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, _| {
            assert_eq!(
                view.player_ctl.ui.bookmarks.len(),
                1,
                "Shift+B within the dedupe window does not duplicate"
            );
            assert!(
                view.player_ctl
                    .ui
                    .bookmark_note
                    .as_deref()
                    .is_some_and(|note| note.contains("already saved"))
            );
        });
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::AddBookmark, window, cx);
            view.handle_player_command(PlayerCommand::JumpBookmark(0), window, cx);
            assert_eq!(
                view.player_ctl.ui.position_secs, 12.5,
                "jumping seeks to the saved position"
            );
            view.handle_player_command(PlayerCommand::RemoveBookmark(0), window, cx);
            assert_eq!(view.player_ctl.ui.bookmarks, Vec::new());
            let key = bookmark_source_key(Some(target)).expect("canonical key");
            assert!(
                view.settings_ctl
                    .settings
                    .bookmarks
                    .for_source(&key)
                    .is_empty(),
                "removing the last bookmark prunes the source"
            );
            assert!(
                view.player_ctl
                    .ui
                    .bookmark_note
                    .as_deref()
                    .is_some_and(|note| note.contains("Bookmark removed"))
            );
        });
    })
    .expect("bookmark shortcut flow");
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one flow exercises scheduling, cancellation, expiry, paused pause, boundaries, action persistence, and close"
)]
fn sleep_timer_commands_schedule_cancel_fire_and_respect_paused_state(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_bookmark_player(&harness, cx, "/library/Timer.Film.mkv");
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.player_ctl.ui.sleep_timer_available = true;
            view.settings_ctl.settings.autoplay_next_episode = false;
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            let idle_generation = view.player_ctl.sleep_timer_generation;
            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::Minutes(7)),
                window,
                cx,
            );
            assert!(
                view.player_ctl.sleep_timer_active.is_none(),
                "invalid minute choices are refused by the timer state machine"
            );
            assert!(view.player_ctl.ui.sleep_timer.is_none());
            assert!(view.player_ctl.sleep_timer_task.is_none());
            assert_eq!(view.player_ctl.sleep_timer_generation, idle_generation);

            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::Minutes(15)),
                window,
                cx,
            );
            assert!(view.player_ctl.sleep_timer_active.is_some());
            assert!(view.player_ctl.ui.sleep_timer.is_some());
            assert!(
                view.player_ctl.sleep_timer_task.is_some(),
                "a clock timer schedules one countdown task"
            );
            assert_ne!(view.player_ctl.sleep_timer_generation, idle_generation);

            let armed_generation = view.player_ctl.sleep_timer_generation;
            view.handle_player_command(PlayerCommand::ClearSleepTimer, window, cx);
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(view.player_ctl.ui.sleep_timer.is_none());
            assert!(view.player_ctl.sleep_timer_task.is_none());
            assert_ne!(view.player_ctl.sleep_timer_generation, armed_generation);

            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::EndOfVideo),
                window,
                cx,
            );
            let event_generation = view.player_ctl.sleep_timer_generation;
            assert!(
                view.player_ctl.sleep_timer_active.is_some(),
                "end-of-video timer arms without a clock deadline"
            );
            assert!(
                view.player_ctl
                    .sleep_timer_active
                    .as_ref()
                    .is_some_and(ActiveSleepTimer::is_event_only)
            );
            assert!(
                view.player_ctl.sleep_timer_task.is_none(),
                "event timers schedule no timer task"
            );
            assert_eq!(
                view.player_ctl.sleep_timer_generation, event_generation,
                "arming an event timer does not create a clock task generation"
            );

            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::Minutes(15)),
                window,
                cx,
            );
            let generation = view.player_ctl.sleep_timer_generation;
            if let Some(active) = view.player_ctl.sleep_timer_active.as_mut() {
                active.deadline = Some(
                    Instant::now()
                        .checked_sub(std::time::Duration::from_secs(1))
                        .expect("clock supports test offset"),
                );
            }
            let next = view.tick_sleep_timer(generation, cx);
            assert!(next.is_none(), "expired timer stops ticking");
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(view.player_ctl.ui.sleep_timer.is_none());
            assert!(
                view.player_ctl.sleep_timer_task.is_none(),
                "expiry clears the countdown task handle"
            );
            assert!(!view.player_ctl.ui.playing);
            assert!(
                view.player_ctl
                    .ui
                    .feedback
                    .as_ref()
                    .is_some_and(|feedback| feedback.text.contains("playback paused"))
            );

            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::Minutes(15)),
                window,
                cx,
            );
            assert!(view.player_ctl.sleep_timer_task.is_some());
            let direct_expiry_generation = view.player_ctl.sleep_timer_generation;
            view.expire_sleep_timer(cx);
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(view.player_ctl.ui.sleep_timer.is_none());
            assert!(
                view.player_ctl.sleep_timer_task.is_none(),
                "direct expiry cancels the sleeping task immediately"
            );
            assert!(
                view.tick_sleep_timer(direct_expiry_generation, cx)
                    .is_none(),
                "stale timer wakes after direct expiry do nothing"
            );
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(!view.player_ctl.ui.playing);

            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::EndOfVideo),
                window,
                cx,
            );
            view.player_ctl.ui.playing = false;
            view.expire_sleep_timer(cx);
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(
                view.player_ctl.sleep_timer_task.is_none(),
                "event timer expiry leaves no task handle"
            );
            assert!(
                !view.player_ctl.ui.playing,
                "pause while already paused must not toggle playback"
            );
            assert!(
                view.player_ctl
                    .ui
                    .feedback
                    .as_ref()
                    .is_some_and(|feedback| feedback.text.contains("already paused"))
            );

            view.player_ctl.ui.playing = true;
            view.player_ctl.ui.has_next_episode = true;
            view.settings_ctl.settings.autoplay_next_episode = true;
            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::EndOfVideo),
                window,
                cx,
            );
            assert!(view.trigger_sleep_timer_boundary(cx));
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(!view.player_ctl.ui.playing);

            view.player_ctl.ui.playing = true;
            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::EndOfEpisodeSequence),
                window,
                cx,
            );
            assert!(
                !view.trigger_sleep_timer_boundary(cx),
                "timer stays armed while the next episode will play"
            );
            assert!(view.player_ctl.sleep_timer_active.is_some());
            assert!(view.player_ctl.ui.playing);
            view.settings_ctl.settings.autoplay_next_episode = false;
            assert!(view.trigger_sleep_timer_boundary(cx));
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(!view.player_ctl.ui.playing);

            view.handle_player_command(PlayerCommand::CycleSleepTimerAction, window, cx);
            assert_eq!(
                view.settings_ctl.settings.sleep_timer_action.label(),
                "Quit"
            );
            assert_eq!(view.player_ctl.ui.sleep_timer_action.label(), "Quit");

            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::Minutes(30)),
                window,
                cx,
            );
            assert!(view.player_ctl.sleep_timer_task.is_some());
            view.teardown_player_session(cx);
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(view.player_ctl.sleep_timer_task.is_none());
            assert!(view.player_ctl.ui.sleep_timer.is_none());
        });
    })
    .expect("sleep timer command flow");
}

#[gpui_kit::test]
fn webview_capabilities_keep_sleep_timer_and_bookmarks_inactive(cx: &mut TestAppContext) {
    let target = "/library/Web.Film.mkv";
    let harness = open_shell(cx);
    seed_bookmark_player(&harness, cx, target);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            let capabilities = BackendCapabilities::webview();
            view.player_ctl.backend.test_set_capabilities(capabilities);
            view.player_ctl.ui.sleep_timer_available = false;
            view.player_ctl.ui.bookmarks_available = false;
            view.player_ctl.ui.bookmark_source_available = false;
            view.player_ctl.ui.bookmarks.clear();
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            view.handle_player_command(PlayerCommand::ToggleBookmarks, window, cx);
            view.handle_player_command(PlayerCommand::AddBookmark, window, cx);
            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::Minutes(15)),
                window,
                cx,
            );
            view.handle_player_command(PlayerCommand::CycleSleepTimerAction, window, cx);
            assert_eq!(
                view.player_ctl.ui.active_menu, None,
                "WebView fallback cannot open the GPUI bookmarks panel"
            );
            assert!(
                view.player_ctl.sleep_timer_active.is_none(),
                "WebView fallback keeps timer state untouched"
            );
            assert!(view.player_ctl.sleep_timer_task.is_none());
            assert_eq!(
                view.player_ctl.ui.bookmarks,
                Vec::new(),
                "WebView fallback ignores bookmark commands"
            );
            assert!(
                view.settings_ctl
                    .settings
                    .bookmarks
                    .for_source(&bookmark_source_key(Some(target)).expect("canonical key"))
                    .is_empty(),
                "WebView fallback does not persist bookmarks"
            );
        });
    })
    .expect("webview capability inertness test");
}

#[gpui_kit::test]
fn source_change_cancels_sleep_timer_unless_autoplay_continues(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_bookmark_player(&harness, cx, "/library/First.Film.mkv");
    let other_path = harness.state_root().join("second.mp4");
    std::fs::write(&other_path, b"fixture").expect("write local fixture");
    let other_target = other_path.display().to_string();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            view.player_ctl.ui.sleep_timer_available = true;

            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::Minutes(15)),
                window,
                cx,
            );
            assert!(view.player_ctl.sleep_timer_active.is_some());
            let other = MediaRef {
                id: "second-film".to_string(),
                title: "Second Film".to_string(),
                play_target: Some(other_target.clone()),
                ..MediaRef::default()
            };
            view.play_media(&other, window, cx);
            assert!(
                view.player_ctl.sleep_timer_active.is_none(),
                "a user-started source change cancels the pending sleep timer"
            );
            assert!(view.player_ctl.sleep_timer_task.is_none());

            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::EndOfEpisodeSequence),
                window,
                cx,
            );
            view.player_ctl.sleep_timer_continue_for_autoplay = true;
            view.play_media(&other, window, cx);
            assert!(
                view.player_ctl.sleep_timer_active.is_some(),
                "an automatic next-episode transition keeps an end-of-sequence timer"
            );
        });
    })
    .expect("source change sleep timer flow");
}

fn arm_end_of_sequence_continuation(view: &mut VistoraView, cx: &mut Context<VistoraView>) {
    view.player_ctl.clear_sleep_timer();
    view.player_ctl.ui.sleep_timer_available = true;
    view.player_ctl.ui.playing = true;
    view.player_ctl.ui.has_next_episode = true;
    view.settings_ctl.settings.autoplay_next_episode = true;
    view.player_ctl.up_next_pending = None;
    view.player_ctl.ui.up_next = None;
    let now = Instant::now();
    let active = ActiveSleepTimer::start(
        SleepTimerChoice::EndOfEpisodeSequence,
        SleepTimerAction::Pause,
        now,
    )
    .expect("valid timer");
    view.player_ctl.sleep_timer_active = Some(active.clone());
    view.player_ctl.ui.sleep_timer = Some(SleepTimerUi::from_active(&active, now));
    view.player_ctl.sleep_timer_continue_for_autoplay = true;
    cx.notify();
}

fn assert_early_return_kept_continuation(
    view: &mut VistoraView,
    cx: &mut Context<VistoraView>,
    context: &str,
) {
    assert!(
        view.player_ctl.sleep_timer_continue_for_autoplay,
        "{context}: continuation flag stays set on an early return"
    );
    assert!(
        view.player_ctl.sleep_timer_active.is_some(),
        "{context}: timer stays armed on an early return"
    );
    assert!(
        view.trigger_sleep_timer_at_stop(cx),
        "{context}: end-of-sequence timer fires at the stop boundary"
    );
    assert!(
        view.player_ctl.sleep_timer_active.is_none(),
        "{context}: stop boundary disarms the timer"
    );
    assert!(
        !view.player_ctl.ui.playing,
        "{context}: pause action applies at the stop boundary"
    );
}

#[gpui_kit::test]
fn mini_player_boundary_ignores_autoplay_continuation(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_bookmark_player(&harness, cx, "/library/Mini.Film.mkv");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            view.player_ctl.ui.sleep_timer_available = true;
            view.player_ctl.ui.playing = true;
            view.player_ctl.ui.has_next_episode = true;
            view.settings_ctl.settings.autoplay_next_episode = true;
            view.page = Page::Player;
            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::EndOfEpisodeSequence),
                window,
                cx,
            );
            assert!(
                !view.trigger_sleep_timer_boundary(cx),
                "Player page autoplay keeps the sequence timer armed"
            );
            assert!(view.player_ctl.sleep_timer_active.is_some());
            view.page = Page::Home;
            assert!(
                view.trigger_sleep_timer_boundary(cx),
                "mini-player completion refuses autoplay, so the boundary fires"
            );
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(!view.player_ctl.ui.playing);
        });
    })
    .expect("mini-player sleep timer boundary test");
}

#[gpui_kit::test]
fn sleep_timer_countdown_ticks_only_while_options_panel_is_visible(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_bookmark_player(&harness, cx, "/library/Countdown.Film.mkv");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            view.player_ctl.ui.sleep_timer_available = true;
            view.handle_player_command(PlayerCommand::ToggleOptions, window, cx);
            assert!(view.player_ctl.ui.is_menu_open(PlayerMenu::Options));
            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::Minutes(15)),
                window,
                cx,
            );
            let visible_generation = view.player_ctl.sleep_timer_generation;
            if let Some(active) = view.player_ctl.sleep_timer_active.as_mut() {
                active.deadline = Some(Instant::now() + Duration::from_secs(5));
            }
            let next = view
                .tick_sleep_timer(visible_generation, cx)
                .expect("visible countdown keeps ticking");
            assert!(
                next <= Duration::from_secs(1),
                "visible countdown wakes at 1 Hz, got {next:?}"
            );
            assert_eq!(
                view.player_ctl
                    .ui
                    .sleep_timer
                    .as_ref()
                    .and_then(|timer| timer.remaining_secs),
                Some(5)
            );

            view.handle_player_command(PlayerCommand::CloseMenu, window, cx);
            assert!(!view.player_ctl.ui.is_menu_open(PlayerMenu::Options));
            let hidden_generation = view.player_ctl.sleep_timer_generation;
            assert_ne!(
                hidden_generation, visible_generation,
                "closing Options reschedules the countdown task"
            );
            assert!(view.player_ctl.sleep_timer_task.is_some());
            if let Some(active) = view.player_ctl.sleep_timer_active.as_mut() {
                active.deadline = Some(Instant::now() + Duration::from_secs(7));
            }
            let next = view
                .tick_sleep_timer(hidden_generation, cx)
                .expect("hidden countdown still has a deadline wake");
            assert!(
                next >= Duration::from_secs(6),
                "hidden countdown wakes only at its deadline, got {next:?}"
            );
            assert_eq!(
                view.player_ctl
                    .ui
                    .sleep_timer
                    .as_ref()
                    .and_then(|timer| timer.remaining_secs),
                Some(5),
                "hidden wake does not churn the countdown UI"
            );

            view.handle_player_command(PlayerCommand::ToggleOptions, window, cx);
            let reopened_generation = view.player_ctl.sleep_timer_generation;
            assert_ne!(
                reopened_generation, hidden_generation,
                "reopening Options reschedules the countdown task"
            );
            assert!(
                view.player_ctl
                    .ui
                    .sleep_timer
                    .as_ref()
                    .and_then(|timer| timer.remaining_secs)
                    .is_some_and(|secs| secs >= 6),
                "reopening Options refreshes the visible countdown immediately"
            );
            let next = view
                .tick_sleep_timer(reopened_generation, cx)
                .expect("reopened countdown ticks");
            assert!(
                next <= Duration::from_secs(1),
                "reopened countdown resumes 1 Hz ticks, got {next:?}"
            );

            view.handle_player_command(PlayerCommand::ClearSleepTimer, window, cx);
            assert!(view.player_ctl.sleep_timer_active.is_none());
            assert!(view.player_ctl.sleep_timer_task.is_none());
        });
    })
    .expect("sleep timer countdown visibility test");
}

#[gpui_kit::test]
fn up_next_countdown_autoplay_preserves_end_of_sequence_sleep_timer(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_bookmark_player(&harness, cx, "/library/First.Countdown.Film.mkv");
    let next_path = harness.state_root().join("next-countdown.mp4");
    std::fs::write(&next_path, b"fixture").expect("write local fixture");
    let next_target = next_path.display().to_string();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            view.player_ctl.ui.sleep_timer_available = true;
            view.player_ctl.ui.playing = true;
            view.player_ctl.ui.has_next_episode = true;
            view.settings_ctl.settings.autoplay_next_episode = true;
            view.page = Page::Player;
            view.handle_player_command(
                PlayerCommand::SetSleepTimer(SleepTimerChoice::EndOfEpisodeSequence),
                window,
                cx,
            );
            assert!(view.player_ctl.sleep_timer_active.is_some());
            let next_media = MediaRef {
                id: "next-countdown-film".to_string(),
                title: "Next Countdown Film".to_string(),
                play_target: Some(next_target.clone()),
                ..MediaRef::default()
            };
            let generation = view.player_ctl.serve_generation;
            view.player_ctl.player_completed = true;
            view.player_ctl.up_next_pending = Some(UpNextPending::new(
                next_media,
                generation,
                Instant::now(),
                0,
            ));
            view.tick_up_next(window, cx);
            assert!(
                view.player_ctl.up_next_pending.is_none(),
                "due Up-Next countdown fires"
            );
            assert!(
                view.player_ctl.sleep_timer_active.is_some(),
                "tick_up_next preserves the sleep timer through the automatic source switch"
            );
            assert!(
                !view.player_ctl.sleep_timer_continue_for_autoplay,
                "play_media consumes the continuation flag on the actual source switch"
            );
        });
    })
    .expect("up-next countdown autoplay sleep timer test");
}

#[gpui_kit::test]
fn play_media_early_returns_keep_continuation_until_stop(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let existing_path = harness.state_root().join("existing.mp4");
    std::fs::write(&existing_path, b"fixture").expect("write local fixture");
    let existing_target = existing_path.display().to_string();
    let missing_target = harness
        .state_root()
        .join("missing-pr13.mp4")
        .display()
        .to_string();
    seed_bookmark_player(&harness, cx, &existing_target);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
            view.profiles_ctl.visibility =
                crate::services::visibility_service::VisibilityPolicy::new(
                    crate::services::visibility_service::Visibility::Enforce,
                );

            arm_end_of_sequence_continuation(view, cx);
            let same = view
                .player_ctl
                .player_media
                .clone()
                .expect("seeded current media");
            view.play_media(&same, window, cx);
            assert_early_return_kept_continuation(view, cx, "same request");

            arm_end_of_sequence_continuation(view, cx);
            view.profiles_ctl.pin_gate = Some(PinGateState {
                slug: "bookmark-film".to_string(),
                label: "Bookmark Film".to_string(),
                corrupt: false,
                throttle: PinThrottle::new(),
                message: None,
                verifying: false,
            });
            let other = MediaRef {
                id: "other-film".to_string(),
                title: "Other Film".to_string(),
                play_target: Some(existing_target.clone()),
                ..MediaRef::default()
            };
            view.play_media(&other, window, cx);
            assert_early_return_kept_continuation(view, cx, "pin locked");
            view.profiles_ctl.pin_gate = None;

            arm_end_of_sequence_continuation(view, cx);
            let no_target = MediaRef {
                id: "no-target".to_string(),
                title: "No Target".to_string(),
                kind: MediaKind::LocalVideo,
                play_target: None,
                ..MediaRef::default()
            };
            view.play_media(&no_target, window, cx);
            assert_early_return_kept_continuation(view, cx, "no target/unplayable");

            arm_end_of_sequence_continuation(view, cx);
            let blocked = MediaRef {
                id: "blocked-film".to_string(),
                title: "Blocked Film".to_string(),
                play_target: Some(existing_target.clone()),
                source_label: "pornhub".to_string(),
                ..MediaRef::default()
            };
            view.play_media(&blocked, window, cx);
            assert_early_return_kept_continuation(view, cx, "blocked by filter");

            arm_end_of_sequence_continuation(view, cx);
            let missing = MediaRef {
                id: "missing-film".to_string(),
                title: "Missing Film".to_string(),
                kind: MediaKind::LocalVideo,
                play_target: Some(missing_target.clone()),
                ..MediaRef::default()
            };
            view.play_media(&missing, window, cx);
            assert_early_return_kept_continuation(view, cx, "missing local file");
        });
    })
    .expect("play_media early-return sleep timer test");
}

#[gpui_kit::test]
fn media_remote_commands_drive_player_and_system_snapshot(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_player(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.player_ctl.player_media = Some(MediaRef {
                title: "Remote Film".to_string(),
                episode_label: Some("S01E02".to_string()),
                source_label: "Local Library".to_string(),
                ..MediaRef::default()
            });
            view.sync_system_integration();
            let snapshot = view.system_integration.snapshot().clone();
            assert_eq!(snapshot.status, MediaPlaybackStatus::Playing);
            assert_eq!(
                snapshot.metadata,
                MediaMetadata {
                    title: "Remote Film".to_string(),
                    artist: "S01E02".to_string(),
                    album: "Local Library".to_string(),
                }
            );

            view.handle_media_remote_command(MediaRemoteCommand::Pause, window, cx);
            assert!(!view.player_ctl.ui.playing);
            assert_eq!(
                view.system_integration.snapshot().status,
                MediaPlaybackStatus::Paused
            );

            view.handle_media_remote_command(MediaRemoteCommand::Pause, window, cx);
            assert!(!view.player_ctl.ui.playing);

            view.handle_media_remote_command(MediaRemoteCommand::Play, window, cx);
            assert!(view.player_ctl.ui.playing);
            assert_eq!(
                view.system_integration.snapshot().status,
                MediaPlaybackStatus::Playing
            );

            view.handle_media_remote_command(MediaRemoteCommand::PlayPause, window, cx);
            assert!(!view.player_ctl.ui.playing);
            assert_eq!(
                view.system_integration.snapshot().status,
                MediaPlaybackStatus::Paused
            );

            view.handle_media_remote_command(MediaRemoteCommand::Stop, window, cx);
            assert_eq!(view.player_ctl.ui.position_secs, 0.0);
        });
    })
    .expect("media remote command flow");
}

#[gpui_kit::test]
fn player_shortcuts_work_from_header_control_focus_and_claim_root(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_player(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        harness
            .view
            .update(cx, |view, cx| view.test_focus_avatar_trigger(window, cx));
        window.render_frame(cx);
        window.press("f", cx);
        window.render_frame(cx);
        assert!(
            harness.view.read(cx).player_is_fullscreen(),
            "f toggles fullscreen while a header control owns focus"
        );
        assert!(
            harness.view.read(cx).test_root_focused(window, cx),
            "entering fullscreen claims shell-root focus"
        );
        window.press("m", cx);
        window.render_frame(cx);
        assert!(
            harness.view.read(cx).player_state().muted,
            "transport shortcuts keep working from reclaimed root focus"
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(!harness.view.read(cx).player_is_fullscreen());
    })
    .expect("header-control player shortcut flow");
}

#[gpui_kit::test]
fn tab_wakes_hidden_player_chrome_for_keyboard_navigation(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    seed_player(&harness, cx);
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.player_ctl.ui.chrome_progress = 0.0;
            view.player_ctl.chrome_phase = crate::player_shell::ChromePhase::Hidden;
            view.player_ctl.last_pointer_activity = Instant::now()
                .checked_sub(Duration::from_secs(10))
                .expect("test clock supports ten-second subtraction");
            cx.notify();
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        harness
            .view
            .update(cx, |view, cx| view.focus.focus(window, cx));
        window.render_frame(cx);
        assert_eq!(harness.view.read(cx).player_ctl.ui.chrome_progress, 0.0);
        window.press("tab", cx);
        window.render_frame(cx);
        assert_eq!(
            harness.view.read(cx).player_ctl.ui.chrome_progress,
            1.0,
            "Tab wakes hidden player controls before moving focus"
        );
        assert!(
            window
                .find(ElementId::from("player-toggle-options".to_owned()))
                .visible(),
            "woken player controls render in the same window"
        );
    })
    .expect("tab wake flow");
}

#[gpui_kit::test]
fn header_controls_remain_visible_and_inside_window_at_tablet_width(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    cx.simulate_window_resize(harness.handle.into(), gpui_kit::size(px(820.), px(800.)));
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let mut ids = vec![
            "header-logo",
            "header-nav-home",
            "search-input",
            "header-profile-menu",
        ];
        if !cx.platform_info().is_mac() {
            ids.extend(["window-minimize", "window-zoom", "window-close"]);
        }
        for id in ids {
            let snapshot = window
                .find_all(ElementId::from(id.to_owned()))
                .into_iter()
                .find(ElementSnapshot::visible)
                .unwrap_or_else(|| panic!("{id} must be visible at 820px"));
            let bounds = snapshot.bounds();
            assert!(
                bounds.origin.x >= px(0.0) && bounds.origin.x + bounds.size.width <= px(820.0),
                "{id} must stay inside the 820px header: {bounds:?}"
            );
        }
    })
    .expect("tablet header geometry");
}

#[gpui_kit::test]
fn escaping_episode_sheet_restores_root_focus_and_fullscreen_exit(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt as _;

    let harness = open_shell(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            let capabilities = BackendCapabilities::native();
            view.page = Page::Player;
            view.player_ctl.backend.test_set_capabilities(capabilities);
            view.player_ctl.player_media = Some(MediaRef {
                id: "series".to_string(),
                title: "Loop Trending Show".to_string(),
                kind: MediaKind::Episode,
                episode_label: Some("S01E02".to_string()),
                play_target: Some("Loop Trending Show s01e02".to_string()),
                ..MediaRef::default()
            });
            view.player_ctl.ui = PlayerUiState {
                title: "Loop Trending Show".to_string(),
                can_embed: true,
                playing: true,
                position_secs: 12.0,
                duration_secs: 600.0,
                episode_label: Some("S01E02".to_string()),
                ..PlayerUiState::default()
            };
            cx.notify();
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.focus.focus(window, cx);
        });
        window.render_frame(cx);
        window.press("f", cx);
        window.render_frame(cx);
        assert!(
            harness.view.read(cx).player_is_fullscreen(),
            "f enters fullscreen"
        );
        harness.view.update(cx, |view, cx| {
            view.test_focus_avatar_trigger(window, cx);
            view.open_player_episodes(window, cx);
        });
        window.render_frame(cx);
        assert!(window.has_active_sheet(cx), "episodes sheet opens");
        harness.view.update(cx, |view, _| {
            view.player_ctl.last_back_at = Some(Instant::now());
        });
        window.press("k", cx);
        window.render_frame(cx);
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(!window.has_active_sheet(cx), "first escape closes sheet");
        assert!(
            harness.view.read(cx).test_root_focused(window, cx),
            "sheet close restores player root focus"
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(
            !harness.view.read(cx).player_is_fullscreen(),
            "second escape exits fullscreen"
        );
    })
    .expect("episode sheet escape flow");
}

fn seed_loaded_series_episode(
    view: &mut VistoraView,
    episode_label: &str,
    has_prev: bool,
    has_next: bool,
) -> MediaRef {
    use crate::services::episode_service::{EpisodeView, SeasonEpisodes, SeriesEpisodes};
    use crate::state::details_state::EpisodesState;

    let media = MediaRef {
        id: format!("series-{episode_label}"),
        title: "Policy Show".to_string(),
        kind: MediaKind::Episode,
        episode_label: Some(episode_label.to_string()),
        play_target: Some("Policy Show s01e01".to_string()),
        ..MediaRef::default()
    };
    view.details_ctl.selected = Some(MediaRef {
        id: "policy-show".to_string(),
        title: "Policy Show".to_string(),
        kind: MediaKind::Series,
        ..MediaRef::default()
    });
    view.details_ctl.episodes_state = EpisodesState::Ready(SeriesEpisodes {
        show_name: "Policy Show".to_string(),
        show_id: 1,
        poster_url: None,
        seasons: vec![SeasonEpisodes {
            season: 1,
            episodes: vec![
                EpisodeView {
                    season: 1,
                    episode: 1,
                    title: None,
                    watched: false,
                    image: None,
                    runtime: None,
                },
                EpisodeView {
                    season: 1,
                    episode: 2,
                    title: None,
                    watched: false,
                    image: None,
                    runtime: None,
                },
            ],
        }],
    });
    view.player_ctl.player_media = Some(media.clone());
    view.player_ctl.ui = PlayerUiState {
        title: "Policy Show".to_string(),
        episode_label: Some(episode_label.to_string()),
        can_embed: true,
        has_prev_episode: has_prev,
        has_next_episode: has_next,
        ..PlayerUiState::default()
    };
    view.page = Page::Player;
    media
}

#[gpui_kit::test]
fn manual_playback_uses_profile_no_vpn_opt_in_for_serve_and_external(cx: &mut TestAppContext) {
    use crate::app_playback::test_serve;
    use crate::services::playback_decision::PlaybackMode;
    use crate::services::settings_service::VpnPolicy;

    let harness = open_shell(cx);
    let media = MediaRef {
        id: "manual-policy".to_string(),
        title: "Manual Policy".to_string(),
        kind: MediaKind::Movie,
        play_target: Some(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
        ),
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("failed_no_match", "");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("manual serve play");
    cx.run_until_parked();
    assert_eq!(
        test_serve::serve_policies(),
        vec![VpnPolicy::AllowNoVpn],
        "manual playback passes the opted-in policy to ServeTitleRequest"
    );

    let external_media = MediaRef {
        id: "manual-external".to_string(),
        title: "Manual External".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("https://example.com/manual.mp4".to_string()),
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.playback_mode = PlaybackMode::AlwaysExternal;
            view.test_reset_external_playback_outcomes();
            view.test_queue_external_playback_outcome("pending", "");
            view.test_reset_serve_outcomes();
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&external_media, window, cx));
    })
    .expect("manual external play");
    cx.run_until_parked();
    let requests = test_serve::external_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].vpn_policy, VpnPolicy::AllowNoVpn);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_reset_external_playback_outcomes();
        });
    });
}

#[gpui_kit::test]
fn next_episode_command_requires_vpn_while_previous_stays_manual(cx: &mut TestAppContext) {
    use crate::app_playback::test_serve;
    use crate::services::settings_service::VpnPolicy;

    let harness = open_shell(cx);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            let _ = seed_loaded_series_episode(view, "S01E01", false, true);
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("failed_no_match", "");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::NextEpisode, window, cx);
        });
    })
    .expect("next episode command");
    cx.run_until_parked();
    assert_eq!(
        test_serve::serve_policies(),
        vec![VpnPolicy::Required],
        "next episode stays automatic-required even when clicked"
    );

    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            let _ = seed_loaded_series_episode(view, "S01E02", true, false);
            view.player_ctl.last_episode_nav_at = None;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("failed_no_match", "");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::PrevEpisode, window, cx);
        });
    })
    .expect("previous episode command");
    cx.run_until_parked();
    assert_eq!(
        test_serve::serve_policies(),
        vec![VpnPolicy::AllowNoVpn],
        "previous episode remains a manual start"
    );
}

#[gpui_kit::test]
fn automatic_up_next_external_play_requires_vpn(cx: &mut TestAppContext) {
    use crate::app_playback::test_serve;
    use crate::services::playback_decision::PlaybackMode;
    use crate::services::settings_service::VpnPolicy;

    let harness = open_shell(cx);
    let current = MediaRef {
        id: "external-current".to_string(),
        title: "External Current".to_string(),
        kind: MediaKind::Episode,
        episode_label: Some("S01E01".to_string()),
        play_target: Some("https://example.com/current.mp4".to_string()),
        ..MediaRef::default()
    };
    let next = MediaRef {
        id: "external-next".to_string(),
        title: "External Next".to_string(),
        kind: MediaKind::Episode,
        episode_label: Some("S01E02".to_string()),
        play_target: Some("https://example.com/next.mp4".to_string()),
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.settings_ctl.settings.playback_mode = PlaybackMode::AlwaysExternal;
            view.player_ctl.player_media = Some(current);
            view.player_ctl.player_completed = true;
            view.player_ctl.up_next_pending = Some(UpNextPending::new(
                next,
                view.player_ctl.serve_generation,
                Instant::now(),
                0,
            ));
            view.test_reset_external_playback_outcomes();
            view.test_queue_external_playback_outcome("pending", "");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.tick_up_next(window, cx));
    })
    .expect("tick up next external");
    cx.run_until_parked();
    let requests = test_serve::external_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].vpn_policy,
        VpnPolicy::Required,
        "automatic external playback must require VPN"
    );
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_reset_external_playback_outcomes();
        });
    });
}

#[gpui_kit::test]
fn up_next_fire_and_tick_require_vpn(cx: &mut TestAppContext) {
    use crate::app_playback::test_serve;
    use crate::services::settings_service::VpnPolicy;

    let harness = open_shell(cx);
    let current = MediaRef {
        id: "current-episode".to_string(),
        title: "Policy Show".to_string(),
        kind: MediaKind::Episode,
        episode_label: Some("S01E01".to_string()),
        play_target: Some("Policy Show s01e01".to_string()),
        ..MediaRef::default()
    };
    let next = MediaRef {
        id: "next-episode".to_string(),
        title: "Policy Show".to_string(),
        kind: MediaKind::Episode,
        episode_label: Some("S01E02".to_string()),
        play_target: Some(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
        ),
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.player_ctl.player_media = Some(current.clone());
            view.player_ctl.ui = PlayerUiState {
                title: "Policy Show".to_string(),
                can_embed: true,
                up_next: None,
                ..PlayerUiState::default()
            };
            view.page = Page::Player;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("failed_no_match", "");
            view.player_ctl.player_completed = true;
            view.player_ctl.up_next_pending = Some(UpNextPending::new(
                next.clone(),
                view.player_ctl.serve_generation,
                Instant::now(),
                0,
            ));
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.tick_up_next(window, cx));
    })
    .expect("tick up next");
    cx.run_until_parked();
    assert_eq!(test_serve::serve_policies(), vec![VpnPolicy::Required]);

    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.player_ctl.player_media = Some(current);
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("failed_no_match", "");
            view.player_ctl.up_next_pending = Some(UpNextPending::new(
                next,
                view.player_ctl.serve_generation,
                Instant::now(),
                10,
            ));
            view.player_ctl.ui.up_next = Some(crate::state::player_ui_state::UpNextCard {
                title: "Policy Show".to_string(),
                episode_label: Some("S01E02".to_string()),
                remaining_secs: 10,
            });
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::PlayUpNextNow, window, cx);
        });
    })
    .expect("play up next now");
    cx.run_until_parked();
    assert_eq!(
        test_serve::serve_policies(),
        vec![VpnPolicy::Required],
        "clicking play-up-next-now still uses the automatic-required policy"
    );
}
