use std::sync::Arc;
use std::time::Duration;

use super::progressive_support::{connect, read_simple_response, send_request, status_code};
use super::*;
use crate::services::playback::remux_service::hardware::GpuBackend;
use crate::services::playback::remux_service::progressive::{
    ProgressiveEvent, ProgressiveOptions, ProgressivePlan, VideoCrop, progressive_args,
    progressive_plan, start_progressive,
};
use crate::services::playback::worker_join::GatedJoinProbe;

fn probe(video: Option<&str>, audio: &[&str]) -> CodecProbe {
    CodecProbe {
        video: video.map(ToString::to_string),
        audio: audio.iter().map(|codec| (*codec).to_string()).collect(),
    }
}

fn assert_has_flags(args: &[String], flags: &[&str]) {
    for flag in flags {
        assert!(
            args.iter().any(|arg| arg == flag),
            "missing {flag:?}: {args:?}"
        );
    }
}

fn filter_arg(args: &[String]) -> &str {
    args.iter()
        .position(|arg| arg == "-vf")
        .and_then(|index| args.get(index + 1))
        .map(String::as_str)
        .expect("transcode filter")
}

#[test]
fn progressive_plan_selects_transcode_and_copy_plans() {
    assert_eq!(
        progressive_plan(&probe(Some("av1"), &["ac3"])),
        Some(ProgressivePlan::TranscodeAv1)
    );
    assert_eq!(
        progressive_plan(&probe(Some("AV1"), &["aac"])),
        Some(ProgressivePlan::TranscodeAv1)
    );
    assert_eq!(
        progressive_plan(&probe(Some("vp9"), &["ac3"])),
        Some(ProgressivePlan::TranscodeVp9)
    );
    assert_eq!(
        progressive_plan(&probe(Some("h264"), &["aac"])),
        Some(ProgressivePlan::CopyH264)
    );
    for video in ["hevc", "HEVC", " h265 ", "H265"] {
        assert_eq!(
            progressive_plan(&probe(Some(video), &["aac"])),
            Some(ProgressivePlan::TranscodeHevc),
            "HEVC/H.265 {video:?} must have a progressive transcode plan"
        );
    }
    for video in ["mpeg4", "vc1", "  "] {
        assert_eq!(progressive_plan(&probe(Some(video), &["aac"])), None);
    }
    assert_eq!(progressive_plan(&probe(None, &["aac"])), None);
}

#[test]
fn progressive_args_transcode_av1_cpu_with_filters() {
    let input = RemuxInput::Url("http://127.0.0.1:3347/s/token/Movie.mkv".to_string());
    let transcode = progressive_args(
        &input,
        ProgressivePlan::TranscodeAv1,
        ProgressiveOptions::default(),
        GpuBackend::Cpu,
    );
    let input_at = transcode
        .iter()
        .position(|arg| arg == "-i")
        .expect("input flag");
    let decoder_at = transcode
        .iter()
        .position(|arg| arg == "libdav1d")
        .expect("AV1 progressive transcode must use CPU libdav1d decode");
    assert!(decoder_at < input_at, "decoder before -i: {transcode:?}");
    assert_has_flags(
        &transcode,
        &[
            "-nostdin",
            "-i",
            "http://127.0.0.1:3347/s/token/Movie.mkv",
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "23",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "48",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-b:a",
            "192k",
            "-frag_duration",
            "500000",
            "-f",
            "mp4",
            "pipe:1",
        ],
    );
    assert!(
        !transcode
            .iter()
            .any(|arg| arg == "copy" || arg == "libopus")
    );
    assert!(transcode.iter().any(|arg| {
        arg.contains("frag_keyframe")
            && arg.contains("empty_moov")
            && arg.contains("default_base_moof")
    }));
    let simple_vf = filter_arg(&transcode);
    assert!(
        simple_vf.contains("min(1920,iw)")
            && simple_vf.contains("min(1080,ih)")
            && simple_vf.contains("flags=fast_bilinear")
            && simple_vf.contains("format=yuv420p")
            && !simple_vf.contains("pad="),
        "SDR aspect-preserving scale without padding: {simple_vf}"
    );
    assert!(
        !simple_vf.contains("zscale") && !simple_vf.contains("tonemap"),
        "SDR input must not be HDR tone-mapped: {simple_vf}"
    );
    let hdr = progressive_args(
        &input,
        ProgressivePlan::TranscodeAv1,
        ProgressiveOptions {
            hdr: true,
            ..ProgressiveOptions::default()
        },
        GpuBackend::Cpu,
    );
    let hdr_vf = filter_arg(&hdr);
    assert!(
        hdr_vf.contains("min(1920,iw)")
            && hdr_vf.contains("zscale")
            && hdr_vf.contains("tonemap")
            && hdr_vf.contains("bt709")
            && hdr_vf.contains("format=yuv420p")
            && !hdr_vf.contains("pad="),
        "HDR tone-map chain preserves source aspect without padding: {hdr_vf}"
    );
}

