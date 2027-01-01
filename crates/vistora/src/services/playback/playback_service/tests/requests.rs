use super::super::{PlaybackOutcome, playback_outcome};
use super::*;

#[test]
fn served_disposition_accepts_direct_and_remuxable_plans_and_defers_external_only() {
    for url in [
        "http://127.0.0.1:3347/Sintel.mp4",
        "https://cdn.example.com/film.webm",
        "https://cdn.example.com/live.m3u8",
        "http://127.0.0.1:3347/Sintel.mkv",
        "https://cdn.example.com/film.mkv",
        "http://127.0.0.1:3347/Sintel.ts",
    ] {
        assert_eq!(
            served_disposition(url),
            ServedDisposition::Playable,
            "url: {url}"
        );
    }
    for url in [
        "http://127.0.0.1:3347/Sintel.avi",
        "http://127.0.0.1:3347/Sintel.wmv",
        "https://www.youtube.com/watch?v=abc123",
        "https://cdn.example.com/stream/12345",
    ] {
        assert_eq!(
            served_disposition(url),
            ServedDisposition::Defer,
            "url: {url}"
        );
    }
}

#[test]
fn remember_fallback_keeps_the_first_url() {
    let mut slot: Option<String> = None;
    remember_fallback(&mut slot, "http://127.0.0.1:1/first.mkv");
    remember_fallback(&mut slot, "http://127.0.0.1:2/second.mkv");
    assert_eq!(slot.as_deref(), Some("http://127.0.0.1:1/first.mkv"));
}

#[test]
fn final_outcome_prefers_external_only_fallback_over_error() {
    let outcome = final_serve_outcome(
        Some("http://127.0.0.1:3347/Sintel.mkv".to_string()),
        Some("boom".to_string()),
        None,
        "sintel",
    );
    match outcome {
        ServeOutcome::ExternalOnly { url } => {
            assert_eq!(url, "http://127.0.0.1:3347/Sintel.mkv");
        }
        other => panic!("expected ExternalOnly, got {other:?}"),
    }

    let outcome = final_serve_outcome(None, Some("boom".to_string()), None, "sintel");
    match outcome {
        ServeOutcome::Failed { failure } => {
            assert_eq!(failure.error, "boom");
            assert_eq!(failure.kind, ServeFailureKind::Other);
        }
        other => panic!("expected Failed, got {other:?}"),
    }

    let outcome = final_serve_outcome(None, None, None, "sintel");
    match outcome {
        ServeOutcome::Failed { failure } => {
            assert_eq!(failure.error, "no match for \"sintel\"");
            assert_eq!(failure.kind, ServeFailureKind::NoMatch);
        }
        other => panic!("expected Failed, got {other:?}"),
    }

    let outcome = final_serve_outcome(
        None,
        None,
        Some("video file \"film.mkv\" is too large".to_string()),
        "sintel",
    );
    match outcome {
        ServeOutcome::TooLarge { error } => {
            assert!(error.contains("too large"), "{error}");
        }
        other => panic!("expected TooLarge, got {other:?}"),
    }
}

#[test]
fn serve_title_requests_default_to_no_subtitles() {
    let request = super::ServeTitleRequest::new("Sintel", "Sintel");
    assert!(!request.include_subtitles);
    assert_eq!(request.subtitle_lang, None);
    assert_eq!(request.subtitle_pick, None);
    assert_eq!((request.season, request.episode), (None, None));
    assert_eq!(
        request.vpn_policy,
        playr::backend::embedded::VpnPolicy::Required
    );
}

