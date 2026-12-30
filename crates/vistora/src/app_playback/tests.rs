use super::embedded_html::{EmbeddedOpenDisposition, embedded_open_disposition};
use super::{serve_failure_message, too_large_serve_message, unplayed_reason};
use crate::services::playback_decision::{Decision, FallbackReason, PlaybackMode, assess, decide};
use crate::services::playback_service::{ServeFailure, ServeFailureKind};
use crate::services::remux_service::CodecProbe;

#[cfg(feature = "vistora-tests")]
mod external;
#[cfg(feature = "vistora-tests")]
mod local_subtitles;
#[cfg(feature = "vistora-tests")]
mod media_info;

#[test]
fn loopback_http_sources_are_recognized_for_direct_crop_probing() {
    use super::embedded::is_loopback_http_url;
    for url in [
        "http://127.0.0.1:3347/film.mp4",
        "http://localhost:8080/stream?token=1",
        "https://[::1]:9443/movie.mkv",
    ] {
        assert!(is_loopback_http_url(url), "loopback: {url}");
    }
    for url in [
        "https://example.com/movie.mp4",
        "file:///tmp/movie.mp4",
        "http://127.0.0.2:3347/movie.mp4",
        "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567",
    ] {
        assert!(!is_loopback_http_url(url), "not loopback: {url}");
    }
}

#[test]
fn cancelled_serve_outcome_is_dropped_before_channel_delivery() {
    use super::serve::forward_serve_outcome;
    use crate::services::playback_service::{
        ServeCancel, ServeCloseHandle, ServeOutcome, ServeRoute,
    };

    let (tx, rx) = gpui_kit::base::async_util::unbounded::<ServeOutcome>();
    let cancelled = ServeCancel::new();
    cancelled.cancel();
    forward_serve_outcome(
        &cancelled,
        &tx,
        ServeOutcome::Serving {
            url: "http://127.0.0.1:3347/film.mp4".to_string(),
            route: ServeRoute::Direct,
            subtitle_path: None,
            subtitle_lang: None,
            subtitle_error: None,
            vpn_protection: None,
            close: ServeCloseHandle::none(),
            live_stats: None,
        },
    );
    assert!(
        rx.try_recv().is_err(),
        "cancelled serve outcome must not reach the pending channel"
    );
    forward_serve_outcome(
        &ServeCancel::new(),
        &tx,
        ServeOutcome::ExternalOnly {
            url: "http://127.0.0.1:3347/film.mkv".to_string(),
        },
    );
    match rx.try_recv() {
        Ok(ServeOutcome::ExternalOnly { url }) => {
            assert_eq!(url, "http://127.0.0.1:3347/film.mkv");
        }
        other => panic!("current serve outcome must reach the channel: {other:?}"),
    }
}

#[test]
fn embedded_open_completion_discards_stale_writes_and_reports_current_errors() {
    assert_eq!(
        embedded_open_disposition(4, 4, false),
        EmbeddedOpenDisposition::Open
    );
    assert_eq!(
        embedded_open_disposition(4, 4, true),
        EmbeddedOpenDisposition::ShowError
    );
    assert_eq!(
        embedded_open_disposition(4, 5, false),
        EmbeddedOpenDisposition::StaleCleanup,
        "a superseded successful write must delete its fresh HTML file"
    );
    assert_eq!(
        embedded_open_disposition(4, 5, true),
        EmbeddedOpenDisposition::StaleNothingToClean,
        "a superseded failed write was already cleaned and touches no state"
    );
}

fn probe(video: Option<&str>, audio: &[&str]) -> CodecProbe {
    CodecProbe {
        video: video.map(ToString::to_string),
        audio: audio.iter().map(|codec| (*codec).to_string()).collect(),
    }
}

#[test]
fn serve_failure_message_maps_no_match_to_actionable_no_source() {
    let failure = ServeFailure::no_match("no match for \"Eshref Tek\"");
    let message = serve_failure_message("Eshref Tek", &failure);
    assert_eq!(
        message,
        "No playable source found for “Eshref Tek”. Try a different title or paste a direct link."
    );
}