#[test]
fn progressive_args_av1_sets_dav1d_frame_delay_before_input() {
    let input = RemuxInput::Url("http://127.0.0.1:3347/s/token/Movie.mkv".to_string());
    let args = progressive_args(
        &input,
        ProgressivePlan::TranscodeAv1,
        ProgressiveOptions::default(),
        GpuBackend::Cpu,
    );
    let input_at = args.iter().position(|arg| arg == "-i").expect("input flag");
    let delay_at = args
        .iter()
        .position(|arg| arg == "-max_frame_delay")
        .expect("AV1 progressive decode must widen the dav1d frame delay");
    assert!(delay_at < input_at, "frame delay before -i: {args:?}");
    assert_eq!(
        args.get(delay_at + 1).map(String::as_str),
        Some("12"),
        "dav1d max_frame_delay enables frame-thread parallelism"
    );
    let vp9 = progressive_args(
        &input,
        ProgressivePlan::TranscodeVp9,
        ProgressiveOptions::default(),
        GpuBackend::Cpu,
    );
    assert!(!vp9.iter().any(|arg| arg == "-max_frame_delay"));
}

#[test]
fn progressive_args_hevc_uses_native_decoder_filters_and_runtime_encoder() {
    let input = RemuxInput::Url("http://127.0.0.1:3347/s/token/Movie.mkv".to_string());
    let cpu = progressive_args(
        &input,
        ProgressivePlan::TranscodeHevc,
        ProgressiveOptions::default(),
        GpuBackend::Cpu,
    );
    let input_at = cpu.iter().position(|arg| arg == "-i").expect("input flag");
    let c_v_at = cpu.iter().position(|arg| arg == "-c:v").expect("encoder");
    assert!(input_at < c_v_at, "HEVC auto-decodes before encoding");
    for forbidden in ["libdav1d", "-max_frame_delay"] {
        assert!(!cpu.iter().any(|arg| arg == forbidden));
    }
    assert_has_flags(&cpu, &["-c:v", "libx264", "-pix_fmt", "yuv420p"]);
    assert_has_flags(&cpu, &["-c:a", "aac", "-ac", "2", "-b:a", "192k"]);
    assert_has_flags(&cpu, &["-f", "mp4", "pipe:1"]);
    assert!(
        cpu.iter()
            .any(|arg| arg == "frag_keyframe+empty_moov+default_base_moof")
    );
    let sdr_vf = filter_arg(&cpu);
    assert!(
        sdr_vf.contains("min(1920,iw)")
            && sdr_vf.contains("format=yuv420p")
            && !sdr_vf.contains("pad="),
        "SDR HEVC aspect-preserving filter: {sdr_vf}"
    );
    assert!(!sdr_vf.contains("zscale") && !sdr_vf.contains("tonemap"));
    let hdr = progressive_args(
        &input,
        ProgressivePlan::TranscodeHevc,
        ProgressiveOptions {
            hdr: true,
            ..ProgressiveOptions::default()
        },
        GpuBackend::Cpu,
    );
    let hdr_vf = filter_arg(&hdr);
    assert!(
        hdr_vf.contains("zscale")
            && hdr_vf.contains("tonemap=hable")
            && hdr_vf.contains("bt709")
            && hdr_vf.contains("format=yuv420p")
            && !hdr_vf.contains("pad="),
        "HDR HEVC tone-map chain preserves source aspect without padding: {hdr_vf}"
    );
    let nvenc = progressive_args(
        &input,
        ProgressivePlan::TranscodeHevc,
        ProgressiveOptions {
            hdr: false,
            seek_start_secs: Some(20.0),
            fps_cap: Some(24),
            source_16_9: true,
            ..ProgressiveOptions::default()
        },
        GpuBackend::NvidiaDedicated { device: 0 },
    );
    let ss_at = nvenc.iter().position(|arg| arg == "-ss").expect("seek -ss");
    let nvenc_input = nvenc.iter().position(|arg| arg == "-i").expect("input");
    assert!(ss_at < nvenc_input, "-ss must precede -i: {nvenc:?}");
    assert_eq!(nvenc.get(ss_at + 1).map(String::as_str), Some("20.000"));
    assert_eq!(
        filter_arg(&nvenc),
        "fps=24,scale=1920:1080:flags=fast_bilinear,format=yuv420p"
    );
    assert_has_flags(&nvenc, &["h264_nvenc", "-gpu", "0"]);
    assert_has_flags(&nvenc, &["aac", "-ac", "2", "-b:a", "192k", "pipe:1"]);
    for forbidden in ["libx264", "libdav1d", "-max_frame_delay"] {
        assert!(!nvenc.iter().any(|arg| arg == forbidden));
    }
}

