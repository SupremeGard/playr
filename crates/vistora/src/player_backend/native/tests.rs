use super::super::PlayerLoopAction;
use std::time::{Duration, Instant};

use super::super::{
    BackendCapabilities, CaptureAction, CaptureOutcome, PlayerBackend, PlayerCapability,
    PlayerPrefsApply, PlayerStateDecode, PlayerStateDecodeRequest, PlayerStatePayload,
    PlayerStateResponse, PresentationMode, RecordingRequest, SurfaceKind, SurfaceSource,
    TrackSelection,
};
use super::NativeBackend;
use super::audio_effects::{
    AF_PROPERTY, PITCH_CORRECTION_PROPERTY, plan_audio_effects, plan_audio_effects_attempt,
};
use super::ffi::{
    Event, MPV_ERROR_AO_INIT_FAILED, MPV_ERROR_VO_INIT_FAILED, Mpv, NodeValue, RenderBuffer,
    SwRenderContext, UpdateWake, render_update_frame_flag,
};
use super::observed::{
    OBSERVED_PROPERTIES, ObservedProperties, observed_video_rotation, parse_audio_device_list,
    parse_tracks, rotation_from_track_list, rotation_from_video_params,
};
use super::render::{
    DecodeMode, FrameFreshness, FrameMailbox, FrameSignalReceiver, FrameUploadOutcome, HWDEC_ENV,
    INITIAL_REQUIRED_GENERATION, PublishOutcome, RenderBackend, SourceFence,
    create_sw_render_context, decode_mode_from_override, decode_mode_with_override,
    force_opaque_alpha, frame_signal_channel, gpu_decode_mode_default, next_required_generation,
    platform_decode_mode_default,
};
use super::rotation::{Rotation, RotationMechanism, RotationPlan};
use super::session::{
    FatalSlot, NativeCommand, NativeFailure, NativeObservations, NativeSource,
    SECONDARY_SUB_SCALE_PROPERTY, SessionConfig, SessionHandle, TrackPropertyChange,
    ass_override_value, buffered_value, capture_frame_command, create_mpv, error_code_for_mpv,
    external_audio_add_args, failure_payload_json, finalize_screenshot_file, frame_step_command,
    loop_file_value, loop_properties, mpv_log_level_is_warn, mpv_volume_to_fraction,
    mpv_volume_to_fraction_with_ceiling, recording_failure_log, rgba_to_mpv_color,
    seek_command_args, seek_target_secs, speed_to_mpv, start_stream_recording,
    stop_stream_recording, subtitle_add_args, subtitle_delay_value, subtitle_margin_for_inset,
    subtitle_position_value, subtitle_scale_for_percent, subtitle_source_path,
    subtitle_style_properties, subtitle_style_properties_for_mpv, summarize_track_list,
    supports_secondary_sub_scale, track_selection_change, volume_to_mpv,
    volume_to_mpv_with_ceiling,
};
use super::sizing::{FrameLayout, RenderTargetSize, TargetSizeError};
use super::video_adjust::{
    HIGH_QUALITY_CSCALE_SCALER, HIGH_QUALITY_DSCALE_SCALER, HIGH_QUALITY_SCALE_SCALER,
    VideoPlanOutcome, decode_mode_for_video_plan, plan_video_adjustments, plan_video_attempt,
    reconcile_video_plan_attempt,
};
use crate::player_snapshot::PlayerSnapshot;
use crate::services::diagnostics_service::WebViewBuildOutcome;
use crate::services::playback::capture::{self, ScreenshotFormat};
use crate::services::playback::player_preferences::{Equalizer, StereoMode};
use crate::services::remux_service::RemuxInput;
use crate::services::remux_service::StreamMetadata;
use crate::services::remux_service::hardware::GpuBackend;
use crate::services::remux_service::progressive::{
    ProgressiveOptions, ProgressivePlan, ProgressiveSeekPlan, ProgressiveTimeline,
};
use crate::state::player_ui_state::{
    AspectRatio, AudioEffects, BackendRecordingOutcomeStatus, BackendRecordingState, ChapterUi,
    CropPreset, DeinterlaceMode, FlipMode, FrameStepDirection, MediaInfo, PlayerTrack, RepeatMode,
    Rotation as VideoRotation, SeekMode, TrackId, TrackKind, VideoAdjustments, ZoomMode,
};

fn decoded_snapshot(decode: PlayerStateDecode) -> PlayerSnapshot {
    match decode {
        PlayerStateDecode::Snapshot(snapshot) => *snapshot,
        PlayerStateDecode::StaleSession => panic!("expected snapshot, got stale session"),
        PlayerStateDecode::StaleProgressive => {
            panic!("expected snapshot, got stale progressive source")
        }
    }
}

fn decode_payload(
    backend: &mut NativeBackend,
    payload: Option<PlayerStatePayload>,
) -> PlayerStateDecode {
    backend.decode_state(PlayerStateDecodeRequest {
        session_current: true,
        response: PlayerStateResponse::Poll(payload),
    })
}

fn track_node(kind: &str, id: i64) -> NodeValue {
    NodeValue::Map(vec![
        ("type".to_string(), NodeValue::String(kind.to_string())),
        ("id".to_string(), NodeValue::Int(id)),
    ])
}

#[expect(
    clippy::too_many_lines,
    reason = "one fixture reports every native observed field including subtitle tracks"
)]
fn full_observations() -> NativeObservations {
    NativeObservations {
        source_token: 4,
        file_loaded: true,
        position: Some(12.5),
        duration: Some(100.0),
        paused: Some(false),
        paused_for_cache: false,
        video_width: Some(1920.0),
        video_tracks: 1,
        audio_count: 2,
        audio_active: Some(1),
        subtitle_count: 2,
        subtitle_active: Some(1),
        secondary_subtitle_id: Some(5),
        subtitle_visible: Some(false),
        volume: Some(volume_to_mpv(0.8)),
        volume_ceiling_percent: 100,
        muted: Some(false),
        audio_device: Some(crate::state::player_ui_state::AudioOutputDeviceSelection::Auto),
        audio_devices: Some(vec![crate::state::player_ui_state::AudioOutputDevice {
            name: "auto".to_string(),
            description: "Autoselect".to_string(),
            driver: None,
        }]),
        volume_max: Some(100.0),
        replaygain: Some("no".to_string()),
        audio_channels: Some("auto".to_string()),
        audio_spdif: Some("ac3".to_string()),
        audio_delay_secs: Some(0.0),
        ended: false,
        speed: Some(1.5),
        error: None,
        tracks: Some(vec![
            PlayerTrack {
                id: TrackId(1),
                kind: TrackKind::Video,
                title: Some("Main".to_string()),
                language: None,
                codec: Some("h264".to_string()),
                external_path: None,
                rotation: Some(90),
                width: Some(1920),
                height: Some(1080),
                albumart: false,
                selected: true,
            },
            PlayerTrack {
                id: TrackId(2),
                kind: TrackKind::Audio,
                title: Some("Commentary".to_string()),
                language: Some("eng".to_string()),
                codec: Some("ac3".to_string()),
                external_path: Some("/tmp/commentary.ac3".to_string()),
                rotation: None,
                width: None,
                height: None,
                albumart: false,
                selected: true,
            },
            PlayerTrack {
                id: TrackId(5),
                kind: TrackKind::Subtitle,
                title: Some("English".to_string()),
                language: Some("eng".to_string()),
                codec: Some("subrip".to_string()),
                external_path: None,
                rotation: None,
                width: None,
                height: None,
                albumart: false,
                selected: false,
            },
            PlayerTrack {
                id: TrackId(6),
                kind: TrackKind::Subtitle,
                title: Some("English SDH".to_string()),
                language: Some("eng".to_string()),
                codec: Some("ass".to_string()),
                external_path: None,
                rotation: None,
                width: None,
                height: None,
                albumart: false,
                selected: true,
            },
        ]),
        chapters: Some(vec![
            ChapterUi {
                start_secs: 0.0,
                title: "Opening".to_string(),
            },
            ChapterUi {
                start_secs: 30.0,
                title: "Part Two".to_string(),
            },
        ]),
        recording: BackendRecordingState::default(),
        media_info: Some(MediaInfo {
            container: Some("matroska,webm".to_string()),
            file_size_bytes: Some(2_147_483_648),
            video_codec: Some("h264".to_string()),
            video_width: Some(1920),
            video_height: Some(1080),
            video_fps: Some(23.976),
            video_fps_estimated: Some(23.976),
            video_bitrate_bps: Some(8_000_000),
            video_pixel_format: Some("yuv420p".to_string()),
            video_color_matrix: Some("bt709".to_string()),
            video_color_transfer: Some("bt709".to_string()),
            video_color_primaries: Some("bt709".to_string()),
            video_color_range: Some("tv".to_string()),
            video_decoder: Some("h264".to_string()),
            video_hwdec: Some("vaapi".to_string()),
            audio_codec: Some("aac".to_string()),
            audio_channels: Some(6),
            audio_channel_layout: Some("5.1".to_string()),
            audio_sample_rate: Some(48_000),
            audio_bitrate_bps: Some(384_000),
            dropped_frames: Some(2),
            decoder_dropped_frames: Some(1),
            buffered_secs: Some(8.0),
            cache_paused: Some(false),
            av_sync_secs: Some(-0.012),
        }),
    }
}

#[test]
fn native_observations_map_into_player_snapshot_fields() {
    let mut backend = NativeBackend::new(PresentationMode::Auto);
    let payload = PlayerStatePayload::new(full_observations().payload_json());
    let snapshot = decoded_snapshot(decode_payload(&mut backend, Some(payload)));
    assert_eq!(snapshot.source_token, 4);
    assert_eq!(snapshot.ready_state, Some(4));
    assert_eq!(snapshot.position, Some(12.5));
    assert_eq!(snapshot.duration, Some(100.0));
    assert_eq!(snapshot.paused, Some(false));
    assert_eq!(
        snapshot.buffered,
        Some(14.5),
        "not paused-for-cache must clear the shell spinner"
    );
    assert_eq!(snapshot.error_code, 0);
    assert_eq!(snapshot.error_message, "");
    assert_eq!(snapshot.video_width, 1920.0);
    assert_eq!(snapshot.video_tracks, 1);
    assert_eq!(snapshot.audio_count, Some(2));
    assert_eq!(snapshot.audio_active, Some(1));
    assert_eq!(snapshot.subtitle_count, Some(2));
    assert_eq!(snapshot.subtitle_active, Some(1));
    assert_eq!(
        snapshot.secondary_subtitle,
        crate::player_snapshot::SecondarySubtitleSnapshot::Active(TrackId(5))
    );
    assert_eq!(snapshot.subtitle_available, Some(true));
    assert_eq!(snapshot.subtitle_visible, Some(false));
    assert!(
        snapshot
            .volume
            .is_some_and(|volume| (volume - 0.8).abs() < 0.0001),
        "volume maps from mpv 0..100 to 0..1: {:?}",
        snapshot.volume
    );
    assert_eq!(snapshot.muted, Some(false));
    assert_eq!(snapshot.ended, Some(false));
    assert_eq!(snapshot.rate, Some(1.5));
    assert_eq!(snapshot.idle_ms, None);
    let tracks = snapshot.tracks.as_deref().expect("rich tracks parsed");
    assert_eq!(tracks.len(), 4);
    assert_eq!(tracks[0].rotation, Some(90));
    assert_eq!(tracks[1].title.as_deref(), Some("Commentary"));
    assert_eq!(
        tracks[1].external_path.as_deref(),
        Some("/tmp/commentary.ac3")
    );
    assert_eq!(tracks[2].kind, TrackKind::Subtitle);
    assert_eq!(tracks[2].codec.as_deref(), Some("subrip"));
    assert!(!tracks[2].selected);
    assert_eq!(tracks[3].kind, TrackKind::Subtitle);
    assert_eq!(tracks[3].codec.as_deref(), Some("ass"));
    assert!(tracks[3].selected);
    assert_eq!(
        snapshot.chapters.as_deref(),
        Some(
            &[
                ChapterUi {
                    start_secs: 0.0,
                    title: "Opening".to_string(),
                },
                ChapterUi {
                    start_secs: 30.0,
                    title: "Part Two".to_string(),
                },
            ][..]
        )
    );
    let media = snapshot.media_info.as_ref().expect("media info parsed");
    assert_eq!(media.container.as_deref(), Some("matroska,webm"));
    assert_eq!(media.file_size_bytes, Some(2_147_483_648));
    assert_eq!(media.video_codec.as_deref(), Some("h264"));
    assert_eq!(media.video_width, Some(1920));
    assert_eq!(media.video_fps_estimated, Some(23.976));
    assert_eq!(media.audio_channels, Some(6));
    assert_eq!(media.audio_channel_layout.as_deref(), Some("5.1"));
    assert_eq!(media.video_decoder.as_deref(), Some("h264"));
    assert_eq!(media.video_hwdec.as_deref(), Some("vaapi"));
    assert_eq!(media.cache_paused, Some(false));

    let mut paused_for_cache = full_observations();
    paused_for_cache.paused_for_cache = true;
    let snapshot = decoded_snapshot(decode_payload(
        &mut backend,
        Some(PlayerStatePayload::new(paused_for_cache.payload_json())),
    ));
    assert_eq!(
        snapshot.buffered,
        Some(12.5),
        "paused-for-cache stays at or below position"
    );
    assert_eq!(buffered_value(Some(-3.0), false), Some(2.0));
    assert_eq!(buffered_value(Some(-3.0), true), Some(0.0));
    assert_eq!(buffered_value(None, false), None);
    assert_eq!(buffered_value(Some(f64::NAN), false), None);
}

#[test]
fn native_decode_maps_load_and_fatal_failures() {
    let mut backend = NativeBackend::new(PresentationMode::Auto);
    let mut observations = full_observations();
    observations.file_loaded = false;
    observations.error = Some(NativeFailure::media_load("load failed"));
    let snapshot = decoded_snapshot(decode_payload(
        &mut backend,
        Some(PlayerStatePayload::new(observations.payload_json())),
    ));
    assert_eq!(snapshot.ready_state, Some(0));
    assert_eq!(snapshot.error_code, 4);
    assert_eq!(snapshot.error_message, "load failed");

    let mut fatal = full_observations();
    fatal.error = Some(NativeFailure::decoder_init("renderer failed"));
    let snapshot = decoded_snapshot(decode_payload(
        &mut backend,
        Some(PlayerStatePayload::new(fatal.payload_json())),
    ));
    assert_eq!(snapshot.error_code, 3);
    assert_eq!(snapshot.error_message, "renderer failed");

    let payload = failure_payload_json(7, 3, "init failed");
    let snapshot = decoded_snapshot(decode_payload(
        &mut backend,
        Some(PlayerStatePayload::new(payload)),
    ));
    assert_eq!(snapshot.source_token, 7);
    assert_eq!(snapshot.error_code, 3);
    assert_eq!(snapshot.error_message, "init failed");
}

#[test]
fn native_decode_rejects_stale_session_and_progressive_tokens() {
    let mut backend = NativeBackend::new(PresentationMode::Auto);
    let stale_session = backend.decode_state(PlayerStateDecodeRequest {
        session_current: false,
        response: PlayerStateResponse::Poll(None),
    });
    assert!(matches!(stale_session, PlayerStateDecode::StaleSession));

    let timeline = ProgressiveTimeline::new(
        RemuxInput::Url("http://127.0.0.1:1/never.mkv".to_string()),
        ProgressivePlan::CopyH264,
        ProgressiveOptions::default(),
        GpuBackend::Cpu,
        StreamMetadata {
            duration_secs: Some(120.0),
            ..StreamMetadata::default()
        },
    );
    backend.install_progressive_timeline(timeline);
    assert!(matches!(
        backend.plan_progressive_seek(10.0),
        Some(ProgressiveSeekPlan::Restart { .. })
    ));
    let observations = full_observations();
    let stale = decode_payload(
        &mut backend,
        Some(PlayerStatePayload::new(observations.payload_json())),
    );
    assert!(matches!(stale, PlayerStateDecode::StaleProgressive));

    let mut mapped = observations;
    mapped.source_token = 1;
    mapped.position = Some(2.5);
    let snapshot = decoded_snapshot(decode_payload(
        &mut backend,
        Some(PlayerStatePayload::new(mapped.payload_json())),
    ));
    assert_eq!(snapshot.position, Some(12.5));
    assert_eq!(snapshot.duration, Some(120.0));
}

#[test]
fn native_malformed_and_missing_payloads_use_empty_fallback() {
    let mut backend = NativeBackend::new(PresentationMode::Auto);
    for payload in [
        None,
        Some(PlayerStatePayload::new("not json".to_string())),
        Some(PlayerStatePayload::new("[]".to_string())),
    ] {
        let snapshot = decoded_snapshot(decode_payload(&mut backend, payload));
        assert_eq!(snapshot.position, None);
        assert_eq!(snapshot.duration, None);
        assert_eq!(snapshot.source_token, 0);
        assert_eq!(snapshot.video_tracks, -1);
        assert_eq!(snapshot.audio_count, None);
    }
}