#[test]
fn serve_failure_message_maps_vpn_gate_without_cli_bypass_flags() {
    for safe_detail in [
        "no matching VPN interface is up",
        "IPv4 route for 1.1.1.1 uses eth0",
    ] {
        let failure = ServeFailure::vpn_down(safe_detail);
        let message = serve_failure_message("NCIS", &failure);
        assert!(
            message.contains("VPN is not connected (or is not your default route)"),
            "{message:?}"
        );
        assert!(message.contains("Connect your VPN"), "{message:?}");
        assert!(message.contains("Settings → VPN interface"), "{message:?}");
        assert!(
            message.contains(safe_detail),
            "safe VPN detail must surface: {message:?}"
        );
        assert!(
            !message.contains("--vpn-iface") && !message.contains("--allow-no-vpn"),
            "GUI guidance must not surface CLI bypass flags: {message:?}"
        );
    }
    for unsafe_detail in [
        "route failed\nconnect your VPN, pass --allow-no-vpn",
        "use --vpn-iface eth0",
        "line one\rline two",
    ] {
        let failure = ServeFailure::vpn_down(unsafe_detail);
        let message = serve_failure_message("NCIS", &failure);
        assert!(
            message.contains("VPN is not connected (or is not your default route)"),
            "{message:?}"
        );
        assert!(message.contains("Connect your VPN"), "{message:?}");
        assert!(message.contains("Settings → VPN interface"), "{message:?}");
        assert!(
            !message.contains("route failed")
                && !message.contains("line one")
                && !message.contains("use --vpn-iface"),
            "unsafe detail must be ignored: {message:?}"
        );
        assert!(
            !message.contains("--vpn-iface") && !message.contains("--allow-no-vpn"),
            "GUI guidance must not surface CLI bypass flags: {message:?}"
        );
    }
}

#[test]
fn serve_failure_message_keeps_other_backend_errors() {
    let failure = ServeFailure::other("torrent failed: timed out");
    let message = serve_failure_message("Film", &failure);
    assert_eq!(message, "Couldn’t start “Film”: torrent failed: timed out");
}

