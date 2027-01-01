use playr::backend::temp_names::is_player_subtitle_name;

#[cfg(unix)]
#[test]
fn write_player_subtitle_is_owner_only_and_refuses_overwrite() {
    use std::os::unix::fs::PermissionsExt as _;

    let path = super::player_subtitle_path();
    let second = super::player_subtitle_path();
    assert_ne!(path, second, "subtitle temp names are unique");
    let content = "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHello\n";
    super::write_player_subtitle(&path, content).expect("write player subtitle");
    let mode = std::fs::metadata(&path)
        .expect("player subtitle metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "subtitle temp file must be owner-only");
    assert!(super::write_player_subtitle(&path, "overwrite").is_err());
    assert_eq!(
        std::fs::read_to_string(&path).expect("read player subtitle"),
        content,
        "create_new failure must not truncate the existing file"
    );
    super::cleanup_player_subtitle_file(&path);
    assert!(!path.exists(), "managed subtitle temp removed");
}

#[test]
fn materialize_player_subtitle_converts_srt_to_managed_temp_webvtt() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("movie.en.srt");
    std::fs::write(
        &source,
        "1\n00:00:01,000 --> 00:00:02,000\nHello\nsecond line\n",
    )
    .expect("write srt sidecar");

    let temp = super::materialize_player_subtitle(&source).expect("materialize subtitle");
    assert!(
        super::is_managed_temp_path(&temp),
        "temp subtitle lives in the process temp dir: {}",
        temp.display()
    );
    let name = temp
        .file_name()
        .and_then(|name| name.to_str())
        .expect("temp subtitle name is utf-8");
    assert!(is_player_subtitle_name(name), "{name}");
    assert_eq!(
        std::fs::read_to_string(&temp).expect("read temp webvtt"),
        "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHello\nsecond line\n"
    );
    super::cleanup_player_subtitle_file(&temp);
    assert!(!temp.exists(), "managed temp subtitle removed");
    super::cleanup_player_subtitle_file(&temp);
}

#[test]
fn materialize_player_subtitle_reports_read_and_conversion_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("missing.srt");
    let error = super::materialize_player_subtitle(&missing).expect_err("missing sidecar fails");
    assert!(error.contains("could not read subtitle"), "{error}");

    let invalid = dir.path().join("empty.srt");
    std::fs::write(&invalid, "not a subtitle\n").expect("write invalid sidecar");
    let error =
        super::materialize_player_subtitle(&invalid).expect_err("invalid sidecar conversion fails");
    assert!(error.contains("no usable subtitle cues found"), "{error}");
}

#[test]
fn cleanup_player_subtitle_file_refuses_files_outside_the_temp_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = dir.path().join("player.vtt");
    std::fs::write(&outside, b"WEBVTT\n").expect("write outside file");
    assert!(!super::is_managed_temp_path(&outside));
    super::cleanup_player_subtitle_file(&outside);
    assert!(
        outside.exists(),
        "cleanup refuses files outside the process temp dir"
    );
}

#[test]
fn prepare_local_sidecar_selects_and_materializes_matching_language() {
    let dir = tempfile::tempdir().expect("tempdir");
    let english = dir.path().join("movie.en.srt");
    let french = dir.path().join("movie.fr.srt");
    std::fs::write(&english, "1\n00:00:01,000 --> 00:00:02,000\nHello\n")
        .expect("write English sidecar");
    std::fs::write(&french, "1\n00:00:03,000 --> 00:00:04,000\nBonjour\n")
        .expect("write French sidecar");

    let outcome = super::prepare_local_sidecar(
        &[english, french],
        Some("fr"),
        super::SubtitleDelivery::WebVtt,
    );
    let (temp_path, lang) = match outcome {
        super::LocalSidecarOutcome::Ready {
            playback_path,
            temp_path: Some(temp_path),
            lang,
        } => {
            assert_eq!(playback_path, temp_path);
            (temp_path, lang)
        }
        other => panic!("expected ready local sidecar outcome, got {other:?}"),
    };
    assert_eq!(lang.as_deref(), Some("fr"));
    assert!(
        super::is_managed_temp_path(&temp_path),
        "ready sidecar temp is managed: {}",
        temp_path.display()
    );
    let name = temp_path
        .file_name()
        .and_then(|name| name.to_str())
        .expect("temp subtitle name is utf-8");
    assert!(is_player_subtitle_name(name), "{name}");
    assert_eq!(
        std::fs::read_to_string(&temp_path).expect("read materialized subtitle"),
        "WEBVTT\n\n00:00:03.000 --> 00:00:04.000\nBonjour\n"
    );
    super::cleanup_player_subtitle_file(&temp_path);
    assert!(!temp_path.exists(), "managed temp subtitle removed");
}

