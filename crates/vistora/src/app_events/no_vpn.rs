use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{
    AppContext as _, ElementId, Role, ScrollDelta, TestAppContext, Window, point, px, size,
};

use crate::app::VistoraView;
use crate::app_profiles::test_support::{ShellHarness, open_shell, profile_ctx};
use crate::components::no_vpn::NO_VPN_ACCESSIBLE_LABEL;
use crate::navigation::Page;
use crate::pages::settings::{
    ALLOW_WITHOUT_VPN_BODY, ALLOW_WITHOUT_VPN_CONFIRM, ALLOW_WITHOUT_VPN_TITLE,
};
use crate::services::downloads_service::test_support::{FakeOp, HandleProbe};
use crate::services::downloads_service::{
    DownloadEntry, DownloadKind, DownloadOrigin, DownloadStatus, ShareProgress, ShareState,
};
use crate::services::playback_service::ServeCloseHandle;
use crate::services::profile_service::PinThrottle;
use crate::services::settings_service::{self, TorrentStartIntent, VpnPolicy, VpnProtection};
use crate::services::{MediaKind, MediaRef};
use crate::state::downloads_state::ShareEntry;
use crate::state::profiles_state::PinGateState;
use crate::state::ui_copy::STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN;

const ROW_ID: &str = "settings-allow-torrents-without-vpn";
const ROW_LABEL_ID: &str = "settings-allow-torrents-without-vpn-label";
const ROW_DETAIL_ID: &str = "settings-allow-torrents-without-vpn-detail";
const ROW_BADGE_ID: &str = "settings-allow-torrents-without-vpn-badge";
const HEADER_BADGE_ID: &str = "header-no-vpn";

fn diagnostics(vpn_connected: bool) -> crate::services::diagnostics_service::Diagnostics {
    crate::services::diagnostics_service::Diagnostics {
        player_bin: "vlc".to_string(),
        player_present: true,
        mpv_present: false,
        ytdlp_bin: "yt-dlp".to_string(),
        ytdlp_version: Some("2026.12.06".to_string()),
        ffmpeg_version: Some("7.1".to_string()),
        vpn_interfaces: vec!["eth0".to_string()],
        vpn_connected,
        vpn_interface: None,
        vpn_interface_up: false,
        vpn_route_interface: None,
        vpn_egress_interfaces: Vec::new(),
        vpn_failure: (!vpn_connected)
            .then(|| "active route is not verified through a VPN interface".to_string()),
        vpn_probe_failed: false,
        history_file: "history.json".to_string(),
        library_dirs: Vec::new(),
        moderation_status: "status".to_string(),
        artwork_cache_bytes: None,
        webview_status: "Built OK".to_string(),
        torrent_compiled_in: false,
        torrent_status: "Engine not compiled in".to_string(),
        tvmaze_cache_bytes: None,
        tvmaze_cache_files: None,
        tools_cache_bytes: None,
        verdict_cache_entries: 0,
        watchlist_file: "watchlist.json".to_string(),
    }
}

fn entry(id: &str, status: DownloadStatus, folder: PathBuf) -> DownloadEntry {
    DownloadEntry {
        id: id.to_string(),
        title: format!("Title {id}"),
        origin: DownloadOrigin::Magnet {
            magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
        },
        kind: DownloadKind::Torrent,
        season: None,
        episode: None,
        episode_label: None,
        poster_path: None,
        folder,
        status,
        session: crate::services::downloads_service::TorrentSessionMeta::default(),
        seeding_prompt: false,
    }
}

fn share_entry(id: &str, name: &str) -> ShareEntry {
    ShareEntry {
        id: id.to_string(),
        name: name.to_string(),
        source: PathBuf::from(format!("/tmp/test-share-{id}")),
        infohash: "a".repeat(40),
        magnet: format!("magnet:?xt=urn:btih:{}", "a".repeat(40)),
        progress: ShareProgress {
            state: ShareState::Seeding,
            total_bytes: 100,
            verified_bytes: 100,
            uploaded_bytes: 0,
            upload_bps: 0,
            peers: Some(1),
            error: None,
        },
    }
}

fn render_frames(harness: &ShellHarness, cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
    })
    .expect("render frames");
}

fn assert_fullscreen_no_vpn_overlay(harness: &ShellHarness, cx: &mut TestAppContext) {
    let previous_capabilities =
        cx.update(|cx| harness.view.read(cx).player_ctl.backend.capabilities());
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.player_ctl
                .backend
                .test_set_capabilities(crate::player_backend::BackendCapabilities::native());
            view.player_ctl.player_fullscreen = true;
            view.player_ctl.fullscreen_set_at = None;
            cx.notify();
        });
    });
    render_frames(harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            !badge_visible(window, HEADER_BADGE_ID),
            "fullscreen hides the shell header indicator"
        );
        let visible_player_badges = window
            .find_all("player-no-vpn")
            .into_iter()
            .filter(ElementSnapshot::visible)
            .count();
        assert_eq!(
            visible_player_badges, 1,
            "fullscreen shows one player No VPN overlay indicator"
        );
        let badge = window.find("player-no-vpn");
        assert_eq!(badge.role(), Some(Role::Status));
        assert_eq!(badge.label(), Some(NO_VPN_ACCESSIBLE_LABEL));
    })
    .expect("assert fullscreen player badge");
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.player_ctl
                .backend
                .test_set_capabilities(previous_capabilities);
            view.player_ctl.player_fullscreen = false;
            cx.notify();
        });
    });
    render_frames(harness, cx);
}