#[test]
fn serve_failure_message_other_kind_ignores_reserved_phrases() {
    let failure = ServeFailure::other(
        "video file \"Film.mkv\" is too large; vpn is not connected; no match for \"Film\"",
    );
    let message = serve_failure_message("Film", &failure);
    assert_eq!(
        message,
        "Couldn’t start “Film”: video file \"Film.mkv\" is too large; \
         vpn is not connected; no match for \"Film\""
    );
    assert!(!message.contains("VPN is not connected"), "{message}");
    assert!(!message.contains("No playable source"), "{message}");
    assert!(!message.contains("streaming limit"), "{message}");
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn show_not_embeddable_records_live_session_facts_and_closes_served_handle(
    cx: &mut gpui_kit::TestAppContext,
) {
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use crate::app_profiles::test_support::{open_shell, profile_ctx};
    use crate::navigation::Page;
    use crate::services::playback_service::ServeCloseHandle;
    use crate::services::range_proxy::RangeProxySession;
    use crate::services::{MediaKind, MediaRef, history_service};
    use crate::state::player_ui_state::PlayerUiState;

    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let (served, served_closed) = ServeCloseHandle::tracked_for_test();
    let started = Instant::now()
        .checked_sub(Duration::from_secs(30))
        .expect("30s before now");
    let old_media = MediaRef {
        id: "old-served".to_string(),
        title: "Old Served Film".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("Old Served Film".to_string()),
        genres: vec!["Drama".to_string()],
        ..MediaRef::default()
    };
    let new_media = MediaRef {
        id: "not-embeddable".to_string(),
        title: "Not Embeddable".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("https://example.com/not-embeddable.avi".to_string()),
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _cx| {
            view.player_ctl.player_media = Some(old_media);
            view.player_ctl.ui = PlayerUiState {
                title: "Old Served Film".to_string(),
                can_embed: true,
                playing: true,
                position_secs: 125.0,
                duration_secs: 3600.0,
                ..PlayerUiState::default()
            };
            view.player_ctl.player_session_started_at = Some(started);
            view.player_ctl.served_player = Some(served);
            view.player_ctl.served_live_stats = Some(Arc::new(Mutex::new(None)));
            view.player_ctl.source_proxy =
                Some(RangeProxySession::start(1024).expect("start source proxy fixture"));
            view.library_ctl.set_duplicate_hash_playback_blocked(true);
        });
    });
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.show_not_embeddable(&new_media, "Not embeddable.".to_string(), true, cx);
        });
    });
    assert_eq!(
        served_closed.try_recv(),
        Ok(()),
        "show_not_embeddable closes the previous live served handle"
    );
    cx.run_until_parked();
    let history = history_service::list_recent(&profile_ctx(&root));
    assert_eq!(history.len(), 1, "outgoing live session recorded once");
    assert_eq!(history[0].title, "Old Served Film");
    assert_eq!(history[0].position_secs, Some(125));
    assert_eq!(history[0].duration_secs, Some(3600));
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.page(), Page::Player);
        assert_eq!(view.player_media_title(), Some("Not Embeddable"));
        assert!(view.player_ctl.served_player.is_none());
        assert!(view.player_ctl.served_live_stats.is_none());
        assert!(!view.test_source_proxy_present());
        assert!(view.player_ctl.player_session_started_at.is_none());
        assert!(!view.player_ctl.ui.can_embed);
        assert!(
            !view
                .library_ctl
                .duplicate_hash_playback_blocked
                .load(Ordering::Relaxed)
        );
    });
}

#[test]
fn too_large_message_names_limit_and_smaller_source_advice() {
    let message = too_large_serve_message("Film");
    assert_eq!(
        message,
        "No source under the 30 GiB (32.2 GB) 4-hour streaming limit for “Film”. \
         Try a lower quality or smaller source."
    );
    assert!(message.contains("30 GiB (32.2 GB)"), "{message}");
    assert!(message.contains("4-hour streaming limit"), "{message}");
    assert!(
        message.contains("lower quality or smaller source"),
        "{message}"
    );
    assert!(!message.contains("Couldn’t start"), "{message}");
    assert!(!message.contains("VPN"), "{message}");
    assert!(
        !message.contains("--vpn-iface") && !message.contains("--allow-no-vpn"),
        "GUI guidance must not surface CLI flags: {message}"
    );
}

#[test]
fn failed_outcome_classification_is_preserved_for_display() {
    let failure = ServeFailure {
        kind: ServeFailureKind::Other,
        error: "torrent failed: timed out".to_string(),
    };
    assert_eq!(
        serve_failure_message("Film", &failure),
        "Couldn’t start “Film”: torrent failed: timed out"
    );
}

#[test]
fn served_non_direct_outcomes_use_precise_container_reasons() {
    for (url, token) in [
        (
            "http://127.0.0.1:3347/Batman.Gotham.By.Gaslight.2018.1080p.mkv",
            "mkv",
        ),
        ("http://127.0.0.1:3347/film.avi", "avi"),
        ("http://127.0.0.1:3347/Sintel.ts", "ts"),
    ] {
        let assessment = assess(url, None);
        let reason = unplayed_reason(&assessment);
        assert_eq!(
            reason,
            FallbackReason::UnsupportedContainer(token.to_string()),
            "url: {url}"
        );
        let text = reason.to_string();
        assert!(text.contains(&format!("({token})")), "real token: {text}");
        assert!(
            !text.contains("this container"),
            "placeholder leaked: {text}"
        );
    }

    let avi = assess("http://127.0.0.1:3347/film.avi", None);
    for (mode, expect_failed) in [
        (PlaybackMode::IntegratedFallback, false),
        (PlaybackMode::IntegratedOnly, true),
    ] {
        let decision = avi.refine_decision_reason(decide(mode, avi.plan, None, None));
        let reason = match decision {
            Decision::OfferFallback { reason } => {
                assert!(!expect_failed, "IntegratedFallback must offer externally");
                reason
            }
            Decision::IntegratedFailed { reason } => {
                assert!(expect_failed, "IntegratedOnly must not offer externally");
                reason
            }
            other => panic!("unexpected decision for {mode:?}: {other:?}"),
        };
        assert_eq!(
            reason,
            FallbackReason::UnsupportedContainer("avi".to_string()),
            "mode: {mode:?}"
        );
    }
}

