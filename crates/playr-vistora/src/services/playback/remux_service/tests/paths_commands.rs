use super::*;

#[test]
fn remux_command_is_copy_with_faststart_and_no_shell_quoting() {
    let input = Path::new("/films/My Movie (2020).mkv");
    let output = Path::new("/tmp/playr-remux/My_Movie-clip.mp4");
    let args = build_remux_command(input, output);
    assert_eq!(
        args,
        vec![
            "-y".to_string(),
            "-i".to_string(),
            "/films/My Movie (2020).mkv".to_string(),
            "-map".to_string(),
            "0:v:0".to_string(),
            "-map".to_string(),
            "0:a?".to_string(),
            "-c".to_string(),
            "copy".to_string(),
            "-dn".to_string(),
            "-movflags".to_string(),
            "+faststart".to_string(),
            "--".to_string(),
            "/tmp/playr-remux/My_Movie-clip.mp4".to_string(),
        ]
    );
    assert!(args.iter().any(|arg| arg == "/films/My Movie (2020).mkv"));
}

#[test]
fn ffprobe_args_end_option_parsing_before_media_path() {
    let args = ffprobe_args(&["-v", "error"], Path::new("-leading.mkv"));
    assert_eq!(
        args,
        vec!["-v", "error", "--", "-leading.mkv"]
            .into_iter()
            .map(str::to_string)
            .collect::<Vec<_>>()
    );
    let normal = ffprobe_args(&["-show_entries"], Path::new("/films/clip.mkv"));
    assert_eq!(
        normal
            .get(normal.len().saturating_sub(2))
            .map(String::as_str),
        Some("--")
    );
    assert_eq!(normal.last().map(String::as_str), Some("/films/clip.mkv"));
}

#[test]
fn remux_command_separates_output_and_normalizes_dash_input() {
    let output = Path::new("/tmp/out.mp4");
    let args = build_remux_command(Path::new("-leading.mkv"), output);
    assert_eq!(
        args.get(args.len().saturating_sub(2)).map(String::as_str),
        Some("--"),
        "output must follow `--`: {args:?}"
    );
    assert_eq!(args.last().map(String::as_str), Some("/tmp/out.mp4"));
    let input_at = args.iter().position(|arg| arg == "-i").expect("input flag");
    let input = &args[input_at + 1];
    assert!(
        !input.starts_with('-'),
        "option-like input must be normalized: {input:?}"
    );
}

#[test]
fn remux_output_path_is_mp4_with_sanitised_stem_inside_session_dir() {
    let dir = create_remux_dir().expect("remux dir");
    let path: PathBuf = remux_output_path(Path::new("/films/My Movie (2020).mkv"), &dir);
    assert_eq!(path.parent(), Some(dir.as_path()));
    assert!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
    );
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    assert!(
        file_name.starts_with("My_Movie__2020_"),
        "stem: {file_name}"
    );
    assert!(
        file_name
            .rsplit('.')
            .next()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
        "file: {file_name}"
    );

    let fallback = remux_output_path(Path::new("/films/.mkv"), &dir);
    let fallback_name = fallback
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    assert!(
        fallback_name
            .rsplit('.')
            .next()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
        "file: {fallback_name}"
    );
    cleanup_remux_output(&path);
    assert!(!dir.exists(), "session dir removed by cleanup");
}

#[test]
fn cleanup_only_deletes_children_of_tracked_remux_session_dirs() {
    let dir = create_remux_dir().expect("remux dir");
    let created = remux_output_path(Path::new("/films/clip.mkv"), &dir);
    assert!(is_remux_output_path(&created), "{created:?}");
    assert!(!is_remux_output_path(&dir), "the dir itself is not output");
    assert!(
        !is_remux_output_path(&dir.join("nested/clip.mp4")),
        "nested paths must not be treated as our outputs"
    );
    assert!(
        !is_remux_output_path(&std::env::temp_dir().join("user-film.mp4")),
        "a user file in the temp root must not be treated as ours"
    );
    assert!(
        !is_remux_output_path(Path::new("/films/clip.mp4")),
        "a user file outside the temp dir must not be treated as ours"
    );
    let untracked = tempfile::tempdir().expect("tempdir");
    assert!(
        !is_remux_output_path(&untracked.path().join("clip.mp4")),
        "an untracked temp dir must not be treated as ours"
    );
    cleanup_remux_output(&created);
    assert!(!dir.exists());
}

