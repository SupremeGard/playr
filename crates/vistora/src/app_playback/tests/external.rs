use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{AppContext as _, Context, TestAppContext};

use crate::app::VistoraView;
use crate::app_playback::test_serve;
use crate::app_profiles::test_support::{ShellHarness, open_shell, profile_ctx};
use crate::navigation::Page;
use crate::player_backend::IpcCommands;
use crate::services::playback_decision::PlaybackMode;
use crate::services::playback_service::{ServeCancel, ServeCloseHandle};
use crate::services::profile::settings_service;
use crate::services::{
    MediaKind, MediaRef, history_service, player_html, player_subtitle, remux_service,
};
use crate::state::player_ui_state::{PlayerCommand, PlayerUiState};

pub(super) struct LiveResources {
    remux_cancel: remux_service::RemuxCancel,
    remux_dir: PathBuf,
    remux_path: PathBuf,
    html_path: PathBuf,
    subtitle_path: PathBuf,
    poll_flag: Arc<AtomicBool>,
    ipc_flag: Arc<AtomicBool>,
    monitor_flag: Arc<AtomicBool>,
    old_embedded_generation: u64,
}

pub(super) struct PendingServe {
    cancel: ServeCancel,
    task_flag: Arc<AtomicBool>,
}

pub(super) fn seed_live_resources(
    view: &mut VistoraView,
    cx: &mut Context<VistoraView>,
) -> LiveResources {
    let started = Instant::now()
        .checked_sub(Duration::from_secs(30))
        .expect("30s before now");
    view.player_ctl.player_media = Some(MediaRef {
        id: "old-session".to_string(),
        title: "Old Session Film".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("Old Session Film".to_string()),
        genres: vec!["Drama".to_string()],
        ..MediaRef::default()
    });
    view.player_ctl.served_player = Some(ServeCloseHandle::none());
    view.player_ctl.served_live_stats = Some(Arc::new(std::sync::Mutex::new(None)));
    view.player_ctl.player_session_started_at = Some(started);
    view.player_ctl.player_completed = false;
    view.player_ctl.player_polling = true;
    let poll_flag = Arc::new(AtomicBool::new(false));
    view.player_ctl.player_poll_task = Some(test_serve::pending_task(cx, &poll_flag));
    let ipc_flag = Arc::new(AtomicBool::new(false));
    view.player_ctl.player_ipc_task = Some(test_serve::pending_task(cx, &ipc_flag));
    let (_ipc_tx, ipc_rx) = gpui_kit::base::async_util::unbounded::<String>();
    view.player_ctl
        .backend
        .test_install_ipc_commands(IpcCommands::new(ipc_rx));
    let (session, timeline) = test_serve::scripted_progressive_timeline();
    view.player_ctl
        .backend
        .test_install_progressive_stream(session);
    view.player_ctl
        .backend
        .test_install_progressive_timeline(timeline);
    let monitor_flag = Arc::new(AtomicBool::new(false));
    view.player_ctl.progressive_monitor_task = Some(test_serve::pending_task(cx, &monitor_flag));
    let remux_cancel = remux_service::RemuxCancel::new();
    view.player_ctl.remux_cancel = Some(remux_cancel.clone());
    let remux_dir = remux_service::create_remux_dir().expect("create remux dir");
    let remux_path =
        remux_service::remux_output_path(Path::new("/films/old-session.mkv"), &remux_dir);
    std::fs::write(&remux_path, b"remuxed").expect("write remux output");
    view.player_ctl.remuxed_player_path = Some(remux_path.clone());
    let html_path = player_html::player_html_path();
    std::fs::write(&html_path, b"<html></html>").expect("write player html");
    view.player_ctl.tracked_player_html_path = Some(html_path.clone());
    let subtitle_path = player_subtitle::player_subtitle_path();
    player_subtitle::write_player_subtitle(&subtitle_path, "WEBVTT\n").expect("write subtitle");
    view.player_ctl.tracked_player_subtitle_path = Some(subtitle_path.clone());
    view.library_ctl.set_duplicate_hash_playback_blocked(true);
    view.player_ctl.player_subtitle_lang = Some("en".to_string());
    view.player_ctl.player_subtitle_explicit = true;
    view.player_ctl.pending_resume_secs = Some(12.0);
    view.player_ctl.ui = PlayerUiState {
        title: "Old Session Film".to_string(),
        can_embed: true,
        playing: true,
        position_secs: 125.0,
        duration_secs: 3600.0,
        volume: 0.35,
        muted: true,
        ..PlayerUiState::default()
    };
    LiveResources {
        remux_cancel,
        remux_dir,
        remux_path,
        html_path,
        subtitle_path,
        poll_flag,
        ipc_flag,
        monitor_flag,
        old_embedded_generation: view.player_ctl.embedded_session_generation,
    }
}