#[test]
fn unplayed_reason_preserves_probed_codec_reasons() {
    let hevc = probe(Some("hevc"), &["aac"]);
    assert_eq!(
        unplayed_reason(&assess("/films/film.mkv", Some(&hevc))),
        FallbackReason::UnsupportedVideoCodec("hevc".to_string())
    );
    let ac3 = probe(Some("h264"), &["ac3"]);
    assert_eq!(
        unplayed_reason(&assess("/films/film.mkv", Some(&ac3))),
        FallbackReason::UnsupportedAudioCodec("ac3".to_string())
    );
}

#[cfg(feature = "vistora-tests")]
fn policy_media() -> crate::services::MediaRef {
    crate::services::MediaRef {
        id: "policy-served".to_string(),
        title: "Policy Served".to_string(),
        kind: crate::services::MediaKind::ExternalRef,
        play_target: Some(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
        ),
        ..crate::services::MediaRef::default()
    }
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn vpn_failure_outcome_surfaces_error_without_retrying(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;

    use crate::app_profiles::test_support::open_shell;

    let harness = open_shell(cx);
    let media = policy_media();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("failed_vpn", "no matching VPN interface is up");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("play with vpn failure");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.test_served_session_live());
        assert!(
            view.player_ctl.serve_cancel.is_none(),
            "failed serve does not retry"
        );
        let status = view.status.as_ref().expect("failure status");
        assert!(
            status.text.contains("VPN is not connected"),
            "{}",
            status.text
        );
        let note = view.player_ctl.ui.error_note.as_deref().unwrap_or_default();
        assert!(note.contains("VPN is not connected"), "{note}");
        assert_eq!(note, status.text);
        assert!(view.player_ctl.ui.error_note.is_some());
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn unprotected_served_playback_stops_on_opt_out_with_message(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;

    use crate::app_profiles::test_support::open_shell;
    use crate::services::settings_service::VpnProtection;
    use crate::state::ui_copy::STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN;

    let harness = open_shell(cx);
    let media = policy_media();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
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
    .expect("play unprotected served remux");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.test_served_session_live(), "unprotected session live");
        assert_eq!(
            view.player_ctl.served_vpn_protection,
            Some(VpnProtection::Unprotected)
        );
    });
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.set_allow_torrents_without_vpn(false, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.test_served_session_live(),
            "unprotected playback stops when opt-out is turned off"
        );
        assert_eq!(view.player_ctl.served_vpn_protection, None);
        assert_eq!(
            view.status_text(),
            Some(STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN)
        );
        assert_eq!(
            view.player_ctl.ui.error_note.as_deref(),
            Some(STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN)
        );
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn protected_served_playback_survives_opt_out(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;

    use crate::app_profiles::test_support::open_shell;
    use crate::services::settings_service::VpnProtection;

    let harness = open_shell(cx);
    let media = policy_media();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome(
                "serving_protected_remux",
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
    .expect("play protected served remux");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.test_served_session_live(), "protected session live");
        assert!(matches!(
            view.player_ctl.served_vpn_protection,
            Some(VpnProtection::Protected { .. })
        ));
    });
    cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.set_allow_torrents_without_vpn(false, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            view.test_served_session_live(),
            "protected playback continues after opt-out"
        );
        assert!(matches!(
            view.player_ctl.served_vpn_protection,
            Some(VpnProtection::Protected { .. })
        ));
    });
    cx.update(|cx| {
        harness
            .view
            .update(cx, crate::app::VistoraView::close_player);
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn unprotected_served_outcome_is_closed_after_opt_out(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;

    use crate::app_profiles::test_support::open_shell;
    use crate::state::ui_copy::STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN;

    let harness = open_shell(cx);
    let media = policy_media();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = true;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("pending", "");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("pending serve play");
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(
            harness.view.read(cx).player_ctl.serve_cancel.is_some(),
            "serve is pending before opt-out"
        );
        harness.view.update(cx, |view, cx| {
            view.set_allow_torrents_without_vpn(false, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.player_ctl.serve_cancel.is_none());
        assert_eq!(
            view.status_text(),
            Some(STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN)
        );
    });
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_deliver_pending_serve_outcome(
                "serving_unprotected_remux",
                "http://127.0.0.1:3347/late.mp4",
            );
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.player_ctl.backend.is_mounted() || !view.test_served_session_live(),
            "late unprotected serving outcome must not open playback"
        );
        assert!(!view.test_served_session_live());
        assert_eq!(
            view.status_text(),
            Some(STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN)
        );
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn default_policy_serve_still_closes_scripted_unprotected_outcome(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::AppContext as _;

    use crate::app_profiles::test_support::open_shell;
    use crate::state::ui_copy::STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN;

    let harness = open_shell(cx);
    let media = policy_media();
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.settings_ctl.settings.allow_torrents_without_vpn = false;
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome(
                "serving_unprotected_remux",
                "http://127.0.0.1:3347/served.mp4",
            );
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("play starts");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.test_served_session_live());
        assert_eq!(
            view.status_text(),
            Some(STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN)
        );
    });
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn served_remux_route_mp4_starts_stream_remux(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;

    use crate::app_profiles::test_support::open_shell;
    use crate::navigation::Page;
    use crate::services::{MediaKind, MediaRef};

    let harness = open_shell(cx);
    let media = MediaRef {
        id: "served-remux-mp4".to_string(),
        title: "Served Remux MP4".to_string(),
        kind: MediaKind::ExternalRef,
        play_target: Some(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567".to_string(),
        ),
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_reset_serve_outcomes();
            view.test_queue_serve_outcome("serving_remux", "http://127.0.0.1:3347/served.mp4");
            view.test_queue_stream_remux_result("error", "scripted remux failure");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&media, window, cx));
    })
    .expect("play served remux mp4");
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.page(), Page::Player);
        let ui = view.player_state();
        assert!(!ui.can_embed, "remux failure latches unsupported");
        let note = ui.embed_note.clone().unwrap_or_default();
        assert!(
            note.contains("Couldn’t prepare"),
            "remux failure note: {note:?}"
        );
        assert!(
            note.contains("scripted remux failure"),
            "remux failure detail: {note:?}"
        );
        assert!(
            !view.test_served_session_live(),
            "failed remux closes the served handle"
        );
    });
}