#[test]
fn native_observations_payload_reports_subtitle_track_fields() {
    let payload: serde_json::Value = serde_json::from_str(&full_observations().payload_json())
        .expect("native payload is valid JSON");
    assert_eq!(payload["sc"], 2);
    assert_eq!(payload["sa"], 1);
    assert_eq!(payload["ssid"], 5);
    assert_eq!(payload["subEnabled"], false);
    let tracks = payload["tracks"].as_array().expect("tracks array");
    assert_eq!(tracks.len(), 4);
    assert_eq!(tracks[3]["kind"], "subtitle");
    assert_eq!(tracks[3]["codec"], "ass");
    assert_eq!(tracks[3]["selected"], true);

    let unknown = NativeObservations::default();
    let payload: serde_json::Value =
        serde_json::from_str(&unknown.payload_json()).expect("default payload is valid JSON");
    assert_eq!(payload["sc"], 0);
    assert_eq!(payload["sa"], -1);
    assert_eq!(payload["ssid"], serde_json::Value::Null);
    assert!(payload["subEnabled"].is_null());
}

#[test]
fn track_summary_counts_video_audio_and_maps_active_index() {
    let node = NodeValue::Array(vec![
        track_node("video", 1),
        track_node("audio", 2),
        track_node("sub", 3),
        track_node("audio", 4),
    ]);
    let summary = summarize_track_list(Some(&node), Some(4), Some(3));
    assert_eq!(summary.video_count, 1);
    assert_eq!(summary.audio_count, 2);
    assert_eq!(summary.audio_active, Some(1));
    assert_eq!(summary.audio_ids, vec![2, 4]);
    assert_eq!(summary.subtitle_count, 1);
    assert_eq!(summary.subtitle_active, Some(0));
    assert_eq!(summary.subtitle_ids, vec![3]);

    let unknown = summarize_track_list(None, Some(1), Some(3));
    assert_eq!(unknown.video_count, -1);
    assert_eq!(unknown.audio_count, -1);
    assert_eq!(unknown.audio_active, None);
    assert_eq!(unknown.subtitle_count, -1);
    assert_eq!(unknown.subtitle_active, None);
    let empty = summarize_track_list(Some(&NodeValue::Array(Vec::new())), Some(1), Some(3));
    assert_eq!(empty.video_count, 0);
    assert_eq!(empty.audio_count, 0);
    assert_eq!(empty.audio_active, None);
    assert_eq!(empty.subtitle_count, 0);
    assert_eq!(empty.subtitle_active, None);
}

#[test]
fn track_summary_caps_track_list_work() {
    let tracks: Vec<NodeValue> = (0..100).map(|id| track_node("audio", id)).collect();
    let node = NodeValue::Array(tracks);
    let summary = summarize_track_list(Some(&node), Some(1), None);
    assert_eq!(summary.audio_count, 64);
    assert_eq!(summary.audio_ids.len(), 64);
    assert_eq!(summary.audio_active, Some(1));

    let subtitles: Vec<NodeValue> = (0..100).map(|id| track_node("sub", id)).collect();
    let node = NodeValue::Array(subtitles);
    let summary = summarize_track_list(Some(&node), None, Some(7));
    assert_eq!(summary.subtitle_count, 64);
    assert_eq!(summary.subtitle_ids.len(), 64);
    assert_eq!(summary.subtitle_active, Some(7));
}

#[test]
fn subtitle_source_helpers_map_local_urls_and_build_sub_add_arguments() {
    assert_eq!(
        subtitle_source_path("file:///tmp/film%20one.en.srt").as_deref(),
        Some("/tmp/film one.en.srt")
    );
    assert_eq!(
        subtitle_source_path("https://example.com/subs/film.en.vtt").as_deref(),
        Some("https://example.com/subs/film.en.vtt")
    );
    assert_eq!(subtitle_source_path("   "), None);
    assert_eq!(
        subtitle_add_args("/tmp/film one.en.srt"),
        ["sub-add", "/tmp/film one.en.srt", "select"]
    );
    assert_eq!(super::session::SUBTITLE_REMOVE_ARGS, ["sub-remove"]);
}

#[test]
fn native_media_route_shapes_map_to_local_paths_or_remote_urls() {
    use crate::services::stream_format_service::{file_url_for_path, mpv_source_path};

    for path in [
        "/films/Film.mp4",
        "/tmp/playr-remux/Film.mp4",
        "/films/Show HEVC.mkv",
        "/films/Stream.m3u8",
    ] {
        let url = file_url_for_path(path);
        assert_eq!(mpv_source_path(&url), path, "local route {path}");
        let source = SurfaceSource::Media {
            url: &url,
            subtitle_url: None,
        };
        assert_eq!(
            source.direct_media(),
            Ok((url.as_str(), None)),
            "native surface accepts local route {path}"
        );
    }
    for url in [
        "http://127.0.0.1:3347/proxy/film.mp4",
        "https://example.com/live/master.m3u8",
        "https://example.com/film.mkv",
    ] {
        assert_eq!(mpv_source_path(url), url, "remote route {url}");
        let source = SurfaceSource::Media {
            url,
            subtitle_url: None,
        };
        assert_eq!(
            source.direct_media(),
            Ok((url, None)),
            "native surface accepts remote route {url}"
        );
    }
}

#[test]
fn mpv_library_loader_reports_all_missing_candidates_without_panicking() {
    use super::library::MpvLibrary;
    use std::path::PathBuf;

    let candidates = [
        PathBuf::from("/missing/libmpv.so.2"),
        PathBuf::from("/missing/libmpv.so.1"),
    ];
    let error = MpvLibrary::load_paths(&candidates, |path| {
        Err(format!("{} is unavailable", path.display()))
    })
    .expect_err("missing libraries must fail");
    assert!(error.contains("/missing/libmpv.so.2"), "{error}");
    assert!(error.contains("/missing/libmpv.so.1"), "{error}");
    assert!(error.contains("could not load libmpv"), "{error}");
    assert!(
        MpvLibrary::load_paths(&[], |_| Err("unused".to_string())).is_err(),
        "an empty candidate list fails without loading"
    );
}

#[test]
fn native_error_codes_map_init_and_load_failures() {
    assert_eq!(error_code_for_mpv(MPV_ERROR_AO_INIT_FAILED), 3);
    assert_eq!(error_code_for_mpv(MPV_ERROR_VO_INIT_FAILED), 3);
    assert_eq!(error_code_for_mpv(-13), 4);
    assert_eq!(error_code_for_mpv(-17), 4);
    assert_eq!(
        NativeFailure::from_mpv_error(MPV_ERROR_VO_INIT_FAILED).code,
        3
    );
    assert_eq!(NativeFailure::from_mpv_error(-13).code, 4);
}

#[test]
fn native_conversion_helpers_clamp_and_map() {
    let mpv_08 = volume_to_mpv(0.8);
    assert!((mpv_08 - 92.8318).abs() < 0.001);
    assert!((mpv_volume_to_fraction(mpv_08) - 0.8).abs() < 0.0001);
    assert!((volume_to_mpv(0.5) - 79.370_052_6).abs() < 0.0001);
    assert!((volume_to_mpv(1.0) - 100.0).abs() < f64::EPSILON);
    assert_eq!(volume_to_mpv(2.0), 100.0);
    assert_eq!(volume_to_mpv(-1.0), 0.0);
    assert_eq!(volume_to_mpv(f32::NAN), 0.0);

    assert!((mpv_volume_to_fraction(100.0) - 1.0).abs() < f64::EPSILON);
    assert!((mpv_volume_to_fraction(50.0) - 0.125).abs() < f64::EPSILON);
    assert!((mpv_volume_to_fraction(80.0) - 0.512).abs() < 0.0001);
    assert_eq!(mpv_volume_to_fraction(150.0), 1.0);
    assert_eq!(mpv_volume_to_fraction(0.0), 0.0);
    assert_eq!(mpv_volume_to_fraction(-10.0), 0.0);
    assert_eq!(mpv_volume_to_fraction(f64::NAN), 0.0);
    assert_eq!(mpv_volume_to_fraction(f64::INFINITY), 0.0);

    assert_eq!(speed_to_mpv(1.5), 1.5);
    assert_eq!(speed_to_mpv(10.0), 10.0);
    assert_eq!(speed_to_mpv(16.0), 16.0);
    assert_eq!(speed_to_mpv(20.0), 16.0);
    assert_eq!(speed_to_mpv(0.1), 0.25);
    assert_eq!(speed_to_mpv(f32::NAN), 1.0);
    assert_eq!(loop_file_value(RepeatMode::Off), "no");
    assert_eq!(loop_file_value(RepeatMode::File), "inf");
    assert_eq!(
        frame_step_command(FrameStepDirection::Back),
        "frame-back-step"
    );
    assert_eq!(
        frame_step_command(FrameStepDirection::Forward),
        "frame-step"
    );
    assert_eq!(
        seek_command_args(12.5, SeekMode::Keyframe),
        Some([
            "seek".to_string(),
            "12.5".to_string(),
            "absolute".to_string(),
        ])
    );
    assert_eq!(
        seek_command_args(12.5, SeekMode::Exact),
        Some([
            "seek".to_string(),
            "12.5".to_string(),
            "absolute+exact".to_string(),
        ])
    );
    assert_eq!(
        seek_command_args(-3.0, SeekMode::Exact).map(|args| args[1].clone()),
        Some("0".to_string())
    );
    assert_eq!(seek_command_args(f64::INFINITY, SeekMode::Exact), None);

    assert_eq!(subtitle_scale_for_percent(125), 1.25);
    assert_eq!(subtitle_scale_for_percent(10), 0.5);
    assert_eq!(subtitle_scale_for_percent(999), 3.0);
    assert_eq!(subtitle_delay_value(12.0), Some(10.0));
    assert_eq!(subtitle_delay_value(-12.0), Some(-10.0));
    assert_eq!(subtitle_delay_value(0.26), Some(0.3));
    assert_eq!(subtitle_delay_value(-0.04), Some(0.0));
    assert_eq!(subtitle_delay_value(f64::NAN), None);
    assert_eq!(subtitle_margin_for_inset(0.0), 34);
    assert_eq!(subtitle_margin_for_inset(112.5), 147);
    assert_eq!(subtitle_margin_for_inset(-10.0), 34);
    assert_eq!(subtitle_margin_for_inset(1_000.0), 634);
    assert_eq!(subtitle_margin_for_inset(f32::NAN), 34);
    assert_eq!(seek_target_secs(-5.0), Some(0.0));
    assert_eq!(seek_target_secs(12.5), Some(12.5));
    assert_eq!(seek_target_secs(f64::INFINITY), None);

    let set = loop_properties(PlayerLoopAction::Set {
        a: Some(10.0),
        b: Some(20.0),
    });
    assert_eq!(set.a, Some(10.0));
    assert_eq!(set.b, Some(20.0));
    let clear = loop_properties(PlayerLoopAction::Clear);
    assert_eq!(clear.a, None);
    assert_eq!(clear.b, None);
    let inverted = loop_properties(PlayerLoopAction::Set {
        a: Some(10.0),
        b: Some(5.0),
    });
    assert_eq!(inverted.a, Some(10.0));
    assert_eq!(inverted.b, None);
    let invalid = loop_properties(PlayerLoopAction::Set {
        a: Some(f64::NAN),
        b: Some(-3.0),
    });
    assert_eq!(invalid.a, None);
    assert_eq!(invalid.b, Some(0.0));
}

#[test]
fn native_backend_defaults_and_source_mismatch_are_safe() {
    let mut backend = NativeBackend::new(PresentationMode::Auto);
    assert!(!backend.is_mounted());
    assert!(backend.surface_element().is_none());
    assert_eq!(backend.build_outcome(), WebViewBuildOutcome::NotAttempted);
    assert_eq!(backend.surface_kind(), SurfaceKind::DirectMedia);
    assert_eq!(backend.capabilities(), BackendCapabilities::native());
    let capabilities = backend.capabilities();
    assert!(capabilities.is_native_surface());
    assert!(capabilities.supports(PlayerCapability::ExternalSubtitleFile));
    assert!(capabilities.supports(PlayerCapability::RichTrackMetadata));
    assert!(capabilities.supports(PlayerCapability::BackendChapters));
    assert!(capabilities.supports(PlayerCapability::MediaInfo));
    assert!(capabilities.supports(PlayerCapability::SubtitleTrackSelection));
    assert!(capabilities.supports(PlayerCapability::SecondarySubtitleTrack));
    assert!(capabilities.supports(PlayerCapability::SubtitleStyle));
    assert!(capabilities.supports(PlayerCapability::DirectSubtitleSources));
    assert!(capabilities.supports(PlayerCapability::SubtitleSearch));
    assert!(capabilities.supports(PlayerCapability::AudioEffects));
    assert!(capabilities.supports(PlayerCapability::Screenshots));
    assert!(capabilities.supports(PlayerCapability::ScreenshotClipboard));
    assert!(capabilities.supports(PlayerCapability::StreamRecording));
    assert!(capabilities.supports(PlayerCapability::SleepTimer));
    assert!(capabilities.supports(PlayerCapability::Bookmarks));
    assert!(backend.take_ipc_commands().is_none());
    assert!(backend.request_state_poll().is_none());
    assert!(
        backend.capture(CaptureAction::StopRecording).is_none(),
        "capture is unavailable before a native session exists"
    );
    assert!(matches!(
        SurfaceSource::HtmlPage {
            url: "file:///tmp/page.html"
        }
        .direct_media(),
        Err(error) if error.contains("direct media")
    ));
    let mut defaulted = NativeBackend::default();
    defaulted.detach_surface();
    assert!(!defaulted.is_mounted());
}

#[test]
fn native_observation_payload_carries_inspector_fields() {
    let payload: serde_json::Value = serde_json::from_str(&full_observations().payload_json())
        .expect("native payload is valid JSON");
    assert_eq!(payload["media"]["file_size_bytes"], 2_147_483_648_u64);
    assert_eq!(payload["media"]["video_fps_estimated"], 23.976);
    assert_eq!(payload["media"]["video_decoder"], "h264");
    assert_eq!(payload["media"]["video_hwdec"], "vaapi");
    assert_eq!(payload["media"]["audio_channel_layout"], "5.1");
    assert_eq!(payload["media"]["cache_paused"], false);
    assert_eq!(
        payload["recording"]["active"], false,
        "recording state rides the snapshot"
    );
    assert!(OBSERVED_PROPERTIES.contains(&"file-size"));
    assert!(OBSERVED_PROPERTIES.contains(&"estimated-vf-fps"));
}

#[test]
fn render_buffer_is_zeroed_aligned_and_rejects_invalid_arguments() {
    for align in [1_usize, 8, 64, 128] {
        let mut buffer = RenderBuffer::new_zeroed(100, align).expect("valid aligned buffer");
        assert_eq!(buffer.len(), 100);
        assert!(
            buffer.as_slice().iter().all(|byte| *byte == 0),
            "new render buffer must be zeroed"
        );
        assert_eq!(buffer.as_mut_slice().len(), 100);
        assert!(
            buffer.as_mut_ptr().addr().is_multiple_of(align),
            "buffer pointer must satisfy {align}-byte alignment"
        );
    }
    assert!(RenderBuffer::new_zeroed(0, 64).is_err());
    assert!(RenderBuffer::new_zeroed(usize::MAX, 64).is_err());
    for align in [0_usize, 3, 6, 96] {
        assert!(
            RenderBuffer::new_zeroed(16, align).is_err(),
            "alignment {align} must be rejected"
        );
    }
}

#[test]
fn force_opaque_alpha_sets_alpha_and_preserves_rgb() {
    let mut partial = [1_u8, 2, 3, 0, 4, 5, 6, 7, 8];
    force_opaque_alpha(&mut partial);
    assert_eq!(partial, [1, 2, 3, 255, 4, 5, 6, 255, 8]);

    let mut pixels = vec![0xAB_u8; FrameLayout::fallback().frame_bytes()];
    force_opaque_alpha(&mut pixels);
    assert!(
        pixels.as_chunks::<4>().0.iter().all(|pixel| {
            pixel[0] == 0xAB && pixel[1] == 0xAB && pixel[2] == 0xAB && pixel[3] == 255
        }),
        "every pixel keeps RGB and gets alpha 255"
    );
}

fn small_layout(width: u32, height: u32) -> FrameLayout {
    FrameLayout::new(RenderTargetSize::try_new(width, height).expect("positive test target"))
        .expect("test layout fits")
}