pub(super) fn seed_pending_serve_tokens(
    view: &mut VistoraView,
    cx: &mut Context<VistoraView>,
) -> PendingServe {
    let cancel = ServeCancel::new();
    view.player_ctl.serve_cancel = Some(cancel.clone());
    let task_flag = Arc::new(AtomicBool::new(false));
    view.player_ctl.serve_pending_task = Some(test_serve::pending_task(cx, &task_flag));
    PendingServe { cancel, task_flag }
}

pub(super) fn assert_intact(
    view: &VistoraView,
    live: &LiveResources,
    pending_serve: &PendingServe,
    serve_generation: u64,
) {
    assert_eq!(view.player_media_title(), Some("Old Session Film"));
    assert!(view.player_ctl.player_session_started_at.is_some());
    assert!(view.player_ctl.served_player.is_some());
    assert!(view.player_ctl.served_live_stats.is_some());
    assert!(view.player_ctl.player_polling);
    assert!(view.player_ctl.player_poll_task.is_some());
    assert!(view.player_ctl.player_ipc_task.is_some());
    assert!(view.player_ctl.backend.test_ipc_commands_present());
    assert!(view.player_ctl.backend.test_progressive_stream_live());
    assert!(view.player_ctl.backend.test_progressive_timeline_present());
    assert!(view.player_ctl.progressive_monitor_task.is_some());
    assert!(view.player_ctl.remux_cancel.is_some());
    assert!(!live.remux_cancel.is_cancelled());
    assert!(view.player_ctl.remuxed_player_path.is_some());
    assert!(live.remux_path.exists());
    assert!(view.player_ctl.tracked_player_html_path.is_some());
    assert!(live.html_path.exists());
    assert!(view.player_ctl.tracked_player_subtitle_path.is_some());
    assert!(live.subtitle_path.exists());
    assert!(
        view.library_ctl
            .duplicate_hash_playback_blocked
            .load(Ordering::Relaxed)
    );
    assert_eq!(view.player_ctl.serve_generation, serve_generation);
    assert_eq!(
        view.player_ctl.embedded_session_generation,
        live.old_embedded_generation
    );
    assert!(view.player_ctl.serve_cancel.is_some());
    assert!(!pending_serve.cancel.is_cancelled());
    assert!(view.player_ctl.serve_pending_task.is_some());
    assert!(!pending_serve.task_flag.load(Ordering::SeqCst));
    assert!(!live.poll_flag.load(Ordering::SeqCst));
    assert!(!live.ipc_flag.load(Ordering::SeqCst));
    assert!(!live.monitor_flag.load(Ordering::SeqCst));
    assert_eq!(view.player_ctl.ui.position_secs, 125.0);
}

fn assert_cleared(cx: &mut TestAppContext, harness: &ShellHarness, live: &LiveResources) {
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(view.player_ctl.player_media.is_none());
        assert!(view.player_ctl.player_session_started_at.is_none());
        assert!(view.player_ctl.served_player.is_none());
        assert!(view.player_ctl.served_live_stats.is_none());
        assert!(!view.player_ctl.backend.is_mounted());
        assert!(!view.player_ctl.player_polling);
        assert!(view.player_ctl.player_poll_task.is_none());
        assert!(view.player_ctl.player_ipc_task.is_none());
        assert!(!view.player_ctl.backend.test_ipc_commands_present());
        assert!(!view.player_ctl.backend.test_progressive_stream_live());
        assert!(!view.player_ctl.backend.test_progressive_timeline_present());
        assert!(view.player_ctl.progressive_monitor_task.is_none());
        assert!(view.player_ctl.remux_cancel.is_none());
        assert!(view.player_ctl.remuxed_player_path.is_none());
        assert!(view.player_ctl.tracked_player_html_path.is_none());
        assert!(view.player_ctl.tracked_player_subtitle_path.is_none());
        assert!(
            !view
                .library_ctl
                .duplicate_hash_playback_blocked
                .load(Ordering::Relaxed)
        );
        assert!(view.player_ctl.player_subtitle_lang.is_none());
        assert!(!view.player_ctl.player_subtitle_explicit);
        assert!(view.player_ctl.pending_resume_secs.is_none());
        assert_eq!(view.player_ctl.ui, PlayerUiState::default());
        assert!(view.player_ctl.serve_cancel.is_none());
        assert!(view.player_ctl.serve_pending_task.is_none());
    });
    assert!(live.remux_cancel.is_cancelled());
    assert!(!live.remux_path.exists());
    assert!(!live.remux_dir.exists());
    assert!(!live.html_path.exists());
    assert!(!live.subtitle_path.exists());
    assert!(live.poll_flag.load(Ordering::SeqCst));
    assert!(live.ipc_flag.load(Ordering::SeqCst));
    assert!(live.monitor_flag.load(Ordering::SeqCst));
}

