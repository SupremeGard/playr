use super::*;

fn cli(target: &str) -> Cli {
    use clap::Parser;
    Cli::parse_from(["playr", target])
}

#[test]
fn magnet_moderation_texts_decode_dn_and_tracker_hosts() {
    let magnet = "magnet:?xt=urn:btih:ABC123\
                  &dn=Hot+Room%20Remix%20%282024%29\
                  &tr=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce\
                  &tr=https://bad.example.org:443/announce";
    assert_eq!(magnet_dn(magnet).as_deref(), Some("Hot Room Remix (2024)"));
    assert_eq!(
        magnet_tracker_hosts(magnet),
        ["tracker.example.com", "bad.example.org"]
    );
    let bare = "magnet:?xt=urn:btih:ABC123";
    assert_eq!(magnet_dn(bare), None);
    assert_eq!(magnet_tracker_hosts(bare), Vec::<String>::new());
    assert_eq!(
        target_moderation_texts(bare),
        Some((Vec::new(), Vec::new()))
    );
}

#[test]
fn url_moderation_texts_use_all_path_segments_query_fragment_and_host() {
    let url = "https://cdn.example.com/films/Some%20Film%20%282024%29/movie.mp4?token=x#t=1";
    assert_eq!(url_path_tail(url, 2), ["Some Film (2024)", "movie.mp4"]);
    assert_eq!(url_path_tail(url, 1), ["movie.mp4"]);
    assert_eq!(
        url_path_all(url),
        ["films", "Some Film (2024)", "movie.mp4"]
    );
    assert_eq!(url_query_fragment_texts(url), ["token x", "t 1"]);
    assert_eq!(host_from_url(url).as_deref(), Some("cdn.example.com"));
    assert_eq!(
        host_from_url("https://user:pw@example.com:8443/a"),
        Some("example.com".to_string())
    );
    assert_eq!(
        target_moderation_texts(url),
        Some((
            vec![
                "films Some Film (2024) movie.mp4".to_string(),
                "token x".to_string(),
                "t 1".to_string(),
            ],
            vec!["cdn.example.com".to_string()],
        ))
    );
    assert_eq!(
        url_path_tail("https://example.com", 2),
        Vec::<String>::new()
    );
    assert_eq!(
        url_path_tail("https://example.com/?v=abc", 2),
        Vec::<String>::new()
    );
    assert_eq!(
        target_moderation_texts("https://example.com/?v=abc"),
        Some((vec!["v abc".to_string()], vec!["example.com".to_string()]))
    );
}

#[test]
fn adult_terms_in_early_path_segments_query_and_fragment_block() {
    for target in [
        "https://cdn.example.com/x/porn/2024/file.mp4",
        "https://cdn.example.com/porn/films/Sintel.mp4",
        "https://cdn.example.com/sex/tape/file.mp4",
        "https://cdn.example.com/films/Sintel.mp4?q=porn",
        "https://example.com/watch?v=123&title=Hot.Porn.Stars",
        "https://cdn.example.com/films/Sintel.mp4#porn",
        "https://cdn.example.com/films/Sintel.mp4?next=/x/hentai/y.mp4",
    ] {
        let error = ensure_target_allowed(&cli(target), target)
            .expect_err("adult term anywhere in the URL must block");
        assert!(
            matches!(error, Error::ModerationBlocked { .. }),
            "{target}: {error:?}"
        );
        assert!(!error.is_usage(), "{target} must not be a usage error");
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
    }
    let punct_only = "https://example.com/---";
    let error = ensure_target_allowed(&cli(punct_only), punct_only)
        .expect_err("punctuation-only path must fail closed");
    assert!(matches!(error, Error::ModerationBlocked { .. }));
}

