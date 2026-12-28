use super::*;

#[test]
fn decide_preflight_direct_and_unknown_and_external_only() {
    let eligible = probe(Some("h264"), &["aac"]);
    for mode in [
        PlaybackMode::IntegratedOnly,
        PlaybackMode::IntegratedFallback,
    ] {
        assert_eq!(
            decide(mode, EmbedPlan::Direct, None, None),
            Decision::PlayIntegrated,
            "{mode:?} Direct"
        );
        assert_eq!(
            decide(mode, EmbedPlan::Direct, Some(&eligible), None),
            Decision::PlayIntegrated,
            "{mode:?} Direct with probe"
        );
    }
    let unknown_reason = FallbackReason::UnsupportedContainer("unknown format".to_string());
    assert_eq!(
        decide(
            PlaybackMode::IntegratedFallback,
            EmbedPlan::Unknown,
            None,
            None
        ),
        Decision::OfferFallback {
            reason: unknown_reason.clone()
        }
    );
    assert_eq!(
        decide(PlaybackMode::IntegratedOnly, EmbedPlan::Unknown, None, None),
        Decision::IntegratedFailed {
            reason: unknown_reason
        }
    );
    let external_reason = FallbackReason::UnsupportedContainer("this container".to_string());
    assert_eq!(
        decide(
            PlaybackMode::IntegratedFallback,
            EmbedPlan::ExternalOnly,
            None,
            None
        ),
        Decision::OfferFallback {
            reason: external_reason.clone()
        }
    );
    assert_eq!(
        decide(
            PlaybackMode::IntegratedOnly,
            EmbedPlan::ExternalOnly,
            None,
            None
        ),
        Decision::IntegratedFailed {
            reason: external_reason
        }
    );
}

#[test]
fn decide_two_phase_remux_contract() {
    let hevc = probe(Some("hevc"), &["aac"]);
    let eligible = probe(Some("h264"), &["aac"]);
    for mode in [
        PlaybackMode::IntegratedOnly,
        PlaybackMode::IntegratedFallback,
    ] {
        assert_eq!(
            decide(mode, EmbedPlan::RemuxCandidate, None, None),
            Decision::RemuxThenIntegrate,
            "{mode:?} unprobed remux"
        );
        assert_eq!(
            decide(mode, EmbedPlan::RemuxCandidate, Some(&eligible), None),
            Decision::RemuxThenIntegrate,
            "{mode:?} eligible remux"
        );
    }
    let reason = FallbackReason::UnsupportedVideoCodec("hevc".to_string());
    assert_eq!(
        decide(
            PlaybackMode::IntegratedFallback,
            EmbedPlan::RemuxCandidate,
            Some(&hevc),
            None
        ),
        Decision::OfferFallback {
            reason: reason.clone()
        }
    );
    assert_eq!(
        decide(
            PlaybackMode::IntegratedOnly,
            EmbedPlan::RemuxCandidate,
            Some(&hevc),
            None
        ),
        Decision::IntegratedFailed { reason }
    );
    let dts = probe(Some("h264"), &["dts"]);
    let audio_reason = FallbackReason::UnsupportedAudioCodec("dts".to_string());
    assert_eq!(
        decide(
            PlaybackMode::IntegratedFallback,
            EmbedPlan::RemuxCandidate,
            Some(&dts),
            None
        ),
        Decision::OfferFallback {
            reason: audio_reason.clone()
        }
    );
    assert_eq!(
        decide(
            PlaybackMode::IntegratedOnly,
            EmbedPlan::RemuxCandidate,
            Some(&dts),
            None
        ),
        Decision::IntegratedFailed {
            reason: audio_reason
        }
    );
    let audio_only = probe(None, &["aac"]);
    assert_eq!(
        decide(
            PlaybackMode::IntegratedFallback,
            EmbedPlan::RemuxCandidate,
            Some(&audio_only),
            None
        ),
        Decision::OfferFallback {
            reason: FallbackReason::UnsupportedMedia
        }
    );
    assert_eq!(
        decide(
            PlaybackMode::IntegratedOnly,
            EmbedPlan::RemuxCandidate,
            Some(&audio_only),
            None
        ),
        Decision::IntegratedFailed {
            reason: FallbackReason::UnsupportedMedia
        }
    );
}

