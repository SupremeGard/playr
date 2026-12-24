use std::io::{BufReader, Read as _};
use std::time::{Duration, Instant};

use super::progressive_support::{
    SlowInputServer, connect, make_hevc_10bit_hdr_mkv_fixture, read_chunk, read_head, send_request,
};
use super::*;
use crate::services::playback::remux_service::hardware::GpuBackend;
use crate::services::playback::remux_service::progressive::{
    ProgressiveEvent, ProgressiveOptions, ProgressivePlan, ProgressiveStartRequest,
    options_for_input, options_for_metadata, progressive_plan, start_progressive,
    start_progressive_with_backend, start_progressive_with_sink,
};

#[test]
fn progressive_av1_10bit_hdr_transcodes_to_playable_h264_while_input_throttled() {
    if !tools_available() {
        eprintln!("skipping progressive h264 fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_av1_10bit_ac3_mkv_fixture(dir.path(), "av1_progressive.mkv") else {
        eprintln!("skipping progressive h264 fixture: AV1/AC3 encoders unavailable");
        return;
    };
    let input_facts = ffprobe_video_facts(&input);
    assert!(
        input_facts.contains("codec_name=av1") && input_facts.contains("pix_fmt=yuv420p10le"),
        "fixture must be 10-bit AV1: {input_facts}"
    );
    assert!(
        input_facts.contains("color_transfer=smpte2084")
            && input_facts.contains("color_primaries=bt2020"),
        "fixture must declare HDR10 metadata: {input_facts}"
    );
    let audio_in = ffprobe_audio_facts(&input);
    assert!(audio_in.contains("channels=6"), "{audio_in}");
    let probe = probe_codecs(&input).expect("probe av1 fixture");
    let plan = progressive_plan(&probe).expect("av1 has progressive plan");
    assert_eq!(plan, ProgressivePlan::TranscodeAv1);
    let total = usize::try_from(std::fs::metadata(&input).expect("fixture len").len())
        .expect("fixture length fits usize");
    let server = SlowInputServer::start(&input, Duration::from_millis(2400));
    let cancel = RemuxCancel::new();
    let started = start_progressive(
        RemuxInput::Url(server.url.clone()),
        plan,
        ProgressiveOptions {
            hdr: true,
            ..ProgressiveOptions::default()
        },
        cancel.clone(),
    )
    .expect("start progressive transcode");
    let (mut stream, authority, path) = connect(started.session.url());
    send_request(&mut stream, "GET", &path, &authority, "");
    let mut reader = BufReader::new(stream);
    let first_started = Instant::now();
    let head = read_head(&mut reader);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("transfer-encoding: chunked")
    );
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: video/mp4")
    );
    let first_chunk = read_chunk(&mut reader).expect("first media chunk");
    let first_elapsed = first_started.elapsed();
    let sent_at_first = server.bytes_sent();
    assert_ne!(
        first_chunk,
        Vec::<u8>::new(),
        "first chunk must carry media"
    );
    assert!(
        sent_at_first < total,
        "first media bytes must arrive before the whole slow input was sent: {sent_at_first}/{total}"
    );
    assert!(
        first_elapsed < Duration::from_secs(3),
        "progressive first chunk took {first_elapsed:?} (sent {sent_at_first}/{total})"
    );
    std::thread::sleep(Duration::from_millis(80));
    let mut body = first_chunk;
    let mut chunks = 1;
    while let Some(chunk) = read_chunk(&mut reader) {
        body.extend_from_slice(&chunk);
        chunks += 1;
    }
    assert!(chunks > 1, "response must arrive as multiple chunks");
    assert!(body.len() > 1024, "stream body too small: {}", body.len());
    assert!(body.windows(4).any(|window| window == b"ftyp"), "mp4 ftyp");
    let out = dir.path().join("progressive.mp4");
    std::fs::write(&out, &body).expect("write mp4");
    let out_probe = probe_output(&out);
    assert_eq!(out_probe.video.as_deref(), Some("h264"));
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    let video_facts = ffprobe_video_facts(&out);
    assert!(video_facts.contains("pix_fmt=yuv420p"), "{video_facts}");
    assert!(
        video_facts.contains("width=320") && video_facts.contains("height=180"),
        "progressive transcode preserves source dimensions without padding: {video_facts}"
    );
    assert!(
        !video_facts.contains("smpte2084") && !video_facts.contains("bt2020"),
        "HDR input must be tone-mapped to SDR bt709: {video_facts}"
    );
    let audio_facts = ffprobe_audio_facts(&out);
    assert!(audio_facts.contains("codec_name=aac"), "{audio_facts}");
    assert!(audio_facts.contains("channels=2"), "{audio_facts}");
    started.session.shutdown_and_join();
    drop(server);
}

