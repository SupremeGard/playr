use super::super::PlayerLoopAction;
use std::time::{Duration, Instant};

use super::super::{
    BackendCapabilities, PlayerBackend, PlayerCapability, PlayerPrefsApply, PlayerStateDecode,
    PlayerStateDecodeRequest, PlayerStatePayload, PlayerStateResponse, PresentationMode,
    SurfaceKind, SurfaceSource, TrackSelection,
};
use super::NativeBackend;
use super::ffi::{
    Event, MPV_ERROR_AO_INIT_FAILED, MPV_ERROR_VO_INIT_FAILED, Mpv, NodeValue, RenderBuffer,
};
use super::observed::{
    ObservedProperties, observed_video_rotation, parse_tracks, rotation_from_track_list,
    rotation_from_video_params,
};
use super::render::{
    DecodeMode, FrameFreshness, FrameMailbox, FrameUploadOutcome, HWDEC_ENV,
    INITIAL_REQUIRED_GENERATION, PublishOutcome, SourceFence, decode_mode_from_override,
    decode_mode_with_override, force_opaque_alpha, gpu_decode_mode_default,
    next_required_generation, platform_decode_mode_default,
};
use super::rotation::{Rotation, RotationMechanism, RotationPlan};
use super::session::{
    NativeFailure, NativeObservations, TrackPropertyChange, ass_override_value, buffered_value,
    create_mpv, error_code_for_mpv, failure_payload_json, loop_properties, mpv_log_level_is_warn,
    mpv_volume_to_fraction, rgba_to_mpv_color, seek_target_secs, speed_to_mpv, subtitle_add_args,
    subtitle_delay_value, subtitle_margin_for_inset, subtitle_position_value,
    subtitle_scale_for_percent, subtitle_source_path, subtitle_style_properties,
    summarize_track_list, track_selection_change, volume_to_mpv,
};
use super::sizing::{FrameLayout, RenderTargetSize, TargetSizeError};
use crate::player_snapshot::PlayerSnapshot;
use crate::services::diagnostics_service::WebViewBuildOutcome;
use crate::services::remux_service::RemuxInput;
use crate::services::remux_service::StreamMetadata;
use crate::services::remux_service::hardware::GpuBackend;
use crate::services::remux_service::progressive::{
    ProgressiveOptions, ProgressivePlan, ProgressiveSeekPlan, ProgressiveTimeline,
};
use crate::state::player_ui_state::{ChapterUi, MediaInfo, PlayerTrack, TrackId, TrackKind};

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
        muted: Some(false),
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
        media_info: Some(MediaInfo {
            container: Some("matroska,webm".to_string()),
            video_codec: Some("h264".to_string()),
            video_width: Some(1920),
            video_height: Some(1080),
            video_fps: Some(23.976),
            video_bitrate_bps: Some(8_000_000),
            video_pixel_format: Some("yuv420p".to_string()),
            video_color_matrix: Some("bt709".to_string()),
            video_color_transfer: Some("bt709".to_string()),
            video_color_primaries: Some("bt709".to_string()),
            video_color_range: Some("tv".to_string()),
            video_decoder: Some("vaapi".to_string()),
            audio_codec: Some("aac".to_string()),
            audio_channels: Some(6),
            audio_sample_rate: Some(48_000),
            audio_bitrate_bps: Some(384_000),
            dropped_frames: Some(2),
            decoder_dropped_frames: Some(1),
            buffered_secs: Some(8.0),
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
    assert_eq!(media.video_codec.as_deref(), Some("h264"));
    assert_eq!(media.video_width, Some(1920));
    assert_eq!(media.audio_channels, Some(6));
    assert_eq!(media.video_decoder.as_deref(), Some("vaapi"));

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
    assert_eq!(speed_to_mpv(10.0), 4.0);
    assert_eq!(speed_to_mpv(0.1), 0.25);
    assert_eq!(speed_to_mpv(f32::NAN), 1.0);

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
    assert!(backend.take_ipc_commands().is_none());
    assert!(backend.request_state_poll().is_none());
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
    ui.session_overrides = PlayerSessionOverrides {
        video: Some(VideoAdjustments {
            brightness: 0.75,
            ..VideoAdjustments::default()
        }),
        ..PlayerSessionOverrides::default()
    };
    let prefs = PlayerPrefsApply::from_ui(&ui);
    assert_eq!(prefs.preferences.video.brightness, 0.75);
    assert_eq!(prefs.preferences.video.contrast, 1.0);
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
    for (name, value) in subtitle_style_properties(&SubtitleStyle::default()) {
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