#[test]
fn native_frame_mailbox_preserves_buffer_and_rejects_wrong_size() {
    let mailbox = FrameMailbox::new();
    let layout = mailbox.layout();
    let mut first = mailbox.acquire_frame().expect("first buffer");
    let first_generation = first.generation;
    let first_layout = first.layout;
    let first_ptr = first.buffer.as_slice().as_ptr();
    assert_eq!(first.buffer.len(), layout.frame_bytes());
    {
        let bytes = first.buffer.as_mut_slice();
        bytes[0] = 7;
        bytes[1] = 8;
        bytes[2] = 9;
        bytes[3] = 0;
        bytes[layout.frame_bytes() - 4] = 11;
    }

    let small = RenderBuffer::new_zeroed(4, 64).expect("small buffer");
    assert_eq!(
        mailbox.publish(first_generation, 1, first_layout, small),
        Err(format!(
            "native video frame is 4 bytes, expected {}",
            layout.frame_bytes()
        ))
    );
    assert!(mailbox.take_latest_after(0).is_none());

    assert_eq!(
        mailbox
            .publish(first_generation, 5, first_layout, first.buffer)
            .expect("full-size frame publishes"),
        PublishOutcome::Accepted
    );
    let snapshot = mailbox
        .take_latest_after(0)
        .expect("latest frame is available");
    assert_eq!(snapshot.seq, 5);
    assert_eq!(snapshot.generation, first_generation);
    assert_eq!(snapshot.layout, layout);
    assert_eq!(snapshot.pixels.len(), layout.frame_bytes());
    assert_eq!(
        snapshot.pixels.as_slice().as_ptr(),
        first_ptr,
        "mailbox must hand off the same buffer without copying"
    );
    let pixels = snapshot.pixels.as_slice();
    assert_eq!(pixels[0], 7);
    assert_eq!(pixels[1], 8);
    assert_eq!(pixels[2], 9);
    assert_eq!(pixels[3], 0, "mailbox must not rewrite alpha");
    assert_eq!(pixels[layout.frame_bytes() - 4], 11);
}

#[test]
fn native_frame_mailbox_publishes_latest_and_recycles_buffers() {
    let mailbox = FrameMailbox::new();
    let layout = mailbox.layout();
    let first = mailbox.acquire_frame().expect("first buffer");
    let first_ptr = first.buffer.as_slice().as_ptr();
    mailbox
        .publish(first.generation, 1, first.layout, first.buffer)
        .expect("first frame publishes");

    let second = mailbox.acquire_frame().expect("second buffer");
    let second_ptr = second.buffer.as_slice().as_ptr();
    assert_ne!(second_ptr, first_ptr, "latest frame stays owned by mailbox");
    mailbox
        .publish(second.generation, 2, second.layout, second.buffer)
        .expect("second frame publishes");

    let replaced = mailbox.acquire_frame().expect("replaced buffer");
    assert_eq!(
        replaced.buffer.as_slice().as_ptr(),
        first_ptr,
        "replaced latest buffer returns to spare"
    );
    mailbox.recycle(replaced.buffer);
    assert_eq!(replaced.layout, layout);

    let latest = mailbox
        .take_latest_after(1)
        .expect("newer frame is delivered");
    assert_eq!(latest.seq, 2, "latest frame wins");
    assert_eq!(latest.pixels.as_slice().as_ptr(), second_ptr);
    mailbox.recycle(latest.pixels);

    let reused = mailbox.acquire_frame().expect("reused buffer");
    assert_eq!(
        reused.buffer.as_slice().as_ptr(),
        second_ptr,
        "recycled foreground buffer is reused"
    );
}

#[test]
fn native_frame_mailbox_skips_and_recycles_stale_snapshots() {
    let mailbox = FrameMailbox::new();
    let layout = mailbox.layout();
    let buffer = mailbox.acquire_frame().expect("buffer");
    let buffer_ptr = buffer.buffer.as_slice().as_ptr();
    mailbox
        .publish(buffer.generation, 5, buffer.layout, buffer.buffer)
        .expect("frame publishes");

    assert!(
        mailbox.take_latest_after(5).is_none(),
        "already uploaded sequence is skipped"
    );
    let buffer = mailbox.acquire_frame().expect("buffer");
    assert_eq!(
        buffer.buffer.as_slice().as_ptr(),
        buffer_ptr,
        "skipped snapshot buffer returns to spare"
    );
    mailbox
        .publish(buffer.generation, 4, buffer.layout, buffer.buffer)
        .expect("older frame publishes");
    assert!(
        mailbox.take_latest_after(5).is_none(),
        "older sequence is skipped"
    );
    let buffer = mailbox.acquire_frame().expect("buffer");
    assert_eq!(
        buffer.buffer.as_slice().as_ptr(),
        buffer_ptr,
        "older snapshot buffer returns to spare"
    );
    assert!(mailbox.take_latest_after(0).is_none());
    assert_eq!(buffer.buffer.len(), layout.frame_bytes());
}

#[test]
fn mpv_log_levels_route_warnings_and_errors_to_warn() {
    for level in ["fatal", "error", "warn"] {
        assert!(mpv_log_level_is_warn(level), "{level} must log at warn");
    }
    for level in ["info", "status", "v", "debug", "trace", ""] {
        assert!(!mpv_log_level_is_warn(level), "{level} must log at debug");
    }
}

#[test]
fn render_backend_decode_mode_matches_presentation_path() {
    let (signal, _receiver) = super::render::frame_signal_channel();
    let software = super::render::RenderBackend::Software {
        mailbox: std::sync::Arc::new(FrameMailbox::new()),
        signal,
        decode_mode: platform_decode_mode_default(),
    };
    assert_eq!(software.decode_mode(), platform_decode_mode_default());
    assert_eq!(
        platform_decode_mode_default().hwdec(),
        if cfg!(target_os = "linux") {
            "auto-copy"
        } else {
            "auto-safe"
        }
    );
}

#[test]
fn decode_mode_policy_negotiates_copy_back_and_keeps_overrides() {
    assert_eq!(DecodeMode::Software.hwdec(), "no");
    assert_eq!(DecodeMode::HardwareCopy.hwdec(), "auto-copy");
    assert_eq!(DecodeMode::HardwareSafe.hwdec(), "auto-safe");
    assert_eq!(platform_decode_mode_default(), {
        if cfg!(target_os = "linux") {
            DecodeMode::HardwareCopy
        } else {
            DecodeMode::HardwareSafe
        }
    });
    assert_eq!(gpu_decode_mode_default(), DecodeMode::HardwareSafe);
    assert_eq!(
        decode_mode_with_override(gpu_decode_mode_default(), None),
        DecodeMode::HardwareSafe,
        "Wayland GPU defaults to auto-safe when no override is set"
    );
    for (value, expected) in [
        ("no", DecodeMode::Software),
        ("auto-copy", DecodeMode::HardwareCopy),
        ("auto-safe", DecodeMode::HardwareSafe),
        ("bogus", DecodeMode::HardwareSafe),
    ] {
        assert_eq!(
            decode_mode_with_override(gpu_decode_mode_default(), Some(value)),
            expected,
            "GPU decode override {value:?}"
        );
    }
    assert_eq!(HWDEC_ENV, "PLAYR_VISTORA_HWDEC");

    for (value, expected) in [
        ("no", Some(DecodeMode::Software)),
        ("software", Some(DecodeMode::Software)),
        ("off", Some(DecodeMode::Software)),
        ("auto-copy", Some(DecodeMode::HardwareCopy)),
        ("copy", Some(DecodeMode::HardwareCopy)),
        (" AUTO-COPY ", Some(DecodeMode::HardwareCopy)),
        ("auto-safe", Some(DecodeMode::HardwareSafe)),
        ("safe", Some(DecodeMode::HardwareSafe)),
        ("", None),
        ("  ", None),
        ("bogus", None),
    ] {
        assert_eq!(
            decode_mode_from_override(Some(value)),
            expected,
            "override {value:?}"
        );
    }
    assert_eq!(decode_mode_from_override(None), None);
    assert_eq!(
        decode_mode_with_override(DecodeMode::HardwareCopy, Some("no")),
        DecodeMode::Software
    );
    assert_eq!(
        decode_mode_with_override(DecodeMode::HardwareCopy, Some("bogus")),
        DecodeMode::HardwareCopy
    );
    assert_eq!(
        decode_mode_with_override(DecodeMode::HardwareCopy, None),
        DecodeMode::HardwareCopy
    );
}

#[test]
fn target_size_table_scales_logical_areas_without_fixed_caps() {
    for (width, height, scale, expected) in [
        (1920.0, 1080.0, 1.0, Some((1920, 1080))),
        (1920.0, 1080.0, 2.0, Some((3840, 2160))),
        (3840.0, 2160.0, 1.0, Some((3840, 2160))),
        (3840.0, 2160.0, 2.0, Some((7680, 4320))),
        (3440.0, 1440.0, 1.0, Some((3440, 1440))),
        (3440.0, 1440.0, 1.5, Some((5160, 2160))),
        (1080.0, 1920.0, 1.0, Some((1080, 1920))),
        (1080.0, 1920.0, 1.5, Some((1620, 2880))),
        (888.0, 500.0, 1.776, Some((1577, 888))),
        (0.2, 0.2, 1.0, Some((1, 1))),
        (0.0, 1080.0, 1.0, None),
        (1920.0, 0.0, 1.0, None),
        (-1920.0, 1080.0, 1.0, None),
        (f32::NAN, 1080.0, 1.0, None),
        (1920.0, f32::INFINITY, 1.0, None),
        (1920.0, 1080.0, 0.0, None),
        (1920.0, 1080.0, -1.0, None),
        (1920.0, 1080.0, f32::NAN, None),
        (f32::MAX, 1080.0, 2.0, None),
    ] {
        let result = RenderTargetSize::from_logical_area(width, height, scale);
        match expected {
            Some((expected_width, expected_height)) => {
                let size = result.expect("valid target size");
                assert_eq!(
                    (size.width(), size.height()),
                    (expected_width, expected_height),
                    "{width}x{height} @ {scale}"
                );
            }
            None => assert!(
                result.is_err(),
                "{width}x{height} @ {scale} must be rejected, got {result:?}"
            ),
        }
    }
    assert_eq!(
        RenderTargetSize::from_logical_area_or_fallback(0.0, 1080.0, 1.0),
        RenderTargetSize::FALLBACK
    );
    assert_eq!(RenderTargetSize::FALLBACK.width(), 640);
    assert_eq!(RenderTargetSize::FALLBACK.height(), 360);
}

#[test]
fn frame_layout_checks_stride_alignment_and_overflow() {
    let layout = small_layout(1920, 1080);
    assert_eq!(layout.stride_u32(), 7680);
    assert_eq!(layout.frame_bytes(), 8_294_400);
    assert_eq!(layout.width_i32(), 1920);
    assert_eq!(layout.height_i32(), 1080);

    let padded = small_layout(500, 100);
    assert_eq!(padded.stride_u32(), 2048);
    assert_eq!(padded.frame_bytes(), 204_800);

    let overflow_width =
        RenderTargetSize::try_new(i32::MAX as u32, 1).expect("dimension fits i32 target");
    assert_eq!(
        FrameLayout::new(overflow_width),
        Err(TargetSizeError::Overflow)
    );
    assert_eq!(
        RenderTargetSize::try_new(0, 1080),
        Err(TargetSizeError::NonPositive)
    );
    assert_eq!(
        RenderTargetSize::try_new(i32::MAX as u32 + 1, 1080),
        Err(TargetSizeError::Overflow)
    );
    let too_wide =
        RenderTargetSize::try_new(1_100_000_000, 1).expect("dimension fits i32 individually");
    assert_eq!(FrameLayout::new(too_wide), Err(TargetSizeError::Overflow));
}

#[test]
fn fallible_render_buffer_reports_invalid_and_overflowing_requests() {
    assert!(RenderBuffer::new_zeroed(usize::MAX, 64).is_err());
    assert!(RenderBuffer::new_zeroed(usize::MAX - 32, 128).is_err());
    assert!(RenderBuffer::new_zeroed(0, 64).is_err());
    let mut buffer = RenderBuffer::new_zeroed(128, 64).expect("small frame allocates");
    assert_eq!(buffer.as_slice().len(), 128);
    assert!(buffer.as_mut_slice().iter().all(|byte| *byte == 0));
}

#[test]
fn frame_mailbox_resizes_pool_reuses_buffers_and_reclaims_old_layout() {
    let initial = small_layout(64, 36);
    let mailbox = FrameMailbox::with_layout(initial);
    let first = mailbox.acquire_frame().expect("first buffer");
    let first_ptr = first.buffer.as_slice().as_ptr();
    mailbox
        .publish(first.generation, 1, first.layout, first.buffer)
        .expect("initial frame publishes");

    let resized = small_layout(128, 72);
    mailbox.request_layout(resized);
    assert!(
        mailbox.try_apply_pending_layout().expect("resize applies"),
        "layout change must be reported"
    );
    assert_eq!(mailbox.layout(), resized);
    assert!(
        mailbox.take_latest_after(0).is_none(),
        "old-layout latest frame is discarded on resize"
    );

    let resized_frame = mailbox.acquire_frame().expect("resized buffer");
    assert_eq!(resized_frame.layout, resized);
    assert_eq!(resized_frame.buffer.len(), resized.frame_bytes());
    assert_ne!(
        resized_frame.buffer.as_slice().as_ptr(),
        first_ptr,
        "growing the target requires a newly sized buffer"
    );
    let resized_ptr = resized_frame.buffer.as_slice().as_ptr();
    mailbox
        .publish(
            resized_frame.generation,
            2,
            resized_frame.layout,
            resized_frame.buffer,
        )
        .expect("resized frame publishes");
    let snapshot = mailbox.take_latest_after(1).expect("resized frame");
    assert_eq!(snapshot.layout, resized);
    assert_eq!(snapshot.pixels.as_slice().as_ptr(), resized_ptr);
    mailbox.recycle(snapshot.pixels);

    let next = mailbox.acquire_frame().expect("reused resized buffer");
    assert_eq!(next.buffer.as_slice().as_ptr(), resized_ptr);
}

#[test]
fn frame_mailbox_resize_allocation_failure_keeps_previous_layout() {
    let original = small_layout(64, 36);
    let mailbox = FrameMailbox::with_layout(original);
    let huge = RenderTargetSize::try_new(1_000_000_000, 1_000_000_000)
        .expect("dimensions fit the target type");
    let huge_layout = FrameLayout::new(huge).expect("layout arithmetic fits");
    mailbox.request_layout(huge_layout);
    let error = mailbox
        .try_apply_pending_layout()
        .expect_err("an impossible frame allocation must be rejected");
    assert!(
        error.contains("could not allocate native video target"),
        "unexpected error: {error}"
    );
    assert_eq!(
        mailbox.layout(),
        original,
        "a failed resize keeps the previous usable target"
    );
    assert!(
        !mailbox
            .try_apply_pending_layout()
            .expect("failed layout is not retried")
    );
    let resized = small_layout(128, 72);
    mailbox.request_layout(resized);
    assert!(
        mailbox
            .try_apply_pending_layout()
            .expect("a later valid layout applies")
    );
    assert_eq!(mailbox.layout(), resized);
}

#[test]
fn frame_mailbox_layout_request_is_idempotent_and_reverts_rejected_layout() {
    let original = small_layout(64, 36);
    let mailbox = FrameMailbox::with_layout(original);
    let larger = small_layout(128, 72);
    mailbox.request_layout(larger);
    mailbox.request_layout(larger);
    assert!(mailbox.try_apply_pending_layout().expect("resize applies"));
    assert!(
        !mailbox
            .try_apply_pending_layout()
            .expect("no pending resize")
    );

    mailbox.revert_layout(larger, original);
    mailbox.request_layout(larger);
    assert!(
        mailbox.try_apply_pending_layout().expect("revert applies"),
        "reverting a rejected layout switches back even while paint requests the rejected size"
    );
    assert_eq!(mailbox.layout(), original);
    mailbox.request_layout(larger);
    mailbox.request_layout(original);
    assert!(
        !mailbox
            .try_apply_pending_layout()
            .expect("cancelled resize is ignored"),
        "returning to the active layout cancels a pending resize"
    );
    mailbox.request_layout(larger);
    assert!(
        !mailbox
            .try_apply_pending_layout()
            .expect("rejected layout ignored"),
        "a rejected layout must not be retried until the target changes"
    );
    let different = small_layout(96, 54);
    mailbox.request_layout(different);
    assert!(
        mailbox
            .try_apply_pending_layout()
            .expect("new layout applies")
    );
    assert_eq!(mailbox.layout(), different);
}

#[test]
fn frame_mailbox_generation_bump_suppresses_stale_frames() {
    let mailbox = FrameMailbox::new();
    let stale = mailbox.acquire_frame().expect("stale frame buffer");
    let stale_generation = stale.generation;
    assert_eq!(
        mailbox
            .publish(stale.generation, 1, stale.layout, stale.buffer)
            .expect("source A frame publishes"),
        PublishOutcome::Accepted
    );

    let new_generation = mailbox.invalidate();
    assert!(new_generation > stale_generation);
    assert!(
        mailbox.take_latest_after(0).is_none(),
        "invalidating clears source A's latest frame"
    );

    let late_a = mailbox.acquire_frame().expect("late source A buffer");
    let late_a_generation = late_a.generation;
    let late_a_layout = late_a.layout;
    assert_eq!(
        mailbox
            .publish(stale_generation, 2, late_a_layout, late_a.buffer)
            .expect("stale generation publish is reported"),
        PublishOutcome::StaleGeneration,
        "stale source generations must be reported as dropped, not accepted"
    );
    assert!(
        mailbox.take_latest_after(0).is_none(),
        "frames from source A's generation must never be delivered"
    );
    assert_eq!(late_a_generation, new_generation);

    let fresh = mailbox.acquire_frame().expect("fresh source B buffer");
    assert_eq!(
        mailbox
            .publish(fresh.generation, 3, fresh.layout, fresh.buffer)
            .expect("source B frame publishes"),
        PublishOutcome::Accepted
    );
    let snapshot = mailbox.take_latest_after(0).expect("source B frame");
    assert_eq!(snapshot.generation, new_generation);
    assert_eq!(snapshot.seq, 3);
}