#[cfg(feature = "vistora-tests")]
mod external_reentry {
    use gpui_kit::TestAppContext;

    use crate::app_helpers::{StatusKind, StatusMessage};
    use crate::app_playback::test_serve;
    use crate::app_playback::tests::external::{
        assert_intact, cleanup_live_files, seed_live_resources, seed_pending_serve_tokens,
    };
    use crate::app_profiles::test_support::{open_shell, profile_ctx};
    use crate::navigation::Page;
    use crate::services::{MediaKind, MediaRef};

    #[gpui_kit::test]
    fn blocked_external_reentry_leaves_active_resources_and_history_untouched(
        cx: &mut TestAppContext,
    ) {
        let harness = open_shell(cx);
        let root = harness.state_root().to_path_buf();
        let media = MediaRef {
            id: "blocked-external".to_string(),
            title: "Blocked External".to_string(),
            kind: MediaKind::Movie,
            play_target: Some("https://example.com/blocked.mp4".to_string()),
            ..MediaRef::default()
        };
        let (live, pending_serve, old_generation) = cx.update(|cx| {
            harness.view.update(cx, |view, cx| {
                view.test_reset_external_playback_outcomes();
                let live = seed_live_resources(view, cx);
                let pending_serve = seed_pending_serve_tokens(view, cx);
                view.player_ctl.pending_fallback_position = Some(9.0);
                view.player_ctl.player_return_page = Some(Page::Search);
                view.page = Page::Details;
                assert!(view.player_ctl.begin_external_launch());
                view.status = Some(StatusMessage::info("Prior status"));
                view.test_queue_external_playback_outcome("pending", "");
                (live, pending_serve, view.player_ctl.serve_generation)
            })
        });
        cx.run_until_parked();
        cx.update(|cx| {
            harness
                .view
                .update(cx, |view, cx| view.play_external(&media, cx));
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let view = harness.view.read(cx);
            assert_intact(view, &live, &pending_serve, old_generation);
            assert!(
                view.player_ctl.external_launch_in_progress,
                "existing launch stays in progress"
            );
            assert_eq!(view.status_text(), Some("Prior status"));
            assert_eq!(view.player_ctl.pending_fallback_position, Some(9.0));
            assert_eq!(view.player_ctl.player_return_page, Some(Page::Search));
            assert_eq!(view.page(), Page::Details);
            assert!(
                test_serve::external_requests().is_empty(),
                "blocked re-entry starts no worker"
            );
        });
        assert!(
            !profile_ctx(&root).history_path().exists(),
            "blocked re-entry records no history"
        );
        cleanup_live_files(&live);
        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.test_reset_external_playback_outcomes();
            });
        });
    }

    #[gpui_kit::test]
    fn missing_play_target_releases_guard_without_touching_active_session(cx: &mut TestAppContext) {
        let harness = open_shell(cx);
        let root = harness.state_root().to_path_buf();
        let media = MediaRef {
            id: "missing-target".to_string(),
            title: "Missing Target".to_string(),
            kind: MediaKind::Movie,
            play_target: None,
            ..MediaRef::default()
        };
        let (live, pending_serve, old_generation) = cx.update(|cx| {
            harness.view.update(cx, |view, cx| {
                view.test_reset_external_playback_outcomes();
                let live = seed_live_resources(view, cx);
                let pending_serve = seed_pending_serve_tokens(view, cx);
                view.player_ctl.pending_fallback_position = Some(9.0);
                view.player_ctl.player_return_page = Some(Page::Search);
                view.page = Page::Details;
                view.test_queue_external_playback_outcome("pending", "");
                (live, pending_serve, view.player_ctl.serve_generation)
            })
        });
        cx.run_until_parked();
        cx.update(|cx| {
            harness
                .view
                .update(cx, |view, cx| view.play_external(&media, cx));
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let view = harness.view.read(cx);
            assert!(
                !view.player_ctl.external_launch_in_progress,
                "missing target releases guard"
            );
            let status = view.status.as_ref().expect("error status");
            assert_eq!(status.kind, StatusKind::Error);
            assert_eq!(
                status.text,
                "No playable source confirmed for “Missing Target” yet"
            );
            assert_intact(view, &live, &pending_serve, old_generation);
            assert_eq!(
                view.player_ctl.pending_fallback_position,
                Some(9.0),
                "no fallback position taken"
            );
            assert_eq!(view.player_ctl.player_return_page, Some(Page::Search));
            assert_eq!(view.page(), Page::Details);
            assert!(
                test_serve::external_requests().is_empty(),
                "missing target starts no worker"
            );
        });
        assert!(
            !profile_ctx(&root).history_path().exists(),
            "missing target records no history"
        );
        cleanup_live_files(&live);
        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.test_reset_external_playback_outcomes();
            });
        });
    }
}