#[test]
fn benign_urls_with_numbers_and_queries_pass_the_early_gate() {
    for target in [
        "https://example.com/docs/v1/guide?version=2&page=10#section-3",
        "https://cdn.example.com/films/Sintel%202010.mp4?token=abc123&expires=1893456000",
        "https://example.com/?v=abc123",
        "https://example.com/watch?v=dQw4w9WgXcQ",
        "http://127.0.0.1:3347/api/v1/torrent/abc/stream/5",
    ] {
        ensure_target_allowed(&cli(target), target).expect("benign URL must pass the gate");
    }
}

#[test]
fn resolved_moderation_detail_gates_resolved_url_and_title() {
    for url in [
        "https://cdn.example.com/media/porn/clip.mp4",
        "https://cdn.example.com/clip.mp4?title=porn",
        "https://cdn.example.com/clip.mp4#hentai",
        "https://pornhub.example.com/clip.mp4",
    ] {
        assert!(
            resolved_moderation_detail(false, url, None).is_some(),
            "resolved URL must block: {url}"
        );
    }
    assert!(
        resolved_moderation_detail(
            false,
            "https://cdn.example.com/clip.mp4",
            Some("Hot Porn Stars"),
        )
        .is_some()
    );
    assert_eq!(
        resolved_moderation_detail(
            false,
            "https://cdn.example.com/films/Sintel.mp4?token=abc123",
            Some("Sintel 2010"),
        ),
        None
    );
    assert_eq!(
        resolved_moderation_detail(
            true,
            "https://cdn.example.com/media/porn/clip.mp4",
            Some("Hot Porn Stars"),
        ),
        None
    );
    let blocked = "https://cdn.example.com/media/porn/clip.mp4";
    let error = ensure_resolved_allowed(&cli(blocked), blocked, None)
        .expect_err("blocked resolved URL must hard-fail");
    assert!(matches!(error, Error::ModerationBlocked { .. }));
    assert!(!error.is_usage());
    assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
    let benign = "https://cdn.example.com/films/Sintel.mp4";
    ensure_resolved_allowed(&cli(benign), benign, None).expect("benign resolved URL passes");
}

#[test]
fn merge_url_list_gates_every_url() {
    let benign_video = "https://cdn.example.com/films/Sintel-video.mp4".to_string();
    let benign_audio = "https://cdn.example.com/films/Sintel-audio.m4a".to_string();
    let adult_audio = "https://cdn.example.com/media/porn/audio.m4a".to_string();

    ensure_resolved_urls_allowed(
        &cli("https://example.com/watch/1"),
        &[benign_video.clone(), benign_audio.clone()],
    )
    .expect("benign merge URLs pass");

    let error = ensure_resolved_urls_allowed(
        &cli("https://example.com/watch/1"),
        &[benign_video, adult_audio],
    )
    .expect_err("adult merge URL must hard-fail");
    assert!(matches!(error, Error::ModerationBlocked { .. }));
    assert!(!error.is_usage());
    assert_eq!(error.exit_code(), std::process::ExitCode::from(3));

    let error = ensure_resolved_urls_allowed(
        &cli("https://example.com/watch/1"),
        &[
            "https://cdn.example.com/media/porn/audio.m4a".to_string(),
            benign_audio,
        ],
    )
    .expect_err("adult first merge URL must hard-fail");
    assert!(matches!(error, Error::ModerationBlocked { .. }));
}

