use super::*;

#[test]
fn preferred_magnet_attempts_first_and_falls_through_to_embeddable_hit() {
    let magnet_a = test_magnet('a');
    let magnet_b = test_magnet('b');
    let magnet_c = test_magnet('c');
    let candidates = serve_candidates(
        Some(magnet_a),
        vec![
            test_hit("Retry Hit", &magnet_b, 10, None, None),
            test_hit("Embeddable Hit", &magnet_c, 5, None, None),
        ],
    );
    let mut progress = AttemptProgress::default();
    let mut attempted = Vec::new();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| match candidate {
            ServeCandidate::PreferredMagnet(_) => {
                attempted.push("preferred".to_string());
                AttemptOutcome::Deferred("http://127.0.0.1:1/preferred.mkv".to_string())
            }
            ServeCandidate::Hit(hit) => {
                attempted.push(hit.title.clone());
                if hit.title == "Retry Hit" {
                    AttemptOutcome::Retry("torrent metadata timed out".to_string())
                } else {
                    AttemptOutcome::Playable("http://127.0.0.1:1/hit.mp4".to_string())
                }
            }
        },
    );
    assert_eq!(
        attempted,
        ["preferred", "Retry Hit", "Embeddable Hit"],
        "preferred magnet is tried before title hits and later hits continue"
    );
    assert_eq!(
        outcome.accepted.as_deref(),
        Some("http://127.0.0.1:1/hit.mp4"),
        "an embeddable later hit wins over the deferred preferred magnet"
    );
    assert_eq!(outcome.fatal, None);
    assert_eq!(
        progress.fallback_url.as_deref(),
        Some("http://127.0.0.1:1/preferred.mkv"),
        "the deferred URL is remembered for a final ExternalOnly outcome"
    );

    let mut retry_progress = AttemptProgress::default();
    let mut retry_attempted = Vec::new();
    let retry_candidates = serve_candidates(
        Some(test_magnet('d')),
        vec![test_hit("Later", &test_magnet('e'), 10, None, None)],
    );
    let retry_outcome = run_attempt_sequence(
        retry_candidates,
        &mut retry_progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| match candidate {
            ServeCandidate::PreferredMagnet(_) => {
                retry_attempted.push("preferred");
                AttemptOutcome::Retry("torrent metadata timed out".to_string())
            }
            ServeCandidate::Hit(_) => {
                retry_attempted.push("later");
                AttemptOutcome::Playable("http://127.0.0.1:1/later.mp4".to_string())
            }
        },
    );
    assert_eq!(
        retry_attempted,
        ["preferred", "later"],
        "recoverable preferred-magnet failure falls through to later hits"
    );
    assert_eq!(
        retry_outcome.accepted.as_deref(),
        Some("http://127.0.0.1:1/later.mp4")
    );
    assert_eq!(retry_progress.fallback_url, None);
}

#[test]
fn title_attempt_reducer_skips_duplicate_infohash() {
    let magnet_a = test_magnet('a');
    let magnet_b = test_magnet('b');
    let magnet_c = test_magnet('c');
    let candidates = serve_candidates(
        Some(magnet_a.clone()),
        vec![
            test_hit("Duplicate Preferred", &magnet_a, 10, None, None),
            test_hit("Unique Retry", &magnet_b, 5, None, None),
            test_hit("Duplicate Unique", &magnet_b, 3, None, None),
            test_hit("Final", &magnet_c, 1, None, None),
        ],
    );
    let mut progress = AttemptProgress::default();
    let mut attempted = Vec::new();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| match candidate {
            ServeCandidate::PreferredMagnet(_) => {
                attempted.push("preferred".to_string());
                AttemptOutcome::Retry("dead magnet".to_string())
            }
            ServeCandidate::Hit(hit) => {
                attempted.push(hit.title.clone());
                if hit.title == "Final" {
                    AttemptOutcome::Playable("http://127.0.0.1:1/final.mp4".to_string())
                } else {
                    AttemptOutcome::Retry("dead hit".to_string())
                }
            }
        },
    );
    assert_eq!(
        attempted,
        ["preferred", "Unique Retry", "Final"],
        "preferred duplicate and repeated hit infohash are skipped without stopping fallback"
    );
    assert_eq!(
        outcome.accepted.as_deref(),
        Some("http://127.0.0.1:1/final.mp4")
    );
}

