use super::*;

fn test_environment(home: &str, user_dirs: Option<&str>) -> CaptureFoldersEnvironment {
    CaptureFoldersEnvironment {
        home: Some(PathBuf::from(home)),
        user_dirs_contents: user_dirs.map(str::to_string),
    }
}

#[test]
fn screenshot_format_roundtrips_extension_and_cycle() {
    assert_eq!(ScreenshotFormat::default(), ScreenshotFormat::Png);
    assert_eq!(ScreenshotFormat::Png.extension(), "png");
    assert_eq!(ScreenshotFormat::Jpeg.extension(), "jpg");
    assert_eq!(ScreenshotFormat::Png.label(), "PNG");
    assert_eq!(ScreenshotFormat::Jpeg.label(), "JPEG");
    assert_eq!(ScreenshotFormat::Png.next(), ScreenshotFormat::Jpeg);
    assert_eq!(ScreenshotFormat::Jpeg.next(), ScreenshotFormat::Png);
}

#[test]
fn capture_preferences_sanitize_folders_and_roundtrip() {
    let raw = CapturePreferences {
        format: ScreenshotFormat::Jpeg,
        screenshots_folder: Some("  /tmp/shots\u{0007}\n ".to_string()),
        recordings_folder: Some("   ".to_string()),
        include_subtitles: false,
        show_buttons: false,
    };
    let sanitized = raw.sanitized();
    assert_eq!(sanitized.screenshots_folder.as_deref(), Some("/tmp/shots"));
    assert_eq!(sanitized.recordings_folder, None);
    let json = serde_json::to_value(&sanitized).expect("serialize capture preferences");
    assert_eq!(json["format"], "jpeg");
    let parsed: CapturePreferences =
        serde_json::from_value(json).expect("deserialize capture preferences");
    assert_eq!(parsed, sanitized);
    let defaults = CapturePreferences::default();
    assert_eq!(defaults.format, ScreenshotFormat::Png);
    assert!(defaults.include_subtitles);
    assert!(defaults.show_buttons);
    assert_eq!(defaults, defaults.sanitized());
}

#[test]
fn xdg_user_dirs_parse_quotes_home_and_escapes() {
    let home = Path::new("/home/alice");
    let dirs = parse_xdg_user_dirs(
        "# comment\nXDG_PICTURES_DIR=\"$HOME/Pictures\"\nXDG_VIDEOS_DIR='${HOME}/My Videos'\nXDG_DOCUMENTS_DIR=\"$HOME/Docs\"\n",
        Some(home),
    );
    assert_eq!(dirs.pictures, Some(PathBuf::from("/home/alice/Pictures")));
    assert_eq!(dirs.videos, Some(PathBuf::from("/home/alice/My Videos")));
    let escaped = parse_xdg_user_dirs(
        "XDG_PICTURES_DIR=\"/mnt/My \\\"Shots\\\"\"\nXDG_VIDEOS_DIR=relative\n",
        Some(home),
    );
    assert_eq!(escaped.pictures, Some(PathBuf::from("/mnt/My \"Shots\"")));
    assert_eq!(escaped.videos, None, "relative user dirs are ignored");
    assert_eq!(
        parse_xdg_user_dirs("bad line", Some(home)),
        UserDirs::default()
    );
}