fn settle_dialog_close(harness: &ShellHarness, cx: &mut TestAppContext) {
    cx.run_until_parked();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .expect("render closing dialog");
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    render_frames(harness, cx);
}

fn open_settings(harness: &ShellHarness, cx: &mut TestAppContext) {
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.navigate_to_page(Page::Settings, window, cx);
        });
        window.render_frame(cx);
    })
    .expect("open settings");
    cx.run_until_parked();
}

fn reveal_element(window: &mut Window, cx: &mut gpui_kit::App, id: &ElementId) {
    for _ in 0..16 {
        window.render_frame(cx);
        let snapshots = window.find_all(id.clone());
        if snapshots.iter().any(ElementSnapshot::visible) {
            return;
        }
        let target_y = snapshots
            .first()
            .map_or(px(0.), |snapshot| snapshot.bounds().origin.y);
        window.scroll(
            ElementId::from("page-scroll"),
            ScrollDelta::Pixels(point(px(0.), px(200.) - target_y)),
            cx,
        );
    }
    window.render_frame(cx);
    assert!(
        window
            .find_all(id.clone())
            .iter()
            .any(ElementSnapshot::visible),
        "element {id:?} never became visible after scrolling"
    );
}

fn reveal_and_click(window: &mut Window, cx: &mut gpui_kit::App, id: &ElementId) {
    reveal_element(window, cx, id);
    window.click(id.clone(), cx);
}

fn badge_visible(window: &Window, id: &str) -> bool {
    window
        .find_all(ElementId::from(id.to_owned()))
        .iter()
        .any(ElementSnapshot::visible)
}

fn visible_bounds(window: &Window, id: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    window
        .find_all(ElementId::from(id.to_owned()))
        .into_iter()
        .find(ElementSnapshot::visible)
        .unwrap_or_else(|| panic!("{id} visible"))
        .bounds()
}

fn finish_download_jobs(harness: &ShellHarness, cx: &mut TestAppContext) {
    for _ in 0..3 {
        cx.update(|cx| {
            let view = harness.view.read(cx);
            view.test_wait_for_download_jobs();
            view.test_wake_download_waiters();
        });
        cx.run_until_parked();
    }
}

fn set_diagnostics(harness: &ShellHarness, cx: &mut TestAppContext, vpn_connected: bool) {
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.details_ctl.diagnostics = Some(diagnostics(vpn_connected));
        });
    });
}