#[test]
fn tv_episode_labels_map_to_safe_magnet_serve_coordinates() {
    use crate::services::{MediaKind, MediaRef};

    let media = |kind, label: Option<&str>| MediaRef {
        kind,
        episode_label: label.map(ToString::to_string),
        ..MediaRef::default()
    };
    assert_eq!(
        super::tv_episode_coordinates(&media(MediaKind::Episode, Some("S02E03"))),
        (Some(2), Some(3)),
        "an episode label selects that exact episode"
    );
    assert_eq!(
        super::tv_episode_coordinates(&media(MediaKind::Season, Some("S01"))),
        (Some(1), None),
        "a season-pack label selects the season tier only"
    );
    assert_eq!(
        super::tv_episode_coordinates(&media(MediaKind::Series, None)),
        (None, None),
        "absent labels leave engine defaults untouched"
    );
    assert_eq!(
        super::tv_episode_coordinates(&media(MediaKind::Movie, Some("S02E03"))),
        (None, None),
        "non-TV kinds never carry episode coordinates"
    );
    for invalid in [Some("garbage"), Some("S02E1000"), Some("E03"), Some("")] {
        assert_eq!(
            super::tv_episode_coordinates(&media(MediaKind::Episode, invalid)),
            (None, None),
            "invalid label {invalid:?} is ignored safely"
        );
    }
}

#[test]
fn serve_title_explicit_coordinates_override_or_extend_parsed_ones() {
    let request = super::ServeTitleRequest::new("The O.C. s01e02", "The O.C.");
    assert_eq!((request.season, request.episode), (None, None));
    let mut explicit = request;
    explicit.season = Some(2);
    explicit.episode = Some(4);
    assert_eq!(
        super::serve_title_query(&explicit),
        ("The O.C.".to_string(), Some(2), Some(4))
    );
    let raw = super::ServeTitleRequest::new(
        "The O.C. Season 01 S01 (1080p WEB-DL x265 HEVC EAC3) NoGroup",
        "The O.C.",
    );
    let (query, season, episode) = super::serve_title_query(&raw);
    assert_eq!(query, "The O.C.");
    assert_eq!((season, episode), (Some(1), None));
}

#[test]
fn start_args_by_player() {
    assert_eq!(start_args("vlc", 3723.0), ["--start-time=3723"]);
    assert_eq!(
        start_args(r"C:\VideoLAN\VLC\vlc.exe", 3723.0),
        ["--start-time=3723"]
    );
    assert_eq!(start_args("VLC", 90.0), ["--start-time=90"]);
    assert_eq!(start_args("mpv --fs", 3723.0), ["--start=3723"]);
    assert_eq!(start_args("mpv", 3723.9), ["--start=3723"]);
    assert_eq!(start_args("totem", 3723.0).len(), 0);
}

#[test]
fn start_args_rejects_beginning_and_non_finite_positions() {
    for secs in [
        0.0,
        0.5,
        1.0,
        -5.0,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        assert!(start_args("vlc", secs).is_empty(), "vlc {secs}");
        assert!(start_args("mpv", secs).is_empty(), "mpv {secs}");
    }
}

#[test]
fn start_args_parse_via_cli_into_player_args() {
    let cli = Cli::try_parse_from([
        "playr",
        "--ytdlp-bin",
        "yt-dlp",
        "https://example.com/a.mp4",
        "--",
        "--start-time=3723",
    ])
    .expect("argv parses");
    assert_eq!(cli.target.as_deref(), Some("https://example.com/a.mp4"));
    assert_eq!(cli.player_args, ["--start-time=3723"]);

    let cli = Cli::try_parse_from([
        "playr",
        "--player",
        "mpv --fs",
        "https://example.com/a.mp4",
        "--",
        "--start=3723",
    ])
    .expect("argv parses");
    assert_eq!(cli.player, "mpv --fs");
    assert_eq!(cli.player_args, ["--start=3723"]);

    let cli = Cli::try_parse_from(["playr", "--player", "totem", "https://example.com/a.mp4"])
        .expect("argv parses");
    assert_eq!(cli.player_args.len(), 0);
}