#[test]
fn frame_mailbox_layout_mismatch_publish_is_reported_and_dropped() {
    let mailbox = FrameMailbox::with_layout(small_layout(64, 36));
    let old_layout = mailbox.layout();
    let old_frame = mailbox.acquire_frame().expect("old layout frame");
    let old_generation = old_frame.generation;
    let pending_layout = small_layout(128, 72);
    mailbox.request_layout(pending_layout);
    assert!(
        mailbox
            .try_apply_pending_layout()
            .expect("layout switch applies")
    );
    assert_eq!(
        mailbox
            .publish(old_generation, 1, old_layout, old_frame.buffer,)
            .expect("mismatched layout publish is reported"),
        PublishOutcome::LayoutMismatch
    );
    assert!(
        mailbox.take_latest_after(0).is_none(),
        "a frame from the old layout must not enter the new mailbox"
    );

    let fresh = mailbox.acquire_frame().expect("new layout frame");
    assert_eq!(
        mailbox
            .publish(fresh.generation, 2, fresh.layout, fresh.buffer)
            .expect("new layout frame publishes"),
        PublishOutcome::Accepted
    );
    let snapshot = mailbox.take_latest_after(1).expect("new layout frame");
    assert_eq!(snapshot.layout, pending_layout);
}

#[test]
fn source_freshness_resets_and_requires_a_new_generation() {
    let mut freshness = FrameFreshness::new();
    assert!(!freshness.has_frame());
    assert!(freshness.accepts_generation(INITIAL_REQUIRED_GENERATION));
    assert_eq!(
        freshness.mark_frame_uploaded(),
        FrameUploadOutcome::BecameVisible
    );
    assert!(freshness.has_frame());
    assert_eq!(
        freshness.mark_frame_uploaded(),
        FrameUploadOutcome::AlreadyVisible
    );

    let fence = SourceFence::new();
    assert_eq!(fence.current(), 0);
    let first = fence.bump();
    freshness.reset_for_source(first);
    assert!(!freshness.has_frame());
    assert!(
        !freshness.accepts_generation(first),
        "source A's last frame generation must be suppressed"
    );
    let second = fence.bump();
    assert!(freshness.accepts_generation(second));
    assert_eq!(
        freshness.mark_frame_uploaded(),
        FrameUploadOutcome::BecameVisible,
        "the first frame of a new source must trigger a visibility redraw"
    );
    assert!(freshness.has_frame());
    assert_eq!(
        next_required_generation(5, 7),
        8,
        "queued source resets advance past the fence"
    );
    assert_eq!(next_required_generation(3, 1), 4);
}

#[cfg(target_os = "linux")]
#[test]
fn wayland_gate_marks_only_current_source_epochs() {
    use super::render::GpuFrameGate;
    use std::sync::atomic::{AtomicU64, Ordering};

    let (signal, _receiver) = super::render::frame_signal_channel();
    let fence = std::sync::Arc::new(SourceFence::new());
    let presented = std::sync::Arc::new(AtomicU64::new(0));
    let gate = GpuFrameGate::new(
        std::sync::Arc::clone(&presented),
        signal,
        std::sync::Arc::clone(&fence),
    );
    let first = fence.bump();
    gate.mark_presented(first);
    assert_eq!(presented.load(Ordering::Acquire), first);

    let second = fence.bump();
    gate.mark_presented(first);
    assert_eq!(
        presented.load(Ordering::Acquire),
        first,
        "stale epoch renders cannot replace the presented frame"
    );
    gate.mark_presented(second);
    assert_eq!(presented.load(Ordering::Acquire), second);
}

#[test]
fn rotation_plan_maps_metadata_and_composes_user_turns() {
    for (degrees, expected) in [
        (0_i64, Some(Rotation::None)),
        (90, Some(Rotation::Clockwise90)),
        (180, Some(Rotation::HalfTurn)),
        (270, Some(Rotation::Clockwise270)),
        (-90, Some(Rotation::Clockwise270)),
        (450, Some(Rotation::Clockwise90)),
        (720, Some(Rotation::None)),
    ] {
        assert_eq!(Rotation::from_degrees(degrees), expected, "{degrees}");
        let plan = RotationPlan::new(Some(degrees), Rotation::None);
        assert_eq!(
            plan.effective(),
            expected.expect("test case is a whole quarter turn")
        );
    }
    for degrees in [45_i64, 100, 135, 359, -45, i64::MAX, i64::MIN] {
        assert_eq!(
            Rotation::from_degrees(degrees),
            None,
            "non-quarter-turn metadata degree {degrees} must not be silently snapped"
        );
        let plan = RotationPlan::new(Some(degrees), Rotation::None);
        assert_eq!(plan.effective(), Rotation::None);
        assert_eq!(plan.filter_string(), None);
        assert_eq!(plan.user_video_rotate_property_value(), "0");
    }

    let cases = [
        (None, Rotation::None, Rotation::None, None, "0"),
        (Some(0), Rotation::None, Rotation::None, None, "0"),
        (
            Some(90),
            Rotation::None,
            Rotation::Clockwise90,
            Some("transpose=clock"),
            "0",
        ),
        (
            Some(180),
            Rotation::None,
            Rotation::HalfTurn,
            Some("transpose=clock,transpose=clock"),
            "0",
        ),
        (
            Some(270),
            Rotation::None,
            Rotation::Clockwise270,
            Some("transpose=cclock"),
            "0",
        ),
        (
            Some(90),
            Rotation::Clockwise90,
            Rotation::HalfTurn,
            Some("transpose=clock,transpose=clock"),
            "90",
        ),
        (Some(270), Rotation::Clockwise90, Rotation::None, None, "90"),
        (Some(180), Rotation::HalfTurn, Rotation::None, None, "180"),
        (
            Some(180),
            Rotation::Clockwise270,
            Rotation::Clockwise90,
            Some("transpose=clock"),
            "270",
        ),
        (
            Some(90),
            Rotation::Clockwise270,
            Rotation::None,
            None,
            "270",
        ),
    ];
    for (metadata, user, effective, filter, rotate_value) in cases {
        let plan = RotationPlan::new(metadata, user);
        assert_eq!(
            plan.effective(),
            effective,
            "metadata {metadata:?} user {user:?}"
        );
        assert_eq!(
            plan.filter_string(),
            filter,
            "metadata {metadata:?} user {user:?}"
        );
        assert_eq!(
            plan.user_video_rotate_property_value(),
            rotate_value,
            "GPU property maps only user rotation for metadata {metadata:?} user {user:?}"
        );
    }
}

#[test]
fn rotation_reset_clears_previous_source_rotation() {
    let metadata_only = RotationPlan::new(Some(270), Rotation::None);
    assert_eq!(metadata_only.effective(), Rotation::Clockwise270);
    assert_eq!(
        metadata_only.user_video_rotate_property_value(),
        "0",
        "GPU numeric property must let mpv add container metadata once"
    );
    assert_eq!(metadata_only.filter_string(), Some("transpose=cclock"));

    let reset = RotationPlan::default();
    assert_eq!(reset.effective(), Rotation::None);
    assert_eq!(reset.user_video_rotate_property_value(), "0");
    assert_eq!(reset.filter_string(), None);
    assert_ne!(
        metadata_only.filter_string(),
        reset.filter_string(),
        "loading a new source clears the previous source's transpose filter"
    );
    assert_eq!(
        RotationPlan::new(Some(90), Rotation::None).user_video_rotate_property_value(),
        "0"
    );
    let user_rotated = RotationPlan::new(Some(270), Rotation::Clockwise90);
    assert_eq!(user_rotated.user_video_rotate_property_value(), "90");
    assert_ne!(
        user_rotated.user_video_rotate_property_value(),
        reset.user_video_rotate_property_value(),
        "loading a new source resets the numeric property to the zero user rotation"
    );
}

#[test]
fn rotation_mechanism_selects_native_property_for_gpu_and_filter_for_software() {
    assert_eq!(
        RotationMechanism::select(true),
        RotationMechanism::VideoRotateProperty
    );
    assert_eq!(
        RotationMechanism::select(false),
        RotationMechanism::TransposeFilter
    );
    let (signal, _receiver) = super::render::frame_signal_channel();
    let software = super::render::RenderBackend::Software {
        mailbox: std::sync::Arc::new(FrameMailbox::new()),
        signal,
        decode_mode: platform_decode_mode_default(),
    };
    assert_eq!(
        software.rotation_mechanism(),
        RotationMechanism::TransposeFilter,
        "software presentation owns rotation through vf over copy-back frames"
    );
}

#[test]
fn observed_rotation_prefers_demux_rotation_and_selected_video_track() {
    let tracks = NodeValue::Array(vec![
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(1)),
            ("demux-rotation".to_string(), NodeValue::Int(90)),
        ]),
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(2)),
            ("selected".to_string(), NodeValue::Flag(true)),
            ("demux-rotation".to_string(), NodeValue::Int(270)),
            ("rotate".to_string(), NodeValue::Int(90)),
        ]),
    ]);
    assert_eq!(rotation_from_track_list(Some(&tracks), None), Some(270));
    assert_eq!(rotation_from_track_list(Some(&tracks), Some(1)), Some(90));
    let only_rotate = NodeValue::Array(vec![NodeValue::Map(vec![
        ("type".to_string(), NodeValue::String("video".to_string())),
        ("id".to_string(), NodeValue::Int(1)),
        ("rotate".to_string(), NodeValue::Int(180)),
    ])]);
    assert_eq!(
        rotation_from_track_list(Some(&only_rotate), None),
        Some(180),
        "legacy rotate metadata remains a fallback"
    );
    let params = NodeValue::Map(vec![("rotate".to_string(), NodeValue::Int(270))]);
    assert_eq!(rotation_from_video_params(Some(&params)), Some(270));
    assert_eq!(rotation_from_track_list(None, None), None);
    assert_eq!(rotation_from_video_params(None), None);

    let mut properties = ObservedProperties::default();
    properties.apply("video-params", params);
    assert_eq!(observed_video_rotation(&properties), Some(270));
    let mut rotated = parse_tracks(
        Some(&NodeValue::Array(vec![NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(1)),
            ("demux-rotation".to_string(), NodeValue::Int(270)),
        ])])),
        Some(1),
        None,
        None,
    );
    assert_eq!(rotated.remove(0).rotation, Some(270));
}

#[test]
fn observed_rotation_selected_track_does_not_borrow_unselected_rotation() {
    let selected_no_rotation = NodeValue::Array(vec![
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(1)),
            ("selected".to_string(), NodeValue::Flag(true)),
        ]),
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(2)),
            ("demux-rotation".to_string(), NodeValue::Int(270)),
        ]),
    ]);
    assert_eq!(
        rotation_from_track_list(Some(&selected_no_rotation), None),
        None,
        "a selected track without rotation must not borrow an unselected track's rotation"
    );
    let selected_no_rotation_second = NodeValue::Array(vec![
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(1)),
            ("demux-rotation".to_string(), NodeValue::Int(270)),
        ]),
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(2)),
            ("selected".to_string(), NodeValue::Flag(true)),
        ]),
    ]);
    assert_eq!(
        rotation_from_track_list(Some(&selected_no_rotation_second), None),
        None,
        "selected track lookup must suppress fallback in either track order"
    );
    let selected_with_rotation = NodeValue::Array(vec![
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(1)),
            ("selected".to_string(), NodeValue::Flag(true)),
            ("demux-rotation".to_string(), NodeValue::Int(90)),
        ]),
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(2)),
            ("demux-rotation".to_string(), NodeValue::Int(270)),
        ]),
    ]);
    assert_eq!(
        rotation_from_track_list(Some(&selected_with_rotation), None),
        Some(90),
        "selected track rotation wins over unselected tracks"
    );
    let no_selected = NodeValue::Array(vec![
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(1)),
            ("demux-rotation".to_string(), NodeValue::Int(180)),
        ]),
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(2)),
            ("demux-rotation".to_string(), NodeValue::Int(270)),
        ]),
    ]);
    assert_eq!(
        rotation_from_track_list(Some(&no_selected), None),
        Some(180),
        "fallback uses the first non-albumart video track only when no video track is selected"
    );
    let no_selected_first_without_rotation = NodeValue::Array(vec![
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(1)),
        ]),
        NodeValue::Map(vec![
            ("type".to_string(), NodeValue::String("video".to_string())),
            ("id".to_string(), NodeValue::Int(2)),
            ("demux-rotation".to_string(), NodeValue::Int(270)),
        ]),
    ]);
    assert_eq!(
        rotation_from_track_list(Some(&no_selected_first_without_rotation), None),
        None,
        "fallback must not skip the first video track to borrow a later track's rotation"
    );
}

#[test]
fn native_mpv_identifies_audio_client_and_accepts_info_logs() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::Software)
        .expect("native mpv initializes without devices or display");
    assert_eq!(
        mpv.get_property_string("audio-client-name").as_deref(),
        Some("VISTORA"),
        "audio-client-name must identify the VISTORA stream"
    );
    assert_eq!(
        mpv.get_property_string("hwdec").as_deref(),
        Some("no"),
        "software decode mode must keep hwdec disabled"
    );
    mpv.request_log_messages("info")
        .expect("requesting info log messages succeeds");
}

fn wait_for_property(mpv: &Mpv, property: &str, timeout: Duration) -> Option<NodeValue> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        match mpv.next_event(0.05) {
            Some(Event::PropertyChange { name, value }) if name == property => return Some(value),
            Some(_) | None => {}
        }
    }
    None
}

#[expect(
    clippy::cast_precision_loss,
    reason = "test helper converts small mpv integer scalar values for comparison"
)]
fn numeric_value(value: &NodeValue) -> Option<f64> {
    match value {
        NodeValue::Float(number) => Some(*number),
        NodeValue::Int(number) => Some(*number as f64),
        _ => None,
    }
}

#[test]
fn native_mpv_accepts_direct_video_decoder_and_video_params_observation() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::Software).expect("native mpv initializes without display");
    mpv.observe_property_node(0, "current-tracks/video/decoder")
        .expect("direct video decoder property path is observable");
    mpv.observe_property_node(0, "video-params")
        .expect("video-params property is observable");
    assert_eq!(
        mpv.get_property_node("current-tracks/video/decoder"),
        None,
        "decoder property is unavailable before media is loaded"
    );
}

#[test]
fn native_mpv_observes_property_change_events() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::Software).expect("native mpv initializes without display");
    mpv.observe_property_node(0, "volume")
        .expect("observing volume succeeds");
    let initial = wait_for_property(&mpv, "volume", Duration::from_secs(2))
        .expect("initial observed property notification");
    assert!(
        numeric_value(&initial).is_some_and(f64::is_finite),
        "volume is observed as a number: {initial:?}"
    );

    mpv.set_property_f64("volume", 42.0)
        .expect("setting volume succeeds");
    let changed = wait_for_property(&mpv, "volume", Duration::from_secs(2))
        .expect("changed observed property notification");
    let changed = numeric_value(&changed).expect("changed volume is numeric");
    assert!(
        (changed - 42.0).abs() < 0.001,
        "observed volume tracks the changed value: {changed}"
    );
}

#[test]
fn native_track_selection_maps_to_mpv_properties() {
    assert_eq!(
        track_selection_change(TrackSelection::Audio { index: 1 }, &[2, 4]),
        Some(TrackPropertyChange::Set {
            property: "aid",
            track_id: 4,
        })
    );
    assert_eq!(
        track_selection_change(TrackSelection::Audio { index: 5 }, &[2, 4]),
        None
    );
    assert_eq!(
        track_selection_change(
            TrackSelection::Subtitle {
                track_id: Some(TrackId(3)),
            },
            &[],
        ),
        Some(TrackPropertyChange::Set {
            property: "sid",
            track_id: 3,
        })
    );
    assert_eq!(
        track_selection_change(TrackSelection::Subtitle { track_id: None }, &[]),
        Some(TrackPropertyChange::Clear { property: "sid" })
    );
    assert_eq!(
        track_selection_change(
            TrackSelection::SecondarySubtitle {
                track_id: Some(TrackId(8)),
            },
            &[],
        ),
        Some(TrackPropertyChange::Set {
            property: "secondary-sid",
            track_id: 8,
        })
    );
    assert_eq!(
        track_selection_change(TrackSelection::SecondarySubtitle { track_id: None }, &[],),
        Some(TrackPropertyChange::Clear {
            property: "secondary-sid",
        })
    );
}

