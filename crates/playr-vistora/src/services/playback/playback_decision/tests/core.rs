use super::*;

#[test]
fn playback_mode_as_str_parse_roundtrip_and_labels() {
    let cases: &[(PlaybackMode, &str, &str)] = &[
        (
            PlaybackMode::IntegratedOnly,
            "integrated_only",
            "Integrated player only",
        ),
        (
            PlaybackMode::IntegratedFallback,
            "integrated_fallback",
            "Integrated player + VLC fallback",
        ),
        (
            PlaybackMode::AlwaysExternal,
            "always_external",
            "Always use external player (VLC)",
        ),
    ];
    for (mode, stored, label) in cases {
        assert_eq!(mode.as_str(), *stored, "as_str: {mode:?}");
        assert_eq!(
            PlaybackMode::parse(stored),
            Some(*mode),
            "parse: {stored:?}"
        );
        assert_eq!(mode.label(), *label, "label: {mode:?}");
    }
    assert_eq!(PlaybackMode::default(), PlaybackMode::IntegratedFallback);
}

#[test]
fn playback_mode_parse_trims_and_ignores_case_on_snake_forms_only() {
    for (input, expected) in [
        ("integrated_only", Some(PlaybackMode::IntegratedOnly)),
        ("  integrated_only\t", Some(PlaybackMode::IntegratedOnly)),
        ("INTEGRATED_ONLY", Some(PlaybackMode::IntegratedOnly)),
        ("Integrated_Only", Some(PlaybackMode::IntegratedOnly)),
        (
            "integrated_fallback",
            Some(PlaybackMode::IntegratedFallback),
        ),
        (
            "  INTEGRATED_FALLBACK ",
            Some(PlaybackMode::IntegratedFallback),
        ),
        ("always_external", Some(PlaybackMode::AlwaysExternal)),
        ("\nAlways_External\n", Some(PlaybackMode::AlwaysExternal)),
        ("", None),
        ("   ", None),
        ("integrated", None),
        ("fallback", None),
        ("integrated-only", None),
        ("integrated only", None),
        ("integrated player only", None),
        ("Integrated player + VLC fallback", None),
        ("Always use external player (VLC)", None),
        ("vlc", None),
        ("external", None),
        ("integrated_only ", Some(PlaybackMode::IntegratedOnly)),
        ("integrated_onlyx", None),
        ("xintegrated_only", None),
    ] {
        assert_eq!(PlaybackMode::parse(input), expected, "parse: {input:?}");
    }
}

#[test]
fn playback_mode_next_cycles_and_allows_fallback_offer() {
    assert_eq!(
        PlaybackMode::IntegratedOnly.next(),
        PlaybackMode::IntegratedFallback
    );
    assert_eq!(
        PlaybackMode::IntegratedFallback.next(),
        PlaybackMode::AlwaysExternal
    );
    assert_eq!(
        PlaybackMode::AlwaysExternal.next(),
        PlaybackMode::IntegratedOnly
    );
    assert_eq!(
        PlaybackMode::IntegratedOnly.next().next().next(),
        PlaybackMode::IntegratedOnly
    );
    for mode in MODES {
        assert_eq!(
            mode.allows_fallback_offer(),
            mode == PlaybackMode::IntegratedFallback,
            "allows_fallback_offer: {mode:?}"
        );
    }
}

#[test]
fn classify_webview_error_table() {
    let cases: &[(i64, MediaErrorKind)] = &[
        (1, MediaErrorKind::Aborted),
        (2, MediaErrorKind::TemporaryNetwork),
        (3, MediaErrorKind::DecoderFailure),
        (4, MediaErrorKind::UnsupportedMedia),
        (0, MediaErrorKind::Unknown),
        (99, MediaErrorKind::Unknown),
        (-1, MediaErrorKind::Unknown),
        (5, MediaErrorKind::Unknown),
        (i64::MIN, MediaErrorKind::Unknown),
        (i64::MAX, MediaErrorKind::Unknown),
    ];
    for (code, expected) in cases {
        assert_eq!(classify_webview_error(*code), *expected, "code: {code}");
    }
}

#[test]
fn fallback_reason_display_contains_tokens_and_is_non_empty() {
    let cases: &[(FallbackReason, &[&str])] = &[
        (
            FallbackReason::UnsupportedContainer("mkv".to_string()),
            &["mkv", "container"],
        ),
        (
            FallbackReason::UnsupportedContainer("unknown format".to_string()),
            &["unknown format"],
        ),
        (
            FallbackReason::UnsupportedVideoCodec("hevc".to_string()),
            &["hevc", "video codec"],
        ),
        (
            FallbackReason::UnsupportedAudioCodec("dts".to_string()),
            &["dts", "audio codec"],
        ),
        (
            FallbackReason::DecoderInitFailed,
            &["integrated player", "started"],
        ),
        (FallbackReason::UnsupportedMedia, &["integrated player"]),
        (
            FallbackReason::UnsupportedContainer("  ".to_string()),
            &["container"],
        ),
        (
            FallbackReason::UnsupportedVideoCodec(String::new()),
            &["video codec"],
        ),
        (
            FallbackReason::UnsupportedAudioCodec(" ".to_string()),
            &["audio codec"],
        ),
    ];
    for (reason, fragments) in cases {
        let text = reason.to_string();
        assert!(!text.trim().is_empty(), "non-empty display: {reason:?}");
        assert!(!text.contains("()"), "no empty parens: {text:?}");
        for fragment in *fragments {
            assert!(
                text.contains(fragment),
                "display {text:?} should contain {fragment:?}"
            );
        }
    }
    assert_eq!(
        FallbackReason::UnsupportedVideoCodec("hevc".to_string()).to_string(),
        "the video codec (hevc) can't be decoded by the integrated player"
    );
}