fn bounds_overlap(
    a: gpui_kit::Bounds<gpui_kit::Pixels>,
    b: gpui_kit::Bounds<gpui_kit::Pixels>,
) -> bool {
    a.left() < b.right() && b.left() < a.right() && a.top() < b.bottom() && b.top() < a.bottom()
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end dialog test covers blocked writes, copy, keyboard traversal, Cancel, Escape, and focus restore"
)]
fn settings_row_off_alert_dialog_copy_cancel_and_escape_keep_off(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    set_diagnostics(&harness, cx, true);
    open_settings(&harness, cx);

    let row = ElementId::from(ROW_ID);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        reveal_element(window, cx, &row);
        assert_eq!(window.find(ROW_ID).label(), Some("Off"));
        assert_eq!(
            window.find(ROW_LABEL_ID).label(),
            Some("Allow torrents without VPN")
        );

        harness.view.update(cx, |view, _| {
            view.profiles_ctl.storage_operation_in_progress = true;
        });
        window.click(ROW_ID, cx);
        window.render_frame(cx);
        assert!(
            !window.has_active_dialog(cx),
            "blocked writes must not open the confirmation"
        );
        harness.view.update(cx, |view, _| {
            view.profiles_ctl.storage_operation_in_progress = false;
        });
        window.click(ROW_ID, cx);
    })
    .expect("open dialog");

    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.profiles_ctl.pin_gate = Some(PinGateState {
                slug: "locked".to_string(),
                label: "Locked".to_string(),
                corrupt: false,
                throttle: PinThrottle::new(),
                message: None,
                verifying: false,
            });
            view.set_allow_torrents_without_vpn(true, cx);
            assert!(
                !view.settings_ctl.settings.allow_torrents_without_vpn,
                "locked profile must not change the no-VPN setting"
            );
            view.profiles_ctl.pin_gate = None;
        });
    });

    render_frames(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        let dialogs = window.find_all_by_role(Role::AlertDialog);
        assert_eq!(dialogs.len(), 1, "alert dialogs: {dialogs:?}");
        let dialog = &dialogs[0];
        assert!(dialog.visible());
        assert_eq!(dialog.label(), Some(ALLOW_WITHOUT_VPN_TITLE));
        assert_eq!(dialog.description(), Some(ALLOW_WITHOUT_VPN_BODY));

        let cancel = window.find_by_label("Cancel");
        assert!(cancel.visible(), "Cancel action visible");
        assert_eq!(cancel.role(), Some(Role::Button));
        assert_eq!(cancel.focused(), Some(true), "Cancel is the default focus");

        let confirm = window.find_by_label(ALLOW_WITHOUT_VPN_CONFIRM);
        assert!(confirm.visible(), "confirm action visible");
        assert_eq!(confirm.role(), Some(Role::Button));
        assert!(!ALLOW_WITHOUT_VPN_TITLE.contains("protected"));
        assert!(!ALLOW_WITHOUT_VPN_BODY.contains("protected"));

        window.press("tab", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find_by_label(ALLOW_WITHOUT_VPN_CONFIRM).focused(),
            Some(true),
            "Tab reaches the confirm action"
        );
        window.press("shift-tab", cx);
        window.render_frame(cx);
        assert_eq!(
            window.find_by_label("Cancel").focused(),
            Some(true),
            "Shift-Tab returns to Cancel"
        );

        window.click("cancel", cx);
    })
    .expect("cancel dialog");
    settle_dialog_close(&harness, cx);

    cx.update_window(harness.handle.into(), |_, window, cx| {
        assert!(window.find_all_by_role(Role::AlertDialog).is_empty());
        assert!(!window.has_active_dialog(cx));
        assert_eq!(window.find(ROW_ID).label(), Some("Off"));
        assert_eq!(
            window.find(ROW_ID).focused(),
            Some(true),
            "focus returns to the row trigger after Cancel"
        );
    })
    .expect("assert cancel");

    let persisted = settings_service::load(&profile_ctx(harness.state_root()));
    assert!(!persisted.allow_torrents_without_vpn);
    let raw = std::fs::read_to_string(
        harness
            .state_root()
            .join("playr")
            .join("vistora-settings.json"),
    )
    .expect("read settings json");
    let json: serde_json::Value = serde_json::from_str(&raw).expect("parse settings json");
    assert_eq!(
        json["allow_torrents_without_vpn"].as_bool(),
        None,
        "Cancel must not persist an opt-in"
    );

    cx.update_window(harness.handle.into(), |_, window, cx| {
        reveal_element(window, cx, &row);
        window.click(ROW_ID, cx);
    })
    .expect("open dialog for escape");
    render_frames(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        assert_eq!(window.find_all_by_role(Role::AlertDialog).len(), 1);
        window.press("escape", cx);
    })
    .expect("escape dialog");
    settle_dialog_close(&harness, cx);

    cx.update_window(harness.handle.into(), |_, window, _| {
        assert!(window.find_all_by_role(Role::AlertDialog).is_empty());
        assert_eq!(window.find(ROW_ID).label(), Some("Off"));
        assert_eq!(
            window.find(ROW_ID).focused(),
            Some(true),
            "focus returns to the row trigger after Escape"
        );
    })
    .expect("assert escape");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.settings_ctl.settings.allow_torrents_without_vpn);
    });
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end test covers confirmation persistence, Save Settings, immediate Off, and clearing the warning"
)]
fn settings_row_confirm_sets_on_persists_and_on_click_turns_off_immediately(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    set_diagnostics(&harness, cx, true);
    open_settings(&harness, cx);

    let row = ElementId::from(ROW_ID);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        reveal_and_click(window, cx, &row);
    })
    .expect("open dialog");
    render_frames(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        assert_eq!(window.find_all_by_role(Role::AlertDialog).len(), 1);
        assert_eq!(
            window.find_by_label("Cancel").focused(),
            Some(true),
            "dialog opens with Cancel focused"
        );
        window.click("ok", cx);
    })
    .expect("confirm dialog");
    settle_dialog_close(&harness, cx);
    cx.run_until_parked();
    cx.run_until_parked();

    cx.update_window(harness.handle.into(), |_, window, cx| {
        assert_eq!(
            window.find(ROW_ID).focused(),
            Some(true),
            "focus returns to the row trigger after confirming"
        );
        reveal_element(window, cx, &row);
        assert_eq!(window.find(ROW_ID).label(), Some("On"));
        let detail = window.find(ROW_DETAIL_ID);
        let detail_text = detail.label().unwrap_or_default();
        assert!(
            detail_text.contains("Torrents may run without a VPN"),
            "{detail_text}"
        );
        assert!(detail_text.contains("see your IP address"), "{detail_text}");
        assert!(!detail_text.contains("protected"), "{detail_text}");
        let badge = window.find(ROW_BADGE_ID);
        assert!(badge.visible());
        assert_eq!(badge.label(), Some(NO_VPN_ACCESSIBLE_LABEL));
        assert!(!badge_visible(window, HEADER_BADGE_ID));
    })
    .expect("assert on state");

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.settings_ctl.settings.allow_torrents_without_vpn);
        assert!(
            !view.no_vpn_indicator_visible(),
            "connected diagnostics keep the header indicator hidden"
        );
        let persisted = settings_service::load(&profile_ctx(harness.state_root()));
        assert!(persisted.allow_torrents_without_vpn);
    });
    let raw = std::fs::read_to_string(
        harness
            .state_root()
            .join("playr")
            .join("vistora-settings.json"),
    )
    .expect("read settings json");
    let json: serde_json::Value = serde_json::from_str(&raw).expect("parse settings json");
    assert_eq!(json["allow_torrents_without_vpn"].as_bool(), Some(true));

    cx.update_window(harness.handle.into(), |_, window, cx| {
        reveal_and_click(window, cx, &ElementId::from("settings-save"));
    })
    .expect("save settings");
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.settings_ctl.settings.allow_torrents_without_vpn,
            "Save Settings preserves the immediate-save opt-in"
        );
        assert!(
            settings_service::load(&profile_ctx(harness.state_root())).allow_torrents_without_vpn
        );
    });

    cx.update_window(harness.handle.into(), |_, window, cx| {
        reveal_element(window, cx, &row);
        window.click(ROW_ID, cx);
        window.render_frame(cx);
        assert!(
            !window.has_active_dialog(cx),
            "turning the setting Off needs no confirmation"
        );
        assert!(window.find_all_by_role(Role::AlertDialog).is_empty());
        assert_eq!(window.find(ROW_ID).label(), Some("Off"));
        assert!(!badge_visible(window, ROW_BADGE_ID));
    })
    .expect("turn off from row");
    cx.run_until_parked();
    cx.run_until_parked();

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.settings_ctl.settings.allow_torrents_without_vpn);
        let persisted = settings_service::load(&profile_ctx(harness.state_root()));
        assert!(!persisted.allow_torrents_without_vpn);
    });
    let raw = std::fs::read_to_string(
        harness
            .state_root()
            .join("playr")
            .join("vistora-settings.json"),
    )
    .expect("read settings json");
    let json: serde_json::Value = serde_json::from_str(&raw).expect("parse settings json");
    assert_eq!(json["allow_torrents_without_vpn"].as_bool(), Some(false));
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end UI opt-out test covers download, seed, share, playback, and indicator cleanup"
)]
fn turning_off_from_settings_row_stops_unprotected_work_and_clears_indicators(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    let folder = root.path().join("work");
    std::fs::create_dir_all(&folder).expect("create folder");
    let active_u = HandleProbe::new("ui-off-active-u");
    let active_p = HandleProbe::new("ui-off-active-p");
    let seed_u = HandleProbe::new("ui-off-seed-u");
    let seed_p = HandleProbe::new("ui-off-seed-p");
    let share_u = HandleProbe::new("ui-off-share-u");
    let share_p = HandleProbe::new("ui-off-share-p");
    let protected = VpnProtection::Protected {
        interface: "tun0".to_string(),
    };
    let media = MediaRef {
        id: "ui-off-media".to_string(),
        title: "UI Offer Media".to_string(),
        kind: MediaKind::Movie,
        play_target: Some(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
        ),
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.details_ctl.diagnostics = Some(diagnostics(false));
            view.downloads_ctl.download_root = root.path().to_path_buf();
            for id in ["ui-off-act-u", "ui-off-act-p"] {
                view.downloads_ctl.insert_entry(entry(
                    id,
                    DownloadStatus::Downloading {
                        progress_bytes: 1,
                        total_bytes: 2,
                        download_bps: 0,
                        upload_bps: 0,
                        uploaded_bytes: 0,
                        peers: None,
                    },
                    folder.clone(),
                ));
            }
            for id in ["ui-off-seed-u", "ui-off-seed-p"] {
                view.downloads_ctl.insert_entry(entry(
                    id,
                    DownloadStatus::Seeding {
                        path: folder.join("Movie.mkv"),
                        total_bytes: 8,
                        uploaded_bytes: 0,
                        upload_bps: 0,
                        peers: None,
                    },
                    folder.clone(),
                ));
            }
            view.test_attach_active_download_with_protection(
                "ui-off-act-u",
                active_u.clone(),
                Some(VpnProtection::Unprotected),
            );
            view.test_attach_active_download_with_protection(
                "ui-off-act-p",
                active_p.clone(),
                Some(protected.clone()),
            );
            view.test_attach_active_seed_with_protection(
                "ui-off-seed-u",
                seed_u.clone(),
                VpnProtection::Unprotected,
            );
            view.test_attach_active_seed_with_protection(
                "ui-off-seed-p",
                seed_p.clone(),
                protected.clone(),
            );
            view.test_attach_share_with_protection(
                "ui-off-share-u",
                share_u.clone(),
                "UI Share Unprotected",
                VpnProtection::Unprotected,
            );
            view.test_attach_share_with_protection(
                "ui-off-share-p",
                share_p.clone(),
                "UI Share Protected",
                protected.clone(),
            );
            view.set_allow_torrents_without_vpn(true, cx);
        });
    });
    open_settings(&harness, cx);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.player_ctl.player_media = Some(media.clone());
            view.player_ctl.served_player = Some(ServeCloseHandle::none());
            view.player_ctl.served_vpn_protection = Some(VpnProtection::Unprotected);
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            badge_visible(window, HEADER_BADGE_ID),
            "active unprotected work shows the header indicator"
        );
        reveal_and_click(window, cx, &ElementId::from(ROW_ID));
    })
    .expect("click on row to turn off");
    cx.run_until_parked();
    finish_download_jobs(&harness, cx);
    render_frames(&harness, cx);

    assert_eq!(active_u.events().len(), 1);
    assert_eq!(active_u.events()[0].op, FakeOp::StopPreservingFiles);
    assert_eq!(seed_u.events().len(), 1);
    assert_eq!(seed_u.events()[0].op, FakeOp::Stop);
    assert_eq!(share_u.events().len(), 1);
    assert_eq!(share_u.events()[0].op, FakeOp::Stop);
    for probe in [&active_p, &seed_p, &share_p] {
        assert!(
            probe.events().is_empty(),
            "protected handle must keep running: {:?}",
            probe.events()
        );
    }

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.settings_ctl.settings.allow_torrents_without_vpn);
        assert!(view.downloads_ctl.unprotected_entries.is_empty());
        assert!(view.downloads_ctl.unprotected_shares.is_empty());
        assert!(view.downloads_runtime.has_active("ui-off-act-p"));
        assert!(!view.downloads_runtime.has_active("ui-off-act-u"));
        assert!(view.downloads_runtime.has_seed("ui-off-seed-p"));
        assert!(!view.downloads_runtime.has_seed("ui-off-seed-u"));
        assert!(view.downloads_ctl.share("ui-off-share-p").is_some());
        assert!(view.downloads_ctl.share("ui-off-share-u").is_none());
        assert!(
            !view.test_served_session_live(),
            "unprotected playback stops on opt-out"
        );
        assert_eq!(view.player_ctl.served_vpn_protection, None);
        assert_eq!(
            view.player_ctl.ui.error_note.as_deref(),
            Some(STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN)
        );
        assert_eq!(
            view.status_text(),
            Some(STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN)
        );
        assert_eq!(view.page, Page::Player);
        assert!(!view.no_vpn_indicator_visible());
        assert!(
            !settings_service::load(&profile_ctx(harness.state_root())).allow_torrents_without_vpn
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(!badge_visible(window, HEADER_BADGE_ID));
        assert!(!badge_visible(window, "player-no-vpn"));
    })
    .expect("render cleared indicators");
}

