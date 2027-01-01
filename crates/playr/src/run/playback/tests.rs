use super::*;

fn cli(target: &str) -> Cli {
    use clap::Parser;
    Cli::parse_from(["playr", target])
}

#[cfg(unix)]
fn write_executable_script(path: &std::path::Path, body: &str) {
    use std::io::Write as _;

    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("spawn script writer");
    {
        let mut stdin = writer.stdin.take().expect("script writer stdin");
        stdin
            .write_all(body.as_bytes())
            .expect("write fixture script");
    }
    assert!(
        writer.wait().expect("wait script writer").success(),
        "script writer failed"
    );
}

#[test]
fn local_paths_and_direct_media_skip_ytdlp() {
    let mut ytdlp = YtDlp::new("definitely-not-installed", Vec::new());
    let spec = FormatSpec::default();

    let source = decide(
        &cli("https://cdn.example.com/a.mp4"),
        &mut ytdlp,
        &spec,
        "https://cdn.example.com/a.mp4",
    )
    .unwrap();
    assert!(matches!(source, Source::Direct(url) if url.ends_with("a.mp4")));

    let source = decide(
        &cli("./some/local/file.mkv"),
        &mut ytdlp,
        &spec,
        "./some/local/file.mkv",
    )
    .unwrap();
    assert!(matches!(source, Source::Direct(_)));
}

#[test]
fn web_pages_need_ytdlp() {
    let mut ytdlp = YtDlp::new("definitely-not-installed", Vec::new());
    let spec = FormatSpec::default();
    let error = decide(
        &cli("https://example.com/watch/1"),
        &mut ytdlp,
        &spec,
        "https://example.com/watch/1",
    )
    .unwrap_err();
    assert!(matches!(error, Error::YtDlpMissing));
}

#[test]
fn bare_words_are_titles_but_urls_and_files_are_not() {
    assert!(looks_like_title("Sintel"));
    assert!(looks_like_title("night of the living dead"));
    assert!(!looks_like_title("https://example.com/watch/1"));
    assert!(!looks_like_title("https://cdn.example.com/a.mp4"));
    assert!(!looks_like_title("./some/file.mkv"));
    assert!(!looks_like_title("film.mkv"));
    assert!(!looks_like_title("Sintel.torrent"));
}