#[test]
fn title_attempt_reducer_all_failed_reports_meaningful_error() {
    let candidates = serve_candidates(
        Some(test_magnet('a')),
        vec![test_hit("Later", &test_magnet('b'), 10, None, None)],
    );
    let mut progress = AttemptProgress::default();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| -> AttemptOutcome<String> {
            match candidate {
                ServeCandidate::PreferredMagnet(_) => {
                    AttemptOutcome::Retry("torrent metadata timed out".to_string())
                }
                ServeCandidate::Hit(_) => {
                    AttemptOutcome::Retry("no peers for chosen file".to_string())
                }
            }
        },
    );
    assert_eq!(outcome.accepted, None);
    assert_eq!(outcome.fatal, None);
    assert_eq!(progress.fallback_url, None);
    assert_eq!(
        progress.last_error.as_deref(),
        Some("no peers for chosen file")
    );
    match final_serve_outcome(
        progress.fallback_url,
        progress.last_error,
        progress.too_large_error,
        "film",
    ) {
        ServeOutcome::Failed { failure } => {
            assert_eq!(failure.error, "no peers for chosen file");
            assert_eq!(failure.kind, ServeFailureKind::Other);
        }
        other => panic!("expected Failed, got {other:?}"),
    }
}

#[test]
fn title_attempt_reducer_vpn_fatal_stops_fallback() {
    let candidates = serve_candidates(
        Some(test_magnet('a')),
        vec![test_hit("Later", &test_magnet('b'), 10, None, None)],
    );
    let mut progress = AttemptProgress::default();
    let mut attempted = Vec::new();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| match candidate {
            ServeCandidate::PreferredMagnet(_) => {
                attempted.push("preferred");
                AttemptOutcome::Fatal(ServeFailure::vpn_down("no matching VPN interface is up"))
            }
            ServeCandidate::Hit(_) => {
                attempted.push("later");
                AttemptOutcome::Playable("http://127.0.0.1:1/later.mp4".to_string())
            }
        },
    );
    assert_eq!(attempted, ["preferred"], "fatal VPN failure stops fallback");
    assert_eq!(outcome.accepted, None);
    assert!(
        outcome
            .fatal
            .as_ref()
            .is_some_and(|failure| failure.kind == ServeFailureKind::VpnDown
                && failure.error == "no matching VPN interface is up"),
        "fatal cause is preserved"
    );
    assert_eq!(progress.fallback_url, None);
}

#[test]
fn title_attempt_reducer_all_deferred_reports_first_fallback_url() {
    let candidates = serve_candidates(
        Some(test_magnet('a')),
        vec![test_hit("Later", &test_magnet('b'), 10, None, None)],
    );
    let mut progress = AttemptProgress::default();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| -> AttemptOutcome<String> {
            match candidate {
                ServeCandidate::PreferredMagnet(_) => {
                    AttemptOutcome::Deferred("http://127.0.0.1:1/first.mkv".to_string())
                }
                ServeCandidate::Hit(_) => {
                    AttemptOutcome::Deferred("http://127.0.0.1:1/second.mkv".to_string())
                }
            }
        },
    );
    assert_eq!(outcome.accepted, None);
    assert_eq!(outcome.fatal, None);
    assert_eq!(
        progress.fallback_url.as_deref(),
        Some("http://127.0.0.1:1/first.mkv"),
        "first deferred URL wins"
    );
    let final_outcome = final_serve_outcome(
        progress.fallback_url,
        progress.last_error,
        progress.too_large_error,
        "film",
    );
    match final_outcome {
        ServeOutcome::ExternalOnly { url } => {
            assert_eq!(url, "http://127.0.0.1:1/first.mkv");
        }
        other => panic!("expected ExternalOnly, got {other:?}"),
    }
}