#[gpui_kit::test]
fn header_no_vpn_indicator_follows_active_risks_and_opt_in(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, _| {
            view.details_ctl.diagnostics = Some(diagnostics(false));
        });
        window.render_frame(cx);
        assert!(!badge_visible(window, HEADER_BADGE_ID));

        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.details_ctl.diagnostics = Some(diagnostics(true));
        });
        window.render_frame(cx);
        assert!(!badge_visible(window, HEADER_BADGE_ID));

        harness.view.update(cx, |view, _| {
            view.details_ctl.diagnostics = Some(diagnostics(false));
        });
        window.render_frame(cx);
        let badge = window.find(HEADER_BADGE_ID);
        assert!(badge.visible());
        assert_eq!(badge.role(), Some(Role::Status));
        assert_eq!(badge.label(), Some(NO_VPN_ACCESSIBLE_LABEL));
        assert!(!NO_VPN_ACCESSIBLE_LABEL.contains("protected"));
        assert!(!NO_VPN_ACCESSIBLE_LABEL.contains("protecting"));

        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = false;
        });
        window.render_frame(cx);
        assert!(!badge_visible(window, HEADER_BADGE_ID));

        harness.view.update(cx, |view, _| {
            view.downloads_ctl
                .unprotected_entries
                .insert("active".to_string());
        });
        window.render_frame(cx);
        assert!(badge_visible(window, HEADER_BADGE_ID));
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.unprotected_entries.clear();
            view.downloads_ctl
                .unprotected_shares
                .insert("share".to_string());
        });
        window.render_frame(cx);
        assert!(badge_visible(window, HEADER_BADGE_ID));
        harness.view.update(cx, |view, _| {
            view.downloads_ctl.unprotected_shares.clear();
            view.player_ctl.served_vpn_protection = Some(VpnProtection::Unprotected);
        });
        window.render_frame(cx);
        assert!(badge_visible(window, HEADER_BADGE_ID));
        harness.view.update(cx, |view, _| {
            view.player_ctl.served_vpn_protection = Some(VpnProtection::Protected {
                interface: "tun0".to_string(),
            });
        });
        window.render_frame(cx);
        assert!(!badge_visible(window, HEADER_BADGE_ID));
        harness.view.update(cx, |view, _| {
            view.player_ctl.served_vpn_protection = None;
        });
        window.render_frame(cx);
        assert!(!badge_visible(window, HEADER_BADGE_ID));
    })
    .expect("header indicator rules");
}