#[test]
fn cli_for_request_defaults_unset_request_fields() {
    let request = PlayRequest::new("https://example.com/a.mp4", "Example");
    let cli = cli_for_request(&request);
    assert!(cli.command.is_none());
    assert_eq!(cli.target.as_deref(), Some("https://example.com/a.mp4"));
    assert_eq!(cli.player, "vlc");
    assert_eq!(cli.quality, None);
    assert_eq!(cli.ytdlp_bin, "yt-dlp");
    assert_eq!(cli.sub_lang, None);
    assert_eq!(cli.sub_pick, None);
    assert_eq!(cli.vpn_iface, None);
    assert!(!cli.allow_no_vpn);
    assert_eq!(cli.player_args.len(), 0);
    assert_eq!(cli.profile, None);
}

#[test]
fn cli_for_request_maps_vpn_policy_to_allow_no_vpn() {
    let mut request = PlayRequest::new("magnet:?xt=urn:btih:abc", "Sintel");
    request.vpn_policy = playr::backend::embedded::VpnPolicy::AllowNoVpn;
    assert!(cli_for_request(&request).allow_no_vpn);
    request.vpn_policy = playr::backend::embedded::VpnPolicy::Required;
    assert!(!cli_for_request(&request).allow_no_vpn);
}

#[test]
fn cli_for_request_passes_explicit_fields_through() {
    let mut request = PlayRequest::new("magnet:?xt=urn:btih:abc", "Sintel");
    request.player = Some("mpv".to_string());
    request.quality_cap = Some(720);
    request.subtitle_lang = Some("en".to_string());
    request.vpn_iface = Some("wg0".to_string());
    request.vpn_policy = playr::backend::embedded::VpnPolicy::AllowNoVpn;
    request.ytdlp_bin = Some("/x/yt-dlp".to_string());
    request.profile = Some("alice".to_string());
    let cli = cli_for_request(&request);
    assert_eq!(cli.target.as_deref(), Some("magnet:?xt=urn:btih:abc"));
    assert_eq!(cli.player, "mpv");
    assert_eq!(cli.quality, playr::backend::media::Height::new(720));
    assert_eq!(cli.sub_lang.as_deref(), Some("en"));
    assert_eq!(cli.vpn_iface.as_deref(), Some("wg0"));
    assert!(cli.allow_no_vpn);
    assert_eq!(cli.ytdlp_bin, "/x/yt-dlp");
    assert_eq!(cli.sub_pick, None);
    assert_eq!(cli.profile.as_deref(), Some("alice"));
}

#[test]
fn cli_for_request_resumes_via_start_args() {
    let mut request = PlayRequest::new("https://example.com/a.mp4", "Example");
    request.start_position_secs = Some(3723.0);
    assert_eq!(
        cli_for_request(&request).player_args,
        start_args("vlc", 3723.0)
    );
    request.player = Some("mpv".to_string());
    assert_eq!(
        cli_for_request(&request).player_args,
        start_args("mpv", 3723.0)
    );
}

#[test]
fn serve_title_query_cleans_raw_movie_and_episode_release_targets() {
    let movie = super::ServeTitleRequest::new("Sintel.2010.1080p.WEBRip.x264-GROUP", "Sintel");
    assert_eq!(
        serve_title_query(&movie),
        ("Sintel".to_string(), None, None),
        "raw movie release target query carries no release junk"
    );
    let episode =
        super::ServeTitleRequest::new("The.O.C.S01E02.1080p.WEB-DL.x265-GROUP", "The O.C.");
    assert_eq!(
        serve_title_query(&episode),
        ("The O.C.".to_string(), Some(1), Some(2)),
        "raw episode target cleans title and keeps episode coordinates"
    );
}