#[test]
fn preferred_oversized_magnet_falls_through_to_under_cap_hit() {
    let candidates = serve_candidates(
        Some(test_magnet('a')),
        vec![test_hit("Under Cap", &test_magnet('b'), 10, None, None)],
    );
    let mut progress = AttemptProgress::default();
    let mut attempted: Vec<String> = Vec::new();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| match candidate {
            ServeCandidate::PreferredMagnet(_) => {
                attempted.push("preferred".to_string());
                AttemptOutcome::TooLarge("video file \"preferred.mkv\" is too large".to_string())
            }
            ServeCandidate::Hit(hit) => {
                attempted.push(hit.title);
                AttemptOutcome::Playable("http://127.0.0.1:1/under-cap.mp4".to_string())
            }
        },
    );
    assert_eq!(attempted, ["preferred", "Under Cap"]);
    assert_eq!(
        outcome.accepted.as_deref(),
        Some("http://127.0.0.1:1/under-cap.mp4")
    );
    assert_eq!(outcome.fatal, None);
    assert!(
        progress
            .too_large_error
            .as_deref()
            .is_some_and(|error| error.contains("too large"))
    );
    assert_eq!(progress.last_error, None);
}

#[test]
fn all_oversized_candidates_report_clear_too_large_outcome() {
    let candidates = serve_candidates(
        Some(test_magnet('a')),
        vec![test_hit("Oversized Hit", &test_magnet('b'), 10, None, None)],
    );
    let mut progress = AttemptProgress::default();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |_candidate| -> AttemptOutcome<String> {
            AttemptOutcome::TooLarge("video file \"huge.mkv\" is too large".to_string())
        },
    );
    assert_eq!(outcome.accepted, None);
    assert_eq!(outcome.fatal, None);
    assert_eq!(progress.last_error, None);
    assert_eq!(
        progress.too_large_error.as_deref(),
        Some("video file \"huge.mkv\" is too large")
    );
    match final_serve_outcome(
        progress.fallback_url,
        progress.last_error,
        progress.too_large_error,
        "film",
    ) {
        ServeOutcome::TooLarge { error } => {
            assert_eq!(error, "video file \"huge.mkv\" is too large");
        }
        other => panic!("expected TooLarge, got {other:?}"),
    }
}

#[test]
fn mixed_dead_and_oversized_candidates_preserve_non_oversize_error() {
    let candidates = serve_candidates(
        Some(test_magnet('a')),
        vec![test_hit("Oversized Hit", &test_magnet('b'), 10, None, None)],
    );
    let mut progress = AttemptProgress::default();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| -> AttemptOutcome<String> {
            match candidate {
                ServeCandidate::PreferredMagnet(_) => {
                    AttemptOutcome::Retry("torrent metadata timed out".to_string())
                }
                ServeCandidate::Hit(_) => {
                    AttemptOutcome::TooLarge("video file \"huge.mkv\" is too large".to_string())
                }
            }
        },
    );
    assert_eq!(outcome.accepted, None);
    assert_eq!(outcome.fatal, None);
    assert_eq!(
        progress.last_error.as_deref(),
        Some("torrent metadata timed out")
    );
    assert!(progress.too_large_error.is_some());
    match final_serve_outcome(
        progress.fallback_url,
        progress.last_error,
        progress.too_large_error,
        "film",
    ) {
        ServeOutcome::Failed { failure } => {
            assert_eq!(failure.error, "torrent metadata timed out");
            assert_eq!(failure.kind, ServeFailureKind::Other);
        }
        other => panic!("expected Failed with dead-copy error, got {other:?}"),
    }
}