#[gpui_kit::test]
fn header_no_vpn_badge_keeps_nav_links_visible_and_clickable_at_desktop_width(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    set_diagnostics(&harness, cx, false);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(badge_visible(window, HEADER_BADGE_ID));
        let nav = visible_bounds(window, "header-nav");
        for id in [
            "header-nav-home",
            "header-nav-movies",
            "header-nav-tv-shows",
            "header-nav-my-list",
            "header-nav-downloads",
        ] {
            let bounds = visible_bounds(window, id);
            assert!(
                bounds.left() >= nav.left() - px(0.5)
                    && bounds.right() <= nav.right() + px(0.5)
                    && bounds.top() >= nav.top() - px(0.5)
                    && bounds.bottom() <= nav.bottom() + px(0.5),
                "{id} stays inside header nav bounds: nav={nav:?}, item={bounds:?}"
            );
        }
        window.click(ElementId::from("header-nav-downloads"), cx);
        assert_eq!(
            harness.view.read(cx).page(),
            Page::Downloads,
            "downloads nav link is clickable at 1280 with no-VPN badge"
        );
        window.render_frame(cx);
        window.click(ElementId::from("search-input"), cx);
        window.render_frame(cx);
        let panel = visible_bounds(window, "search-panel");
        let field = visible_bounds(window, "header-search-field");
        assert!(
            (panel.left() - field.left()).abs() <= px(1.0)
                && (panel.right() - field.right()).abs() <= px(1.0),
            "search panel aligns with header search field: panel={panel:?}, field={field:?}"
        );
        assert!(
            panel.top() >= field.bottom() && panel.top() - field.bottom() <= px(24.0),
            "search panel sits under header search field: panel={panel:?}, field={field:?}"
        );
    })
    .expect("render header at 1280");
}

