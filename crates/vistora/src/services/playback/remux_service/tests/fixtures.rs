use super::*;
use crate::services::playback::range_proxy::RangeProxySession;

fn uncancelled() -> RemuxCancel {
    RemuxCancel::default()
}

#[test]
fn remux_fixture_h264_aac_file_and_loopback_url_copy_to_faststart_mp4() {
    if !tools_available() {
        eprintln!("skipping ffmpeg remux fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_mkv_fixture(dir.path(), "h264_aac.mkv", "libx264", "aac") else {
        eprintln!("skipping h264/aac fixture: required encoders unavailable");
        return;
    };
    let probe = probe_codecs(&input).expect("probe input");
    assert_eq!(probe.video.as_deref(), Some("h264"));
    assert_eq!(remux_plan(&probe), Some(RemuxPlan::Copy));

    let local_out =
        remux_local_file_with_cancel(&input, &uncancelled()).expect("remux local fixture");
    assert_faststart_mp4(&local_out);
    let out_probe = probe_output(&local_out);
    assert_eq!(out_probe.video.as_deref(), Some("h264"));
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    cleanup_remux_output(&local_out);

    let server = LoopbackRangeServer::start(&input);
    let url_out = remux_input_with_cancel(&RemuxInput::Url(server.url.clone()), &uncancelled())
        .expect("remux loopback HTTP fixture URL");
    assert_faststart_mp4(&url_out);
    let out_probe = probe_output(&url_out);
    assert_eq!(out_probe.video.as_deref(), Some("h264"));
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    cleanup_remux_output(&url_out);
}

#[test]
fn remux_fixture_h264_ac3_transcodes_audio_to_aac() {
    if !tools_available() {
        eprintln!("skipping ac3 transcode fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_mkv_fixture(dir.path(), "h264_ac3.mkv", "libx264", "ac3") else {
        eprintln!("skipping h264/ac3 fixture: required encoders unavailable");
        return;
    };
    let probe = probe_codecs(&input).expect("probe input");
    assert_eq!(probe.video.as_deref(), Some("h264"));
    assert!(probe.audio.iter().any(|codec| codec == "ac3"));
    assert_eq!(remux_plan(&probe), Some(RemuxPlan::CopyVideoTranscodeAudio));
    let output = remux_input_with_cancel(&RemuxInput::Local(input), &uncancelled())
        .expect("audio-transcode fixture");
    assert_faststart_mp4(&output);
    let out_probe = probe_output(&output);
    assert_eq!(out_probe.video.as_deref(), Some("h264"));
    assert!(
        out_probe.audio.iter().any(|codec| codec == "aac"),
        "audio became AAC: {out_probe:?}"
    );
    cleanup_remux_output(&output);
}

#[test]
fn remux_fixture_av1_10bit_ac3_copies_video_transcodes_audio_fast() {
    if !tools_available() {
        eprintln!("skipping av1 fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_av1_10bit_ac3_mkv_fixture(dir.path(), "av1_10bit_ac3.mkv") else {
        eprintln!("skipping av1/ac3 fixture: libsvtav1/libaom-av1 or ac3 unavailable");
        return;
    };
    let input_facts = ffprobe_video_facts(&input);
    assert!(
        input_facts.contains("codec_name=av1") && input_facts.contains("pix_fmt=yuv420p10le"),
        "fixture must be AV1 10-bit: {input_facts}"
    );
    let input_audio = ffprobe_audio_facts(&input);
    assert!(
        input_audio.contains("channels=6"),
        "fixture must carry 5.1 AC3 audio: {input_audio}"
    );
    let probe = probe_codecs(&input).expect("probe av1 fixture");
    assert_eq!(probe.video.as_deref(), Some("av1"));
    assert!(probe.audio.iter().any(|codec| codec == "ac3"));
    assert_eq!(
        remux_plan(&probe),
        Some(RemuxPlan::CopyVideoTranscodeAudio),
        "AV1 10-bit + AC3 must copy video and only transcode audio"
    );

    let started = std::time::Instant::now();
    let local_output = remux_input_with_cancel(&RemuxInput::Local(input.clone()), &uncancelled())
        .expect("av1 local remux");
    let elapsed = started.elapsed();
    eprintln!("AV1 10-bit + AC3 copy-remux local took {elapsed:?}");
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "copy took {elapsed:?}"
    );
    assert_faststart_mp4(&local_output);
    let out_probe = probe_output(&local_output);
    assert_eq!(
        out_probe.video.as_deref(),
        Some("av1"),
        "video must stay AV1, never transcode to H.264: {out_probe:?}"
    );
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    let out_facts = ffprobe_video_facts(&local_output);
    assert!(
        out_facts.contains("pix_fmt=yuv420p10le"),
        "10-bit pixel format must be preserved: {out_facts}"
    );
    let out_audio = ffprobe_audio_facts(&local_output);
    assert!(
        out_audio.contains("codec_name=aac") && out_audio.contains("channels=2"),
        "5.1 AC3 must downmix to stereo AAC for guaranteed WebView playback: {out_audio}"
    );
    cleanup_remux_output(&local_output);

    let server = LoopbackRangeServer::start(&input);
    let started = std::time::Instant::now();
    let url_output = remux_input_with_cancel(&RemuxInput::Url(server.url.clone()), &uncancelled())
        .expect("av1 loopback URL remux");
    let elapsed = started.elapsed();
    eprintln!("AV1 10-bit + AC3 copy-remux loopback URL took {elapsed:?}");
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "copy took {elapsed:?}"
    );
    assert_faststart_mp4(&url_output);
    let out_probe = probe_output(&url_output);
    assert_eq!(out_probe.video.as_deref(), Some("av1"));
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    assert!(
        ffprobe_video_facts(&url_output).contains("pix_fmt=yuv420p10le"),
        "URL copy must preserve 10-bit video"
    );
    assert!(
        ffprobe_audio_facts(&url_output).contains("channels=2"),
        "URL copy must downmix 5.1 audio to stereo AAC"
    );
    cleanup_remux_output(&url_output);
}

#[test]
fn cancelling_remux_during_probe_kills_ffprobe_promptly() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    if !tools_available() {
        eprintln!("skipping remux cancellation fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind stall server");
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let addr = listener.local_addr().expect("stall addr");
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let (accepted_tx, accepted_rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let mut held = Vec::new();
        while !stop_thread.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    held.push(stream);
                    let _ = accepted_tx.send(());
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        drop(held);
    });

    let cancel = RemuxCancel::new();
    let worker_cancel = cancel.clone();
    let url = format!("http://{addr}/stall.mkv");
    let started = std::time::Instant::now();
    let worker =
        std::thread::spawn(move || remux_input_with_cancel(&RemuxInput::Url(url), &worker_cancel));
    accepted_rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("ffprobe connects to the stall server");
    cancel.cancel();
    let error = worker
        .join()
        .expect("cancelled worker joins")
        .expect_err("cancel during probe must fail");
    assert!(
        error.to_string().to_ascii_lowercase().contains("cancel"),
        "error names cancellation: {error}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "probe cancellation must be prompt: {:?}",
        started.elapsed()
    );
    stop.store(true, Ordering::Relaxed);
    server.join().expect("stall server joins");
}