#[test]
fn attempt_config_maps_magnet_options_and_malformed_magnet_retries_before_vpn() {
    use playr::backend::embedded::VpnPolicy;

    use super::super::attempts::{HitAttemptConfig, attempt_magnet};

    let subtitles = playr::backend::embedded::ServeSubtitleOptions {
        include_subtitles: false,
        sub_lang: None,
        sub_pick: None,
    };
    let mut config = HitAttemptConfig {
        quality: None,
        season: None,
        episode: None,
        query: "The O.C.",
        vpn_iface: None,
        vpn_policy: VpnPolicy::Required,
        allow_adult: false,
        subtitles: &subtitles,
        discovery: playr::backend::embedded::TorrentDiscoveryConfig::local(),
    };
    let defaults = config.magnet_options();
    assert_eq!((defaults.season, defaults.episode), (None, None));
    assert_eq!(defaults.vpn_iface, None);
    assert_eq!(defaults.vpn_policy, VpnPolicy::Required);

    config.season = Some(2);
    config.episode = Some(3);
    config.vpn_iface = Some("definitely-absent0");
    let options = config.magnet_options();
    assert_eq!((options.season, options.episode), (Some(2), Some(3)));
    assert_eq!(options.vpn_iface, Some("definitely-absent0"));
    assert_eq!(options.vpn_policy, VpnPolicy::Required);

    config.vpn_policy = VpnPolicy::AllowNoVpn;
    assert_eq!(config.magnet_options().vpn_policy, VpnPolicy::AllowNoVpn);

    let result = attempt_magnet("not a magnet", &mut config);
    assert!(
        matches!(result, AttemptOutcome::Retry(_)),
        "malformed magnet must return Retry without contacting the VPN gate"
    );
}

#[test]
fn malformed_magnet_is_retry_before_vpn_preflight() {
    use super::super::magnet::{MagnetServeOptions, ServeAttemptError, start_served_magnet};

    let subtitles = playr::backend::embedded::ServeSubtitleOptions {
        include_subtitles: false,
        sub_lang: None,
        sub_pick: None,
    };
    let options = MagnetServeOptions {
        vpn_iface: Some("definitely-absent0"),
        vpn_policy: playr::backend::embedded::VpnPolicy::Required,
        season: None,
        episode: None,
        subtitles: &subtitles,
        discovery: playr::backend::embedded::TorrentDiscoveryConfig::local(),
    };
    let result = start_served_magnet("not a magnet", &options);
    assert!(
        matches!(result, Err(ServeAttemptError::Retry(_))),
        "malformed magnet must return Retry without contacting the VPN gate"
    );
}

#[test]
fn classify_serve_error_separates_oversize_retry_and_fatal_vpn() {
    use super::super::magnet::{ServeAttemptError, classify_serve_error};

    let oversized = classify_serve_error(playr::backend::error::Error::RemoteVideoTooLarge {
        file: "huge.mkv".to_string(),
        bytes: playr::backend::media_limit::MAX_REMOTE_VIDEO_BYTES + 1,
        limit_bytes: playr::backend::media_limit::MAX_REMOTE_VIDEO_BYTES,
    });
    assert!(
        matches!(oversized, ServeAttemptError::TooLarge(ref error) if error.contains("too large")),
        "oversize must classify as recoverable TooLarge"
    );
    let timeout = classify_serve_error(playr::backend::error::Error::TorrentMetadataTimeout);
    assert!(matches!(timeout, ServeAttemptError::Retry(_)));
    let vpn = classify_serve_error(playr::backend::error::Error::TorrentVpnDown {
        wanted: "tun0".to_string(),
    });
    assert!(matches!(
        vpn,
        ServeAttemptError::Fatal(ref failure)
            if failure.kind == ServeFailureKind::VpnDown
                && failure.error == "no matching VPN interface is up"
                && !failure.error.contains("--vpn-iface")
                && !failure.error.contains("--allow-no-vpn")
    ));
    let not_routed = classify_serve_error(playr::backend::error::Error::TorrentVpnNotRouted {
        detail: "IPv4 route for 1.1.1.1 uses eth0".to_string(),
    });
    assert!(matches!(
        not_routed,
        ServeAttemptError::Fatal(ref failure)
            if failure.kind == ServeFailureKind::VpnDown
                && failure.error == "IPv4 route for 1.1.1.1 uses eth0"
    ));
}