#[test]
fn prepare_local_sidecar_reports_failed_sidecar_with_language() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("movie.en.srt");
    let outcome = super::prepare_local_sidecar(
        std::slice::from_ref(&missing),
        Some("en"),
        super::SubtitleDelivery::WebVtt,
    );
    match outcome {
        super::LocalSidecarOutcome::Failed {
            source_path,
            lang,
            error,
        } => {
            assert_eq!(source_path, missing);
            assert_eq!(lang.as_deref(), Some("en"));
            assert!(error.contains("could not read subtitle"), "{error}");
        }
        other => panic!("expected failed local sidecar outcome, got {other:?}"),
    }
}

#[test]
fn prepare_direct_sidecar_keeps_original_format_and_creates_no_temp() {
    let dir = tempfile::tempdir().expect("tempdir");
    let styled = dir.path().join("Movie (2020).English.ass");
    let content = "[Script Info]\nTitle: Styled\n\n[Events]\n\
                   Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,{\\b1}Styled{\\b0}\n";
    std::fs::write(&styled, content).expect("write ASS sidecar");
    let bitmap = dir.path().join("Movie (2020).fr.sup");
    std::fs::write(&bitmap, [0u8, 1, 2, 255]).expect("write SUP sidecar");

    let outcome = super::prepare_local_sidecar(
        std::slice::from_ref(&styled),
        Some("en"),
        super::SubtitleDelivery::Direct,
    );
    match outcome {
        super::LocalSidecarOutcome::Ready {
            playback_path,
            temp_path,
            lang,
        } => {
            assert_eq!(playback_path, styled);
            assert_eq!(temp_path, None, "direct loading creates no managed temp");
            assert_eq!(lang.as_deref(), Some("en"));
            assert_eq!(
                std::fs::read_to_string(&playback_path).expect("original ASS is untouched"),
                content
            );
        }
        other => panic!("expected direct ready outcome, got {other:?}"),
    }
    assert!(
        matches!(
            super::prepare_local_sidecar(
                std::slice::from_ref(&bitmap),
                Some("fr"),
                super::SubtitleDelivery::Direct,
            ),
            super::LocalSidecarOutcome::Ready {
                playback_path,
                temp_path: None,
                lang: Some(lang),
            } if playback_path == bitmap && lang == "fr"
        ),
        "bitmap SUP sidecars are accepted for direct native loading"
    );
}

#[test]
fn webvtt_fallback_reports_clear_note_for_unconvertible_formats() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bitmap = dir.path().join("Movie.en.sup");
    std::fs::write(&bitmap, [0u8, 1, 2, 255]).expect("write SUP sidecar");
    let outcome = super::prepare_local_sidecar(
        std::slice::from_ref(&bitmap),
        Some("en"),
        super::SubtitleDelivery::WebVtt,
    );
    match outcome {
        super::LocalSidecarOutcome::Failed {
            source_path,
            lang,
            error,
        } => {
            assert_eq!(source_path, bitmap);
            assert_eq!(lang.as_deref(), Some("en"));
            assert!(
                error.contains("can’t be converted for the WebView player"),
                "{error}"
            );
        }
        other => panic!("expected unsupported WebVTT format note, got {other:?}"),
    }
    let materialized =
        super::materialize_player_subtitle(&bitmap).expect_err("WebView conversion rejects SUP");
    assert!(
        materialized.contains("can’t be converted for the WebView player"),
        "{materialized}"
    );
}

#[test]
fn direct_sidecar_validation_requires_readable_supported_files_and_idx_pair() {
    let dir = tempfile::tempdir().expect("tempdir");
    let missing = dir.path().join("movie.en.ass");
    let error =
        super::validate_direct_subtitle(&missing).expect_err("missing direct sidecar fails");
    assert!(error.contains("could not read subtitle"), "{error}");

    let text = dir.path().join("movie.en.txt");
    std::fs::write(&text, b"notes").expect("write txt");
    let error = super::validate_direct_subtitle(&text).expect_err("txt is unsupported");
    assert!(
        error.contains("not supported by the native player"),
        "{error}"
    );

    let idx = dir.path().join("movie.en.idx");
    std::fs::write(&idx, b"# VobSub index file").expect("write idx");
    let error = super::validate_direct_subtitle(&idx).expect_err("orphan idx is rejected");
    assert!(error.contains("missing companion .sub file"), "{error}");

    let sub = dir.path().join("Movie.en.SUB");
    std::fs::write(&sub, b"sub companion").expect("write sub companion");
    assert_eq!(
        super::validate_direct_subtitle(&idx).expect("idx with case-insensitive sub companion"),
        idx
    );
}