#[test]
fn probe_gate_blocks_adult_and_propagates_probe_errors() {
    let cli = cli("https://example.com/watch/1");
    for probe in [
        Probe::Single("https://cdn.example.com/media/porn/clip.mp4".to_string()),
        Probe::Merge(vec![
            "https://cdn.example.com/films/Sintel-video.mp4".to_string(),
            "https://cdn.example.com/media/porn/audio.m4a".to_string(),
        ]),
    ] {
        let error = gate_probe(&cli, Ok(probe)).expect_err("adult probed URL must hard-fail");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
        assert!(!error.is_usage());
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
    }
    gate_probe(
        &cli,
        Ok(Probe::Merge(vec![
            "https://cdn.example.com/films/Sintel-video.mp4".to_string(),
            "https://cdn.example.com/films/Sintel-audio.m4a".to_string(),
        ])),
    )
    .expect("benign probe passes");

    let error =
        gate_probe(&cli, Err(Error::YtDlpNoUrl)).expect_err("probe failure must fail closed");
    assert!(matches!(error, Error::YtDlpNoUrl), "{error:?}");
    assert_eq!(error.exit_code(), std::process::ExitCode::from(1));

    let error = gate_probe(
        &cli,
        Err(Error::YtDlpFailed {
            detail: "outdated".to_string(),
        }),
    )
    .expect_err("probe failure must propagate its underlying error");
    assert!(
        matches!(&error, Error::YtDlpFailed { detail } if detail == "outdated"),
        "{error:?}"
    );
    assert_eq!(error.exit_code(), std::process::ExitCode::from(1));
}

#[test]
fn empty_merge_resolution_fails_closed() {
    let error = ensure_probe_allowed(
        &cli("https://example.com/watch/1"),
        &Probe::Merge(Vec::new()),
    )
    .expect_err("empty merge resolution must fail closed");
    assert!(matches!(error, Error::ModerationBlocked { .. }));
    assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
}

#[test]
fn allow_adult_flag_without_admin_env_still_blocks_probes() {
    let _env = crate::moderation::lock_moderation_admin_env();
    let mut adult_cli = cli("https://example.com/watch/1");
    adult_cli.allow_adult = true;
    let error = ensure_probe_allowed(
        &adult_cli,
        &Probe::Single("https://cdn.example.com/media/porn/clip.mp4".to_string()),
    )
    .expect_err("user flag alone must not lift the resolved gate");
    assert!(matches!(error, Error::ModerationBlocked { .. }));
}

#[test]
fn local_moderation_texts_use_stem_and_parent_dir() {
    assert_eq!(
        local_path_texts("/home/user/Videos/Some.Film.2024.mkv"),
        ["Some.Film.2024", "Videos"]
    );
    assert_eq!(local_path_texts("movie.mp4"), ["movie"]);
    let dir = std::env::temp_dir();
    let file = dir.join("PlayrGateProbe.mkv");
    std::fs::write(&file, b"").expect("probe file");
    let texts = target_moderation_texts(&file.to_string_lossy());
    let _ = std::fs::remove_file(&file);
    assert_eq!(
        texts,
        Some((
            vec![
                "PlayrGateProbe".to_string(),
                dir.file_name()
                    .expect("temp dir name")
                    .to_string_lossy()
                    .into_owned(),
            ],
            Vec::new(),
        ))
    );
}

#[test]
fn bare_titles_skip_the_early_gate_and_clean_targets_pass_it() {
    assert_eq!(target_moderation_texts("Sintel"), None);
    assert_eq!(target_moderation_texts("some.words.here"), None);
    for target in [
        "https://cdn.example.com/films/Sintel%20%282010%29.mkv",
        "magnet:?xt=urn:btih:ABC123&dn=Sintel&tr=udp://tracker.example.com:1337/announce",
        "magnet:?xt=urn:btih:ABC123&tr=udp://tracker.example.com:1337/announce",
    ] {
        ensure_target_allowed(&cli(target), target).expect("clean target passes");
    }
    for target in [
        "https://cdn.example.com/films/Hot.Porn.Stars.XXX.2023.mkv",
        "magnet:?xt=urn:btih:ABC123&dn=Hot.Porn.Stars.XXX.2023",
        "magnet:?xt=urn:btih:ABC123&dn=Sintel&tr=udp://pornhub.example.com:1337/announce",
    ] {
        let error = ensure_target_allowed(&cli(target), target).expect_err("blocked target");
        assert!(
            matches!(error, Error::ModerationBlocked { .. }),
            "{target}: {error:?}"
        );
        assert!(!error.is_usage(), "{target} must not be a usage error");
    }
}