#[test]
fn native_subtitle_snapshot_reconciles_available_enabled_and_active_track() {
    let mut backend = NativeBackend::new(PresentationMode::Auto);
    let payload = PlayerStatePayload::new(full_observations().payload_json());
    let snapshot = decoded_snapshot(decode_payload(&mut backend, Some(payload)));
    let mut state = crate::state::player_ui_state::PlayerUiState::default();
    let mut completed = false;
    let mut rate = 1.0f32;
    crate::player_snapshot::reconcile_player_snapshot_fields(
        &mut state,
        &snapshot,
        &mut completed,
        &mut rate,
        true,
    );
    assert!(state.subtitle_available);
    assert!(
        !state.subtitles_enabled,
        "subEnabled=false from mpv hides subtitles while keeping the active track"
    );
    assert_eq!(state.selected_subtitle_track, Some(TrackId(6)));
    assert_eq!(
        state.secondary_subtitle_track,
        Some(TrackId(5)),
        "secondary-sid observed from mpv reconciles into player state"
    );
    assert_eq!(
        state
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Subtitle)
            .count(),
        2
    );
}

#[test]
fn native_prefs_apply_from_ui_carries_effective_preferences() {
    use crate::state::player_ui_state::preferences::{PlayerSessionOverrides, VideoAdjustments};

    let mut ui = crate::state::player_ui_state::PlayerUiState::default();
    ui.preferences.video.brightness = 0.25;
    ui.preferences.audio_effects.compressor = true;
    ui.session_overrides = PlayerSessionOverrides {
        video: Some(VideoAdjustments {
            brightness: 0.75,
            ..VideoAdjustments::default()
        }),
        audio_effects: Some(AudioEffects {
            normalizer: true,
            pitch_semitones: 9.0,
            ..AudioEffects::default()
        }),
        ..PlayerSessionOverrides::default()
    };
    let prefs = PlayerPrefsApply::from_ui(&ui);
    assert_eq!(prefs.preferences.video.brightness, 0.75);
    assert_eq!(prefs.preferences.video.contrast, 1.0);
    assert!(prefs.preferences.audio_effects.normalizer);
    assert_eq!(prefs.preferences.audio_effects.pitch_semitones, 9.0);
    assert_eq!(prefs.session_overrides, ui.session_overrides);
    assert_eq!(prefs.volume, 1.0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture asserts every mapped subtitle style property, default, and range"
)]
fn native_subtitle_style_properties_map_ranges_and_defaults() {
    use crate::state::player_ui_state::{AssOverride, RgbaColor, SubtitlePosition, SubtitleStyle};

    let style = SubtitleStyle {
        font_family: "Fira Sans".to_string(),
        size_percent: 125,
        text_color: RgbaColor {
            r: 0x12,
            g: 0x34,
            b: 0x56,
            a: 0xFF,
        },
        background_color: RgbaColor {
            r: 0,
            g: 0,
            b: 0,
            a: 0x80,
        },
        position: SubtitlePosition::Middle,
        outline_px: 2.5,
        shadow_px: 1.0,
        ass_override: AssOverride::Force,
        codepage: Some("UTF-8".to_string()),
        embedded_fonts: false,
    };
    assert_eq!(
        subtitle_style_properties(&style),
        vec![
            ("sub-font", "Fira Sans".to_string()),
            ("sub-scale", "1.25".to_string()),
            ("sub-color", "#FF123456".to_string()),
            ("sub-back-color", "#80000000".to_string()),
            ("sub-pos", "50".to_string()),
            ("sub-border-size", "2.5".to_string()),
            ("sub-shadow-offset", "1".to_string()),
            ("sub-ass-override", "force".to_string()),
            ("sub-codepage", "UTF-8".to_string()),
            ("embeddedfonts", "no".to_string()),
            ("secondary-sub-scale", "1.25".to_string()),
            ("secondary-sub-ass-override", "force".to_string()),
        ]
    );
    assert!(
        subtitle_style_properties(&style)
            .iter()
            .all(|(name, _)| *name != "sub-margin-y"),
        "subtitle lift above controls stays owned by sub-margin-y"
    );

    let defaults = subtitle_style_properties(&SubtitleStyle::default());
    for (name, value) in [
        ("sub-font", "sans-serif"),
        ("sub-scale", "1"),
        ("sub-color", "#FFFFFFFF"),
        ("sub-back-color", "#80000000"),
        ("sub-pos", "100"),
        ("sub-border-size", "1"),
        ("sub-shadow-offset", "0"),
        ("sub-ass-override", "scale"),
        ("sub-codepage", "auto"),
        ("embeddedfonts", "yes"),
        ("secondary-sub-scale", "1"),
        ("secondary-sub-ass-override", "scale"),
    ] {
        assert_eq!(
            defaults
                .iter()
                .find(|(property, _)| *property == name)
                .map(|(_, value)| value.as_str()),
            Some(value),
            "default property {name}"
        );
    }

    let extreme = SubtitleStyle {
        font_family: "  ".to_string(),
        size_percent: 999,
        position: SubtitlePosition::Top,
        outline_px: -5.0,
        shadow_px: 99.0,
        ass_override: AssOverride::Strip,
        codepage: Some("  ".to_string()),
        embedded_fonts: true,
        ..SubtitleStyle::default()
    };
    let props = subtitle_style_properties(&extreme);
    let get = |name: &str| {
        props
            .iter()
            .find(|(property, _)| *property == name)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(get("sub-font"), Some("sans-serif"));
    assert_eq!(get("sub-scale"), Some("3"));
    assert_eq!(get("sub-pos"), Some("10"));
    assert_eq!(get("sub-border-size"), Some("0"));
    assert_eq!(get("sub-shadow-offset"), Some("8"));
    assert_eq!(get("sub-ass-override"), Some("strip"));
    assert_eq!(get("sub-codepage"), Some("auto"));
    assert_eq!(get("embeddedfonts"), Some("yes"));
    assert_eq!(
        rgba_to_mpv_color(RgbaColor {
            r: 1,
            g: 2,
            b: 3,
            a: 4
        }),
        "#04010203"
    );
    assert_eq!(subtitle_position_value(SubtitlePosition::Bottom), 100.0);
    assert_eq!(subtitle_position_value(SubtitlePosition::LowerThird), 75.0);
    assert_eq!(subtitle_position_value(SubtitlePosition::Top), 10.0);
    assert_eq!(ass_override_value(AssOverride::No), "no");
    assert_eq!(ass_override_value(AssOverride::Scale), "scale");
    assert_eq!(ass_override_value(AssOverride::Yes), "yes");
    assert_eq!(ass_override_value(AssOverride::Force), "force");
}

#[test]
fn native_mpv_accepts_subtitle_style_properties() {
    use crate::state::player_ui_state::SubtitleStyle;

    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::Software).expect("native mpv initializes without display");
    let style = SubtitleStyle::default();
    let all_properties = subtitle_style_properties(&style);
    let supported = subtitle_style_properties_for_mpv(&mpv, &style);
    if supports_secondary_sub_scale(&mpv) {
        assert_eq!(supported, all_properties);
    } else {
        assert!(
            all_properties
                .iter()
                .any(|(name, _)| *name == SECONDARY_SUB_SCALE_PROPERTY)
        );
        assert_eq!(supported.len(), all_properties.len() - 1);
        assert!(
            supported
                .iter()
                .all(|(name, _)| *name != SECONDARY_SUB_SCALE_PROPERTY)
        );
        assert_eq!(mpv.get_property_string(SECONDARY_SUB_SCALE_PROPERTY), None);
    }
    for (name, value) in supported {
        mpv.set_property_string(name, &value)
            .unwrap_or_else(|error| panic!("{name}={value} rejected: {error}"));
    }
    assert_eq!(
        mpv.get_property_string("sub-color").as_deref(),
        Some("#FFFFFFFF")
    );
    assert_eq!(
        mpv.get_property_string("embeddedfonts").as_deref(),
        Some("yes")
    );
}

#[test]
fn native_mpv_hardware_decode_mode_requests_safe_hardware_decode() {
    assert_eq!(DecodeMode::Software.hwdec(), "no");
    assert_eq!(DecodeMode::HardwareCopy.hwdec(), "auto-copy");
    assert_eq!(DecodeMode::HardwareSafe.hwdec(), "auto-safe");
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    for (mode, expected) in [
        (DecodeMode::Software, "no"),
        (DecodeMode::HardwareCopy, "auto-copy"),
        (DecodeMode::HardwareSafe, "auto-safe"),
    ] {
        let mpv = create_mpv(mode)
            .unwrap_or_else(|error| panic!("{mode:?} initializes without devices: {error:?}"));
        assert_eq!(
            mpv.get_property_string("hwdec").as_deref(),
            Some(expected),
            "{mode:?} must configure the expected hardware decode mode"
        );
    }
}

#[test]
fn native_mpv_config_disables_automatic_rotation_and_accepts_rotation_filter() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::Software)
        .expect("native mpv initializes without devices or display");
    assert_eq!(
        mpv.get_property_string("video-rotate").as_deref(),
        Some("no"),
        "libmpv auto rotation must be disabled so explicit rotation owns orientation"
    );
    let hardware = create_mpv(DecodeMode::HardwareSafe)
        .expect("hardware-safe mpv initializes without devices or display");
    assert_eq!(
        hardware.get_property_string("video-rotate").as_deref(),
        Some("no"),
        "GPU configuration also starts with explicit auto rotation disabled"
    );
    mpv.set_property_string("vf", "transpose=clock")
        .expect("rotation filter is accepted");
    assert!(
        mpv.get_property_string("vf")
            .as_deref()
            .is_some_and(|value| value.contains("transpose"))
    );
    mpv.set_property_string("vf", "")
        .expect("rotation filter clears");
    assert!(
        !mpv.get_property_string("vf")
            .as_deref()
            .is_some_and(|value| value.contains("transpose"))
    );
}

#[test]
fn native_mpv_accepts_native_rotation_property_for_gpu_presentation() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::HardwareSafe)
        .expect("native mpv initializes without devices or display");
    assert_eq!(
        mpv.get_property_string("video-rotate").as_deref(),
        Some("no"),
        "base configuration keeps auto rotation disabled before session setup"
    );
    for (value, expected) in [
        ("0", "0"),
        ("90", "90"),
        ("180", "180"),
        ("270", "270"),
        ("no", "no"),
    ] {
        mpv.set_property_string("video-rotate", value)
            .unwrap_or_else(|error| panic!("video-rotate={value} rejected: {error}"));
        assert_eq!(
            mpv.get_property_string("video-rotate").as_deref(),
            Some(expected),
            "native rotation property must report {expected}"
        );
    }
}

#[test]
fn video_plan_neutral_gpu_keeps_zero_copy_path_and_neutral_properties() {
    let plan = plan_video_adjustments(
        &VideoAdjustments::default(),
        RotationMechanism::VideoRotateProperty,
        Some(90),
        Some((1920, 1080)),
    );
    assert_eq!(plan.filter_chain, None);
    assert!(!plan.requires_copy_back);
    assert!(!plan.high_quality_scaling);
    assert!(!plan.custom_filters_rejected);
    for (property, expected) in [
        ("video-rotate", "0"),
        ("video-aspect-override", "no"),
        ("video-crop", ""),
        ("video-zoom", "0"),
        ("video-unscaled", "no"),
        ("panscan", "0"),
        ("video-pan-x", "0"),
        ("video-pan-y", "0"),
        ("video-align-x", "0"),
        ("video-align-y", "0"),
        ("brightness", "0"),
        ("contrast", "0"),
        ("saturation", "0"),
        ("gamma", "0"),
        ("hue", "0"),
        ("deinterlace", "no"),
    ] {
        assert_eq!(
            plan.property(property),
            Some(expected),
            "neutral GPU property {property}"
        );
    }
    for scaler in ["scale", "dscale", "cscale"] {
        assert_eq!(plan.property(scaler), None, "no scaler work when neutral");
    }
}

#[test]
fn video_plan_gpu_maps_properties_filter_chain_and_color_ranges() {
    let adjustments = VideoAdjustments {
        aspect: AspectRatio::Standard16x9,
        crop: CropPreset::Standard4x3,
        zoom: ZoomMode::Half,
        rotation: VideoRotation::Clockwise90,
        flip: FlipMode::Both,
        deinterlace: DeinterlaceMode::Bwdif,
        brightness: 0.5,
        contrast: 1.2,
        saturation: 0.8,
        gamma: 2.0,
        hue: 45.0,
        pan_x: 0.25,
        pan_y: -0.5,
        high_quality_scaling: true,
        custom_filters: "scale=2,eq=contrast=1.1".to_string(),
    };
    let plan = plan_video_adjustments(
        &adjustments,
        RotationMechanism::VideoRotateProperty,
        Some(270),
        Some((1920, 1080)),
    );
    assert_eq!(plan.property("video-rotate"), Some("90"));
    assert_eq!(plan.property("video-aspect-override"), Some("16:9"));
    assert_eq!(plan.property("video-crop"), Some("4:3"));
    assert_eq!(plan.property("video-zoom"), Some("-1"));
    assert_eq!(plan.property("video-unscaled"), Some("yes"));
    assert_eq!(plan.property("panscan"), Some("0"));
    assert_eq!(plan.property("video-pan-x"), Some("0.25"));
    assert_eq!(plan.property("video-pan-y"), Some("-0.5"));
    assert_eq!(plan.property("brightness"), Some("50"));
    assert_eq!(plan.property("contrast"), Some("20"));
    assert_eq!(plan.property("saturation"), Some("-20"));
    assert_eq!(plan.property("gamma"), Some("50"));
    assert_eq!(plan.property("hue"), Some("25"));
    assert_eq!(plan.property("deinterlace"), Some("no"));
    assert_eq!(plan.property("scale"), Some(HIGH_QUALITY_SCALE_SCALER));
    assert_eq!(plan.property("dscale"), Some(HIGH_QUALITY_DSCALE_SCALER));
    assert_eq!(plan.property("cscale"), Some(HIGH_QUALITY_CSCALE_SCALER));
    assert_eq!(
        plan.filter_chain.as_deref(),
        Some("hflip,vflip,bwdif,scale=2,eq=contrast=1.1")
    );
    assert!(plan.requires_copy_back);
    assert!(plan.high_quality_scaling);
    assert!(!plan.custom_filters_rejected);

    let extreme = VideoAdjustments {
        brightness: 99.0,
        contrast: -5.0,
        saturation: 99.0,
        gamma: 0.0,
        hue: -999.0,
        ..VideoAdjustments::default()
    };
    let plan = plan_video_adjustments(&extreme, RotationMechanism::VideoRotateProperty, None, None);
    assert_eq!(plan.property("brightness"), Some("100"));
    assert_eq!(plan.property("contrast"), Some("-100"));
    assert_eq!(plan.property("saturation"), Some("100"));
    assert_eq!(plan.property("gamma"), Some("-100"));
    assert_eq!(plan.property("hue"), Some("-100"));
}

#[test]
fn video_plan_gamma_equalizer_maps_neutral_and_endpoints() {
    for (gamma, expected) in [(1.0, "0"), (0.1, "-100"), (3.0, "100"), (2.0, "50")] {
        let plan = plan_video_adjustments(
            &VideoAdjustments {
                gamma,
                ..VideoAdjustments::default()
            },
            RotationMechanism::VideoRotateProperty,
            None,
            None,
        );
        assert_eq!(
            plan.property("gamma"),
            Some(expected),
            "gamma {gamma} maps to mpv range"
        );
    }
    for gamma in [0.0_f32, -1.0] {
        let plan = plan_video_adjustments(
            &VideoAdjustments {
                gamma,
                ..VideoAdjustments::default()
            },
            RotationMechanism::VideoRotateProperty,
            None,
            None,
        );
        assert_eq!(plan.property("gamma"), Some("-100"), "gamma {gamma} clamps");
    }
    for gamma in [3.5_f32, 99.0] {
        let plan = plan_video_adjustments(
            &VideoAdjustments {
                gamma,
                ..VideoAdjustments::default()
            },
            RotationMechanism::VideoRotateProperty,
            None,
            None,
        );
        assert_eq!(plan.property("gamma"), Some("100"), "gamma {gamma} clamps");
    }
    for gamma in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY] {
        let plan = plan_video_adjustments(
            &VideoAdjustments {
                gamma,
                ..VideoAdjustments::default()
            },
            RotationMechanism::VideoRotateProperty,
            None,
            None,
        );
        assert_eq!(
            plan.property("gamma"),
            Some("0"),
            "non-finite gamma {gamma} uses the neutral default"
        );
    }
}