#[test]
fn discover_local_sidecars_finds_same_stem_and_sibling_subtitle_folders() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Movie (2020).mkv");
    std::fs::write(&video, b"video").expect("video");
    std::fs::write(dir.path().join("Movie (2020).en.srt"), b"sub").expect("same stem");
    std::fs::write(dir.path().join("movie (2020).fr.vtt"), b"sub").expect("case-insensitive stem");
    std::fs::write(dir.path().join("Movie (2020) extra.srt"), b"sub").expect("near miss");
    std::fs::write(dir.path().join("Other.srt"), b"sub").expect("other movie");
    std::fs::create_dir(dir.path().join("Subs")).expect("Subs dir");
    std::fs::write(dir.path().join("Subs").join("Movie (2020).es.ass"), b"sub")
        .expect("Subs sidecar");
    std::fs::write(dir.path().join("Subs").join("Other.srt"), b"sub").expect("Subs near miss");
    std::fs::create_dir(dir.path().join("Subtitles")).expect("Subtitles dir");
    std::fs::write(
        dir.path().join("Subtitles").join("movie (2020).de.sub"),
        b"sub",
    )
    .expect("Subtitles sidecar");

    assert_eq!(
        super::discover_local_sidecars(&video),
        vec![
            dir.path().join("Movie (2020).en.srt"),
            dir.path().join("movie (2020).fr.vtt"),
            dir.path().join("Subs").join("Movie (2020).es.ass"),
            dir.path().join("Subtitles").join("movie (2020).de.sub"),
        ]
    );
}

#[test]
fn discover_local_sidecars_tolerates_missing_paths() {
    assert_eq!(
        super::discover_local_sidecars(std::path::Path::new("/missing/movie.mkv")),
        Vec::<std::path::PathBuf>::new()
    );
}

#[test]
fn discover_local_sidecars_covers_expanded_extensions_and_fuzzy_language_names() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("Episode.S01E01.mkv");
    std::fs::write(&video, b"video").expect("video");
    let mut expected = Vec::new();
    for ext in [
        "srt", "vtt", "ass", "ssa", "sub", "sup", "pgs", "idx", "utf", "utf-8", "utf8", "lrc",
        "mks", "sbv", "scc", "smi", "srv3", "ytt",
    ] {
        let path = dir.path().join(format!("Episode.S01E01.en.{ext}"));
        std::fs::write(&path, b"sidecar").expect("sidecar");
        expected.push(path);
    }
    for name in [
        "Episode.S01E01.fr.SRT",
        "Episode.S01E01 English.srt",
        "Episode.S01E01 (Spanish).ass",
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, b"sidecar").expect("fuzzy sidecar");
        expected.push(path);
    }
    for ignored in [
        "Episode.S01E01 extra.srt",
        "Episode.S01E01release.en.srt",
        "Other.en.srt",
        "Episode.S01E01.en.txt",
    ] {
        std::fs::write(dir.path().join(ignored), b"ignored").expect("ignored file");
    }
    expected.sort();
    assert_eq!(super::discover_local_sidecars(&video), expected);
}

#[test]
fn discover_local_sidecars_scans_every_sidecar_folder_name_case_insensitively() {
    for folder in ["subs", "Subs", "subtitles", "Subtitles", "sub", "Sub"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Film.mkv");
        std::fs::write(&video, b"video").expect("video");
        let subdir = dir.path().join(folder);
        std::fs::create_dir(&subdir).expect("sidecar folder");
        let expected = subdir.join("Film.It.srt");
        std::fs::write(&expected, b"sidecar").expect("sidecar");
        assert_eq!(
            super::discover_local_sidecars(&video),
            vec![expected],
            "folder {folder}"
        );
    }
}

#[test]
fn prepare_local_sidecar_returns_none_without_match_or_when_disabled() {
    let dir = tempfile::tempdir().expect("tempdir");
    let french = dir.path().join("movie.fr.srt");
    std::fs::write(&french, "1\n00:00:03,000 --> 00:00:04,000\nBonjour\n")
        .expect("write French sidecar");

    assert!(matches!(
        super::prepare_local_sidecar(&[], None, super::SubtitleDelivery::WebVtt),
        super::LocalSidecarOutcome::None
    ));
    assert!(matches!(
        super::prepare_local_sidecar(
            std::slice::from_ref(&french),
            Some("en"),
            super::SubtitleDelivery::WebVtt
        ),
        super::LocalSidecarOutcome::None
    ));
    assert!(matches!(
        super::prepare_local_sidecar(
            std::slice::from_ref(&french),
            Some("none"),
            super::SubtitleDelivery::WebVtt
        ),
        super::LocalSidecarOutcome::None
    ));
    assert!(matches!(
        super::prepare_local_sidecar(
            std::slice::from_ref(&french),
            Some("en"),
            super::SubtitleDelivery::Direct
        ),
        super::LocalSidecarOutcome::None
    ));
}
