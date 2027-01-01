use super::super::player_snapshot::{PlayerSnapshot, snapshot_fixture};
use super::super::services::diagnostics_service::WebViewBuildOutcome;
use super::super::services::remux_service::RemuxInput;
use super::super::services::remux_service::hardware::GpuBackend;
use super::super::services::remux_service::progressive::{
    self, ProgressiveOptions, ProgressivePlan, ProgressiveSeekPlan, ProgressiveTimeline,
};
use super::super::services::remux_service::{RemuxCancel, StreamMetadata};
use super::super::state::player_ui_state::{
    PlayerPreferences, PlayerSessionOverrides, PlayerUiState, TrackId,
};
use super::*;

const PROGRESSIVE_URL: &str = "http://127.0.0.1:1/never.mkv";

fn progressive_timeline() -> ProgressiveTimeline {
    ProgressiveTimeline::new(
        RemuxInput::Url(PROGRESSIVE_URL.to_string()),
        ProgressivePlan::CopyH264,
        ProgressiveOptions::default(),
        GpuBackend::Cpu,
        StreamMetadata {
            duration_secs: Some(120.0),
            ..StreamMetadata::default()
        },
    )
}

fn bridge_payload(state: &str) -> PlayerStatePayload {
    PlayerStatePayload::new(
        serde_json::to_string(state).expect("encode bridge state as a JSON string"),
    )
}

fn decode_poll(
    backend: &mut WebViewBackend,
    payload: Option<PlayerStatePayload>,
) -> PlayerStateDecode {
    backend.decode_state(PlayerStateDecodeRequest {
        session_current: true,
        response: PlayerStateResponse::Poll(payload),
    })
}

fn decoded_snapshot(decode: PlayerStateDecode) -> PlayerSnapshot {
    match decode {
        PlayerStateDecode::Snapshot(snapshot) => *snapshot,
        PlayerStateDecode::StaleSession => panic!("expected a snapshot, got stale session"),
        PlayerStateDecode::StaleProgressive => {
            panic!("expected a snapshot, got stale progressive source")
        }
    }
}

#[test]
fn backend_object_safe_ipc_mapping_and_surface_detach() {
    use super::super::services::stream_format_service::{
        IPC_BACK, IPC_FULLSCREEN, IPC_NEXT_EPISODE, IPC_PREV_EPISODE, IPC_SPEED_CYCLE,
    };

    let mut backend: Box<dyn PlayerBackend> = default_player_backend();
    assert!(!backend.is_mounted());
    assert!(backend.surface_element().is_none());
    assert_eq!(backend.build_outcome(), WebViewBuildOutcome::NotAttempted);

    assert_eq!(
        backend.ipc_command(IPC_FULLSCREEN),
        Some(PlayerCommand::Fullscreen)
    );
    assert_eq!(backend.ipc_command(IPC_BACK), Some(PlayerCommand::Escape));
    assert_eq!(
        backend.ipc_command(IPC_SPEED_CYCLE),
        Some(PlayerCommand::CycleSpeed)
    );
    assert_eq!(
        backend.ipc_command(IPC_NEXT_EPISODE),
        Some(PlayerCommand::NextEpisode)
    );
    assert_eq!(
        backend.ipc_command(IPC_PREV_EPISODE),
        Some(PlayerCommand::PrevEpisode)
    );
    assert_eq!(
        backend.ipc_command(&format!("  {IPC_FULLSCREEN}\n")),
        Some(PlayerCommand::Fullscreen)
    );
    assert_eq!(
        backend.ipc_command(&format!("\t{IPC_BACK} ")),
        Some(PlayerCommand::Escape)
    );
    assert_eq!(backend.ipc_command("vistora-play"), None);
    assert_eq!(backend.ipc_command(""), None);
    assert_eq!(backend.ipc_command("   "), None);

    backend.test_set_build_outcome(WebViewBuildOutcome::BuiltOk);
    let (_tx, rx) = gpui_kit::base::async_util::unbounded::<String>();
    backend.test_install_ipc_commands(IpcCommands::new(rx));
    assert!(backend.test_ipc_commands_present());

    backend.detach_surface();
    assert!(!backend.is_mounted());
    assert!(backend.surface_element().is_none());
    assert!(!backend.test_ipc_commands_present());
    assert_eq!(
        backend.build_outcome(),
        WebViewBuildOutcome::BuiltOk,
        "detaching the surface preserves the last build outcome for diagnostics"
    );
}