#[test]
fn progressive_args_crops_baked_letterbox_before_aspect_preserving_scale() {
    let input = RemuxInput::Url("http://127.0.0.1:3347/s/token/Movie.mkv".to_string());
    let options = ProgressiveOptions {
        source_16_9: true,
        crop: Some(VideoCrop {
            x: 0,
            y: 260,
            width: 3840,
            height: 1632,
        }),
        ..ProgressiveOptions::default()
    };
    let args = progressive_args(
        &input,
        ProgressivePlan::TranscodeHevc,
        options,
        GpuBackend::Cpu,
    );
    assert_eq!(
        filter_arg(&args),
        "crop=3840:1632:0:260,scale=w='min(1920,iw)':h='min(1080,ih)':force_original_aspect_ratio=decrease:force_divisible_by=2:flags=fast_bilinear,format=yuv420p",
        "baked bars must be cropped before an aspect-preserving scale"
    );
}

#[test]
fn progressive_args_sdr_48fps_caps_fps_fast_scales_and_emits_seek_ss() {
    let input = RemuxInput::Url("http://127.0.0.1:3347/s/token/Movie.mkv".to_string());
    let options = ProgressiveOptions {
        hdr: false,
        seek_start_secs: Some(20.0),
        fps_cap: Some(24),
        source_16_9: true,
        ..ProgressiveOptions::default()
    };
    let args = progressive_args(
        &input,
        ProgressivePlan::TranscodeAv1,
        options,
        GpuBackend::NvidiaDedicated { device: 0 },
    );
    let ss_at = args
        .iter()
        .position(|arg| arg == "-ss")
        .expect("seek restart must emit -ss before input");
    let input_at = args.iter().position(|arg| arg == "-i").expect("input flag");
    assert!(ss_at < input_at, "-ss must precede -i: {args:?}");
    assert_eq!(args.get(ss_at + 1).map(String::as_str), Some("20.000"));
    let vf = filter_arg(&args);
    assert_eq!(
        vf, "fps=24,scale=1920:1080:flags=fast_bilinear,format=yuv420p",
        "SDR 48fps 16:9 cap/fast path"
    );
    assert!(!vf.contains("zscale") && !vf.contains("tonemap") && !vf.contains("pad="));
    assert_has_flags(
        &args,
        &["libdav1d", "h264_nvenc", "-gpu", "0", "aac", "-ac", "2"],
    );
}

#[test]
fn progressive_args_nvenc_vp9_and_h264_copy_commands() {
    let input = RemuxInput::Url("http://127.0.0.1:3347/s/token/Movie.mkv".to_string());
    let vp9 = progressive_args(
        &input,
        ProgressivePlan::TranscodeVp9,
        ProgressiveOptions::default(),
        GpuBackend::Cpu,
    );
    assert!(!vp9.iter().any(|arg| arg == "libdav1d"));
    assert!(vp9.iter().any(|arg| arg == "libx264"));

    let nvenc = progressive_args(
        &input,
        ProgressivePlan::TranscodeAv1,
        ProgressiveOptions {
            hdr: true,
            ..ProgressiveOptions::default()
        },
        GpuBackend::NvidiaDedicated { device: 0 },
    );
    assert_has_flags(
        &nvenc,
        &[
            "h264_nvenc",
            "-gpu",
            "-preset",
            "p1",
            "-tune",
            "ll",
            "-surfaces",
            "1",
            "-async_depth",
            "1",
            "-bf",
            "0",
            "-g",
            "48",
        ],
    );
    assert!(!nvenc.iter().any(|arg| arg == "libx264"));
    assert!(nvenc.iter().any(|arg| arg == "libdav1d"));

    let copy = progressive_args(
        &input,
        ProgressivePlan::CopyH264,
        ProgressiveOptions::default(),
        GpuBackend::Cpu,
    );
    assert_has_flags(
        &copy,
        &[
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-frag_duration",
            "500000",
            "-f",
            "mp4",
            "pipe:1",
        ],
    );
    for forbidden in ["libdav1d", "libx264", "h264_nvenc"] {
        assert!(!copy.iter().any(|arg| arg == forbidden));
    }
    let copy_seek = progressive_args(
        &input,
        ProgressivePlan::CopyH264,
        ProgressiveOptions {
            seek_start_secs: Some(2.0),
            ..ProgressiveOptions::default()
        },
        GpuBackend::Cpu,
    );
    let input_at = copy_seek
        .iter()
        .position(|arg| arg == "-i")
        .expect("input flag");
    let ss_at = copy_seek
        .iter()
        .position(|arg| arg == "-ss")
        .expect("copy seek emits -ss");
    assert!(
        ss_at < input_at,
        "copy seek uses fast input-side -ss before -i: {copy_seek:?}"
    );
    assert_eq!(copy_seek.get(ss_at + 1).map(String::as_str), Some("2.000"));
}