#[test]
fn remux_fixture_hevc_aac_transcodes_video_to_h264() {
    if !tools_available() {
        eprintln!("skipping hevc transcode fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_mkv_fixture(dir.path(), "hevc_aac.mkv", "libx265", "aac") else {
        eprintln!("skipping hevc/aac fixture: libx265 unavailable");
        return;
    };
    let probe = probe_codecs(&input).expect("probe input");
    assert_eq!(probe.video.as_deref(), Some("hevc"));
    assert_eq!(remux_plan(&probe), Some(RemuxPlan::TranscodeVideo));
    let output = remux_input_with_cancel(&RemuxInput::Local(input), &uncancelled())
        .expect("video-transcode fixture");
    assert_faststart_mp4(&output);
    let out_probe = probe_output(&output);
    assert_eq!(
        out_probe.video.as_deref(),
        Some("h264"),
        "video became H.264: {out_probe:?}"
    );
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    cleanup_remux_output(&output);
}

#[test]
fn remux_dirs_are_unique_owner_only_and_removed_on_cleanup() {
    let dirs = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..6)
            .map(|_| scope.spawn(|| create_remux_dir().expect("remux dir")))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("worker thread"))
            .collect::<Vec<_>>()
    });
    let unique: std::collections::HashSet<PathBuf> = dirs.iter().cloned().collect();
    assert_eq!(unique.len(), dirs.len(), "session dirs must be unique");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        for dir in &dirs {
            let mode = std::fs::metadata(dir)
                .expect("dir metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "owner-only remux dir");
        }
    }
    for (index, dir) in dirs.iter().enumerate() {
        let output = remux_output_path(Path::new("/films/clip.mkv"), dir);
        if index == 0 {
            std::fs::write(&output, b"partial").expect("write partial output");
        }
        cleanup_remux_output(&output);
        assert!(!dir.exists(), "session dir removed on cleanup: {dir:?}");
        assert!(!is_remux_output_path(&output));
    }
}