#[gpui_kit::test]
fn header_no_vpn_badge_fits_wide_tablet_and_phone_widths(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    set_diagnostics(&harness, cx, false);
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
        });
    });
    for width in [1280.0_f32, 820.0, 390.0] {
        cx.simulate_window_resize(harness.handle.into(), size(px(width), px(800.)));
        cx.update_window(harness.handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let viewport = window.viewport_size();
            for id in [
                HEADER_BADGE_ID,
                "header-logo",
                "search-input",
                "header-profile-menu",
            ] {
                let snapshot = window
                    .find_all(ElementId::from(id.to_owned()))
                    .into_iter()
                    .find(ElementSnapshot::visible)
                    .unwrap_or_else(|| panic!("{id} visible at width {width}"));
                let bounds = snapshot.bounds();
                assert!(
                    bounds.left() >= px(-0.5) && bounds.right() <= viewport.width + px(0.5),
                    "{id} stays inside {width}px header: {bounds:?}"
                );
            }
            let badge = window.find(HEADER_BADGE_ID).bounds();
            for other in ["header-logo", "search-input", "header-profile-menu"] {
                let bounds = window.find(other).bounds();
                assert!(
                    !bounds_overlap(badge, bounds),
                    "badge overlaps {other} at width {width}: badge={badge:?} other={bounds:?}"
                );
            }
        })
        .expect("render header width");
    }
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "renders both download and share badges at phone width to prove status controls stay uncovered"
)]
fn downloads_and_shares_show_no_vpn_badges_without_covering_status(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = tempfile::tempdir().expect("download root");
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.details_ctl.diagnostics = Some(diagnostics(true));
            view.downloads_ctl.download_root = root.path().to_path_buf();
            view.downloads_ctl.insert_entry(entry(
                "unprot",
                DownloadStatus::Downloading {
                    progress_bytes: 1,
                    total_bytes: 2,
                    download_bps: 0,
                    upload_bps: 0,
                    uploaded_bytes: 0,
                    peers: Some(1),
                },
                root.path().join("unprot"),
            ));
            view.downloads_ctl.insert_entry(entry(
                "prot",
                DownloadStatus::Downloading {
                    progress_bytes: 1,
                    total_bytes: 2,
                    download_bps: 0,
                    upload_bps: 0,
                    uploaded_bytes: 0,
                    peers: Some(1),
                },
                root.path().join("prot"),
            ));
            view.downloads_ctl
                .unprotected_entries
                .insert("unprot".to_string());
            view.downloads_ctl
                .shares
                .push(share_entry("share-u", "Shared Unprotected"));
            view.downloads_ctl
                .shares
                .push(share_entry("share-p", "Shared Protected"));
            view.downloads_ctl
                .unprotected_shares
                .insert("share-u".to_string());
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.navigate_to_page(Page::Downloads, window, cx);
        });
        window.render_frame(cx);
    })
    .expect("open downloads");
    cx.simulate_window_resize(harness.handle.into(), size(px(390.), px(800.)));
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let download_badge = ElementId::from("download-no-vpn-unprot");
        reveal_element(window, cx, &download_badge);
        let badge = window.find(download_badge);
        assert!(badge.visible());
        assert_eq!(badge.label(), Some(NO_VPN_ACCESSIBLE_LABEL));
        assert!(
            !badge_visible(window, "download-no-vpn-prot"),
            "protected download has no No VPN badge"
        );
        let status = window.find("download-status-unprot").bounds();
        let progress = window.find("download-progress-unprot").bounds();
        assert!(
            !bounds_overlap(badge.bounds(), status),
            "badge must not cover status: badge={:?} status={status:?}",
            badge.bounds()
        );
        assert!(
            !bounds_overlap(badge.bounds(), progress),
            "badge must not cover progress: badge={:?} progress={progress:?}",
            badge.bounds()
        );

        let share_badge = ElementId::from("share-no-vpn-share-u");
        reveal_element(window, cx, &share_badge);
        let badge = window.find(share_badge);
        assert!(badge.visible());
        assert_eq!(badge.label(), Some(NO_VPN_ACCESSIBLE_LABEL));
        assert!(
            !badge_visible(window, "share-no-vpn-share-p"),
            "protected share has no No VPN badge"
        );
        let share_status = window.find("share-status-share-u").bounds();
        assert!(
            !bounds_overlap(badge.bounds(), share_status),
            "share badge must not cover status: badge={:?} status={share_status:?}",
            badge.bounds()
        );
    })
    .expect("assert download badges");

    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.set_allow_torrents_without_vpn(false, cx);
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(!badge_visible(window, "download-no-vpn-unprot"));
        assert!(!badge_visible(window, "share-no-vpn-share-u"));
    })
    .expect("assert badges cleared");
}