#[test]
fn decide_runtime_error_dominates_plan_and_probe() {
    let hevc = probe(Some("hevc"), &["aac"]);
    let cases: &[(PlaybackMode, EmbedPlan, MediaErrorKind, Decision)] = &[
        (
            PlaybackMode::IntegratedFallback,
            EmbedPlan::Direct,
            MediaErrorKind::TemporaryNetwork,
            Decision::TemporaryFailure,
        ),
        (
            PlaybackMode::IntegratedOnly,
            EmbedPlan::Direct,
            MediaErrorKind::Aborted,
            Decision::TemporaryFailure,
        ),
        (
            PlaybackMode::IntegratedFallback,
            EmbedPlan::RemuxCandidate,
            MediaErrorKind::TemporaryNetwork,
            Decision::TemporaryFailure,
        ),
        (
            PlaybackMode::IntegratedOnly,
            EmbedPlan::Unknown,
            MediaErrorKind::Unknown,
            Decision::TemporaryFailure,
        ),
        (
            PlaybackMode::IntegratedFallback,
            EmbedPlan::ExternalOnly,
            MediaErrorKind::Aborted,
            Decision::TemporaryFailure,
        ),
        (
            PlaybackMode::IntegratedFallback,
            EmbedPlan::Direct,
            MediaErrorKind::DecoderFailure,
            Decision::OfferFallback {
                reason: FallbackReason::UnsupportedMedia,
            },
        ),
        (
            PlaybackMode::IntegratedFallback,
            EmbedPlan::Direct,
            MediaErrorKind::UnsupportedMedia,
            Decision::OfferFallback {
                reason: FallbackReason::UnsupportedMedia,
            },
        ),
        (
            PlaybackMode::IntegratedOnly,
            EmbedPlan::Direct,
            MediaErrorKind::DecoderFailure,
            Decision::IntegratedFailed {
                reason: FallbackReason::UnsupportedMedia,
            },
        ),
        (
            PlaybackMode::IntegratedOnly,
            EmbedPlan::RemuxCandidate,
            MediaErrorKind::UnsupportedMedia,
            Decision::IntegratedFailed {
                reason: FallbackReason::UnsupportedMedia,
            },
        ),
    ];
    for (mode, plan, kind, expected) in cases {
        assert_eq!(
            decide(*mode, *plan, Some(&hevc), Some(*kind)),
            *expected,
            "{mode:?} {plan:?} {kind:?}"
        );
    }
}

#[test]
fn decide_always_external_wins_over_everything() {
    let hevc = probe(Some("hevc"), &["aac"]);
    let eligible = probe(Some("h264"), &[]);
    let probes: [Option<&CodecProbe>; 3] = [None, Some(&hevc), Some(&eligible)];
    for plan in PLANS {
        for probe in probes {
            for error in [None].into_iter().chain(ALL_KINDS.into_iter().map(Some)) {
                assert_eq!(
                    decide(PlaybackMode::AlwaysExternal, plan, probe, error),
                    Decision::ExternalNow,
                    "AlwaysExternal {plan:?} error={error:?}"
                );
            }
        }
    }
}

#[test]
fn decide_is_total_over_mode_plan_probe_error_classes() {
    let probes: [CodecProbe; 6] = [
        probe(Some("h264"), &["aac"]),
        probe(Some("hevc"), &["dts"]),
        probe(Some("h264"), &["dts"]),
        probe(None, &["aac"]),
        probe(Some(""), &[""]),
        CodecProbe::default(),
    ];
    for mode in MODES {
        for plan in PLANS {
            for error in [None].into_iter().chain(ALL_KINDS.into_iter().map(Some)) {
                for candidate in &probes {
                    let decision = decide(mode, plan, Some(candidate), error);
                    match mode {
                        PlaybackMode::AlwaysExternal => {
                            assert_eq!(decision, Decision::ExternalNow);
                        }
                        PlaybackMode::IntegratedOnly => {
                            assert!(
                                !matches!(decision, Decision::OfferFallback { .. }),
                                "IntegratedOnly must never offer: {decision:?}"
                            );
                        }
                        PlaybackMode::IntegratedFallback => {
                            assert!(
                                !matches!(decision, Decision::IntegratedFailed { .. }),
                                "IntegratedFallback must never fail buttonless: {decision:?}"
                            );
                        }
                    }
                    if mode == PlaybackMode::AlwaysExternal {
                        continue;
                    }
                    if error.is_some() {
                        assert_ne!(decision, Decision::PlayIntegrated);
                        assert_ne!(decision, Decision::RemuxThenIntegrate);
                    }
                }
                let _ = decide(mode, plan, None, error);
            }
        }
    }
}