#[test]
fn proxy_range_probe_and_complete_remux_read_fixture_within_budget() {
    if !tools_available() {
        eprintln!("skipping proxy remux fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_mkv_fixture(dir.path(), "proxy_fixture.mkv", "libx264", "aac") else {
        eprintln!("skipping proxy remux fixture: required encoders unavailable");
        return;
    };
    let limit = 8 * 1024 * 1024;
    let upstream = LoopbackRangeServer::start(&input);
    let session = RangeProxySession::start_fixture(limit).expect("start proxy fixture");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture source");
    assert_eq!(
        Path::new(&proxy_url)
            .extension()
            .and_then(|ext| ext.to_str()),
        Some("mkv"),
        "proxy URL preserves fixture filename extension: {proxy_url}"
    );
    let proxy_input = RemuxInput::Url(proxy_url);
    let probe = probe_codecs_input(&proxy_input, None).expect("probe fixture through proxy");
    assert_eq!(probe.video.as_deref(), Some("h264"));
    assert!(probe.audio.iter().any(|codec| codec == "aac"));
    let output = remux_input_with_cancel(&proxy_input, &uncancelled())
        .expect("complete remux fixture through proxy");
    assert_faststart_mp4(&output);
    let out_probe = probe_output(&output);
    assert_eq!(out_probe.video.as_deref(), Some("h264"));
    assert!(out_probe.audio.iter().any(|codec| codec == "aac"));
    assert!(session.budget_used() > 0, "proxy charged upstream bytes");
    assert!(
        session.budget_used() <= limit,
        "proxy stayed within cap: {} > {limit}",
        session.budget_used()
    );
    cleanup_remux_output(&output);
}

#[test]
fn proxy_exhausted_budget_stops_probe_and_remux_without_exceeding_cap() {
    if !tools_available() {
        eprintln!("skipping exhausted proxy fixture: ffmpeg/ffprobe unavailable");
        return;
    }
    let dir = tempfile::tempdir().expect("fixture dir");
    let Some(input) = make_mkv_fixture(dir.path(), "exhausted_proxy.mkv", "libx264", "aac") else {
        eprintln!("skipping exhausted proxy fixture: required encoders unavailable");
        return;
    };
    let upstream = LoopbackRangeServer::start(&input);
    let cap = 8;
    let session = RangeProxySession::start_fixture(cap).expect("start capped proxy fixture");
    let proxy_url = session
        .register_fixture_source(&upstream.url)
        .expect("register fixture source");
    let token = proxy_url
        .split('/')
        .nth(4)
        .expect("proxy capability token segment")
        .to_string();
    let proxy_input = RemuxInput::Url(proxy_url.clone());
    let probe_error =
        probe_codecs_input(&proxy_input, None).expect_err("exhausted proxy stops probe");
    assert_ne!(probe_error.to_string(), "");
    assert!(
        session.budget_used() <= cap,
        "probe never exceeds cap: {} > {cap}",
        session.budget_used()
    );
    let remux_error = remux_input_with_cancel(&proxy_input, &uncancelled())
        .expect_err("exhausted proxy stops complete remux");
    let detail = remux_error.to_string();
    assert!(
        session.budget_used() <= cap,
        "remux never exceeds cap: {} > {cap}",
        session.budget_used()
    );
    for leaked in [
        token.as_str(),
        "/p/",
        proxy_url.as_str(),
        upstream.url.as_str(),
    ] {
        assert!(!detail.contains(leaked), "error leaked {leaked}: {detail}");
    }
}