pub(super) fn cleanup_live_files(live: &LiveResources) {
    remux_service::cleanup_remux_output(&live.remux_path);
    player_html::cleanup_player_html_file(&live.html_path);
    player_subtitle::cleanup_player_subtitle_file(&live.subtitle_path);
}

#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end test drives pending serve, active teardown, late outcome rejection, request copy, history, and completion"
)]
fn accepted_external_launch_tears_down_active_session_and_rejects_late_serve(
    cx: &mut TestAppContext,
) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let serve_media = MediaRef {
        id: "pending-serve".to_string(),
        title: "Pending Serve".to_string(),
        kind: MediaKind::ExternalRef,
        play_target: Some(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Old".to_string(),
        ),
        ..MediaRef::default()
    };
    let external_media = MediaRef {
        id: "external-film".to_string(),
        title: "External Film".to_string(),
        kind: MediaKind::Movie,
        play_target: Some("https://example.com/external.mp4".to_string()),
        ..MediaRef::default()
    };
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_reset_serve_outcomes();
            view.test_reset_external_playback_outcomes();
            view.settings_ctl.settings.player = "mpv".to_string();
            view.settings_ctl.settings.quality_cap = Some(1080);
            view.settings_ctl.settings.subtitle_lang = Some("fr".to_string());
            view.settings_ctl.settings.ytdlp_bin = Some("/opt/yt-dlp".to_string());
            view.settings_ctl.settings.vpn_iface = Some("tun0".to_string());
            view.test_queue_serve_outcome("pending", "");
            view.test_queue_external_playback_outcome("pending", "");
        });
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&serve_media, window, cx));
    })
    .expect("pending serve play");
    let live = cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            let live = seed_live_resources(view, cx);
            view.player_ctl.pending_fallback_position = Some(42.0);
            view.player_ctl.player_return_page = Some(Page::Details);
            view.settings_ctl.settings.playback_mode = PlaybackMode::AlwaysExternal;
            view.page = Page::Details;
            live
        })
    });
    cx.run_until_parked();
    let (serve_cancel, old_generation) = cx.update(|cx| {
        let view = harness.view.read(cx);
        let cancel = view
            .player_ctl
            .serve_cancel
            .clone()
            .expect("pending serve token");
        assert!(!cancel.is_cancelled());
        (cancel, view.player_ctl.serve_generation)
    });
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.play_media(&external_media, window, cx));
    })
    .expect("external launch");
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_deliver_pending_serve_outcome("serving", "http://127.0.0.1:3347/late.mp4");
        });
    });
    assert_cleared(cx, &harness, &live);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(serve_cancel.is_cancelled(), "pending serve token cancelled");
        assert_eq!(
            view.player_ctl.serve_generation,
            old_generation.saturating_add(1),
            "teardown bumps serve generation once"
        );
        assert_eq!(view.page(), Page::Details, "mini-player page stays put");
        assert!(
            view.player_ctl.external_launch_in_progress,
            "launch awaits completion"
        );
        assert_eq!(
            view.status_text(),
            Some("Playing “External Film” in your player…")
        );
        assert_eq!(view.player_ctl.player_return_page, Some(Page::Details));
        assert_eq!(view.player_ctl.pending_fallback_position, None);
        assert_eq!(
            view.player_ctl.embedded_session_generation,
            live.old_embedded_generation + 1
        );
        assert!(
            view.player_ctl.player_media.is_none(),
            "late Serving must not start embedded playback"
        );
    });
    let history_ctx = profile_ctx(&root);
    let history = history_service::list_recent(&history_ctx);
    assert_eq!(history.len(), 1, "outgoing history recorded once");
    assert_eq!(history[0].title, "Old Session Film");
    assert_eq!(history[0].position_secs, Some(125));
    assert_eq!(history[0].play_count, 1);
    let requests = test_serve::external_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].target, "https://example.com/external.mp4");
    assert_eq!(requests[0].title, "External Film");
    assert_eq!(requests[0].player.as_deref(), Some("mpv"));
    assert_eq!(requests[0].quality_cap, Some(1080));
    assert_eq!(requests[0].subtitle_lang.as_deref(), Some("fr"));
    assert_eq!(requests[0].ytdlp_bin.as_deref(), Some("/opt/yt-dlp"));
    assert_eq!(requests[0].vpn_iface.as_deref(), Some("tun0"));
    assert_eq!(requests[0].start_position_secs, Some(42.0));
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_deliver_pending_external_playback_outcome("finished", "");
        });
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(
            !view.player_ctl.external_launch_in_progress,
            "completion releases guard"
        );
        assert_eq!(view.status_text(), Some("Finished “External Film”"));
        assert_eq!(
            view.history_ctl.history.len(),
            1,
            "reload keeps one history row"
        );
    });
    assert_eq!(
        history_service::list_recent(&history_ctx).len(),
        1,
        "completion reload adds no row"
    );
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_reset_serve_outcomes();
            view.test_reset_external_playback_outcomes();
        });
    });
}