#[test]
fn progressive_http_auth_head_and_range_are_loopback_token_gated() {
    let cancel = RemuxCancel::new();
    let started = start_progressive(
        RemuxInput::Url("http://127.0.0.1:1/never.mkv".to_string()),
        ProgressivePlan::CopyH264,
        ProgressiveOptions::default(),
        cancel.clone(),
    )
    .expect("start progressive session");
    let url = started.session.url().to_string();
    let (mut stream, authority, path) = connect(&url);
    let bad_path = path.replace("/stream.mp4", "/other.mp4");
    send_request(&mut stream, "GET", &bad_path, &authority, "");
    let response = read_simple_response(stream);
    assert_eq!(status_code(response.lines().next().unwrap_or("")), 403);

    let (mut stream, _authority, path) = connect(&url);
    send_request(&mut stream, "GET", &path, "evil.example:80", "");
    let response = read_simple_response(stream);
    assert_eq!(status_code(response.lines().next().unwrap_or("")), 403);

    let (mut stream, authority, path) = connect(&url);
    send_request(&mut stream, "POST", &path, &authority, "");
    let response = read_simple_response(stream);
    assert_eq!(status_code(response.lines().next().unwrap_or("")), 405);

    let (mut stream, authority, path) = connect(&url);
    send_request(&mut stream, "HEAD", &path, &authority, "");
    let response = read_simple_response(stream);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(
        response
            .to_ascii_lowercase()
            .contains("content-type: video/mp4")
    );
    assert!(
        response
            .to_ascii_lowercase()
            .contains("accept-ranges: none")
    );
    assert!(!cancel.is_cancelled());

    let (mut stream, authority, path) = connect(&url);
    send_request(&mut stream, "GET", &path, &authority, "Range: bytes=5-\r\n");
    let response = read_simple_response(stream);
    assert_eq!(status_code(response.lines().next().unwrap_or("")), 416);
    started.session.shutdown_and_join();
}

#[test]
fn progressive_failure_returns_503_and_emits_failed_event() {
    let cancel = RemuxCancel::new();
    let started = start_progressive(
        RemuxInput::Url("http://127.0.0.1:1/missing.mkv".to_string()),
        ProgressivePlan::CopyH264,
        ProgressiveOptions::default(),
        cancel,
    )
    .expect("start progressive");
    let (mut stream, authority, path) = connect(started.session.url());
    send_request(&mut stream, "GET", &path, &authority, "");
    let response = read_simple_response(stream);
    assert!(
        response.starts_with("HTTP/1.1 503"),
        "early ffmpeg failure response: {response:?}"
    );
    let event = started
        .events
        .recv_timeout(Duration::from_secs(5))
        .expect("failure event");
    match event {
        ProgressiveEvent::Failed(message) => {
            assert!(
                message.to_ascii_lowercase().contains("stream")
                    || message.to_ascii_lowercase().contains("ffmpeg"),
                "failure event: {message}"
            );
        }
    }
    started.session.shutdown_and_join();
}

#[test]
fn progressive_teardown_joins_worker_off_ui_thread() {
    let cancel = RemuxCancel::new();
    let mut started = start_progressive(
        RemuxInput::Url("http://127.0.0.1:1/never.mkv".to_string()),
        ProgressivePlan::CopyH264,
        ProgressiveOptions::default(),
        cancel,
    )
    .expect("start progressive session");
    let probe = Arc::new(GatedJoinProbe::new("progressive"));
    started.session.test_attach_join_probe(Arc::clone(&probe));
    let ui_thread = std::thread::current().id();
    let _release_gate = probe.open_on_drop();
    drop(started.session);
    assert!(
        probe.violations().is_empty(),
        "progressive teardown joined the worker on the UI thread: {:?}",
        probe.violations()
    );
    probe.wait_for_entered(1);
    assert!(
        probe.completed_threads().is_empty(),
        "worker join completed before the gate was released"
    );
    probe.open_gate();
    probe.wait_for_completed(1);
    let entered = probe.entered_threads();
    let completed = probe.completed_threads();
    assert_eq!(entered.len(), 1, "one worker join attempt: {entered:?}");
    assert_eq!(
        completed.len(),
        1,
        "one worker join completion: {completed:?}"
    );
    assert_ne!(
        entered[0], ui_thread,
        "worker join started on a background thread"
    );
    assert_ne!(
        completed[0], ui_thread,
        "worker join finished on a background thread"
    );
}