#[test]
fn attempt_sequence_stops_between_candidates_when_cancelled() {
    let cancel = ServeCancel::new();
    let candidates = serve_candidates(
        None,
        vec![
            test_hit("First", &test_magnet('a'), 10, None, None),
            test_hit("Second", &test_magnet('b'), 5, None, None),
        ],
    );
    let mut progress = AttemptProgress::default();
    let mut attempted = Vec::new();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &cancel,
        attempt_infohash,
        |candidate| -> AttemptOutcome<()> {
            match candidate {
                ServeCandidate::Hit(hit) => {
                    attempted.push(hit.title);
                    cancel.cancel();
                    AttemptOutcome::Retry("first failed".to_string())
                }
                ServeCandidate::PreferredMagnet(_) => unreachable!("no preferred magnet"),
            }
        },
    );
    assert_eq!(
        attempted,
        ["First"],
        "cancellation stops before the next candidate is attempted"
    );
    assert!(outcome.accepted.is_none());
    assert!(outcome.fatal.is_none());
}

#[test]
fn served_route_uses_codecs_and_mp4_layout_with_direct_fallback() {
    use crate::services::playback::mp4_layout::Mp4Layout;
    use crate::services::remux_service::CodecProbe;

    let codec_probe = |video: &str, audio: &[&str]| CodecProbe {
        video: Some(video.to_string()),
        audio: audio.iter().map(|codec| (*codec).to_string()).collect(),
    };
    let route = |probe: Result<CodecProbe, String>, layout: Mp4Layout| {
        served_route_with(
            "http://127.0.0.1:3347/served.mp4",
            move |_| probe,
            move |_| layout,
        )
    };
    let h264_aac = codec_probe("h264", &["aac"]);

    assert_eq!(
        route(Ok(h264_aac.clone()), Mp4Layout::Faststart),
        ServeRoute::Direct
    );
    assert_eq!(
        route(Ok(h264_aac.clone()), Mp4Layout::MoovAfterMdat),
        ServeRoute::Remux
    );
    assert_eq!(
        route(Ok(codec_probe("hevc", &["eac3"])), Mp4Layout::Faststart),
        ServeRoute::Remux
    );
    assert_eq!(
        route(Err("probe failed".to_string()), Mp4Layout::Faststart),
        ServeRoute::Direct
    );
    assert_eq!(
        route(Err("probe failed".to_string()), Mp4Layout::MoovAfterMdat),
        ServeRoute::Remux
    );
    assert_eq!(route(Ok(h264_aac), Mp4Layout::Unknown), ServeRoute::Direct);

    let non_faststart = served_route_with(
        "http://127.0.0.1:3347/served.mp4",
        |_| panic!("moov-after-mdat mp4 must route without probing codecs"),
        |_| Mp4Layout::MoovAfterMdat,
    );
    assert_eq!(non_faststart, ServeRoute::Remux);

    let remux_candidate = served_route_with(
        "http://127.0.0.1:3347/served.mkv",
        |_| panic!("remux candidate must not probe codecs"),
        |_| panic!("remux candidate must not inspect mp4 layout"),
    );
    assert_eq!(remux_candidate, ServeRoute::Remux);

    let non_mp4_direct = served_route_with(
        "http://127.0.0.1:3347/served.webm",
        |_| panic!("non-mp4 direct target must not probe codecs"),
        |_| panic!("non-mp4 direct target must not inspect mp4 layout"),
    );
    assert_eq!(non_mp4_direct, ServeRoute::Direct);

    let remote_mp4 = served_route_with(
        "https://cdn.example.com/served.mp4",
        |_| panic!("non-loopback direct target must not probe codecs"),
        |_| panic!("non-loopback direct target must not inspect mp4 layout"),
    );
    assert_eq!(remote_mp4, ServeRoute::Direct);
}