#[cfg(unix)]
#[test]
fn download_branch_gates_adult_probe_before_downloading() {
    let run_case = |probe_url: &str| -> Result<Option<u64>> {
        use clap::Parser;
        let dir = std::env::temp_dir().join(format!(
            "playr-dl-gate-{}-{}",
            std::process::id(),
            probe_url.contains("porn")
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("case dir");
        let bin = dir.join("fake-ytdlp");
        write_executable_script(
            &bin,
            &format!(
                "#!/bin/sh\n\
                 for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo '{probe_url}'; exit 0; fi; done\n\
                 echo 'downloaded-file.mp4'\n\
                 exit 0\n"
            ),
        );

        let out = dir.join("out");
        let cli = Cli::parse_from([
            "playr",
            "--download",
            "--to",
            out.to_string_lossy().as_ref(),
            "https://example.com/watch/1",
        ]);
        let player = Player::parse("mpv").expect("player");
        let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
        let spec = FormatSpec::default();
        let result = play_inner(
            &mut ytdlp,
            &PlayTarget {
                cli: &cli,
                player: &player,
                spec: &spec,
                target: "https://example.com/watch/1",
                start_secs: None,
            },
        );
        let _ = std::fs::remove_dir_all(&dir);
        result
    };

    let error = run_case("https://cdn.example.com/media/porn/clip.mp4")
        .expect_err("adult probe must block the download branch");
    assert!(
        matches!(error, Error::ModerationBlocked { .. }),
        "{error:?}"
    );
    assert_eq!(error.exit_code(), std::process::ExitCode::from(3));

    run_case("https://cdn.example.com/films/Sintel.mp4")
        .expect("benign probe must fall through to download");
}

#[cfg(unix)]
#[test]
fn decide_gates_merge_second_url_and_pipe_adult_probe() {
    let run_case = |label: &str, pipe: bool, probe_lines: &str| -> Result<Source> {
        let dir =
            std::env::temp_dir().join(format!("playr-decide-gate-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("case dir");
        let bin = dir.join("fake-ytdlp");
        write_executable_script(
            &bin,
            &format!(
                "#!/bin/sh\n\
                 for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then printf '%s\\n' {probe_lines}; exit 0; fi; done\n\
                 exit 0\n"
            ),
        );

        let mut cli = cli("https://example.com/watch/1");
        cli.pipe = pipe;
        let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
        let spec = FormatSpec::default();
        let result = decide(&cli, &mut ytdlp, &spec, "https://example.com/watch/1");
        let _ = std::fs::remove_dir_all(&dir);
        result
    };

    let error = run_case(
        "merge-adult-second",
        false,
        "'https://cdn.example.com/films/Sintel-video.mp4' 'https://cdn.example.com/media/porn/audio.m4a'",
    )
    .expect_err("adult second merge URL must block in decide()");
    assert!(
        matches!(error, Error::ModerationBlocked { .. }),
        "{error:?}"
    );
    assert_eq!(error.exit_code(), std::process::ExitCode::from(3));

    let source = run_case(
        "merge-benign",
        false,
        "'https://cdn.example.com/films/Sintel-video.mp4' 'https://cdn.example.com/films/Sintel-audio.m4a'",
    )
    .expect("benign merge probe must pass decide()");
    assert!(matches!(source, Source::Merge));

    let error = run_case(
        "pipe-adult",
        true,
        "'https://cdn.example.com/media/porn/clip.mp4'",
    )
    .expect_err("adult pipe probe must block in decide()");
    assert!(
        matches!(error, Error::ModerationBlocked { .. }),
        "{error:?}"
    );

    let source = run_case(
        "pipe-benign",
        true,
        "'https://cdn.example.com/films/Sintel-video.mp4' 'https://cdn.example.com/films/Sintel-audio.m4a'",
    )
    .expect("benign pipe probe must pass decide()");
    assert!(matches!(source, Source::Merge));
}

#[cfg(unix)]
#[test]
fn download_dry_run_skips_the_probe_gate() {
    use clap::Parser;

    let dir = std::env::temp_dir().join(format!("playr-dl-dryrun-gate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("case dir");
    let bin = dir.join("fake-ytdlp");
    write_executable_script(
        &bin,
        "#!/bin/sh\n\
         for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'https://cdn.example.com/media/porn/clip.mp4'; exit 0; fi; done\n\
         echo 'downloaded-file.mp4'\n\
         exit 0\n",
    );

    let out = dir.join("out");
    let cli = Cli::parse_from([
        "playr",
        "--download",
        "--dry-run",
        "--to",
        out.to_string_lossy().as_ref(),
        "https://example.com/watch/1",
    ]);
    let player = Player::parse("mpv").expect("player");
    let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
    let spec = FormatSpec::default();
    let result = play_inner(
        &mut ytdlp,
        &PlayTarget {
            cli: &cli,
            player: &player,
            spec: &spec,
            target: "https://example.com/watch/1",
            start_secs: None,
        },
    );
    let _ = std::fs::remove_dir_all(&dir);
    result.expect("dry-run download must skip the probe gate");
}

#[cfg(unix)]
#[test]
fn download_dry_run_does_not_create_to_dir_or_run_ytdlp() {
    use clap::Parser;

    let dir = std::env::temp_dir().join(format!("playr-dl-dryrun-to-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("case dir");
    let marker = dir.join("ytdlp-ran");
    let bin = dir.join("fake-ytdlp");
    write_executable_script(
        &bin,
        &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    );

    let out = dir.join("out");
    let cli = Cli::parse_from([
        "playr",
        "--download",
        "--dry-run",
        "--to",
        out.to_string_lossy().as_ref(),
        "https://example.com/watch/1",
    ]);
    let player = Player::parse("mpv").expect("player");
    let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
    let spec = FormatSpec::default();
    let result = play_inner(
        &mut ytdlp,
        &PlayTarget {
            cli: &cli,
            player: &player,
            spec: &spec,
            target: "https://example.com/watch/1",
            start_secs: None,
        },
    );
    let to_exists = out.exists();
    let ran = marker.exists();
    let _ = std::fs::remove_dir_all(&dir);
    result.expect("download dry-run must succeed");
    assert!(!to_exists, "dry-run must not create the --to directory");
    assert!(!ran, "dry-run must not execute yt-dlp");
}

#[cfg(unix)]
#[test]
fn download_probe_failure_fails_closed_before_downloading() {
    use clap::Parser;

    let dir = std::env::temp_dir().join(format!("playr-dl-probe-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("case dir");
    let marker = dir.join("download-ran");
    let bin = dir.join("fake-ytdlp");
    write_executable_script(
        &bin,
        &format!(
            "#!/bin/sh\n\
             for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'ERROR: probe failed' >&2; exit 1; fi; done\n\
             touch '{}'\n\
             echo 'downloaded-file.mp4'\n\
             exit 0\n",
            marker.display()
        ),
    );

    let out = dir.join("out");
    let cli = Cli::parse_from([
        "playr",
        "--download",
        "--to",
        out.to_string_lossy().as_ref(),
        "https://example.com/watch/1",
    ]);
    let player = Player::parse("mpv").expect("player");
    let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
    let spec = FormatSpec::default();
    let result = play_inner(
        &mut ytdlp,
        &PlayTarget {
            cli: &cli,
            player: &player,
            spec: &spec,
            target: "https://example.com/watch/1",
            start_secs: None,
        },
    );
    let downloaded = marker.exists();
    let out_created = out.exists();
    let _ = std::fs::remove_dir_all(&dir);

    let error = result.expect_err("probe failure must block the download branch");
    assert!(
        matches!(&error, Error::YtDlpFailed { detail } if detail.contains("probe failed")),
        "{error:?}"
    );
    assert_eq!(error.exit_code(), std::process::ExitCode::from(1));
    assert!(!downloaded, "download must not run after probe failure");
    assert!(
        !out_created,
        "download directory must not be created after probe failure"
    );
}

#[cfg(unix)]
#[test]
fn decide_probe_failure_fails_closed_for_play_and_pipe() {
    for pipe in [false, true] {
        let dir = std::env::temp_dir().join(format!(
            "playr-decide-probe-fail-{}-{pipe}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("case dir");
        let bin = dir.join("fake-ytdlp");
        write_executable_script(
            &bin,
            "#!/bin/sh\n\
             for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'ERROR: probe failed' >&2; exit 1; fi; done\n\
             exit 0\n",
        );

        let mut cli = cli("https://example.com/watch/1");
        cli.pipe = pipe;
        let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
        let spec = FormatSpec::default();
        let result = decide(&cli, &mut ytdlp, &spec, "https://example.com/watch/1");
        let _ = std::fs::remove_dir_all(&dir);

        let error = result.expect_err("probe failure must not become Source::Merge");
        assert!(
            matches!(&error, Error::YtDlpFailed { detail } if detail.contains("probe failed")),
            "pipe={pipe}: {error:?}"
        );
        assert_eq!(
            error.exit_code(),
            std::process::ExitCode::from(1),
            "pipe={pipe}"
        );
    }
}

#[cfg(unix)]
#[test]
fn fetch_merged_probe_failure_fails_closed_before_fetching() {
    let dir = std::env::temp_dir().join(format!("playr-fetch-probe-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("case dir");
    let marker = dir.join("fetch-ran");
    let bin = dir.join("fake-ytdlp");
    write_executable_script(
        &bin,
        &format!(
            "#!/bin/sh\n\
             for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'ERROR: probe failed' >&2; exit 1; fi; done\n\
             prev=\"\"\n\
             for a in \"$@\"; do if [ \"$prev\" = \"-o\" ]; then tmpl=\"$a\"; fi; prev=\"$a\"; done\n\
             out=$(printf %s \"$tmpl\" | sed 's/%(ext)s/mkv/')\n\
             printf x > \"$out\"\n\
             touch '{}'\n\
             printf %s \"$out\"\n\
             exit 0\n",
            marker.display()
        ),
    );

    let cli = cli("https://example.com/watch/1");
    let spec = FormatSpec {
        audio: false,
        quality: Some(crate::media::Height::parse_cap("720").expect("quality")),
    };
    let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
    let result = fetch_merged(&cli, &mut ytdlp, &spec, "https://example.com/watch/1", &dir);
    let fetched = marker.exists();
    let _ = std::fs::remove_dir_all(&dir);

    let error = result.expect_err("probe failure must block the merged fetch");
    assert!(
        matches!(&error, Error::YtDlpFailed { detail } if detail.contains("probe failed")),
        "{error:?}"
    );
    assert_eq!(error.exit_code(), std::process::ExitCode::from(1));
    assert!(!fetched, "merged fetch must not run after probe failure");
}

#[test]
fn play_merged_dry_run_returns_before_creating_or_fetching() {
    use clap::Parser;

    let cli = Cli::parse_from(["playr", "--dry-run", "https://example.com/watch/1"]);
    let player = Player::parse("definitely-not-a-player").expect("player");
    let spec = FormatSpec::default();
    let mut ytdlp = YtDlp::new("definitely-not-installed", Vec::new());
    let result = play_merged(
        &mut ytdlp,
        &PlayTarget {
            cli: &cli,
            player: &player,
            spec: &spec,
            target: "https://example.com/watch/1",
            start_secs: None,
        },
    );
    assert!(
        result.expect("dry-run merge plan").is_none(),
        "dry-run merge returns no playback position"
    );
}