#[test]
fn capture_folder_resolution_uses_configured_or_xdg_or_standard_defaults() {
    let env = test_environment(
        "/home/alice",
        Some("XDG_PICTURES_DIR=\"$HOME/Pics\"\nXDG_VIDEOS_DIR=\"$HOME/Movies\"\n"),
    );
    assert_eq!(
        resolve_capture_folder(None, CaptureFolderKind::Screenshots, &env).expect("pictures"),
        PathBuf::from("/home/alice/Pics/Vistora")
    );
    assert_eq!(
        resolve_capture_folder(None, CaptureFolderKind::Recordings, &env).expect("videos"),
        PathBuf::from("/home/alice/Movies/Vistora")
    );
    assert_eq!(
        resolve_capture_folder(
            Some(" /tmp/custom/\n"),
            CaptureFolderKind::Screenshots,
            &env
        )
        .expect("configured"),
        PathBuf::from("/tmp/custom")
    );
    assert_eq!(
        resolve_capture_folder(
            Some("~/Shots/./today"),
            CaptureFolderKind::Screenshots,
            &env
        )
        .expect("tilde"),
        PathBuf::from("/home/alice/Shots/today")
    );

    let no_xdg = test_environment("/home/alice", None);
    assert_eq!(
        resolve_capture_folder(None, CaptureFolderKind::Screenshots, &no_xdg).expect("fallback"),
        PathBuf::from("/home/alice/Pictures/Vistora")
    );
    assert_eq!(
        resolve_capture_folder(None, CaptureFolderKind::Recordings, &no_xdg).expect("fallback"),
        PathBuf::from("/home/alice/Videos/Vistora")
    );
    let no_home = CaptureFoldersEnvironment::default();
    assert_eq!(
        resolve_capture_folder(None, CaptureFolderKind::Screenshots, &no_home),
        Err(CaptureError::MissingHome)
    );
}

#[test]
fn capture_folder_resolution_rejects_unsafe_names_and_non_directories() {
    let env = test_environment("/home/alice", None);
    assert!(matches!(
        resolve_capture_folder(Some("relative/path"), CaptureFolderKind::Screenshots, &env),
        Err(CaptureError::RelativeFolder(_))
    ));
    assert!(matches!(
        resolve_capture_folder(Some("/tmp/../etc"), CaptureFolderKind::Screenshots, &env),
        Err(CaptureError::ParentFolder(_))
    ));
    assert!(matches!(
        resolve_capture_folder(Some("~/../etc"), CaptureFolderKind::Recordings, &env),
        Err(CaptureError::ParentFolder(_))
    ));
    assert_eq!(
        resolve_capture_folder(Some("/"), CaptureFolderKind::Screenshots, &env),
        Err(CaptureError::RootFolder)
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("not-a-dir");
    fs::write(&file, b"x").expect("write file");
    assert!(matches!(
        ensure_capture_folder(&file, CaptureFolderKind::Screenshots),
        Err(CaptureError::NotDirectory { .. })
    ));
    let nested = dir.path().join("nested").join("Vistora");
    ensure_capture_folder(&nested, CaptureFolderKind::Recordings).expect("create nested");
    assert!(nested.is_dir());
}

#[test]
fn title_sanitization_removes_traversal_reserved_names_and_controls() {
    assert_eq!(
        sanitize_title_stem("../../etc/passwd", SCREENSHOT_TITLE_FALLBACK),
        "etc passwd"
    );
    assert_eq!(
        sanitize_title_stem("..\\..\\windows\\system32", SCREENSHOT_TITLE_FALLBACK),
        "windows system32"
    );
    assert_eq!(
        sanitize_title_stem("  ..  ", SCREENSHOT_TITLE_FALLBACK),
        SCREENSHOT_TITLE_FALLBACK
    );
    assert_eq!(
        sanitize_title_stem("bad\0\u{0007}\nname", SCREENSHOT_TITLE_FALLBACK),
        "bad name"
    );
    assert_eq!(
        sanitize_title_stem("a:b*c?d<e>f|g\"h", SCREENSHOT_TITLE_FALLBACK),
        "a b c d e f g h"
    );
    assert_eq!(
        sanitize_title_stem("CON", SCREENSHOT_TITLE_FALLBACK),
        "_CON"
    );
    assert_eq!(
        sanitize_title_stem("con.txt", SCREENSHOT_TITLE_FALLBACK),
        "_con.txt"
    );
    assert_eq!(
        sanitize_title_stem("LPT1", SCREENSHOT_TITLE_FALLBACK),
        "_LPT1"
    );
    let long = "x".repeat(200);
    let sanitized = sanitize_title_stem(&long, SCREENSHOT_TITLE_FALLBACK);
    assert_eq!(sanitized.chars().count(), MAX_FILENAME_CHARS);
    assert_eq!(
        sanitize_title_stem("Trailing dots... ", SCREENSHOT_TITLE_FALLBACK),
        "Trailing dots"
    );
}

#[test]
fn unique_capture_paths_avoid_collisions_and_keep_a_single_file_name() {
    let folder = Path::new("/shots");
    let mut taken = vec![
        PathBuf::from("/shots/Movie.png"),
        PathBuf::from("/shots/Movie (2).png"),
    ];
    let path = unique_capture_path(folder, "Movie", "png", |candidate| {
        taken.iter().any(|existing| existing == candidate)
    });
    assert_eq!(path, PathBuf::from("/shots/Movie (3).png"));
    assert_eq!(path.parent(), Some(folder));
    assert_eq!(path.components().count(), 3);
    taken.clear();
    let jpeg = screenshot_path(
        folder,
        "../Movie: Part 1",
        ScreenshotFormat::Jpeg,
        |candidate| taken.iter().any(|existing| existing == candidate),
    );
    assert_eq!(jpeg, PathBuf::from("/shots/Movie Part 1.jpg"));
    let mkv = recording_path(folder, "Episode 1?", |_| false);
    assert_eq!(mkv, PathBuf::from("/shots/Episode 1.mkv"));
}

#[test]
fn screenshot_command_args_select_subtitles_or_video_and_leave_other_paths_untouched() {
    let path = Path::new("/tmp/shots/Movie (2).png");
    assert_eq!(
        screenshot_command_args(path, true).expect("args"),
        [
            "screenshot-to-file".to_string(),
            "/tmp/shots/Movie (2).png".to_string(),
            "subtitles".to_string(),
        ]
    );
    assert_eq!(
        screenshot_command_args(path, false).expect("args"),
        [
            "screenshot-to-file".to_string(),
            "/tmp/shots/Movie (2).png".to_string(),
            "video".to_string(),
        ]
    );
    assert_eq!(screenshot_flag(true), "subtitles");
    assert_eq!(screenshot_flag(false), "video");
}

#[test]
fn image_dimensions_parse_png_and_jpeg_headers_and_reject_invalid_bytes() {
    let mut png = PNG_MAGIC.to_vec();
    png.extend_from_slice(&13_u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&640_u32.to_be_bytes());
    png.extend_from_slice(&360_u32.to_be_bytes());
    assert_eq!(
        image_dimensions(&png, ScreenshotFormat::Png),
        Ok((640, 360))
    );
    assert!(matches!(
        image_dimensions(b"not a png at all", ScreenshotFormat::Png),
        Err(CaptureError::InvalidImage(_))
    ));

    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00];
    jpeg.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01, 0x68, 0x02, 0x80, 0x03, 0x01, 0x22, 0x00, 0x02, 0x11,
        0x01, 0x03, 0x11, 0x01,
    ]);
    assert_eq!(
        image_dimensions(&jpeg, ScreenshotFormat::Jpeg),
        Ok((640, 360))
    );
    assert!(matches!(
        image_dimensions(&[0xFF, 0xD8, 0xFF, 0xD9], ScreenshotFormat::Jpeg),
        Err(CaptureError::InvalidImage(_))
    ));
}