#[test]
fn cleanup_removes_created_output_and_session_dir_but_spares_other_files() {
    let dir = create_remux_dir().expect("remux dir");
    let owned = remux_output_path(Path::new("/films/cleanup-owned.mkv"), &dir);
    std::fs::write(&owned, b"remuxed").expect("write owned remux output");
    assert!(owned.exists());
    cleanup_remux_output(&owned);
    assert!(!owned.exists(), "owned remux output should be removed");
    assert!(!dir.exists(), "owned remux session dir should be removed");

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let foreign = std::env::temp_dir().join(format!(
        "playr-remux-foreign-test-{}-{stamp}.mp4",
        std::process::id()
    ));
    std::fs::write(&foreign, b"user file").expect("write foreign file");
    cleanup_remux_output(&foreign);
    let foreign_survived = foreign.exists();
    let _ = std::fs::remove_file(&foreign);
    assert!(foreign_survived, "foreign file must not be deleted");
}

#[test]
fn remux_plan_prefers_copy_then_audio_transcode_then_video_transcode() {
    let probe = |video: Option<&str>, audio: &[&str]| CodecProbe {
        video: video.map(ToString::to_string),
        audio: audio.iter().map(|codec| (*codec).to_string()).collect(),
    };
    for (video, audio) in [
        (Some("h264"), vec![]),
        (Some("h264"), vec!["aac"]),
        (Some("h264"), vec!["mp3"]),
        (Some("h264"), vec!["aac", "mp3"]),
        (Some("H264"), vec!["AAC"]),
        (Some("av1"), vec![]),
        (Some("av1"), vec!["aac"]),
        (Some("av1"), vec!["mp3"]),
        (Some("VP9"), vec!["aac"]),
    ] {
        assert_eq!(
            remux_plan(&probe(video, &audio)),
            Some(RemuxPlan::Copy),
            "{video:?}/{audio:?}"
        );
    }
    for (video, audio) in [
        (Some("h264"), vec!["ac3"]),
        (Some("h264"), vec!["eac3"]),
        (Some("h264"), vec!["dts"]),
        (Some("h264"), vec!["aac", "ac3"]),
        (Some("h264"), vec!["truehd"]),
        (Some("av1"), vec!["ac3"]),
        (Some("av1"), vec!["eac3"]),
        (Some("AV1"), vec!["AC3"]),
        (Some("vp9"), vec!["ac3"]),
        (Some("vp9"), vec!["eac3"]),
    ] {
        assert_eq!(
            remux_plan(&probe(video, &audio)),
            Some(RemuxPlan::CopyVideoTranscodeAudio),
            "{video:?}/{audio:?}"
        );
    }
    for (video, audio) in [
        (Some("hevc"), vec!["aac"]),
        (Some("hevc"), vec!["eac3"]),
        (Some("mpeg4"), vec!["aac"]),
    ] {
        assert_eq!(
            remux_plan(&probe(video, &audio)),
            Some(RemuxPlan::TranscodeVideo),
            "{video:?}/{audio:?}"
        );
    }
    assert_eq!(remux_plan(&probe(None, &["aac"])), None);
    assert_eq!(remux_plan(&probe(Some("  "), &["aac"])), None);
    assert!(is_copy_remux_eligible(&probe(Some("h264"), &["aac"])));
    assert!(!is_copy_remux_eligible(&probe(Some("h264"), &["ac3"])));
}

#[test]
fn copy_plans_use_inactivity_bounds_and_transcode_uses_deadline() {
    use playr::backend::subprocess::WaitPolicy;

    assert!(matches!(
        super::super::runner::remux_bounds(RemuxPlan::Copy).wait,
        WaitPolicy::Inactivity(_)
    ));
    assert!(matches!(
        super::super::runner::remux_bounds(RemuxPlan::CopyVideoTranscodeAudio).wait,
        WaitPolicy::Inactivity(_)
    ));
    assert!(matches!(
        super::super::runner::remux_bounds(RemuxPlan::TranscodeVideo).wait,
        WaitPolicy::Deadline(_)
    ));
}

#[test]
fn pre_cancelled_remux_fails_fast_without_spawning() {
    let cancel = RemuxCancel::new();
    cancel.cancel();
    let started = std::time::Instant::now();
    let error = remux_input_with_cancel(
        &RemuxInput::Url("http://127.0.0.1:1/never.mkv".to_string()),
        &cancel,
    )
    .expect_err("pre-cancelled remux must fail");
    assert!(
        error.to_string().to_ascii_lowercase().contains("cancel"),
        "error names cancellation: {error}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "pre-cancelled remux must not spawn ffmpeg: {:?}",
        started.elapsed()
    );
}

