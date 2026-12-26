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
use super::render::{
    DecodeMode, FRAME_BYTES, FrameMailbox, force_opaque_alpha, platform_decode_mode,
};
use super::session::{
    NativeFailure, NativeObservations, TrackPropertyChange, ass_override_value, buffered_value,
    create_mpv, error_code_for_mpv, failure_payload_json, loop_properties, mpv_log_level_is_warn,
    mpv_volume_to_fraction, rgba_to_mpv_color, seek_target_secs, speed_to_mpv, subtitle_add_args,
    subtitle_delay_value, subtitle_margin_for_inset, subtitle_position_value,
    subtitle_scale_for_percent, subtitle_source_path, subtitle_style_properties,
    summarize_track_list, track_selection_change, volume_to_mpv,
};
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

    let mut pixels = vec![0xAB_u8; FRAME_BYTES];
    force_opaque_alpha(&mut pixels);
    assert!(
        pixels.as_chunks::<4>().0.iter().all(|pixel| {
            pixel[0] == 0xAB && pixel[1] == 0xAB && pixel[2] == 0xAB && pixel[3] == 255
        }),
        "every pixel keeps RGB and gets alpha 255"
    );
}

#[test]
fn native_frame_mailbox_preserves_buffer_and_rejects_wrong_size() {
    let mailbox = FrameMailbox::new();
    let mut first = mailbox.acquire_buffer().expect("first buffer");
    let first_ptr = first.as_mut_ptr();
    assert_eq!(first.len(), FRAME_BYTES);
    {
        let bytes = first.as_mut_slice();
        bytes[0] = 7;
        bytes[1] = 8;
        bytes[2] = 9;
        bytes[3] = 0;
        bytes[FRAME_BYTES - 4] = 11;
    }

    let small = RenderBuffer::new_zeroed(4, 64).expect("small buffer");
    assert_eq!(
        mailbox.publish(1, small),
        Err(format!(
            "native video frame is 4 bytes, expected {FRAME_BYTES}"
        ))
    );
    assert!(mailbox.take_latest_after(0).is_none());

    mailbox
        .publish(5, first)
        .expect("full-size frame publishes");
    let mut snapshot = mailbox
        .take_latest_after(0)
        .expect("latest frame is available");
    assert_eq!(snapshot.seq, 5);
    assert_eq!(snapshot.pixels.len(), FRAME_BYTES);
    assert_eq!(
        snapshot.pixels.as_mut_ptr(),
        first_ptr,
        "mailbox must hand off the same buffer without copying"
    );
    let pixels = snapshot.pixels.as_slice();
    assert_eq!(pixels[0], 7);
    assert_eq!(pixels[1], 8);
    assert_eq!(pixels[2], 9);
    assert_eq!(pixels[3], 0, "mailbox must not rewrite alpha");
    assert_eq!(pixels[FRAME_BYTES - 4], 11);
}

#[test]
fn native_frame_mailbox_publishes_latest_and_recycles_buffers() {
    let mailbox = FrameMailbox::new();
    let mut first = mailbox.acquire_buffer().expect("first buffer");
    let first_ptr = first.as_mut_ptr();
    mailbox.publish(1, first).expect("first frame publishes");

    let mut second = mailbox.acquire_buffer().expect("second buffer");
    let second_ptr = second.as_mut_ptr();
    assert_ne!(second_ptr, first_ptr, "latest frame stays owned by mailbox");
    mailbox.publish(2, second).expect("second frame publishes");

    let mut replaced = mailbox.acquire_buffer().expect("replaced buffer");
    assert_eq!(
        replaced.as_mut_ptr(),
        first_ptr,
        "replaced latest buffer returns to spare"
    );
    mailbox.recycle(replaced);

    let mut latest = mailbox
        .take_latest_after(1)
        .expect("newer frame is delivered");
    assert_eq!(latest.seq, 2, "latest frame wins");
    assert_eq!(latest.pixels.as_mut_ptr(), second_ptr);
    mailbox.recycle(latest.pixels);

    let mut reused = mailbox.acquire_buffer().expect("reused buffer");
    assert_eq!(
        reused.as_mut_ptr(),
        second_ptr,
        "recycled foreground buffer is reused"
    );
}

#[test]
fn native_frame_mailbox_skips_and_recycles_stale_snapshots() {
    let mailbox = FrameMailbox::new();
    let mut buffer = mailbox.acquire_buffer().expect("buffer");
    let buffer_ptr = buffer.as_mut_ptr();
    mailbox.publish(5, buffer).expect("frame publishes");

    assert!(
        mailbox.take_latest_after(5).is_none(),
        "already uploaded sequence is skipped"
    );
    let mut buffer = mailbox.acquire_buffer().expect("buffer");
    assert_eq!(
        buffer.as_mut_ptr(),
        buffer_ptr,
        "skipped snapshot buffer returns to spare"
    );
    mailbox.publish(4, buffer).expect("older frame publishes");
    assert!(
        mailbox.take_latest_after(5).is_none(),
        "older sequence is skipped"
    );
    let mut buffer = mailbox.acquire_buffer().expect("buffer");
    assert_eq!(
        buffer.as_mut_ptr(),
        buffer_ptr,
        "older snapshot buffer returns to spare"
    );
    assert!(mailbox.take_latest_after(0).is_none());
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
        decode_mode: platform_decode_mode(),
    };
    assert_eq!(software.decode_mode(), platform_decode_mode());
    assert_eq!(
        platform_decode_mode().hwdec(),
        if cfg!(target_os = "linux") {
            "no"
        } else {
            "auto-safe"
        }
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
    assert_eq!(DecodeMode::HardwareSafe.hwdec(), "auto-safe");
    if super::library::MpvLibrary::availability().is_err() {
        return;
    }
    let mpv = create_mpv(DecodeMode::HardwareSafe)
        .expect("hardware-safe mode initializes without devices or display");
    assert_eq!(
        mpv.get_property_string("hwdec").as_deref(),
        Some("auto-safe"),
        "GPU presentation mode must request safe hardware decoding"
    );
}