#[gpui_kit::test]
fn player_chrome_shows_no_vpn_badge_for_unprotected_served_playback_and_clears(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    let media = MediaRef {
        id: "no-vpn-player".to_string(),
        title: "No VPN Player".to_string(),
        kind: MediaKind::ExternalRef,
        play_target: Some(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
        ),
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.details_ctl.diagnostics = Some(diagnostics(true));
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome(
                "serving_unprotected_remux",
                "http://127.0.0.1:3347/served.mp4",
            );
            view.test_queue_stream_remux_result("pending", "");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("play unprotected serve");
    cx.run_until_parked();
    render_frames(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(badge_visible(window, HEADER_BADGE_ID));
        let header_badge = window.find(HEADER_BADGE_ID);
        assert_eq!(header_badge.label(), Some(NO_VPN_ACCESSIBLE_LABEL));
        assert!(
            !badge_visible(window, "player-no-vpn"),
            "normal player chrome must not duplicate the header No VPN badge"
        );
    })
    .expect("assert header badge");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.test_served_session_live());
        assert_eq!(
            view.player_ctl.served_vpn_protection,
            Some(VpnProtection::Unprotected)
        );
        assert_eq!(view.page, Page::Player);
    });

    assert_fullscreen_no_vpn_overlay(&harness, cx);

    cx.update(|cx| {
        harness.view.update(cx, VistoraView::close_player);
    });
    render_frames(&harness, cx);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.test_served_session_live());
        assert_eq!(view.player_ctl.served_vpn_protection, None);
        assert!(!view.no_vpn_indicator_visible());
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(!badge_visible(window, "player-no-vpn"));
        assert!(!badge_visible(window, HEADER_BADGE_ID));
    })
    .expect("assert badge cleared on close");

    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("failed_vpn", "no matching VPN interface is up");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("play failed serve");
    cx.run_until_parked();
    render_frames(&harness, cx);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.test_served_session_live());
        assert_eq!(view.player_ctl.served_vpn_protection, None);
        assert!(!view.no_vpn_indicator_visible());
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(!badge_visible(window, "player-no-vpn"));
        assert!(!badge_visible(window, HEADER_BADGE_ID));
    })
    .expect("assert badge cleared on failure");
}

fn playback_vpn_media() -> MediaRef {
    MediaRef {
        id: "playback-vpn-media".to_string(),
        title:
            "A Very Long Movie Title That Keeps Going And Going To Stress The Warning Card Layout"
                .to_string(),
        kind: MediaKind::ExternalRef,
        play_target: Some(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
        ),
        ..MediaRef::default()
    }
}

fn queue_playback_vpn_failure(harness: &ShellHarness, cx: &mut TestAppContext) {
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.details_ctl.diagnostics = Some(diagnostics(false));
            view.settings_ctl.settings.allow_torrents_without_vpn = false;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("failed_vpn", "no matching VPN interface is up");
        });
    });
}

#[gpui_kit::test]
fn vpn_failure_warning_and_status_fit_narrow_viewport_and_offer_opt_in(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let media = playback_vpn_media();
    queue_playback_vpn_failure(&harness, cx);
    cx.simulate_window_resize(harness.handle.into(), size(px(390.), px(800.)));
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("play failing VPN media");
    cx.run_until_parked();
    render_frames(&harness, cx);

    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let viewport = window.viewport_size();
        let toast = visible_bounds(window, "status-toast");
        assert!(
            toast.left() >= px(0.)
                && toast.right() <= viewport.width + px(0.5)
                && toast.top() >= px(0.)
                && toast.bottom() <= viewport.height + px(0.5),
            "status toast must stay inside narrow viewport: toast={toast:?} viewport={viewport:?}"
        );

        let video = visible_bounds(window, "player-video");
        let card = visible_bounds(window, "player-error-card");
        assert!(
            card.left() >= video.left() - px(0.5)
                && card.right() <= video.right() + px(0.5)
                && card.top() >= video.top() - px(0.5)
                && card.bottom() <= video.bottom() + px(0.5),
            "warning card stays inside the video area: card={card:?} video={video:?}"
        );
        assert!(
            card.size.width <= px(544.0),
            "warning card is capped to its max width: {card:?}"
        );
        let message = visible_bounds(window, "player-error-message");
        assert!(
            message.left() >= card.left() - px(0.5) && message.right() <= card.right() + px(0.5),
            "warning copy wraps inside the card: message={message:?} card={card:?}"
        );
        assert!(
            badge_visible(window, "player-retry"),
            "Try Again is visible"
        );
        assert!(
            badge_visible(window, "player-error-play-without-vpn"),
            "Play without VPN is visible after a VPN-required failure"
        );
    })
    .expect("assert warning layout");

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.settings_ctl.settings.allow_torrents_without_vpn);
        assert_eq!(view.status_text(), view.player_ctl.ui.error_note.as_deref());
    });
}