#[test]
fn reason_for_probe_table_and_agrees_with_eligibility_on_canonical_probes() {
    let cases: &[(CodecProbe, Option<FallbackReason>)] = &[
        (probe(Some("h264"), &[]), None),
        (probe(Some("h264"), &["aac"]), None),
        (probe(Some("h264"), &["mp3"]), None),
        (probe(Some("h264"), &["aac", "mp3"]), None),
        (
            probe(Some("hevc"), &["aac"]),
            Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string())),
        ),
        (
            probe(Some("hevc"), &["dts"]),
            Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string())),
        ),
        (
            probe(Some("av1"), &[]),
            Some(FallbackReason::UnsupportedVideoCodec("av1".to_string())),
        ),
        (
            probe(Some("h264"), &["dts"]),
            Some(FallbackReason::UnsupportedAudioCodec("dts".to_string())),
        ),
        (
            probe(Some("h264"), &["aac", "ac3"]),
            Some(FallbackReason::UnsupportedAudioCodec("ac3".to_string())),
        ),
        (
            probe(Some("h264"), &["ac3", "dts"]),
            Some(FallbackReason::UnsupportedAudioCodec("ac3".to_string())),
        ),
        (
            probe(None, &["aac"]),
            Some(FallbackReason::UnsupportedMedia),
        ),
        (probe(None, &[]), Some(FallbackReason::UnsupportedMedia)),
        (
            probe(Some(""), &["aac"]),
            Some(FallbackReason::UnsupportedMedia),
        ),
        (
            probe(Some("   "), &["dts"]),
            Some(FallbackReason::UnsupportedMedia),
        ),
        (probe(Some("h264"), &["", "aac"]), None),
        (probe(Some("h264"), &[""]), None),
        (probe(Some(" H264 "), &[" AAC "]), None),
        (
            probe(Some(" HEVC "), &[]),
            Some(FallbackReason::UnsupportedVideoCodec("HEVC".to_string())),
        ),
        (
            probe(Some("h264"), &[" DTS "]),
            Some(FallbackReason::UnsupportedAudioCodec("DTS".to_string())),
        ),
    ];
    for (candidate, expected) in cases {
        assert_eq!(
            reason_for_probe(candidate),
            *expected,
            "probe: {candidate:?}"
        );
    }
    for candidate in cases
        .iter()
        .map(|(candidate, _)| candidate)
        .filter(|candidate| {
            let video_ok = candidate.video.as_deref().is_some_and(|v| {
                v == v.trim() && !v.trim().is_empty() && v == v.to_ascii_lowercase()
            });
            let audio_ok = candidate
                .audio
                .iter()
                .all(|a| a == a.trim() && !a.is_empty() && a == &a.to_ascii_lowercase());
            video_ok && audio_ok
        })
    {
        assert_eq!(
            reason_for_probe(candidate).is_none(),
            is_copy_remux_eligible(candidate),
            "canonical agreement: {candidate:?}"
        );
    }
}

#[test]
fn browser_decode_reason_table() {
    for (video, audio) in [
        ("h264", vec!["aac"]),
        ("vp9", vec!["opus"]),
        ("av1", vec!["vorbis"]),
        ("vp8", vec!["pcm_s16le"]),
        ("theora", vec!["flac"]),
        ("H264", vec!["AAC"]),
    ] {
        assert_eq!(
            reason_for_browser_decode(&probe(Some(video), &audio)),
            None,
            "{video}/{audio:?} should be browser-decodable"
        );
    }
    assert_eq!(reason_for_browser_decode(&probe(None, &["aac"])), None);
    assert_eq!(
        reason_for_browser_decode(&probe(Some("h264"), &["dts", "aac"])),
        None
    );
    assert_eq!(
        reason_for_browser_decode(&probe(Some("hevc"), &["dts"])),
        Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string()))
    );
    assert_eq!(
        reason_for_browser_decode(&probe(Some("prores"), &["aac"])),
        Some(FallbackReason::UnsupportedVideoCodec("prores".to_string()))
    );
    assert_eq!(
        reason_for_browser_decode(&probe(Some("h264"), &["dts", "ac3"])),
        Some(FallbackReason::UnsupportedAudioCodec("dts".to_string()))
    );
}

#[test]
fn container_label_covers_every_plan() {
    for plan in PLANS {
        let label = container_label(plan);
        assert!(!label.trim().is_empty(), "label for {plan:?}");
    }
    assert_eq!(container_label(EmbedPlan::Unknown), "unknown format");
    assert_eq!(
        container_label(EmbedPlan::ExternalOnly),
        "unsupported container"
    );
}