#[test]
fn backend_decode_state_parses_bridge_json_and_missing_fallbacks() {
    let mut backend = WebViewBackend::new();

    let missing = decoded_snapshot(decode_poll(&mut backend, None));
    assert_eq!(missing.position, None);
    assert_eq!(missing.duration, None);
    assert_eq!(missing.source_token, 0);
    assert_eq!(missing.video_tracks, -1);
    assert_eq!(missing.audio_count, None);

    let wrapped = decoded_snapshot(decode_poll(
        &mut backend,
        Some(bridge_payload(
            r#"{"t":12.5,"d":100.0,"paused":false,"ac":2,"aa":1,"st":4,"rs":4,"me":[[1,"toggle_subtitles"],[2,"chapter:30"]]}"#,
        )),
    ));
    assert_eq!(wrapped.position, Some(12.5));
    assert_eq!(wrapped.duration, Some(100.0));
    assert_eq!(wrapped.paused, Some(false));
    assert_eq!(wrapped.audio_count, Some(2));
    assert_eq!(wrapped.audio_active, Some(1));
    assert_eq!(wrapped.source_token, 4);
    assert_eq!(wrapped.ready_state, Some(4));
    assert_eq!(
        wrapped.menu_events,
        vec![
            super::super::player_snapshot::MenuActionEvent {
                id: 1,
                action: "toggle_subtitles".to_string(),
            },
            super::super::player_snapshot::MenuActionEvent {
                id: 2,
                action: "chapter:30".to_string(),
            },
        ],
        "bridge menu events decode through the polled payload"
    );

    let direct = decoded_snapshot(decode_poll(
        &mut backend,
        Some(PlayerStatePayload::new(r#"{"t":3.0,"d":10.0}"#.to_string())),
    ));
    assert_eq!(direct.position, Some(3.0));
    assert_eq!(direct.duration, Some(10.0));

    let malformed = decoded_snapshot(decode_poll(
        &mut backend,
        Some(PlayerStatePayload::new("not json".to_string())),
    ));
    assert_eq!(malformed.position, None);
    assert_eq!(malformed.source_token, 0);

    let malformed_inner = decoded_snapshot(decode_poll(
        &mut backend,
        Some(PlayerStatePayload::new(
            serde_json::to_string("not-json").expect("encode malformed inner bridge state"),
        )),
    ));
    assert_eq!(malformed_inner.position, None);
    assert_eq!(malformed_inner.source_token, 0);
}

#[test]
fn backend_decode_state_drops_stale_session_and_progressive_source() {
    let mut backend = WebViewBackend::new();
    backend.install_progressive_timeline(progressive_timeline());
    let mut snapshot = snapshot_fixture(Some(5.0), 0, 1280.0, 1);
    snapshot.ready_state = Some(4);

    let stale_session = backend.decode_state(PlayerStateDecodeRequest {
        session_current: false,
        response: PlayerStateResponse::Snapshot(Box::new(snapshot.clone())),
    });
    assert!(matches!(stale_session, PlayerStateDecode::StaleSession));
    assert!(
        backend.progressive_awaiting_media(),
        "stale session responses must not observe the progressive timeline"
    );

    snapshot.source_token = 1;
    let stale_source = backend.decode_state(PlayerStateDecodeRequest {
        session_current: true,
        response: PlayerStateResponse::Snapshot(Box::new(snapshot.clone())),
    });
    assert!(matches!(stale_source, PlayerStateDecode::StaleProgressive));
    assert!(
        backend.progressive_awaiting_media(),
        "stale progressive tokens must not observe the timeline"
    );

    assert!(matches!(
        backend.plan_progressive_seek(10.0),
        Some(ProgressiveSeekPlan::Restart { .. })
    ));
    snapshot.source_token = 1;
    snapshot.position = Some(2.5);
    let mapped = decoded_snapshot(backend.decode_state(PlayerStateDecodeRequest {
        session_current: true,
        response: PlayerStateResponse::Snapshot(Box::new(snapshot)),
    }));
    assert_eq!(
        mapped.position,
        Some(12.5),
        "segment position maps through the seek base"
    );
    assert_eq!(
        mapped.duration,
        Some(120.0),
        "source timeline duration overrides the segment duration"
    );
    assert!(
        !backend.progressive_awaiting_media(),
        "observing a live segment clears the awaiting-media latch"
    );
}

#[test]
fn backend_progressive_state_plans_seeks_and_ends() {
    let mut backend = WebViewBackend::new();
    assert!(backend.plan_progressive_seek(10.0).is_none());
    assert!(!backend.progressive_at_end());
    assert!(!backend.has_progressive_timeline());
    assert!(!backend.progressive_awaiting_media());
    assert_eq!(backend.progressive_seek_generation(), None);
    assert!(!backend.progressive_seek_is_current(0));

    backend.install_progressive_timeline(progressive_timeline());
    assert!(backend.has_progressive_timeline());
    assert!(backend.progressive_awaiting_media());
    assert_eq!(backend.progressive_seek_generation(), Some(0));
    assert!(backend.progressive_seek_is_current(0));
    assert!(
        backend.progressive_at_end(),
        "a timeline without a live stream is the ended state"
    );

    match backend
        .plan_progressive_seek(10.0)
        .expect("progressive seek plan")
    {
        ProgressiveSeekPlan::Restart {
            target_secs,
            duration_secs,
            seek_generation,
            ..
        } => {
            assert_eq!(target_secs, 10.0);
            assert_eq!(duration_secs, 120.0);
            assert_eq!(seek_generation, 1);
        }
        other => panic!("expected progressive restart, got {other:?}"),
    }
    assert_eq!(backend.progressive_seek_generation(), Some(1));
    assert!(backend.progressive_seek_is_current(1));
    assert!(!backend.progressive_seek_is_current(0));
    assert!(backend.progressive_awaiting_media());

    match backend
        .plan_progressive_seek(120.0)
        .expect("progressive end plan")
    {
        ProgressiveSeekPlan::End { duration_secs } => assert_eq!(duration_secs, 120.0),
        other => panic!("expected progressive end, got {other:?}"),
    }
    assert!(matches!(
        backend.plan_progressive_seek(f64::NAN),
        Some(ProgressiveSeekPlan::Ignore)
    ));

    backend.shutdown_progressive_stream();
    assert!(backend.progressive_at_end());
    backend.finish_progressive_at_end();
    assert_eq!(
        backend.progressive_seek_generation(),
        Some(2),
        "end clamp advances the source token by one"
    );
    assert!(!backend.progressive_awaiting_media());
    assert!(backend.progressive_at_end());
    assert!(backend.progressive_seek_is_current(2));

    let input = backend.test_progressive_input();
    assert_eq!(input, Some(RemuxInput::Url(PROGRESSIVE_URL.to_string())));
    backend.cleanup_progressive();
    assert!(!backend.has_progressive_timeline());
    assert!(!backend.progressive_at_end());
    assert_eq!(backend.test_progressive_input(), None);
}

#[test]
fn backend_cleanup_progressive_shuts_down_live_stream() {
    let mut backend = WebViewBackend::new();
    let progressive = progressive::start_progressive(
        RemuxInput::Url(PROGRESSIVE_URL.to_string()),
        ProgressivePlan::CopyH264,
        ProgressiveOptions::default(),
        RemuxCancel::new(),
    )
    .expect("start progressive session");
    backend.install_progressive_stream(progressive.session);
    backend.install_progressive_timeline(progressive_timeline());
    assert!(backend.test_progressive_stream_live());
    assert!(backend.test_progressive_timeline_present());
    assert!(!backend.progressive_at_end());

    backend.cleanup_progressive();
    assert!(!backend.test_progressive_stream_live());
    assert!(!backend.test_progressive_timeline_present());
    assert!(!backend.progressive_at_end());
}

#[test]
fn prefs_apply_from_ui_reads_player_ui_fields() {
    let ui = PlayerUiState {
        volume: 0.8,
        muted: true,
        speed: 1.5,
        subtitle_size_percent: 125,
        subtitle_offset_secs: 0.5,
        audio_delay_secs: 0.05,
        ..PlayerUiState::default()
    };
    assert_eq!(
        PlayerPrefsApply::from_ui(&ui),
        PlayerPrefsApply {
            volume: 0.8,
            muted: true,
            speed: 1.5,
            subtitle_size_percent: 125,
            subtitle_offset_secs: 0.5,
            audio_delay_secs: 0.05,
            preferences: PlayerPreferences::default(),
            session_overrides: PlayerSessionOverrides::default(),
        }
    );
}

#[test]
fn native_player_flag_parser_accepts_only_trimmed_truthy_values() {
    for truthy in [
        "1", "true", "TRUE", "True", "yes", "YES", "Yes", " true ", "\tyes\n", " 1 ",
    ] {
        assert!(
            parse_native_player_flag(truthy),
            "expected truthy flag: {truthy:?}"
        );
    }
    for falsy in [
        "",
        "0",
        "false",
        "no",
        "off",
        "on",
        "2",
        "y",
        "t",
        "truth",
        "yes please",
        "true false",
    ] {
        assert!(
            !parse_native_player_flag(falsy),
            "expected falsy flag: {falsy:?}"
        );
    }
}

#[test]
fn native_player_policy_defaults_by_feature_and_platform() {
    for os in [
        NativePlayerOs::Linux,
        NativePlayerOs::MacOs,
        NativePlayerOs::Windows,
    ] {
        assert!(native_player_platform_supported(os), "{os:?}");
        assert!(native_player_default_enabled(true, os), "{os:?}");
        assert!(!native_player_default_enabled(false, os), "{os:?}");
    }
    assert!(!native_player_platform_supported(NativePlayerOs::Other));
    assert!(!native_player_default_enabled(true, NativePlayerOs::Other));
    assert!(!native_player_default_enabled(false, NativePlayerOs::Other));
}

#[test]
fn native_player_env_override_applies_over_default_selection() {
    for value in ["1", "true", "TRUE", "yes", "Yes", " true ", " 1 "] {
        assert!(
            native_player_requested_from_env(Some(value), false),
            "{value:?}"
        );
        assert!(
            native_player_requested_from_env(Some(value), true),
            "{value:?}"
        );
    }
    for value in ["0", "false", "no", "off", "on", "2", "maybe"] {
        assert!(
            !native_player_requested_from_env(Some(value), true),
            "{value:?}"
        );
        assert!(
            !native_player_requested_from_env(Some(value), false),
            "{value:?}"
        );
    }
    for value in [None, Some(""), Some("   ")] {
        assert!(!native_player_requested_from_env(value, false), "{value:?}");
        assert!(native_player_requested_from_env(value, true), "{value:?}");
    }
}

#[test]
fn native_player_requested_uses_compile_feature_and_current_platform() {
    let default_enabled = cfg!(feature = "native-player")
        && native_player_platform_supported(NativePlayerOs::current());
    assert_eq!(native_player_requested(None), default_enabled);
    assert_eq!(native_player_requested(Some("")), default_enabled);
    assert!(!native_player_requested(Some("0")));
    assert!(!native_player_requested(Some("off")));
    assert!(native_player_requested(Some("1")));
    assert!(native_player_requested(Some("true")));
}

#[test]
fn presentation_mode_parser_accepts_trimmed_known_modes_and_defaults_auto() {
    assert_eq!(PresentationMode::parse(None), PresentationMode::Auto);
    assert_eq!(PresentationMode::parse(Some("")), PresentationMode::Auto);
    assert_eq!(PresentationMode::parse(Some("  ")), PresentationMode::Auto);
    assert_eq!(
        PresentationMode::parse(Some("unknown")),
        PresentationMode::Auto
    );
    for value in ["auto", "AUTO", " Auto "] {
        assert_eq!(
            PresentationMode::parse(Some(value)),
            PresentationMode::Auto,
            "value {value:?}"
        );
    }
    for value in ["software", "SOFTWARE", "\tsoftware\n"] {
        assert_eq!(
            PresentationMode::parse(Some(value)),
            PresentationMode::Software,
            "value {value:?}"
        );
    }
    for value in ["gpu", "GPU", " gpu "] {
        assert_eq!(
            PresentationMode::parse(Some(value)),
            PresentationMode::Gpu,
            "value {value:?}"
        );
    }
}

#[test]
fn gpu_presentation_plan_selects_wayland_attempts_and_software_fallbacks() {
    assert_eq!(
        plan_gpu_presentation(PresentationMode::Software, true),
        GpuPresentationPlan::Software { warn: false }
    );
    assert_eq!(
        plan_gpu_presentation(PresentationMode::Software, false),
        GpuPresentationPlan::Software { warn: false }
    );
    assert_eq!(
        plan_gpu_presentation(PresentationMode::Auto, true),
        GpuPresentationPlan::Attempt
    );
    assert_eq!(
        plan_gpu_presentation(PresentationMode::Auto, false),
        GpuPresentationPlan::Software { warn: false }
    );
    assert_eq!(
        plan_gpu_presentation(PresentationMode::Gpu, true),
        GpuPresentationPlan::Attempt
    );
    assert_eq!(
        plan_gpu_presentation(PresentationMode::Gpu, false),
        GpuPresentationPlan::Software { warn: true }
    );
}

#[test]
fn surface_sources_reject_mismatched_kinds_without_panicking() {
    let html = SurfaceSource::HtmlPage {
        url: "file:///tmp/player.html",
    };
    assert_eq!(html.html_page_url(), Ok("file:///tmp/player.html"));
    assert!(html.direct_media().is_err());

    let media = SurfaceSource::Media {
        url: "http://127.0.0.1:3347/film.mp4",
        subtitle_url: Some("file:///tmp/film.srt"),
    };
    assert_eq!(
        media.direct_media(),
        Ok((
            "http://127.0.0.1:3347/film.mp4",
            Some("file:///tmp/film.srt"),
        ))
    );
    assert!(media.html_page_url().is_err());
    assert_eq!(
        SurfaceSource::Media {
            url: "file:///tmp/film.mp4",
            subtitle_url: None,
        }
        .direct_media(),
        Ok(("file:///tmp/film.mp4", None))
    );
}

#[test]
fn backend_capabilities_default_to_webview_html() {
    let backend = WebViewBackend::new();
    assert_eq!(backend.capabilities(), BackendCapabilities::webview());
    let capabilities = backend.capabilities();
    assert!(!capabilities.is_native_surface());
    for capability in [
        PlayerCapability::ExternalSubtitleFile,
        PlayerCapability::RichTrackMetadata,
        PlayerCapability::BackendChapters,
        PlayerCapability::MediaInfo,
        PlayerCapability::SubtitleTrackSelection,
        PlayerCapability::SecondarySubtitleTrack,
        PlayerCapability::SubtitleStyle,
        PlayerCapability::DirectSubtitleSources,
        PlayerCapability::SubtitleSearch,
        PlayerCapability::VideoAdjustments,
        PlayerCapability::AudioOutputDevice,
        PlayerCapability::AudioDelay,
        PlayerCapability::VolumeCeiling,
        PlayerCapability::ReplayGain,
        PlayerCapability::AudioChannelLayout,
        PlayerCapability::AudioPassthrough,
        PlayerCapability::ExternalAudioFile,
        PlayerCapability::AudioEffects,
        PlayerCapability::Screenshots,
        PlayerCapability::ScreenshotClipboard,
        PlayerCapability::StreamRecording,
        PlayerCapability::SleepTimer,
        PlayerCapability::Bookmarks,
    ] {
        assert!(
            !capabilities.supports(capability),
            "WebView must report {capability:?} unsupported"
        );
    }
    assert_eq!(
        capabilities.audio(),
        crate::state::player_ui_state::AudioCapabilities::default()
    );
    assert_eq!(
        capabilities.capture(),
        crate::services::playback::capture::CaptureCapabilities::default(),
        "WebView hides all capture controls"
    );
    assert_eq!(backend.surface_kind(), SurfaceKind::HtmlPage);
    assert!(!backend.uses_native_underlay());
}

#[test]
fn track_selection_keeps_primary_and_secondary_targets_distinct() {
    let track_id = TrackId(3);
    let primary = TrackSelection::Subtitle {
        track_id: Some(track_id),
    };
    let secondary = TrackSelection::SecondarySubtitle {
        track_id: Some(track_id),
    };
    assert_ne!(
        primary, secondary,
        "primary and secondary subtitle selectors are distinct"
    );
    assert!(matches!(
        TrackSelection::Audio { index: 0 },
        TrackSelection::Audio { .. }
    ));
}

#[test]
fn native_capabilities_report_the_native_feature_set() {
    let capabilities = BackendCapabilities::native();
    assert_eq!(capabilities.surface, SurfaceKind::DirectMedia);
    assert_eq!(capabilities.menu, MenuPresentation::GpuiPanel);
    assert!(capabilities.is_native_surface());
    for capability in [
        PlayerCapability::ExternalSubtitleFile,
        PlayerCapability::RichTrackMetadata,
        PlayerCapability::BackendChapters,
        PlayerCapability::MediaInfo,
        PlayerCapability::SubtitleTrackSelection,
        PlayerCapability::SecondarySubtitleTrack,
        PlayerCapability::SubtitleStyle,
        PlayerCapability::DirectSubtitleSources,
        PlayerCapability::SubtitleSearch,
        PlayerCapability::VideoAdjustments,
        PlayerCapability::AudioOutputDevice,
        PlayerCapability::AudioDelay,
        PlayerCapability::VolumeCeiling,
        PlayerCapability::ReplayGain,
        PlayerCapability::AudioChannelLayout,
        PlayerCapability::AudioPassthrough,
        PlayerCapability::ExternalAudioFile,
        PlayerCapability::AudioEffects,
        PlayerCapability::TimelinePreview,
        PlayerCapability::Screenshots,
        PlayerCapability::ScreenshotClipboard,
        PlayerCapability::StreamRecording,
        PlayerCapability::SleepTimer,
        PlayerCapability::Bookmarks,
    ] {
        assert!(
            capabilities.supports(capability),
            "native backend must report {capability:?} supported"
        );
    }
    assert_eq!(
        capabilities.audio(),
        crate::state::player_ui_state::AudioCapabilities::all()
    );
    assert_eq!(
        capabilities.capture(),
        crate::services::playback::capture::CaptureCapabilities::all()
    );
}

#[test]
fn shell_capabilities_map_each_backend_feature() {
    assert_eq!(
        BackendCapabilities::native().shell(),
        ShellCapabilities {
            sleep_timer: true,
            bookmarks: true,
        }
    );
    assert_eq!(
        BackendCapabilities::webview().shell(),
        ShellCapabilities::default(),
        "WebView supports neither shell feature"
    );
    let only_timer = BackendCapabilities {
        features: CapabilitySet(PlayerCapability::SleepTimer.bit()),
        ..BackendCapabilities::webview()
    }
    .shell();
    assert_eq!(
        only_timer,
        ShellCapabilities {
            sleep_timer: true,
            bookmarks: false,
        }
    );
    let only_bookmarks = BackendCapabilities {
        features: CapabilitySet(PlayerCapability::Bookmarks.bit()),
        ..BackendCapabilities::webview()
    }
    .shell();
    assert_eq!(
        only_bookmarks,
        ShellCapabilities {
            sleep_timer: false,
            bookmarks: true,
        }
    );
}

#[test]
fn webview_test_capability_override_keeps_html_surface_and_subtitle_mode() {
    let mut backend = WebViewBackend::new();
    backend.test_set_capabilities(BackendCapabilities::webview_with_direct_subtitles());
    let capabilities = backend.capabilities();
    assert_eq!(capabilities.surface, SurfaceKind::HtmlPage);
    assert_eq!(capabilities.menu, MenuPresentation::WebViewHtml);
    assert!(capabilities.supports(PlayerCapability::DirectSubtitleSources));
    assert!(!capabilities.supports(PlayerCapability::SubtitleTrackSelection));
    assert!(!capabilities.supports(PlayerCapability::SubtitleSearch));
    assert!(!capabilities.supports(PlayerCapability::VideoAdjustments));
    assert!(
        !capabilities.supports(PlayerCapability::TimelinePreview),
        "WebView capability fallback keeps the HTML text preview without GPUI frame cards"
    );
}

#[test]
fn select_player_backend_falls_back_to_webview_when_native_unavailable() {
    let backend = select_player_backend_with(true, PresentationMode::Auto, |_| {
        Err("libmpv missing".to_string())
    });
    assert_eq!(backend.capabilities(), BackendCapabilities::default());
    assert_eq!(backend.capabilities().menu, MenuPresentation::WebViewHtml);
    assert_eq!(backend.surface_kind(), SurfaceKind::HtmlPage);
    assert!(!backend.capabilities().is_native_surface());
    assert!(backend.surface_element().is_none());
}

#[test]
fn select_player_backend_skips_native_builder_when_not_requested() {
    let mut called = false;
    let backend = select_player_backend_with(false, PresentationMode::Auto, |_| {
        called = true;
        Err("should not be called".to_string())
    });
    assert!(
        !called,
        "WebView selection must not probe the native builder"
    );
    assert_eq!(backend.capabilities(), BackendCapabilities::default());
}

#[cfg(feature = "native-player")]
#[test]
fn select_player_backend_uses_native_backend_when_builder_succeeds() {
    let backend = select_player_backend_with(true, PresentationMode::Auto, |presentation| {
        Ok(Box::new(NativeBackend::new(presentation)) as Box<dyn PlayerBackend>)
    });
    assert_eq!(backend.capabilities().menu, MenuPresentation::GpuiPanel);
    assert_eq!(backend.surface_kind(), SurfaceKind::DirectMedia);
    assert!(
        backend
            .capabilities()
            .supports(PlayerCapability::ExternalSubtitleFile)
    );
    assert!(backend.capabilities().is_native_surface());
}

#[cfg(all(feature = "native-player", target_os = "linux"))]
#[test]
fn native_backend_selection_probe_matches_runtime_availability() {
    let available = native_player_available();
    let backend = select_player_backend(true, PresentationMode::Auto);
    let expected_menu = if available {
        MenuPresentation::GpuiPanel
    } else {
        MenuPresentation::WebViewHtml
    };
    assert_eq!(backend.capabilities().menu, expected_menu);
}

#[test]
fn webview_backend_test_accessors_start_unset() {
    let backend = WebViewBackend::new();
    assert_eq!(backend.test_last_seek_preview(), None);
    assert_eq!(backend.test_last_controls_inset(), None);
    assert_eq!(backend.test_last_menu_script(), None);
    assert_eq!(backend.test_last_subtitle_source(), None);
}

#[cfg(feature = "vistora-tests")]
#[test]
fn webview_audio_io_commands_are_harmless_noops() {
    let cx = gpui_kit::TestAppContext::single();
    cx.update(|cx| {
        let mut backend = WebViewBackend::new();
        backend.set_audio_device(
            &crate::state::player_ui_state::AudioOutputDeviceSelection::Named("pulse".to_string()),
            cx,
        );
        backend.set_volume_ceiling(200, cx);
        backend.set_replay_gain(crate::state::player_ui_state::ReplayGainMode::Album, cx);
        backend.set_audio_channels(
            crate::state::player_ui_state::AudioChannelLayout::Surround51,
            cx,
        );
        backend.set_audio_passthrough(crate::state::player_ui_state::AudioPassthrough::All, cx);
        backend.set_audio_delay(0.05, cx);
        backend.load_external_audio("/tmp/track.ac3", cx);
        backend.set_audio_effects(&crate::state::player_ui_state::AudioEffects::default(), cx);
        assert_eq!(backend.test_last_menu_script(), None);
    });
}

#[test]
fn webview_backend_defaults_and_surface_kind_are_stable() {
    let mut backend = WebViewBackend::new();
    assert!(!backend.is_mounted());
    assert!(backend.surface_element().is_none());
    assert_eq!(backend.build_outcome(), WebViewBuildOutcome::NotAttempted);
    assert_eq!(backend.surface_kind(), SurfaceKind::HtmlPage);
    assert!(backend.take_ipc_commands().is_none());
    backend.detach_surface();
    assert!(!backend.is_mounted());
    assert_eq!(backend.build_outcome(), WebViewBuildOutcome::NotAttempted);
}

#[test]
fn progressive_state_maps_snapshots_and_rejects_stale_tokens() {
    let mut state = ProgressiveState::new();
    let plain = snapshot_fixture(Some(4.0), 0, 1280.0, 1);
    assert_eq!(
        state
            .map_snapshot(&plain)
            .expect("no timeline passes the snapshot through")
            .position,
        Some(4.0)
    );

    state.install_timeline(progressive_timeline());
    assert!(state.awaiting_media());
    let mut segment = snapshot_fixture(Some(2.5), 0, 1280.0, 1);
    segment.ready_state = Some(4);
    let mapped = state
        .map_snapshot(&segment)
        .expect("matching source token maps through the timeline");
    assert_eq!(mapped.position, Some(2.5));
    assert_eq!(mapped.duration, Some(120.0));
    assert!(!state.awaiting_media());

    assert!(matches!(
        state.plan_seek(10.0),
        Some(ProgressiveSeekPlan::Restart { .. })
    ));
    assert_eq!(state.seek_generation(), Some(1));
    assert!(state.seek_is_current(1));
    assert!(
        state.map_snapshot(&segment).is_none(),
        "stale token is rejected after a progressive seek"
    );

    segment.source_token = 1;
    let mapped = state
        .map_snapshot(&segment)
        .expect("new source token maps through the seek base");
    assert_eq!(mapped.position, Some(12.5));
    assert_eq!(mapped.duration, Some(120.0));
}

#[test]
fn capabilities_report_native_and_webview_transport_limits() {
    let webview = BackendCapabilities::webview().transport();
    assert_eq!(
        webview.speed_range,
        crate::state::player_ui_state::SpeedRange::WEBVIEW
    );
    assert_eq!(webview.speed_range.max, 4.0);
    assert_eq!(webview.speed_range.presets().len(), 8);
    assert!(!webview.repeat_file);
    assert!(!webview.frame_step);
    assert!(!webview.shuttle);
    assert!(!webview.exact_seek);

    let native = BackendCapabilities::native().transport();
    assert_eq!(
        native.speed_range,
        crate::state::player_ui_state::SpeedRange::NATIVE
    );
    assert_eq!(native.speed_range.max, 16.0);
    assert_eq!(native.speed_range.min, 0.25);
    assert_eq!(native.speed_range.presets().len(), 10);
    assert!(native.repeat_file);
    assert!(native.frame_step);
    assert!(native.shuttle);
    assert!(native.exact_seek);
}