#[test]
fn wait_for_stable_file_detects_complete_file_and_times_out_cleanly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("shot.png");
    let writer = {
        let path = path.clone();
        std::thread::spawn(move || {
            fs::write(&path, b"partial").expect("partial");
            std::thread::sleep(Duration::from_millis(15));
            fs::write(&path, b"partial-complete").expect("complete");
        })
    };
    let length = wait_for_stable_file(&path, Duration::from_secs(3), Duration::from_millis(500))
        .expect("completed file");
    writer.join().expect("writer joins");
    assert_eq!(length, b"partial-complete".len() as u64);

    let missing = dir.path().join("missing.png");
    assert!(matches!(
        wait_for_stable_file(
            &missing,
            Duration::from_millis(20),
            Duration::from_millis(5)
        ),
        Err(CaptureError::WaitTimeout { .. })
    ));
    fs::write(&missing, b"").expect("empty");
    assert!(matches!(
        wait_for_stable_file(
            &missing,
            Duration::from_millis(20),
            Duration::from_millis(5)
        ),
        Err(CaptureError::EmptyFile { .. })
    ));
}

#[test]
fn clipboard_temp_paths_read_validate_cleanup_and_reject_foreign_paths() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = clipboard_temp_png_path(dir.path(), 7);
    assert_eq!(
        path.file_name().and_then(|name| name.to_str()),
        Some(
            format!(
                "{CLIPBOARD_TEMP_PREFIX}{}-0000000000000007{CLIPBOARD_TEMP_SUFFIX}",
                std::process::id()
            )
            .as_str()
        )
    );
    assert!(
        !is_managed_clipboard_temp(&path),
        "custom temp dirs are not managed global temp paths"
    );
    let mut png = PNG_MAGIC.to_vec();
    png.extend_from_slice(&13_u32.to_be_bytes());
    png.extend_from_slice(b"IHDR");
    png.extend_from_slice(&320_u32.to_be_bytes());
    png.extend_from_slice(&180_u32.to_be_bytes());
    fs::write(&path, &png).expect("write png");
    let (bytes, width, height) = read_clipboard_png(&path).expect("valid clipboard png");
    assert_eq!(bytes, png);
    assert_eq!((width, height), (320, 180));

    fs::write(&path, b"not a png").expect("write invalid");
    assert!(matches!(
        read_clipboard_png(&path),
        Err(CaptureError::InvalidImage(_))
    ));

    let managed = fresh_clipboard_temp_png_path();
    assert!(is_managed_clipboard_temp(&managed));
    fs::write(&managed, b"temp").expect("write managed");
    cleanup_clipboard_temp(&managed);
    assert!(!managed.exists(), "managed clipboard temp removed");
    let foreign = dir.path().join("foreign.png");
    fs::write(&foreign, b"keep").expect("write foreign");
    cleanup_clipboard_temp(&foreign);
    assert!(foreign.exists(), "cleanup refuses unmanaged paths");
}