#[gpui_kit::test]
fn non_vpn_failure_does_not_offer_play_without_vpn(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let media = playback_vpn_media();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.details_ctl.diagnostics = Some(diagnostics(false));
            view.settings_ctl.settings.allow_torrents_without_vpn = false;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("failed_no_match", "nothing matched");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("play failing no-match media");
    cx.run_until_parked();
    render_frames(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(badge_visible(window, "player-retry"));
        assert!(
            !badge_visible(window, "player-error-play-without-vpn"),
            "only VPN-required failures offer Play without VPN"
        );
    })
    .expect("assert no-match actions");
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end UI test covers dialog copy, focus, Cancel, persistence, indicator, retry policy, and conditional action removal"
)]
fn playback_play_without_vpn_requires_confirm_then_retries_manually(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let media = playback_vpn_media();
    queue_playback_vpn_failure(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("play failing VPN media");
    cx.run_until_parked();
    render_frames(&harness, cx);
    assert_eq!(
        crate::app_playback::test_serve::serve_policies(),
        vec![VpnPolicy::Required]
    );

    let action_id = ElementId::from("player-error-play-without-vpn");
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(action_id.clone(), cx);
    })
    .expect("open confirm dialog");
    render_frames(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        let dialogs = window.find_all_by_role(Role::AlertDialog);
        assert_eq!(dialogs.len(), 1, "alert dialogs: {dialogs:?}");
        assert_eq!(dialogs[0].label(), Some("Play without VPN?"));
        assert_eq!(
            dialogs[0].description(),
            Some(
                "Other people in the torrent can see your IP address and associate it with torrents you play. This turns on “Allow torrents without VPN” for this profile: manual torrent starts can run without a VPN, automatic starts still require one, and if the VPN drops during a torrent where a VPN was detected, Vistora stops it instead of continuing without a VPN."
            )
        );
        assert_eq!(window.find_by_label("Cancel").focused(), Some(true));
        assert_eq!(
            window
                .find_by_label("Allow and play")
                .focused(),
            Some(false)
        );
        window.click("cancel", cx);
    })
    .expect("cancel confirm dialog");
    settle_dialog_close(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, _cx| {
        assert!(window.find_all_by_role(Role::AlertDialog).is_empty());
        assert!(badge_visible(window, "player-error-play-without-vpn"));
    })
    .expect("assert cancelled dialog");
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.settings_ctl.settings.allow_torrents_without_vpn);
        assert!(
            !settings_service::load(&profile_ctx(harness.state_root())).allow_torrents_without_vpn
        );
        assert_eq!(
            crate::app_playback::test_serve::serve_policies(),
            vec![VpnPolicy::Required],
            "Cancel must not retry playback or switch the VPN policy"
        );
    });

    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_queue_serve_outcome("failed_no_match", "nothing matched after confirm");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(action_id, cx);
    })
    .expect("reopen confirm dialog");
    render_frames(&harness, cx);
    cx.update_window(harness.handle.into(), |_, window, cx| {
        assert_eq!(window.find_all_by_role(Role::AlertDialog).len(), 1);
        window.click("ok", cx);
    })
    .expect("confirm play without VPN");
    settle_dialog_close(&harness, cx);
    cx.run_until_parked();
    render_frames(&harness, cx);

    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.settings_ctl.settings.allow_torrents_without_vpn);
        assert!(
            settings_service::load(&profile_ctx(harness.state_root())).allow_torrents_without_vpn,
            "confirming persists the opt-in through the existing path"
        );
        assert!(view.no_vpn_indicator_visible());
        assert_eq!(
            view.torrent_vpn_policy(TorrentStartIntent::Manual),
            VpnPolicy::AllowNoVpn
        );
        assert_eq!(
            view.torrent_vpn_policy(TorrentStartIntent::Automatic),
            VpnPolicy::Required,
            "automatic starts still require a VPN"
        );
        assert_eq!(
            crate::app_playback::test_serve::serve_policies(),
            vec![VpnPolicy::Required, VpnPolicy::AllowNoVpn],
            "confirming retries the playback once with the manual opt-in policy"
        );
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(badge_visible(window, HEADER_BADGE_ID));
        assert!(!badge_visible(window, "player-error-play-without-vpn"));
        assert!(badge_visible(window, "player-retry"));
    })
    .expect("assert retried failure state");
}