#[gpui_kit::test]
fn open_external_command_restores_return_page_and_records_history_once(cx: &mut TestAppContext) {
    let harness = open_shell(cx);
    let root = harness.state_root().to_path_buf();
    let (live, old_generation) = cx.update(|cx| {
        harness.view.update(cx, |view, cx| {
            view.test_reset_external_playback_outcomes();
            let live = seed_live_resources(view, cx);
            view.player_ctl.player_return_page = Some(Page::Details);
            view.page = Page::Player;
            view.test_queue_external_playback_outcome("pending", "");
            (live, view.player_ctl.serve_generation)
        })
    });
    cx.run_until_parked();
    cx.update_window(harness.handle.into(), |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.handle_player_command(PlayerCommand::OpenExternal, window, cx);
        });
    })
    .expect("OpenExternal command");
    assert_cleared(cx, &harness, &live);
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert_eq!(view.page(), Page::Details, "return page restored");
        assert_eq!(
            view.player_ctl.player_return_page, None,
            "return page consumed"
        );
        assert!(view.player_ctl.external_launch_in_progress);
        assert_eq!(
            view.status_text(),
            Some("Playing “Old Session Film” in your player…")
        );
        assert_eq!(
            view.player_ctl.serve_generation,
            old_generation + 1,
            "one teardown generation bump"
        );
        assert_eq!(
            view.player_ctl.embedded_session_generation,
            live.old_embedded_generation + 1
        );
    });
    let history_ctx = profile_ctx(&root);
    let history = history_service::list_recent(&history_ctx);
    assert_eq!(
        history.len(),
        1,
        "OpenExternal records outgoing history once"
    );
    assert_eq!(history[0].title, "Old Session Film");
    assert_eq!(history[0].play_count, 1);
    let settings = settings_service::load(&history_ctx);
    assert!(
        (settings.player_volume - 0.35).abs() < 1e-6,
        "volume persisted: {}",
        settings.player_volume
    );
    assert!(settings.player_muted, "muted persisted");
    let requests = test_serve::external_requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].target, "Old Session Film");
    assert_eq!(requests[0].start_position_secs, Some(125.0));
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_deliver_pending_external_playback_outcome("finished", "");
        });
    });
    cx.run_until_parked();
    assert_eq!(
        history_service::list_recent(&history_ctx).len(),
        1,
        "completion reload records no second row"
    );
    cx.update(|cx| {
        let view = harness.view.read(cx);
        assert!(!view.player_ctl.external_launch_in_progress);
        assert_eq!(
            view.history_ctl.history.len(),
            1,
            "history reload keeps the row"
        );
    });
    cx.update(|cx| {
        harness.view.update(cx, |view, _| {
            view.test_reset_external_playback_outcomes();
        });
    });
}