#[test]
fn recording_validation_is_read_only_and_cleanup_is_explicit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let valid = dir.path().join("recording.mkv");
    let mut bytes = MKV_EBML_MAGIC.to_vec();
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&MKV_CLUSTER_ID);
    bytes.extend_from_slice(&[0; 8]);
    fs::write(&valid, &bytes).expect("write valid mkv");
    assert_eq!(
        validate_recording_file(&valid).expect("valid recording"),
        bytes.len() as u64
    );

    let header_only = dir.path().join("header-only.mkv");
    let mut header = MKV_EBML_MAGIC.to_vec();
    header.extend_from_slice(&[0; 760]);
    fs::write(&header_only, &header).expect("write bare header");
    assert!(matches!(
        validate_recording_file(&header_only),
        Err(CaptureError::EmptyRecording { .. })
    ));
    assert!(
        header_only.exists(),
        "validation is read-only and leaves cleanup to the caller"
    );
    cleanup_recording_file(&header_only);
    assert!(!header_only.exists());

    let empty = dir.path().join("empty.mkv");
    fs::write(&empty, b"").expect("write empty");
    assert!(matches!(
        validate_recording_file(&empty),
        Err(CaptureError::EmptyRecording { .. })
    ));
    assert!(empty.exists());
    cleanup_recording_file(&empty);
    assert!(!empty.exists());

    let partial = dir.path().join("partial.mkv");
    fs::write(&partial, b"partial").expect("write partial");
    cleanup_recording_file(&partial);
    assert!(!partial.exists());
    cleanup_recording_file(&partial);
}

#[test]
fn wait_for_stable_file_cancellation_returns_promptly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("never-written.png");
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let thread_cancel = std::sync::Arc::clone(&cancel);
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(15));
        thread_cancel.store(true, std::sync::atomic::Ordering::Release);
    });
    let started = Instant::now();
    let result = wait_for_stable_file_cancellable(
        &path,
        Duration::from_secs(8),
        Duration::from_millis(5),
        || cancel.load(std::sync::atomic::Ordering::Acquire),
    );
    canceller.join().expect("canceller joins");
    assert_eq!(result, Err(CaptureError::Cancelled));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "cancellation must not wait for the full timeout"
    );
}