#[test]
fn serve_title_request_for_media_cleans_page_and_magnet_queries() {
    let page_movie = test_media(
        MediaKind::Movie,
        "Sintel",
        Some("Sintel.2010.1080p.WEBRip.x264-GROUP"),
        None,
    );
    let movie_request = serve_title_request_for_media(&page_movie);
    assert_eq!(movie_request.target, "Sintel");
    assert_eq!(movie_request.title, "Sintel");
    assert_eq!((movie_request.season, movie_request.episode), (None, None));
    assert_eq!(movie_request.preferred_magnet, None);

    let page_episode = test_media(
        MediaKind::Episode,
        "The O.C.",
        Some("The.O.C.S01E03.1080p.WEB-DL.x265-GROUP"),
        Some("S01E02"),
    );
    let episode_request = serve_title_request_for_media(&page_episode);
    assert_eq!(episode_request.target, "The O.C.");
    assert_eq!(
        (episode_request.season, episode_request.episode),
        (Some(1), Some(2)),
        "explicit episode label coordinates win over the raw target"
    );
    assert_eq!(
        serve_title_query(&episode_request),
        ("The O.C.".to_string(), Some(1), Some(2)),
        "page episode request preserves punctuation and cleans its query"
    );
    assert_eq!(episode_request.preferred_magnet, None);

    let magnet = test_magnet('a');
    let magnet_movie = test_media(MediaKind::ExternalRef, "Sintel", Some(&magnet), None);
    let magnet_request = serve_title_request_for_media(&magnet_movie);
    assert_eq!(magnet_request.target, "Sintel");
    assert!(
        !magnet_request.target.contains("magnet:"),
        "magnet URI must never become the title search query"
    );
    assert_eq!(
        magnet_request.preferred_magnet.as_deref(),
        Some(magnet.as_str())
    );

    let magnet_episode = test_media(
        MediaKind::Episode,
        "Breaking Bad",
        Some(&test_magnet('b')),
        Some("S02E03"),
    );
    let magnet_episode_request = serve_title_request_for_media(&magnet_episode);
    assert_eq!(magnet_episode_request.target, "Breaking Bad");
    assert_eq!(
        (
            magnet_episode_request.season,
            magnet_episode_request.episode
        ),
        (Some(2), Some(3))
    );
    assert!(magnet_episode_request.preferred_magnet.is_some());

    let empty_title = test_media(
        MediaKind::ExternalRef,
        "  ",
        Some("magnet:?xt=urn:btih:dddddddddddddddddddddddddddddddddddddddd&dn=Sintel"),
        None,
    );
    let fallback_request = serve_title_request_for_media(&empty_title);
    assert_eq!(fallback_request.target, "Sintel");
    assert_ne!(fallback_request.target, "");
    assert!(!fallback_request.target.contains("magnet:"));
}

#[test]
fn playback_outcome_maps_success_to_finished() {
    assert_eq!(playback_outcome(Ok(())), PlaybackOutcome::Finished);
}

#[test]
fn playback_outcome_maps_player_missing_and_keeps_rendered_message() {
    let error = playr::backend::error::Error::PlayerMissing("vlc".to_string());
    let rendered = error.to_string();
    assert_eq!(
        playback_outcome(Err(error)),
        PlaybackOutcome::PlayerMissing(rendered)
    );
}

#[test]
fn playback_outcome_maps_other_errors_to_failed_even_when_text_matches_player_missing() {
    let error = playr::backend::error::Error::TorrentFailed {
        detail: "player not found".to_string(),
    };
    let rendered = error.to_string();
    assert!(rendered.contains("player not found"));
    assert_eq!(
        playback_outcome(Err(error)),
        PlaybackOutcome::Failed(rendered)
    );
}

#[test]
fn serve_title_request_new_uses_effective_discovery_for_direct_callers() {
    use playr::backend::embedded::DiscoveryMode;

    let request = ServeTitleRequest::new("Sintel", "Sintel");
    assert_eq!(
        request.discovery.mode(),
        DiscoveryMode::Local,
        "test builds force local discovery for direct callers"
    );
    assert_eq!(request.discovery.state_dir(), None);
    let media = MediaRef {
        title: "Sintel".to_string(),
        ..MediaRef::default()
    };
    let resolved = super::super::serve_title_request_for_media(&media);
    assert_eq!(resolved.discovery.mode(), DiscoveryMode::Local);
}