#[test]
fn video_plan_gpu_maps_zoom_aspect_crop_and_deinterlace_choices() {
    let plan_with = |adjustments: VideoAdjustments| {
        plan_video_adjustments(
            &adjustments,
            RotationMechanism::VideoRotateProperty,
            None,
            Some((640, 360)),
        )
    };
    for (zoom, expected) in [
        (ZoomMode::Fit, ("0", "no", "0")),
        (ZoomMode::Fill, ("0", "no", "1")),
        (ZoomMode::Half, ("-1", "yes", "0")),
        (ZoomMode::Native, ("0", "yes", "0")),
        (ZoomMode::Double, ("1", "yes", "0")),
    ] {
        let plan = plan_with(VideoAdjustments {
            zoom,
            ..VideoAdjustments::default()
        });
        assert_eq!(plan.property("video-zoom"), Some(expected.0), "{zoom:?}");
        assert_eq!(
            plan.property("video-unscaled"),
            Some(expected.1),
            "{zoom:?}"
        );
        assert_eq!(plan.property("panscan"), Some(expected.2), "{zoom:?}");
    }
    let fill_crop = plan_with(VideoAdjustments {
        crop: CropPreset::Fill,
        ..VideoAdjustments::default()
    });
    assert_eq!(fill_crop.property("video-crop"), Some(""));
    assert_eq!(fill_crop.property("panscan"), Some("1"));

    for (aspect, expected) in [
        (AspectRatio::Auto, "no"),
        (AspectRatio::Standard16x9, "16:9"),
        (AspectRatio::Standard4x3, "4:3"),
        (AspectRatio::Wide21x9, "21:9"),
        (AspectRatio::Square, "1:1"),
    ] {
        let plan = plan_with(VideoAdjustments {
            aspect,
            ..VideoAdjustments::default()
        });
        assert_eq!(
            plan.property("video-aspect-override"),
            Some(expected),
            "{aspect:?}"
        );
    }
    for (crop, expected) in [
        (CropPreset::Off, ""),
        (CropPreset::Fill, ""),
        (CropPreset::Standard16x9, "16:9"),
        (CropPreset::Standard4x3, "4:3"),
        (CropPreset::Wide21x9, "21:9"),
        (CropPreset::Square, "1:1"),
    ] {
        let plan = plan_with(VideoAdjustments {
            crop,
            ..VideoAdjustments::default()
        });
        assert_eq!(plan.property("video-crop"), Some(expected), "{crop:?}");
    }
    for (deinterlace, expected, filter, copy_back) in [
        (DeinterlaceMode::Off, "no", None, false),
        (DeinterlaceMode::Auto, "auto", None, true),
        (DeinterlaceMode::Yadif, "no", Some("yadif"), true),
        (DeinterlaceMode::Bwdif, "no", Some("bwdif"), true),
    ] {
        let plan = plan_with(VideoAdjustments {
            deinterlace,
            ..VideoAdjustments::default()
        });
        assert_eq!(
            plan.property("deinterlace"),
            Some(expected),
            "{deinterlace:?}"
        );
        assert_eq!(plan.filter_chain.as_deref(), filter, "{deinterlace:?}");
        assert_eq!(plan.requires_copy_back, copy_back, "{deinterlace:?}");
    }
}

#[test]
fn video_plan_gpu_keeps_metadata_rotation_out_of_the_numeric_property() {
    for metadata in [Some(0_i64), Some(90), Some(180), Some(270), None] {
        for (user, expected) in [
            (VideoRotation::None, "0"),
            (VideoRotation::Clockwise90, "90"),
            (VideoRotation::Clockwise180, "180"),
            (VideoRotation::Clockwise270, "270"),
        ] {
            let plan = plan_video_adjustments(
                &VideoAdjustments {
                    rotation: user,
                    ..VideoAdjustments::default()
                },
                RotationMechanism::VideoRotateProperty,
                metadata,
                Some((640, 360)),
            );
            assert_eq!(
                plan.property("video-rotate"),
                Some(expected),
                "metadata {metadata:?} user {user:?} must only map the user turn"
            );
            assert_eq!(plan.filter_chain, None);
            assert!(!plan.requires_copy_back);
        }
    }
}

#[test]
fn video_plan_sw_folds_metadata_and_user_rotation_into_filter_chain() {
    for (metadata, user, expected_filter, copy_back) in [
        (Some(0), VideoRotation::None, None, false),
        (Some(90), VideoRotation::None, Some("transpose=clock"), true),
        (
            Some(90),
            VideoRotation::Clockwise90,
            Some("transpose=clock,transpose=clock"),
            true,
        ),
        (Some(270), VideoRotation::Clockwise90, None, false),
        (
            Some(270),
            VideoRotation::None,
            Some("transpose=cclock"),
            true,
        ),
        (
            Some(180),
            VideoRotation::Clockwise270,
            Some("transpose=clock"),
            true,
        ),
        (
            None,
            VideoRotation::Clockwise180,
            Some("transpose=clock,transpose=clock"),
            true,
        ),
        (
            Some(45),
            VideoRotation::Clockwise270,
            Some("transpose=cclock"),
            true,
        ),
        (Some(360), VideoRotation::None, None, false),
    ] {
        let plan = plan_video_adjustments(
            &VideoAdjustments {
                rotation: user,
                ..VideoAdjustments::default()
            },
            RotationMechanism::TransposeFilter,
            metadata,
            Some((640, 360)),
        );
        assert_eq!(
            plan.filter_chain.as_deref(),
            expected_filter,
            "metadata {metadata:?} user {user:?}"
        );
        assert_eq!(plan.property("video-rotate"), None);
        assert_eq!(
            plan.requires_copy_back, copy_back,
            "metadata {metadata:?} user {user:?}"
        );
    }
    let combined = plan_video_adjustments(
        &VideoAdjustments {
            rotation: VideoRotation::Clockwise90,
            flip: FlipMode::Horizontal,
            deinterlace: DeinterlaceMode::Yadif,
            custom_filters: "eq=contrast=1.1".to_string(),
            ..VideoAdjustments::default()
        },
        RotationMechanism::TransposeFilter,
        Some(90),
        Some((640, 360)),
    );
    assert_eq!(
        combined.filter_chain.as_deref(),
        Some("transpose=clock,transpose=clock,hflip,yadif,eq=contrast=1.1")
    );
    assert!(combined.requires_copy_back);
    assert_eq!(combined.property("video-rotate"), None);
}

#[test]
fn video_plan_sw_crop_centers_rect_and_waits_for_geometry() {
    let plan_with = |crop, size| {
        plan_video_adjustments(
            &VideoAdjustments {
                crop,
                ..VideoAdjustments::default()
            },
            RotationMechanism::TransposeFilter,
            None,
            size,
        )
    };
    assert_eq!(
        plan_with(CropPreset::Standard16x9, Some((1920, 1080))).property("video-crop"),
        Some("1920x1080+0+0")
    );
    assert_eq!(
        plan_with(CropPreset::Square, Some((640, 360))).property("video-crop"),
        Some("360x360+140+0")
    );
    assert_eq!(
        plan_with(CropPreset::Wide21x9, Some((640, 360))).property("video-crop"),
        Some("640x274+0+43")
    );
    assert_eq!(
        plan_with(CropPreset::Standard4x3, Some((640, 360))).property("video-crop"),
        Some("480x360+80+0")
    );
    assert_eq!(
        plan_with(CropPreset::Square, Some((640, 359))).property("video-crop"),
        Some("359x359+140+0")
    );
    assert_eq!(
        plan_with(CropPreset::Square, None).property("video-crop"),
        Some(""),
        "SW crop waits until mpv reports video geometry"
    );
    assert_eq!(
        plan_with(CropPreset::Square, Some((1, 1))).property("video-crop"),
        Some(""),
        "degenerate geometry does not emit an invalid crop"
    );
    for ((width, height), crop, expected) in [
        ((2, 2), CropPreset::Square, "2x2+0+0"),
        ((3, 3), CropPreset::Square, "3x3+0+0"),
        ((15, 9), CropPreset::Square, "9x9+3+0"),
        ((9, 15), CropPreset::Standard16x9, "9x5+0+5"),
        ((2, 3), CropPreset::Standard16x9, "2x1+0+1"),
        ((17, 9), CropPreset::Wide21x9, "17x7+0+1"),
    ] {
        let plan = plan_with(crop, Some((width, height)));
        assert_eq!(
            plan.property("video-crop"),
            Some(expected),
            "tiny or odd source {width}x{height} with {crop:?}"
        );
    }
    assert_eq!(
        plan_video_adjustments(
            &VideoAdjustments {
                crop: CropPreset::Wide21x9,
                ..VideoAdjustments::default()
            },
            RotationMechanism::VideoRotateProperty,
            None,
            Some((640, 360)),
        )
        .property("video-crop"),
        Some("21:9"),
        "GPU keeps mpv's hardware-safe crop property"
    );
}

#[test]
fn video_plan_rejects_unsafe_custom_filters_without_dropping_other_filters() {
    let plan = plan_video_adjustments(
        &VideoAdjustments {
            flip: FlipMode::Vertical,
            custom_filters: "hflip;quit".to_string(),
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    assert!(plan.custom_filters_rejected);
    assert_eq!(plan.filter_chain.as_deref(), Some("vflip"));
    assert!(plan.requires_copy_back);

    let only_bad = plan_video_adjustments(
        &VideoAdjustments {
            custom_filters: "movie=/tmp/a.mp4".to_string(),
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    assert!(only_bad.custom_filters_rejected);
    assert_eq!(only_bad.filter_chain, None);
    assert!(!only_bad.requires_copy_back);
}

#[test]
fn video_decode_mode_uses_copy_back_only_when_filters_need_system_frames() {
    let neutral = plan_video_adjustments(
        &VideoAdjustments::default(),
        RotationMechanism::VideoRotateProperty,
        Some(90),
        None,
    );
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::HardwareSafe, &neutral),
        DecodeMode::HardwareSafe,
        "neutral GPU adjustments keep zero-copy auto-safe decode"
    );
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::HardwareCopy, &neutral),
        DecodeMode::HardwareCopy,
        "explicit copy-back override stays copy-back"
    );
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::Software, &neutral),
        DecodeMode::Software,
        "forced software decode stays software"
    );

    let filtered = plan_video_adjustments(
        &VideoAdjustments {
            flip: FlipMode::Horizontal,
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::HardwareSafe, &filtered),
        DecodeMode::HardwareCopy,
        "filters switch GPU presentation to copy-back without losing hardware decode"
    );
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::HardwareCopy, &filtered),
        DecodeMode::HardwareCopy
    );
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::Software, &filtered),
        DecodeMode::Software
    );

    let sw_rotation = plan_video_adjustments(
        &VideoAdjustments::default(),
        RotationMechanism::TransposeFilter,
        Some(90),
        Some((640, 360)),
    );
    assert!(sw_rotation.requires_copy_back);
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::HardwareSafe, &sw_rotation),
        DecodeMode::HardwareCopy
    );

    let reset = plan_video_adjustments(
        &VideoAdjustments::default(),
        RotationMechanism::VideoRotateProperty,
        Some(90),
        None,
    );
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::HardwareSafe, &reset),
        DecodeMode::HardwareSafe,
        "reset returns to auto-safe zero-copy decode"
    );
}

