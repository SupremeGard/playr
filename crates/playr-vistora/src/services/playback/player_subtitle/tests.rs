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

    let outcome = super::prepare_local_sidecar(&[english, french], Some("fr"));
    let (temp_path, lang) = match outcome {
        super::LocalSidecarOutcome::Ready { temp_path, lang } => (temp_path, lang),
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
    let outcome = super::prepare_local_sidecar(std::slice::from_ref(&missing), Some("en"));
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
fn prepare_local_sidecar_returns_none_without_match_or_when_disabled() {
    let dir = tempfile::tempdir().expect("tempdir");
    let french = dir.path().join("movie.fr.srt");
    std::fs::write(&french, "1\n00:00:03,000 --> 00:00:04,000\nBonjour\n")
        .expect("write French sidecar");

    assert!(matches!(
        super::prepare_local_sidecar(&[], None),
        super::LocalSidecarOutcome::None
    ));
    assert!(matches!(
        super::prepare_local_sidecar(std::slice::from_ref(&french), Some("en")),
        super::LocalSidecarOutcome::None
    ));
    assert!(matches!(
        super::prepare_local_sidecar(std::slice::from_ref(&french), Some("none")),
        super::LocalSidecarOutcome::None
    ));
}