#[test]
fn transcode_command_builders_encode_audio_and_video_policy() {
    let output = Path::new("/tmp/playr-remux-x/out.mp4");
    let input = RemuxInput::Local(PathBuf::from("/films/Movie.mkv"));
    let audio = build_remux_command_for(&input, output, RemuxPlan::CopyVideoTranscodeAudio);
    assert_eq!(
        audio,
        [
            "-y",
            "-i",
            "/films/Movie.mkv",
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-c:v",
            "copy",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-b:a",
            "192k",
            "-dn",
            "-movflags",
            "+faststart",
            "--",
            "/tmp/playr-remux-x/out.mp4",
        ]
        .map(str::to_string)
    );
    let video = build_remux_command_for(&input, output, RemuxPlan::TranscodeVideo);
    for flag in [
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "23",
        "-pix_fmt",
        "yuv420p",
        "-vf",
        "-c:a",
        "aac",
        "-ac",
        "2",
        "-b:a",
        "192k",
        "-dn",
        "-movflags",
        "+faststart",
        "--",
    ] {
        assert!(
            video.iter().any(|arg| arg == flag),
            "missing transcode flag {flag:?} in {video:?}"
        );
    }
    let scale = video
        .iter()
        .position(|arg| arg == "-vf")
        .and_then(|index| video.get(index + 1))
        .expect("transcode fallback has a scale filter");
    assert!(
        scale.contains("min(1920,iw)") && scale.contains("min(1080,ih)"),
        "4K H.264 fallback must downscale into 1080p: {scale}"
    );
    assert_eq!(
        video.last().map(String::as_str),
        Some("/tmp/playr-remux-x/out.mp4")
    );

    let url_input = RemuxInput::Url("http://127.0.0.1:3347/s/token/Movie%20Name.mkv".to_string());
    let url_args = build_remux_command_for(&url_input, output, RemuxPlan::Copy);
    assert_eq!(
        url_args.get(2).map(String::as_str),
        Some("http://127.0.0.1:3347/s/token/Movie%20Name.mkv"),
        "URL input is passed verbatim"
    );
    assert_eq!(
        remux_output_path_for_input(&url_input, Path::new("/tmp/playr-remux-x")),
        Path::new("/tmp/playr-remux-x/Movie_20Name.mp4"),
        "URL output stem is sanitized from the last path segment"
    );
}

#[test]
fn remux_cleanup_removes_tracked_subtitle_sidecar_and_copies_safely() {
    let dir = create_remux_dir().expect("remux dir");
    let owned = remux_output_path(Path::new("/films/Movie.mkv"), &dir);
    std::fs::write(&owned, b"mp4").expect("write owned mp4");
    let source_dir = tempfile::tempdir().expect("subtitle source");
    let source = source_dir.path().join("subtitle.vtt");
    std::fs::write(&source, b"WEBVTT\n\n00:00.000 --> 00:01.000\nHi\n").expect("write vtt");
    let copied = copy_remux_subtitle(&owned, &source).expect("copy subtitle sidecar");
    assert_eq!(copied, remux_subtitle_path(&owned));
    assert_eq!(
        std::fs::read_to_string(&copied).expect("read copied vtt"),
        "WEBVTT\n\n00:00.000 --> 00:01.000\nHi\n"
    );

    let foreign = dir.join("foreign.txt");
    std::fs::write(&foreign, b"not ours").expect("write foreign file");
    cleanup_remux_output(&owned);
    assert!(!owned.exists(), "owned mp4 removed");
    assert!(!copied.exists(), "owned subtitle sidecar removed");
    assert!(foreign.exists(), "foreign file inside dir must survive");
    assert!(dir.exists(), "non-empty dir with foreign file must survive");
    std::fs::remove_file(&foreign).expect("cleanup foreign test file");
    std::fs::remove_dir(&dir).expect("remove test dir");

    let untracked_dir = tempfile::tempdir().expect("untracked dir");
    let untracked = untracked_dir.path().join("out.mp4");
    std::fs::write(&untracked, b"mp4").expect("write untracked mp4");
    assert!(
        copy_remux_subtitle(&untracked, &source).is_err(),
        "subtitle copy refuses an untracked output path"
    );
}