#[test]
fn video_plan_attempt_builds_fallback_without_custom_filters_and_reconciles_decode() {
    let valid_custom = VideoAdjustments {
        custom_filters: "eq=contrast=1.1".to_string(),
        ..VideoAdjustments::default()
    };
    let attempt = plan_video_attempt(
        &valid_custom,
        RotationMechanism::VideoRotateProperty,
        None,
        Some((640, 360)),
    );
    assert_eq!(
        attempt.primary.filter_chain.as_deref(),
        Some("eq=contrast=1.1")
    );
    assert!(!attempt.primary.custom_filters_rejected);
    assert!(attempt.primary.requires_copy_back);
    let fallback = attempt.fallback.as_ref().expect("fallback plan");
    assert_eq!(fallback.filter_chain, None);
    assert!(fallback.custom_filters_rejected);
    assert!(!fallback.requires_copy_back);
    assert_eq!(fallback.properties, attempt.primary.properties);
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::HardwareSafe, &attempt.primary),
        DecodeMode::HardwareCopy
    );
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::HardwareSafe, fallback),
        DecodeMode::HardwareSafe,
        "custom-only fallback restores the zero-copy path"
    );

    let with_other_filters = plan_video_attempt(
        &VideoAdjustments {
            flip: FlipMode::Horizontal,
            custom_filters: "not_a_real_filter".to_string(),
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    let fallback = with_other_filters.fallback.as_ref().expect("fallback");
    assert_eq!(fallback.filter_chain.as_deref(), Some("hflip"));
    assert!(fallback.custom_filters_rejected);
    assert_eq!(
        decode_mode_for_video_plan(DecodeMode::HardwareSafe, fallback),
        DecodeMode::HardwareCopy,
        "fallback keeps copy-back while generated filters remain"
    );

    let invalid_pure = plan_video_attempt(
        &VideoAdjustments {
            custom_filters: "hflip;quit".to_string(),
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    assert!(invalid_pure.primary.custom_filters_rejected);
    assert!(invalid_pure.fallback.is_none());

    let neutral = plan_video_attempt(
        &VideoAdjustments::default(),
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    assert!(neutral.fallback.is_none());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one reconcile fixture covers primary, fallback, rollback, and failed rollback transitions"
)]
fn video_plan_reconcile_handles_fallback_and_atomic_rollback() {
    let custom_only = plan_video_attempt(
        &VideoAdjustments {
            custom_filters: "not_a_real_filter".to_string(),
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    let fallback = custom_only.fallback.clone().expect("fallback plan");
    let primary_filters = custom_only
        .primary
        .filter_chain
        .clone()
        .expect("primary filter chain");
    let fallback_filters = fallback.filter_chain.clone().unwrap_or_default();

    let events = std::cell::RefCell::new(Vec::new());
    let outcome = reconcile_video_plan_attempt(
        DecodeMode::HardwareSafe,
        DecodeMode::HardwareSafe,
        None,
        &custom_only,
        |mode| {
            events.borrow_mut().push(format!("decode:{mode:?}"));
            true
        },
        |filters| {
            events.borrow_mut().push(format!("filter:{filters}"));
            filters != primary_filters
        },
    );
    assert_eq!(
        outcome,
        VideoPlanOutcome::Applied {
            plan: fallback.clone(),
            decode_mode: DecodeMode::HardwareSafe,
            used_fallback: true,
        }
    );
    assert_eq!(
        events.into_inner(),
        vec![
            "decode:HardwareCopy".to_string(),
            format!("filter:{primary_filters}"),
            "decode:HardwareSafe".to_string(),
            format!("filter:{fallback_filters}"),
        ],
        "fallback restores auto-safe decode and filters together"
    );

    let filtered = plan_video_attempt(
        &VideoAdjustments {
            flip: FlipMode::Horizontal,
            custom_filters: "not_a_real_filter".to_string(),
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    let filtered_fallback = filtered.fallback.clone().expect("flip fallback");
    let filtered_primary_filters = filtered.primary.filter_chain.clone().unwrap();
    let events = std::cell::RefCell::new(Vec::new());
    let outcome = reconcile_video_plan_attempt(
        DecodeMode::HardwareSafe,
        DecodeMode::HardwareSafe,
        None,
        &filtered,
        |mode| {
            events.borrow_mut().push(format!("decode:{mode:?}"));
            true
        },
        |filters| {
            events.borrow_mut().push(format!("filter:{filters}"));
            filters != filtered_primary_filters
        },
    );
    assert_eq!(
        outcome,
        VideoPlanOutcome::Applied {
            plan: filtered_fallback,
            decode_mode: DecodeMode::HardwareCopy,
            used_fallback: true,
        },
        "fallback keeps copy-back when other filters still need it"
    );
    assert_eq!(
        events.into_inner(),
        vec![
            "decode:HardwareCopy".to_string(),
            format!("filter:{filtered_primary_filters}"),
            "filter:hflip".to_string(),
        ]
    );

    let previous = plan_video_adjustments(
        &VideoAdjustments {
            flip: FlipMode::Vertical,
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    let events = std::cell::RefCell::new(Vec::new());
    let outcome = reconcile_video_plan_attempt(
        DecodeMode::HardwareSafe,
        DecodeMode::HardwareCopy,
        Some(&previous),
        &custom_only,
        |mode| {
            events.borrow_mut().push(format!("decode:{mode:?}"));
            true
        },
        |filters| {
            events.borrow_mut().push(format!("filter:{filters}"));
            filters == "vflip"
        },
    );
    assert_eq!(
        outcome,
        VideoPlanOutcome::RolledBack {
            decode_mode: DecodeMode::HardwareCopy,
            restored: true,
        }
    );
    assert_eq!(
        events.into_inner(),
        vec![
            format!("filter:{primary_filters}"),
            "decode:HardwareSafe".to_string(),
            format!("filter:{fallback_filters}"),
            "decode:HardwareCopy".to_string(),
            "filter:vflip".to_string(),
        ]
    );

    let events = std::cell::RefCell::new(Vec::new());
    let outcome = reconcile_video_plan_attempt(
        DecodeMode::HardwareSafe,
        DecodeMode::HardwareSafe,
        None,
        &custom_only,
        |mode| {
            events.borrow_mut().push(format!("decode:{mode:?}"));
            mode == DecodeMode::HardwareCopy
        },
        |filters| {
            events.borrow_mut().push(format!("filter:{filters}"));
            filters.is_empty()
        },
    );
    assert_eq!(
        outcome,
        VideoPlanOutcome::RolledBack {
            decode_mode: DecodeMode::HardwareCopy,
            restored: false,
        },
        "rollback failure reports the actual promoted decode mode"
    );
    assert_eq!(
        events.into_inner(),
        vec![
            "decode:HardwareCopy".to_string(),
            format!("filter:{primary_filters}"),
            "decode:HardwareSafe".to_string(),
            "decode:HardwareSafe".to_string(),
            "filter:".to_string(),
        ]
    );
}

#[test]
fn native_mpv_rejects_unknown_custom_filter_and_accepts_fallback_plan() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let custom_only = plan_video_attempt(
        &VideoAdjustments {
            custom_filters: "not_a_real_filter".to_string(),
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    let primary = &custom_only.primary;
    let fallback = custom_only
        .fallback
        .as_ref()
        .expect("custom filter has a fallback plan");
    let mpv = create_mpv(DecodeMode::HardwareSafe)
        .expect("native mpv initializes without devices or display");
    let primary_hwdec = decode_mode_for_video_plan(DecodeMode::HardwareSafe, primary).hwdec();
    mpv.set_property_string("hwdec", primary_hwdec)
        .expect("copy-back promotion is accepted");
    assert_eq!(
        mpv.get_property_string("hwdec").as_deref(),
        Some("auto-copy")
    );
    assert!(
        mpv.set_property_string("vf", primary.filter_chain.as_deref().unwrap_or(""))
            .is_err(),
        "unknown custom filter is rejected by mpv"
    );
    let fallback_hwdec = decode_mode_for_video_plan(DecodeMode::HardwareSafe, fallback).hwdec();
    assert_eq!(fallback_hwdec, "auto-safe");
    mpv.set_property_string("hwdec", fallback_hwdec)
        .expect("fallback restores auto-safe decode");
    assert_eq!(
        mpv.get_property_string("hwdec").as_deref(),
        Some("auto-safe")
    );
    mpv.set_property_string("vf", fallback.filter_chain.as_deref().unwrap_or(""))
        .expect("fallback filter chain clears");

    let with_flip = plan_video_attempt(
        &VideoAdjustments {
            flip: FlipMode::Horizontal,
            custom_filters: "not_a_real_filter".to_string(),
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    assert!(
        mpv.set_property_string(
            "vf",
            with_flip.primary.filter_chain.as_deref().unwrap_or("")
        )
        .is_err()
    );
    let flip_fallback = with_flip.fallback.as_ref().expect("flip fallback");
    assert_eq!(flip_fallback.filter_chain.as_deref(), Some("hflip"));
    mpv.set_property_string("hwdec", "auto-copy")
        .expect("copy-back for flip fallback");
    mpv.set_property_string("vf", flip_fallback.filter_chain.as_deref().unwrap_or(""))
        .expect("generated flip filter survives dropped custom filter");
}

#[test]
fn video_plan_high_quality_scaling_maps_verified_scaler_profiles() {
    let neutral = plan_video_adjustments(
        &VideoAdjustments::default(),
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    assert!(!neutral.high_quality_scaling);
    assert_eq!(neutral.property("scale"), None);

    let high = plan_video_adjustments(
        &VideoAdjustments {
            high_quality_scaling: true,
            ..VideoAdjustments::default()
        },
        RotationMechanism::VideoRotateProperty,
        None,
        None,
    );
    assert!(high.high_quality_scaling);
    assert_eq!(high.property("scale"), Some(HIGH_QUALITY_SCALE_SCALER));
    assert_eq!(high.property("dscale"), Some(HIGH_QUALITY_DSCALE_SCALER));
    assert_eq!(high.property("cscale"), Some(HIGH_QUALITY_CSCALE_SCALER));
    assert_eq!(high.filter_chain, None);
    assert!(!high.requires_copy_back);
}

#[test]
fn native_mpv_accepts_video_adjustments_and_rejects_unknown_filters_cleanly() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let adjustments = VideoAdjustments {
        aspect: AspectRatio::Standard4x3,
        crop: CropPreset::Standard4x3,
        zoom: ZoomMode::Half,
        rotation: VideoRotation::Clockwise270,
        flip: FlipMode::Both,
        deinterlace: DeinterlaceMode::Bwdif,
        brightness: -0.5,
        contrast: 1.4,
        saturation: 0.7,
        gamma: 1.5,
        hue: -45.0,
        pan_x: 0.5,
        pan_y: -0.25,
        high_quality_scaling: true,
        custom_filters: "hflip,eq=brightness=0.1".to_string(),
    };
    let plan = plan_video_adjustments(
        &adjustments,
        RotationMechanism::VideoRotateProperty,
        Some(90),
        Some((640, 360)),
    );
    let mpv = create_mpv(DecodeMode::HardwareSafe)
        .expect("native mpv initializes without devices or display");
    for (name, value) in &plan.properties {
        mpv.set_property_string(name, value)
            .unwrap_or_else(|error| panic!("{name}={value} rejected: {error}"));
    }
    let vf = plan.filter_chain.as_deref().unwrap_or("");
    mpv.set_property_string("vf", vf)
        .unwrap_or_else(|error| panic!("vf={vf} rejected: {error}"));
    mpv.set_property_string("hwdec", "auto-copy")
        .expect("runtime hwdec switch to copy-back is accepted");
    assert_eq!(
        mpv.get_property_string("hwdec").as_deref(),
        Some("auto-copy")
    );
    mpv.set_property_string("hwdec", "auto-safe")
        .expect("runtime hwdec restore to auto-safe is accepted");
    assert_eq!(
        mpv.get_property_string("hwdec").as_deref(),
        Some("auto-safe")
    );
    assert!(
        mpv.set_property_string("vf", "definitely_not_a_real_filter")
            .is_err(),
        "unknown filters return an error instead of crashing playback"
    );
    mpv.set_property_string("vf", "")
        .expect("empty vf clears filters");
    for deinterlace in ["no", "auto", "yes"] {
        mpv.set_property_string("deinterlace", deinterlace)
            .unwrap_or_else(|error| panic!("deinterlace={deinterlace} rejected: {error}"));
    }
    mpv.set_property_string("video-crop", "")
        .expect("empty video-crop restores container crop");
    assert_eq!(
        mpv.get_property_string("scale").as_deref(),
        Some(HIGH_QUALITY_SCALE_SCALER)
    );
    assert_eq!(
        mpv.get_property_string("video-rotate").as_deref(),
        Some("270"),
        "GPU numeric rotation maps only the user rotation"
    );
    let sw_crop = plan_video_adjustments(
        &adjustments,
        RotationMechanism::TransposeFilter,
        Some(90),
        Some((640, 360)),
    );
    if let Some(crop) = sw_crop.property("video-crop")
        && !crop.is_empty()
    {
        mpv.set_property_string("video-crop", crop)
            .unwrap_or_else(|error| panic!("SW video-crop={crop} rejected: {error}"));
    }
}

#[test]
fn native_mpv_accepts_audio_io_properties_and_observes_device_list() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::Software)
        .expect("native mpv initializes without devices or display");
    for device in ["auto", "pulse"] {
        mpv.set_property_string("audio-device", device)
            .unwrap_or_else(|error| panic!("audio-device={device} rejected: {error}"));
    }
    for ceiling in [100.0, 150.0, 200.0] {
        mpv.set_property_f64("volume-max", ceiling)
            .unwrap_or_else(|error| panic!("volume-max={ceiling} rejected: {error}"));
    }
    for mode in ["no", "track", "album"] {
        mpv.set_property_string("replaygain", mode)
            .unwrap_or_else(|error| panic!("replaygain={mode} rejected: {error}"));
    }
    for channels in ["auto", "mono", "stereo", "5.1", "7.1"] {
        mpv.set_property_string("audio-channels", channels)
            .unwrap_or_else(|error| panic!("audio-channels={channels} rejected: {error}"));
    }
    for spdif in ["", "ac3", "ac3,dts", "ac3,eac3,dts,dts-hd,truehd"] {
        mpv.set_property_string("audio-spdif", spdif)
            .unwrap_or_else(|error| panic!("audio-spdif={spdif:?} rejected: {error}"));
    }
    for delay in [-10.0, -0.05, 0.0, 0.05, 10.0] {
        mpv.set_property_f64("audio-delay", delay)
            .unwrap_or_else(|error| panic!("audio-delay={delay} rejected: {error}"));
    }
    let list = mpv.get_property_node("audio-device-list");
    if let Some(node) = list {
        assert!(
            parse_audio_device_list(Some(&node)).is_some(),
            "audio-device-list parses as an array when reported"
        );
    }
}

#[test]
fn native_volume_ceiling_mapping_allows_boost_without_breaking_100_percent() {
    assert!((volume_to_mpv_with_ceiling(1.0, 100) - 100.0).abs() < f64::EPSILON);
    assert!((volume_to_mpv_with_ceiling(0.125, 100) - 50.0).abs() < 1e-9);
    assert!((volume_to_mpv_with_ceiling(1.0, 150) - 150.0).abs() < f64::EPSILON);
    assert!((volume_to_mpv_with_ceiling(1.0, 200) - 200.0).abs() < f64::EPSILON);
    assert!(volume_to_mpv_with_ceiling(1.0, 200) > 100.0);
    assert!(volume_to_mpv_with_ceiling(0.5, 200) > 100.0);

    for ceiling in [100, 150, 200] {
        for fraction in [0.0, 0.1, 0.5, 0.9, 1.0] {
            let mpv_volume = volume_to_mpv_with_ceiling(fraction, ceiling);
            let roundtrip = mpv_volume_to_fraction_with_ceiling(mpv_volume, ceiling);
            assert!(
                (roundtrip - f64::from(fraction)).abs() < 1e-6,
                "ceiling {ceiling} fraction {fraction} -> {mpv_volume} -> {roundtrip}"
            );
        }
    }
    assert!((volume_to_mpv_with_ceiling(1.0, 999) - 200.0).abs() < f64::EPSILON);
    assert!((volume_to_mpv_with_ceiling(1.0, 0) - 100.0).abs() < f64::EPSILON);
    assert_eq!(mpv_volume_to_fraction_with_ceiling(f64::NAN, 200), 0.0);
    assert_eq!(mpv_volume_to_fraction_with_ceiling(-5.0, 200), 0.0);
    assert_eq!(
        external_audio_add_args("/tmp/commentary.ac3"),
        ["audio-add", "/tmp/commentary.ac3", "select"],
        "external audio adds the track and selects it as active"
    );
}

#[test]
fn native_observations_payload_and_snapshot_map_audio_observed_fields() {
    let observations = full_observations();
    let payload: serde_json::Value =
        serde_json::from_str(&observations.payload_json()).expect("valid native payload");
    assert_eq!(payload["audioDevice"], "auto");
    assert_eq!(payload["audioDevices"][0]["name"], "auto");
    assert_eq!(payload["volumeMax"], 100.0);
    assert_eq!(payload["replaygain"], "no");
    assert_eq!(payload["audioChannels"], "auto");
    assert_eq!(payload["audioSpdif"], "ac3");
    assert_eq!(payload["audioDelay"], 0.0);

    let mut backend = NativeBackend::new(PresentationMode::Auto);
    let snapshot = decoded_snapshot(decode_payload(
        &mut backend,
        Some(PlayerStatePayload::new(observations.payload_json())),
    ));
    assert_eq!(
        snapshot.audio_device,
        Some(crate::state::player_ui_state::AudioOutputDeviceSelection::Auto)
    );
    assert_eq!(
        snapshot
            .audio_devices
            .as_ref()
            .map(|devices| devices[0].name.as_str()),
        Some("auto")
    );

    let mut boosted = full_observations();
    boosted.volume_ceiling_percent = 200;
    boosted.volume = Some(volume_to_mpv_with_ceiling(0.5, 200));
    let snapshot = decoded_snapshot(decode_payload(
        &mut backend,
        Some(PlayerStatePayload::new(boosted.payload_json())),
    ));
    assert!(
        snapshot
            .volume
            .is_some_and(|volume| (volume - 0.5).abs() < 1e-5),
        "200% ceiling maps the observed mpv volume back to the same slider fraction"
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one libmpv fixture verifies every audio effect filter and preserved non-effect properties"
)]
fn native_mpv_accepts_audio_effect_filters_and_preserves_other_audio_video_properties() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::Software)
        .expect("native mpv initializes without devices or display");
    mpv.set_property_f64("audio-delay", 0.25)
        .expect("audio-delay accepts");
    mpv.set_property_f64("volume-max", 200.0)
        .expect("volume-max accepts");
    mpv.set_property_string("replaygain", "album")
        .expect("replaygain accepts");
    mpv.set_property_string("audio-channels", "stereo")
        .expect("audio-channels accepts");
    mpv.set_property_string("vf", "hflip")
        .expect("video filter accepts");

    let effects = AudioEffects {
        equalizer: Equalizer {
            enabled: true,
            headroom: true,
            preamp_db: -2.0,
            bands_db: [4.0, 0.0, -3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.5],
            ..Equalizer::default()
        },
        compressor: true,
        normalizer: true,
        stereo_widen: 0.5,
        crossfeed: 0.4,
        spatializer: true,
        stereo_mode: StereoMode::Karaoke,
        pitch_semitones: -5.0,
        pitch_correction: true,
        custom_filters: "volume=-1dB,equalizer=f=1000:t=q:w=1:g=1".to_string(),
    };
    let plan = plan_audio_effects(&effects);
    for (property, value) in plan.properties() {
        mpv.set_property_string(property, &value)
            .unwrap_or_else(|error| panic!("{property}={value} rejected: {error}"));
    }
    assert_eq!(
        mpv.get_property_string(PITCH_CORRECTION_PROPERTY)
            .as_deref(),
        Some("yes")
    );
    mpv.set_property_f64("speed", 1.5)
        .expect("speed remains accepted with rubberband pitch filter");
    mpv.set_property_string("audio-pitch-correction", "no")
        .expect("pitch correction toggle accepts no");
    assert_eq!(
        mpv.get_property_string(PITCH_CORRECTION_PROPERTY)
            .as_deref(),
        Some("no")
    );
    let observed_speed = mpv
        .get_property_node("speed")
        .and_then(|node| numeric_value(&node));
    assert!(
        observed_speed.is_some_and(|speed| (speed - 1.5).abs() < 1e-6),
        "pitch filter keeps independent playback speed: {observed_speed:?}"
    );
    let observed_delay = mpv
        .get_property_node("audio-delay")
        .and_then(|node| numeric_value(&node));
    assert!(
        observed_delay.is_some_and(|delay| (delay - 0.25).abs() < 1e-6),
        "audio effects do not disturb PR-7 audio delay: {observed_delay:?}"
    );
    let observed_ceiling = mpv
        .get_property_node("volume-max")
        .and_then(|node| numeric_value(&node));
    assert!(
        observed_ceiling.is_some_and(|ceiling| (ceiling - 200.0).abs() < 1e-6),
        "audio effects do not disturb PR-7 volume ceiling: {observed_ceiling:?}"
    );
    assert_eq!(
        mpv.get_property_string("replaygain").as_deref(),
        Some("album")
    );
    assert_eq!(
        mpv.get_property_string("audio-channels").as_deref(),
        Some("stereo")
    );
    assert_eq!(
        mpv.get_property_string("vf").as_deref(),
        Some("hflip"),
        "audio effects do not disturb PR-6 video filters"
    );

    let reset = plan_audio_effects(&AudioEffects::default());
    assert_eq!(reset.af, None);
    mpv.set_property_string(AF_PROPERTY, "")
        .expect("reset clears af");
    mpv.set_property_string(
        PITCH_CORRECTION_PROPERTY,
        reset
            .property(PITCH_CORRECTION_PROPERTY)
            .expect("pitch property"),
    )
    .expect("reset restores pitch correction default");
    assert_eq!(
        mpv.get_property_string(PITCH_CORRECTION_PROPERTY)
            .as_deref(),
        Some("yes")
    );
}

#[test]
fn native_mpv_accepts_repeat_speed_frame_step_and_exact_seek_commands() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_headless_mpv();
    for speed in [0.25, 0.5, 1.0, 8.0, 16.0] {
        mpv.set_property_f64("speed", speed)
            .unwrap_or_else(|error| panic!("speed {speed} rejected: {error}"));
        let observed = mpv
            .get_property_node("speed")
            .and_then(|node| numeric_value(&node));
        assert!(
            observed.is_some_and(|value| (value - speed).abs() < 1e-6),
            "observed speed {observed:?} matches {speed}"
        );
    }
    mpv.set_property_string("loop-file", loop_file_value(RepeatMode::File))
        .expect("loop-file inf accepts");
    assert_eq!(mpv.get_property_string("loop-file").as_deref(), Some("inf"));
    mpv.set_property_string("loop-file", loop_file_value(RepeatMode::Off))
        .expect("loop-file no accepts");
    assert_eq!(mpv.get_property_string("loop-file").as_deref(), Some("no"));

    mpv.set_property_string(AF_PROPERTY, "rubberband=pitch-scale=1.0")
        .expect("pitch correction filter accepts");
    mpv.set_property_f64("speed", speed_to_mpv(16.0))
        .expect("16x speed stays accepted with pitch correction");
    let observed = mpv
        .get_property_node("speed")
        .and_then(|node| numeric_value(&node));
    assert!(
        observed.is_some_and(|speed| (speed - 16.0).abs() < 1e-6),
        "pitch filter keeps independent 16x speed: {observed:?}"
    );
    mpv.set_property_string(AF_PROPERTY, "")
        .expect("clears pitch filter");

    let dir = tempfile::tempdir().expect("transport fixture tempdir");
    let Some(fixture) = make_capture_fixture(dir.path()) else {
        return;
    };
    let fixture_path = fixture.to_str().expect("fixture path utf-8");
    mpv.command(&["loadfile", fixture_path, "replace"])
        .expect("load transport fixture");
    let deadline = Instant::now() + Duration::from_secs(5);
    while playback_time_secs(&mpv).is_none() && Instant::now() < deadline {
        while mpv.next_event(0.0).is_some() {}
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        playback_time_secs(&mpv).is_some(),
        "transport fixture must report playback time before seeking"
    );
    mpv.set_property_flag("pause", true)
        .expect("pause fixture for frame stepping");
    let exact = seek_command_args(0.2, SeekMode::Exact).expect("exact seek args");
    let exact_refs: Vec<&str> = exact.iter().map(String::as_str).collect();
    mpv.command(&exact_refs)
        .expect("mpv accepts exact absolute seek");
    let keyframe = seek_command_args(0.0, SeekMode::Keyframe).expect("keyframe seek args");
    let keyframe_refs: Vec<&str> = keyframe.iter().map(String::as_str).collect();
    mpv.command(&keyframe_refs)
        .expect("mpv accepts keyframe absolute seek");
    mpv.command(&[frame_step_command(FrameStepDirection::Forward)])
        .expect("mpv accepts frame-step");
    mpv.command(&[frame_step_command(FrameStepDirection::Back)])
        .expect("mpv accepts frame-back-step");
}

#[test]
fn native_mpv_rejects_bad_audio_filter_and_fallback_chain_succeeds() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::Software)
        .expect("native mpv initializes without devices or display");
    let effects = AudioEffects {
        compressor: true,
        custom_filters: "notarealfilter=1".to_string(),
        ..AudioEffects::default()
    };
    let attempt = plan_audio_effects_attempt(&effects);
    assert!(
        attempt
            .primary
            .af
            .as_deref()
            .is_some_and(|af| af.contains("notarealfilter"))
    );
    assert_eq!(attempt.fallbacks.len(), 1);
    assert!(attempt.fallbacks[0].custom_filters_rejected);
    assert_eq!(
        attempt.fallbacks[0].af.as_deref(),
        Some("acompressor=threshold=0.125:ratio=4:attack=20:release=250")
    );
    assert!(
        mpv.set_property_string(
            AF_PROPERTY,
            attempt.primary.af.as_deref().unwrap_or_default()
        )
        .is_err(),
        "mpv rejects unknown filters cleanly"
    );
    mpv.set_property_string(
        AF_PROPERTY,
        attempt.fallbacks[0].af.as_deref().unwrap_or_default(),
    )
    .expect("fallback chain without custom filters applies");
    assert!(
        mpv.set_property_string(AF_PROPERTY, "").is_ok(),
        "empty af clears filters"
    );
}

fn capture_tool_available(tool: &str) -> bool {
    std::process::Command::new(tool)
        .arg("-version")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn make_capture_fixture(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    if !capture_tool_available("ffmpeg") {
        return None;
    }
    let path = dir.join("capture-fixture.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=0x204060:s=640x360:r=24:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=3",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "24",
            "-c:a",
            "aac",
            "-b:a",
            "64k",
        ])
        .arg(&path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    (status.success() && path.is_file()).then_some(path)
}

fn sw_capture_renderer(mpv: &Mpv) -> (SwRenderContext, RenderBuffer) {
    let wake = std::sync::Arc::new(UpdateWake::new());
    let render = create_sw_render_context(mpv.handle_addr(), wake)
        .expect("software render context initializes");
    let buffer = RenderBuffer::new_zeroed(1280 * 720 * 4, 64).expect("capture render buffer");
    (render, buffer)
}

fn capture_frame_for_test(
    mpv: &Mpv,
    path: &std::path::Path,
    format: ScreenshotFormat,
    include_subtitles: bool,
) -> Result<(u32, u32), capture::CaptureError> {
    capture_frame_command(mpv, path, include_subtitles)?;
    let cancelled = std::sync::atomic::AtomicBool::new(false);
    finalize_screenshot_file(path, format, &cancelled)
}

fn pump_capture_frames(
    mpv: &Mpv,
    render: &SwRenderContext,
    buffer: &mut RenderBuffer,
    duration: Duration,
    until: impl Fn(&Mpv) -> bool,
) {
    let deadline = Instant::now() + duration;
    loop {
        while mpv.next_event(0.0).is_some() {}
        if render.update() & render_update_frame_flag() != 0 {
            render
                .render(1280, 720, buffer, 1280 * 4)
                .expect("scaled render target renders");
        }
        if until(mpv) || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}

fn playback_time_secs(mpv: &Mpv) -> Option<f64> {
    mpv.get_property_string("time-pos")
        .and_then(|value| value.parse::<f64>().ok())
}

fn create_headless_mpv() -> Mpv {
    let mpv = create_mpv(DecodeMode::Software).expect("native mpv initializes without display");
    mpv.set_property_string("ao", "null")
        .expect("null audio output accepts");
    mpv
}

#[test]
fn native_mpv_screenshot_saves_source_resolution_with_and_without_subtitles() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let dir = tempfile::tempdir().expect("capture tempdir");
    let Some(fixture) = make_capture_fixture(dir.path()) else {
        return;
    };
    let subtitle = dir.path().join("capture.srt");
    std::fs::write(
        &subtitle,
        "1\n00:00:00,000 --> 00:00:05,000\nVistora capture subtitle\n",
    )
    .expect("write capture subtitle");
    let fixture_path = fixture.to_str().expect("fixture path utf-8");
    let subtitle_path = subtitle.to_str().expect("subtitle path utf-8");

    let mpv = create_mpv(DecodeMode::Software).expect("native mpv");
    let (render, mut buffer) = sw_capture_renderer(&mpv);
    mpv.command(&["loadfile", fixture_path, "replace"])
        .expect("load fixture");
    mpv.set_property_flag("pause", false)
        .expect("resume playback");
    pump_capture_frames(&mpv, &render, &mut buffer, Duration::from_secs(5), |mpv| {
        playback_time_secs(mpv).is_some_and(|time| time >= 0.35)
    });
    mpv.command(&["sub-add", subtitle_path, "select"])
        .expect("select subtitle");
    pump_capture_frames(&mpv, &render, &mut buffer, Duration::from_secs(2), |mpv| {
        mpv.get_property_string("sub-text")
            .is_some_and(|text| text.contains("Vistora"))
    });

    let with_subtitles = dir.path().join("with-subtitles.png");
    let video_only = dir.path().join("video-only.png");
    let jpeg = dir.path().join("frame.jpg");
    assert_eq!(
        capture_frame_for_test(&mpv, &with_subtitles, ScreenshotFormat::Png, true)
            .expect("subtitles screenshot"),
        (640, 360),
        "screenshot keeps source dimensions even with a 1280x720 render target"
    );
    assert_eq!(
        capture_frame_for_test(&mpv, &video_only, ScreenshotFormat::Png, false)
            .expect("video screenshot"),
        (640, 360)
    );
    assert_eq!(
        capture_frame_for_test(&mpv, &jpeg, ScreenshotFormat::Jpeg, false)
            .expect("jpeg screenshot"),
        (640, 360)
    );

    let with_bytes = std::fs::read(&with_subtitles).expect("read subtitles screenshot");
    let video_bytes = std::fs::read(&video_only).expect("read video screenshot");
    assert_ne!(
        with_bytes, video_bytes,
        "subtitles and video flags must produce different rendered frames"
    );
    assert_eq!(
        capture::image_file_dimensions(&with_subtitles, ScreenshotFormat::Png)
            .expect("png dimensions"),
        (640, 360)
    );
    let jpeg_bytes = std::fs::read(&jpeg).expect("read jpeg screenshot");
    assert_eq!(&jpeg_bytes[..2], &[0xFF, 0xD8], "JPEG magic is present");
    assert_eq!(
        capture::image_file_dimensions(&jpeg, ScreenshotFormat::Jpeg).expect("jpeg dimensions"),
        (640, 360)
    );
}

#[test]
fn native_mpv_stream_record_start_stop_produces_playable_mkv() {
    if super::library::MpvLibrary::availability().is_err() || !capture_tool_available("ffprobe") {
        return;
    }
    let dir = tempfile::tempdir().expect("capture tempdir");
    let Some(fixture) = make_capture_fixture(dir.path()) else {
        return;
    };
    let fixture_path = fixture.to_str().expect("fixture path utf-8");
    let mpv = create_headless_mpv();
    let (render, mut buffer) = sw_capture_renderer(&mpv);
    mpv.command(&["loadfile", fixture_path, "replace"])
        .expect("load fixture");
    mpv.set_property_flag("pause", false)
        .expect("resume playback");
    pump_capture_frames(&mpv, &render, &mut buffer, Duration::from_secs(5), |mpv| {
        playback_time_secs(mpv).is_some_and(|time| time >= 0.3)
    });

    let output = dir.path().join("recording-test.mkv");
    start_stream_recording(&mpv, &output).expect("stream-record starts");
    pump_capture_frames(&mpv, &render, &mut buffer, Duration::from_secs(4), |mpv| {
        playback_time_secs(mpv).is_some_and(|time| time >= 1.8)
    });
    stop_stream_recording(&mpv).expect("stream-record stops");
    capture::wait_for_stable_file(
        &output,
        capture::RECORDING_STOP_TIMEOUT,
        capture::RECORDING_STOP_POLL,
    )
    .expect("recording file stabilizes");
    let bytes = capture::validate_recording_file(&output).expect("recording is a valid MKV");
    assert!(bytes > 1_000, "recording captured media packets: {bytes}");

    let output_path = output.to_str().expect("recording path utf-8");
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,width,height",
            "-of",
            "csv=p=0",
            output_path,
        ])
        .output()
        .expect("ffprobe runs");
    assert!(
        probe.status.success(),
        "ffprobe accepts the recording: {}",
        String::from_utf8_lossy(&probe.stderr)
    );
    let streams = String::from_utf8_lossy(&probe.stdout);
    assert!(
        streams
            .lines()
            .any(|line| line.starts_with("video") && line.contains("640") && line.contains("360")),
        "recording has 640x360 video: {streams}"
    );
    assert!(
        streams.lines().any(|line| line.starts_with("audio")),
        "recording has audio: {streams}"
    );
}

#[test]
fn recording_failure_log_classifies_recorder_disable_errors() {
    assert_eq!(
        recording_failure_log("recorder", "Writing header failed.\n"),
        Some("Writing header failed.".to_string())
    );
    assert_eq!(
        recording_failure_log(" lavf ", "Disabling recording."),
        Some("Disabling recording.".to_string())
    );
    assert_eq!(
        recording_failure_log("recorder", "Starting recording."),
        None
    );
    assert_eq!(recording_failure_log("lavf", "EOF reached."), None);
    assert_eq!(
        recording_failure_log("cplayer", "Disabling recording."),
        None
    );
    assert_eq!(
        recording_failure_log("ffmpeg", "Writing header failed."),
        None
    );
}

fn make_movtext_capture_fixture(dir: &std::path::Path) -> Option<std::path::PathBuf> {
    if !capture_tool_available("ffmpeg") {
        return None;
    }
    let subtitle = dir.join("movtext.srt");
    std::fs::write(
        &subtitle,
        "1\n00:00:00,000 --> 00:00:05,000\nVistora mov_text subtitle\n",
    )
    .ok()?;
    let path = dir.join("capture-movtext.mp4");
    let status = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=0x204060:s=640x360:r=24:d=3",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=3",
        ])
        .arg("-i")
        .arg(&subtitle)
        .args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:s",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "64k",
            "-c:s",
            "mov_text",
            "-shortest",
        ])
        .arg(&path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    (status.success() && path.is_file()).then_some(path)
}

fn spawn_capturing_session(
    fixture: &std::path::Path,
) -> (
    SessionHandle,
    FrameSignalReceiver,
    std::sync::Arc<FatalSlot>,
) {
    let mailbox = std::sync::Arc::new(FrameMailbox::new());
    let (signal, signal_receiver) = frame_signal_channel();
    let fatal = std::sync::Arc::new(FatalSlot::new());
    let mut session = SessionHandle::spawn(SessionConfig {
        initial: NativeSource {
            url: fixture.to_str().expect("fixture path utf-8").to_string(),
            subtitle_url: None,
            autoplay: true,
            source_token: 1,
        },
        render: RenderBackend::Software {
            mailbox,
            signal,
            decode_mode: DecodeMode::Software,
        },
        fatal: std::sync::Arc::clone(&fatal),
        controls_inset_px: 0.0,
    })
    .expect("native session spawns");
    session
        .wait_started(Duration::from_secs(10))
        .expect("native session starts");
    (session, signal_receiver, fatal)
}

fn request_session_snapshot(session: &SessionHandle) -> PlayerSnapshot {
    let (reply, receiver) = std::sync::mpsc::channel();
    assert!(
        session.send(NativeCommand::RequestState { reply }),
        "native session accepts state requests"
    );
    let payload = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("native state response");
    crate::player_backend::parse_state_payload(Some(&payload))
}

fn wait_for_session_snapshot(
    session: &SessionHandle,
    timeout: Duration,
    mut predicate: impl FnMut(&PlayerSnapshot) -> bool,
) -> PlayerSnapshot {
    let deadline = Instant::now() + timeout;
    loop {
        let snapshot = request_session_snapshot(session);
        if predicate(&snapshot) {
            return snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for native session snapshot; recording={:?}",
            snapshot.recording
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn send_capture_action(session: &SessionHandle, action: CaptureAction) -> CaptureOutcome {
    let (reply, receiver) = gpui_kit::base::async_util::unbounded();
    assert!(
        session.send(NativeCommand::Capture { action, reply }),
        "native session accepts capture commands"
    );
    receiver.recv_blocking().expect("capture outcome reply")
}

#[test]
fn native_session_recorder_failure_publishes_terminal_failure_and_cleans_output() {
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let dir = tempfile::tempdir().expect("capture tempdir");
    let Some(fixture) = make_movtext_capture_fixture(dir.path()) else {
        return;
    };
    let (session, _signal, fatal) = spawn_capturing_session(&fixture);
    wait_for_session_snapshot(&session, Duration::from_secs(5), |snapshot| {
        snapshot.position.is_some_and(|position| position >= 0.1)
    });
    let output = dir.path().join("failed-recording.mkv");
    let start = send_capture_action(
        &session,
        CaptureAction::StartRecording(RecordingRequest {
            path: output.clone(),
        }),
    );
    assert!(
        matches!(start, CaptureOutcome::RecordingStart { result: Ok(()), .. }),
        "recording start reply: {start:?}"
    );
    let snapshot = wait_for_session_snapshot(&session, Duration::from_secs(5), |snapshot| {
        snapshot.recording.as_ref().is_some_and(|state| {
            !state.active
                && state
                    .outcome
                    .as_ref()
                    .is_some_and(|outcome| outcome.status == BackendRecordingOutcomeStatus::Failed)
        })
    });
    let recording = snapshot.recording.expect("recording snapshot");
    let outcome = recording.outcome.expect("terminal failure outcome");
    assert_eq!(outcome.path, output.display().to_string());
    assert!(
        outcome.note.as_deref().is_some_and(|note| {
            note.contains("Writing header failed") || note.contains("Disabling recording")
        }),
        "failure note names recorder error: {:?}",
        outcome.note
    );
    assert!(
        !output.exists(),
        "recorder failure cleanup removes the partial output file"
    );
    assert!(
        fatal.get().is_none(),
        "recorder failure is not a fatal session error"
    );
    session.shutdown();
}

#[test]
fn native_session_recording_finalizes_and_saves_at_eof_with_keep_open() {
    if super::library::MpvLibrary::availability().is_err() || !capture_tool_available("ffprobe") {
        return;
    }
    let dir = tempfile::tempdir().expect("capture tempdir");
    let Some(fixture) = make_capture_fixture(dir.path()) else {
        return;
    };
    let (session, _signal, fatal) = spawn_capturing_session(&fixture);
    wait_for_session_snapshot(&session, Duration::from_secs(5), |snapshot| {
        snapshot.position.is_some_and(|position| position >= 0.1)
    });
    let output = dir.path().join("eof-recording.mkv");
    let start = send_capture_action(
        &session,
        CaptureAction::StartRecording(RecordingRequest {
            path: output.clone(),
        }),
    );
    assert!(
        matches!(start, CaptureOutcome::RecordingStart { result: Ok(()), .. }),
        "recording start reply: {start:?}"
    );
    let snapshot = wait_for_session_snapshot(&session, Duration::from_secs(8), |snapshot| {
        snapshot.recording.as_ref().is_some_and(|state| {
            !state.active
                && state
                    .outcome
                    .as_ref()
                    .is_some_and(|outcome| outcome.status == BackendRecordingOutcomeStatus::Saved)
        })
    });
    let recording = snapshot.recording.expect("recording snapshot");
    let outcome = recording.outcome.expect("terminal saved outcome");
    assert_eq!(outcome.path, output.display().to_string());
    assert!(
        output.exists(),
        "EOF finalization keeps the validated recording file"
    );
    let bytes = capture::validate_recording_file(&output).expect("EOF recording is a valid MKV");
    assert!(
        bytes > 1_000,
        "EOF recording captured media packets: {bytes}"
    );
    assert!(
        fatal.get().is_none(),
        "EOF finalization leaves session healthy"
    );
    session.shutdown();
}