#[test]
fn progressive_cancel_kills_stream_and_closes_server_promptly() {
    if !tools_available() {
        eprintln!("skipping progressive cancel fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_mkv_fixture(dir.path(), "h264_cancel.mkv", "libx264", "ac3") else {
        return;
    };
    let probe = probe_codecs(&input).expect("probe fixture");
    let plan = progressive_plan(&probe).expect("progressive plan");
    assert_eq!(plan, ProgressivePlan::CopyH264);
    let total = usize::try_from(std::fs::metadata(&input).expect("fixture len").len())
        .expect("fixture length fits usize");
    let server = SlowInputServer::start(&input, Duration::from_secs(6));
    let cancel = RemuxCancel::new();
    let started = start_progressive(
        RemuxInput::Url(server.url.clone()),
        plan,
        ProgressiveOptions::default(),
        cancel.clone(),
    )
    .expect("start progressive");
    let (mut stream, authority, path) = connect(started.session.url());
    send_request(&mut stream, "GET", &path, &authority, "");
    let mut reader = BufReader::new(stream);
    let head = read_head(&mut reader);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let first = read_chunk(&mut reader).expect("first chunk before cancel");
    assert_ne!(first, Vec::<u8>::new(), "first chunk must carry media");
    cancel.cancel();
    let stopped = Instant::now();
    started.session.shutdown_and_join();
    assert!(
        stopped.elapsed() < Duration::from_secs(2),
        "cancel cleanup took {:?}",
        stopped.elapsed()
    );
    let mut rest = Vec::new();
    let _ = reader.read_to_end(&mut rest);
    assert!(
        server.bytes_sent() < total,
        "cancel must stop before full slow input: {}/{}",
        server.bytes_sent(),
        total
    );
}

#[test]
fn progressive_cpu_fallback_transcodes_av1_hdr_to_playable_h264() {
    if !tools_available() {
        eprintln!("skipping progressive CPU fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_av1_10bit_ac3_mkv_fixture(dir.path(), "av1_cpu_fallback.mkv") else {
        eprintln!("skipping progressive CPU fixture: AV1/AC3 encoders unavailable");
        return;
    };
    let cancel = RemuxCancel::new();
    let started = start_progressive_with_backend(
        RemuxInput::Local(input),
        ProgressivePlan::TranscodeAv1,
        ProgressiveOptions {
            hdr: true,
            ..ProgressiveOptions::default()
        },
        GpuBackend::Cpu,
        cancel,
    )
    .expect("start CPU progressive transcode");
    let (mut stream, authority, path) = connect(started.session.url());
    send_request(&mut stream, "GET", &path, &authority, "");
    let mut reader = BufReader::new(stream);
    let head = read_head(&mut reader);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let mut body = Vec::new();
    while let Some(chunk) = read_chunk(&mut reader) {
        body.extend_from_slice(&chunk);
    }
    assert!(body.len() > 1024, "stream body too small: {}", body.len());
    let out = dir.path().join("cpu_fallback.mp4");
    std::fs::write(&out, &body).expect("write CPU fallback mp4");
    let out_probe = probe_output(&out);
    assert_eq!(out_probe.video.as_deref(), Some("h264"));
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    let video_facts = ffprobe_video_facts(&out);
    assert!(video_facts.contains("pix_fmt=yuv420p"), "{video_facts}");
    assert!(
        video_facts.contains("width=320") && video_facts.contains("height=180"),
        "CPU fallback preserves source dimensions without padding: {video_facts}"
    );
    let audio_facts = ffprobe_audio_facts(&out);
    assert!(audio_facts.contains("codec_name=aac"), "{audio_facts}");
    assert!(audio_facts.contains("channels=2"), "{audio_facts}");
    started.session.shutdown_and_join();
}

#[test]
fn progressive_hevc_10bit_hdr_transcodes_to_playable_1080p_h264() {
    if !tools_available() {
        eprintln!("skipping progressive HEVC fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_hevc_10bit_hdr_mkv_fixture(dir.path(), "hevc_progressive.mkv") else {
        eprintln!("skipping progressive HEVC fixture: libx265 unavailable");
        return;
    };
    let input_facts = ffprobe_video_facts(&input);
    assert!(
        input_facts.contains("codec_name=hevc") && input_facts.contains("pix_fmt=yuv420p10le"),
        "fixture must be 10-bit HEVC: {input_facts}"
    );
    assert!(
        input_facts.contains("color_transfer=smpte2084")
            && input_facts.contains("color_primaries=bt2020"),
        "fixture must declare HDR10 metadata: {input_facts}"
    );
    let probe = probe_codecs(&input).expect("probe HEVC fixture");
    let plan = progressive_plan(&probe).expect("HEVC has progressive plan");
    assert_eq!(plan, ProgressivePlan::TranscodeHevc);
    let metadata = probe_stream_metadata(&RemuxInput::Local(input.clone()), None);
    assert!(
        metadata.is_hdr(),
        "fixture metadata must be HDR: {metadata:?}"
    );
    let started = start_progressive_with_backend(
        RemuxInput::Local(input),
        plan,
        options_for_metadata(&metadata, None),
        GpuBackend::Cpu,
        RemuxCancel::new(),
    )
    .expect("start HEVC progressive transcode");
    let out = dir.path().join("hevc_progressive.mp4");
    let (body, head) = read_whole_progressive_body(started.session.url(), &out);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: video/mp4")
    );
    assert!(body.len() > 1024, "stream body too small: {}", body.len());
    assert!(body.windows(4).any(|window| window == b"ftyp"), "mp4 ftyp");
    let out_probe = probe_output(&out);
    assert_eq!(out_probe.video.as_deref(), Some("h264"));
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    let video_facts = ffprobe_video_facts(&out);
    assert!(video_facts.contains("pix_fmt=yuv420p"), "{video_facts}");
    assert!(
        video_facts.contains("width=1920") && video_facts.contains("height=1080"),
        "HEVC transcode must produce a standard 1080p canvas: {video_facts}"
    );
    assert!(
        !video_facts.contains("smpte2084") && !video_facts.contains("bt2020"),
        "HDR HEVC must be tone-mapped to SDR bt709: {video_facts}"
    );
    let audio_facts = ffprobe_audio_facts(&out);
    assert!(audio_facts.contains("codec_name=aac"), "{audio_facts}");
    assert!(audio_facts.contains("channels=2"), "{audio_facts}");
    started.session.shutdown_and_join();
}

fn read_whole_progressive_body(url: &str, out: &std::path::Path) -> (Vec<u8>, String) {
    let (mut stream, authority, path) = connect(url);
    send_request(&mut stream, "GET", &path, &authority, "");
    let mut reader = BufReader::new(stream);
    let head = read_head(&mut reader);
    let mut body = Vec::new();
    while let Some(chunk) = read_chunk(&mut reader) {
        body.extend_from_slice(&chunk);
    }
    std::fs::write(out, &body).expect("write streamed output");
    (body, head)
}

#[test]
fn progressive_seek_start_local_and_url_streams_emit_remaining_segment() {
    if !tools_available() {
        eprintln!("skipping progressive seek fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) =
        make_mkv_fixture_duration(dir.path(), "seek_h264_ac3.mkv", "libx264", "ac3", 4)
    else {
        return;
    };
    let probe = probe_codecs(&input).expect("probe seek fixture");
    let plan = progressive_plan(&probe).expect("progressive plan");
    assert_eq!(plan, ProgressivePlan::CopyH264);
    let options = ProgressiveOptions {
        seek_start_secs: Some(2.0),
        ..ProgressiveOptions::default()
    };

    let local_out = dir.path().join("seek_local.mp4");
    let started = start_progressive(
        RemuxInput::Local(input.clone()),
        plan,
        options,
        RemuxCancel::new(),
    )
    .expect("start local seek progressive");
    let (local_body, head) = read_whole_progressive_body(started.session.url(), &local_out);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(local_body.len() > 1024);
    let local_duration = ffprobe_format_duration(&local_out);
    assert!(
        (1.0..3.2).contains(&local_duration),
        "seek to 2s of 4s must emit remaining ~2s, got {local_duration}s"
    );
    started.session.shutdown_and_join();

    let server = SlowInputServer::start(&input, Duration::from_millis(80));
    let url_out = dir.path().join("seek_url.mp4");
    let started = start_progressive(
        RemuxInput::Url(server.url.clone()),
        plan,
        options,
        RemuxCancel::new(),
    )
    .expect("start URL seek progressive");
    let (url_body, head) = read_whole_progressive_body(started.session.url(), &url_out);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(url_body.len() > 1024);
    let url_duration = ffprobe_format_duration(&url_out);
    assert!(
        (1.0..3.2).contains(&url_duration),
        "URL seek to 2s of 4s must emit remaining ~2s, got {url_duration}s"
    );
    assert!(
        server.bytes_sent() > 0,
        "URL seek reads through the loopback range HTTP server"
    );
    started.session.shutdown_and_join();
    drop(server);
}

#[test]
fn progressive_widescreen_transcode_preserves_true_aspect_without_black_padding() {
    if !tools_available() {
        eprintln!("skipping progressive widescreen fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_mkv_fixture_sized(
        dir.path(),
        "widescreen_hevc.mkv",
        "libx265",
        "aac",
        "320x134",
        1,
    ) else {
        eprintln!("skipping progressive widescreen fixture: HEVC/AAC encoders unavailable");
        return;
    };
    let probe = probe_codecs(&input).expect("probe widescreen fixture");
    let plan = progressive_plan(&probe).expect("HEVC has progressive plan");
    assert_eq!(plan, ProgressivePlan::TranscodeHevc);
    let metadata = probe_stream_metadata(&RemuxInput::Local(input.clone()), None);
    let options = options_for_metadata(&metadata, None);
    assert!(!options.source_16_9, "320x134 is widescreen, not 16:9");
    let started = start_progressive_with_backend(
        RemuxInput::Local(input),
        plan,
        options,
        GpuBackend::Cpu,
        RemuxCancel::new(),
    )
    .expect("start widescreen progressive transcode");
    let out = dir.path().join("widescreen_out.mp4");
    let (body, head) = read_whole_progressive_body(started.session.url(), &out);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.len() > 1024);
    let video_facts = ffprobe_video_facts(&out);
    assert!(
        video_facts.contains("width=320") && video_facts.contains("height=134"),
        "transcode must keep the source aspect instead of padding a 1920x1080 canvas: {video_facts}"
    );
    started.session.shutdown_and_join();
}

fn make_letterboxed_hevc_fixture(dir: &Path, name: &str) -> Option<PathBuf> {
    if !tools_available() || !encoder_available("libx265") {
        return None;
    }
    let path = dir.join(name);
    let output = Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=320x180:r=10:d=2",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x136:r=10:d=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-filter_complex",
            "[0:v][1:v]overlay=0:22:shortest=1,format=yuv420p[v]",
            "-map",
            "[v]",
            "-map",
            "2:a",
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-x265-params",
            "log-level=error",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-shortest",
        ])
        .arg(&path)
        .output()
        .ok()?;
    (output.status.success() && path.is_file()).then_some(path)
}

#[test]
fn progressive_letterboxed_video_crops_baked_bars_before_scale() {
    if !tools_available() {
        eprintln!("skipping progressive letterbox fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_letterboxed_hevc_fixture(dir.path(), "letterbox_hevc.mkv") else {
        eprintln!("skipping progressive letterbox fixture: libx265 unavailable");
        return;
    };
    let probe = probe_codecs(&input).expect("probe letterbox fixture");
    let plan = progressive_plan(&probe).expect("HEVC has progressive plan");
    assert_eq!(plan, ProgressivePlan::TranscodeHevc);
    let metadata = probe_stream_metadata(&RemuxInput::Local(input.clone()), None);
    assert_eq!((metadata.width, metadata.height), (Some(320), Some(180)));
    let options = options_for_input(&RemuxInput::Local(input.clone()), &metadata, None);
    let crop = options.crop.expect("baked bars are detected");
    assert_eq!((crop.x, crop.width), (0, 320), "crop={crop:?}");
    assert!(
        (128..=140).contains(&crop.height) && (16..=24).contains(&crop.y),
        "crop={crop:?}"
    );
    let started = start_progressive_with_backend(
        RemuxInput::Local(input),
        plan,
        options,
        GpuBackend::Cpu,
        RemuxCancel::new(),
    )
    .expect("start letterbox progressive transcode");
    let out = dir.path().join("letterbox_out.mp4");
    let (body, head) = read_whole_progressive_body(started.session.url(), &out);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.len() > 1024);
    let video_facts = ffprobe_video_facts(&out);
    let expected_height = format!("height={}", crop.height);
    assert!(
        video_facts.contains("width=320") && video_facts.contains(&expected_height),
        "transcode must crop the baked bars instead of re-emitting a 320x180 frame: {video_facts}"
    );
    started.session.shutdown_and_join();
}

#[test]
fn progressive_sdr_48fps_dts_fixture_caps_to_24fps_without_tonemap_and_downmixes_aac() {
    if !tools_available() {
        eprintln!("skipping progressive 48fps fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_sdr_48fps_dts_fixture(dir.path(), "odysseyish.mkv") else {
        eprintln!("skipping progressive 48fps fixture: AV1/DTS encoders unavailable");
        return;
    };
    let metadata = probe_stream_metadata(&RemuxInput::Local(input.clone()), None);
    assert_eq!(metadata.width, Some(320));
    assert_eq!(metadata.height, Some(180));
    let fps = metadata.source_fps().expect("48fps metadata");
    assert!((fps - 48.0).abs() < 0.1, "fps={fps}");
    assert!(
        !metadata.is_hdr(),
        "bt709 SDR metadata must not trigger zscale/tonemap: {metadata:?}"
    );
    let duration = metadata.known_duration_secs().expect("duration metadata");
    assert!((duration - 2.0).abs() < 0.3, "duration={duration}");
    let probe = probe_codecs(&input).expect("probe 48fps fixture");
    assert_eq!(probe.video.as_deref(), Some("av1"));
    assert!(probe.audio.iter().any(|codec| codec == "dts"));
    let plan = progressive_plan(&probe).expect("progressive plan");
    let options = options_for_metadata(&metadata, None);
    assert!(!options.hdr);
    assert_eq!(options.fps_cap, Some(24));
    assert!(options.source_16_9);
    let started = start_progressive_with_backend(
        RemuxInput::Local(input),
        plan,
        options,
        GpuBackend::Cpu,
        RemuxCancel::new(),
    )
    .expect("start 48fps SDR progressive");
    let out = dir.path().join("odysseyish.mp4");
    let (body, head) = read_whole_progressive_body(started.session.url(), &out);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(body.len() > 1024);
    let out_probe = probe_output(&out);
    assert_eq!(out_probe.video.as_deref(), Some("h264"));
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    let video_facts = ffprobe_video_facts(&out);
    assert!(video_facts.contains("pix_fmt=yuv420p"), "{video_facts}");
    assert!(
        video_facts.contains("width=1920")
            && video_facts.contains("height=1080")
            && video_facts.contains("r_frame_rate=24/1"),
        "48fps SDR capped to 24fps 1080p canvas: {video_facts}"
    );
    let audio_facts = ffprobe_audio_facts(&out);
    assert!(audio_facts.contains("codec_name=aac"), "{audio_facts}");
    assert!(audio_facts.contains("channels=2"), "{audio_facts}");
    started.session.shutdown_and_join();
}

#[test]
fn progressive_h264_copy_streams_fragmented_mp4_with_stereo_aac() {
    if !tools_available() {
        eprintln!("skipping progressive fmp4 fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_mkv_fixture(dir.path(), "h264_ac3.mkv", "libx264", "ac3") else {
        return;
    };
    let probe = probe_codecs(&input).expect("probe h264 fixture");
    let plan = progressive_plan(&probe).expect("h264 progressive plan");
    assert_eq!(plan, ProgressivePlan::CopyH264);
    let cancel = RemuxCancel::new();
    let started = start_progressive(
        RemuxInput::Local(input),
        plan,
        ProgressiveOptions::default(),
        cancel,
    )
    .expect("start fmp4 progressive");
    let (mut stream, authority, path) = connect(started.session.url());
    send_request(&mut stream, "GET", &path, &authority, "");
    let mut reader = BufReader::new(stream);
    let head = read_head(&mut reader);
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("content-type: video/mp4")
    );
    let mut body = Vec::new();
    while let Some(chunk) = read_chunk(&mut reader) {
        body.extend_from_slice(&chunk);
    }
    assert!(body.len() > 1024);
    assert!(
        body.windows(4).any(|w| w == b"ftyp"),
        "fragmented MP4 needs ftyp"
    );
    let out = dir.path().join("progressive.mp4");
    std::fs::write(&out, &body).expect("write mp4");
    let out_probe = probe_output(&out);
    assert_eq!(out_probe.video.as_deref(), Some("h264"));
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    let audio_facts = ffprobe_audio_facts(&out);
    assert!(audio_facts.contains("channels=2"), "{audio_facts}");
    started.session.shutdown_and_join();
}

#[test]
fn progressive_sink_receives_failed_event() {
    let (tx, rx) = std::sync::mpsc::channel();
    let session = start_progressive_with_sink(
        ProgressiveStartRequest {
            input: RemuxInput::Url("http://127.0.0.1:1/missing.mkv".to_string()),
            plan: ProgressivePlan::CopyH264,
            options: ProgressiveOptions::default(),
            cancel: RemuxCancel::new(),
        },
        move |event| {
            let _ = tx.send(event);
        },
    )
    .expect("start progressive");
    let (mut stream, authority, path) = connect(session.url());
    send_request(&mut stream, "GET", &path, &authority, "");
    let head = read_head(&mut BufReader::new(stream));
    assert!(
        head.starts_with("HTTP/1.1 503"),
        "early ffmpeg failure: {head:?}"
    );
    let event = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("failure event");
    match event {
        ProgressiveEvent::Failed(message) => assert!(
            message.to_ascii_lowercase().contains("stream")
                || message.to_ascii_lowercase().contains("ffmpeg"),
            "failure event: {message}"
        ),
    }
    session.shutdown_and_join();
}
