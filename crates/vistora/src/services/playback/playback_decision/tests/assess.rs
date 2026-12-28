use super::*;

#[cfg(test)]
mod table {
    use super::*;

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one table covering every plan x probe class; shrink tracked by the size-budget.toml ratchet (scripts/size-budget.py)"
    )]
    fn assess_table() {
        type Case = (
            &'static str,
            Option<CodecProbe>,
            CompatStatus,
            Option<&'static str>,
            Option<FallbackReason>,
            EmbedPlan,
        );
        use CompatStatus::{Embeddable, ExternalOnly, Remuxable, Unchecked, Unknown};
        let video_reason =
            |codec: &str| Some(FallbackReason::UnsupportedVideoCodec(codec.to_string()));
        let audio_reason =
            |codec: &str| Some(FallbackReason::UnsupportedAudioCodec(codec.to_string()));
        let container_reason =
            |token: &str| Some(FallbackReason::UnsupportedContainer(token.to_string()));
        let cases: &[Case] = &[
            (
                "https://cdn.example.com/film.mp4?token=1",
                None,
                Unchecked,
                Some("mp4"),
                None,
                EmbedPlan::Direct,
            ),
            (
                "/home/user/film.mp4",
                None,
                Unchecked,
                Some("mp4"),
                None,
                EmbedPlan::Direct,
            ),
            (
                "http://127.0.0.1:3347/Sintel.mp4",
                None,
                Unchecked,
                Some("mp4"),
                None,
                EmbedPlan::Direct,
            ),
            (
                "https://cdn.example.com/live.m3u8",
                None,
                Unchecked,
                Some("m3u8"),
                None,
                EmbedPlan::Direct,
            ),
            (
                "/home/user/film.mp4",
                Some(probe(Some("h264"), &["aac"])),
                Embeddable,
                Some("mp4"),
                None,
                EmbedPlan::Direct,
            ),
            (
                "/home/user/film.mp4",
                Some(probe(Some("hevc"), &["aac"])),
                ExternalOnly,
                Some("mp4"),
                video_reason("hevc"),
                EmbedPlan::Direct,
            ),
            (
                "/home/user/film.mp4",
                Some(probe(Some("h264"), &["dts"])),
                ExternalOnly,
                Some("mp4"),
                audio_reason("dts"),
                EmbedPlan::Direct,
            ),
            (
                "/home/user/film.webm",
                Some(probe(Some("vp9"), &["opus"])),
                Embeddable,
                Some("webm"),
                None,
                EmbedPlan::Direct,
            ),
            (
                "/home/user/film.mkv",
                None,
                Remuxable,
                Some("mkv"),
                None,
                EmbedPlan::RemuxCandidate,
            ),
            (
                "http://127.0.0.1:3347/Sintel.mkv",
                None,
                Remuxable,
                Some("mkv"),
                None,
                EmbedPlan::RemuxCandidate,
            ),
            (
                "/home/user/film.mkv",
                Some(probe(Some("h264"), &["aac"])),
                Remuxable,
                Some("mkv"),
                None,
                EmbedPlan::RemuxCandidate,
            ),
            (
                "/home/user/film.mkv",
                Some(probe(Some("hevc"), &["aac"])),
                ExternalOnly,
                Some("mkv"),
                video_reason("hevc"),
                EmbedPlan::RemuxCandidate,
            ),
            (
                "/home/user/film.mkv",
                Some(probe(Some("vp9"), &["opus"])),
                ExternalOnly,
                Some("mkv"),
                video_reason("vp9"),
                EmbedPlan::RemuxCandidate,
            ),
            (
                "/home/user/film.mkv",
                Some(probe(Some("h264"), &["dts"])),
                ExternalOnly,
                Some("mkv"),
                audio_reason("dts"),
                EmbedPlan::RemuxCandidate,
            ),
            (
                "/home/user/film.avi",
                None,
                ExternalOnly,
                Some("avi"),
                container_reason("avi"),
                EmbedPlan::ExternalOnly,
            ),
            (
                "/home/user/film.avi",
                Some(probe(Some("h264"), &["aac"])),
                ExternalOnly,
                Some("avi"),
                container_reason("avi"),
                EmbedPlan::ExternalOnly,
            ),
            (
                "https://cdn.example.com/stream/12345",
                None,
                Unknown,
                None,
                container_reason("unknown format"),
                EmbedPlan::Unknown,
            ),
            (
                "magnet:?xt=urn:btih:abc&dn=film.mp4",
                None,
                Unknown,
                None,
                container_reason("unknown format"),
                EmbedPlan::Unknown,
            ),
            (
                "Sintel",
                None,
                Unknown,
                None,
                container_reason("unknown format"),
                EmbedPlan::Unknown,
            ),
            (
                "https://cdn.example.com/track.mp3",
                None,
                Unchecked,
                Some("mp3"),
                None,
                EmbedPlan::Direct,
            ),
            (
                "/home/user/track.mp3",
                Some(probe(None, &["mp3"])),
                Embeddable,
                Some("mp3"),
                None,
                EmbedPlan::Direct,
            ),
            (
                "/home/user/track.mp3",
                Some(probe(None, &["dts"])),
                ExternalOnly,
                Some("mp3"),
                audio_reason("dts"),
                EmbedPlan::Direct,
            ),
        ];
        for (target, candidate, compat, container, reason, plan) in cases {
            let assessment = assess(target, candidate.as_ref());
            assert_eq!(
                assessment,
                SourceAssessment {
                    container: container.map(ToString::to_string),
                    compat: *compat,
                    reason: reason.clone(),
                    plan: *plan,
                    probed: candidate.is_some(),
                },
                "target: {target:?} probe: {candidate:?}"
            );
            if candidate.is_none() {
                assert_ne!(
                    assessment.compat,
                    CompatStatus::Embeddable,
                    "unprobed must never verify: {target:?}"
                );
            }
        }
    }
}

#[test]
fn assess_unprobed_direct_is_unchecked_and_decide_still_plays_integrated() {
    let remote = assess("https://cdn.example.com/film.mp4", None);
    assert_eq!(remote.compat, CompatStatus::Unchecked);
    assert!(!remote.is_verified_embeddable());
    assert_eq!(
        decide(PlaybackMode::IntegratedFallback, remote.plan, None, None),
        Decision::PlayIntegrated
    );

    let hevc = probe(Some("hevc"), &["aac"]);
    let local_hevc = assess("/home/user/film.mp4", Some(&hevc));
    assert_eq!(local_hevc.compat, CompatStatus::ExternalOnly);
    assert_eq!(
        local_hevc.reason,
        Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string()))
    );

    let eligible = probe(Some("h264"), &["aac"]);
    let local_mkv = assess("/home/user/film.mkv", Some(&eligible));
    assert_eq!(local_mkv.compat, CompatStatus::Remuxable);
    assert_eq!(
        decide(
            PlaybackMode::IntegratedFallback,
            local_mkv.plan,
            Some(&eligible),
            None
        ),
        Decision::RemuxThenIntegrate
    );
    let bad_mkv = assess("/home/user/film.mkv", Some(&hevc));
    assert_eq!(
        decide(
            PlaybackMode::IntegratedFallback,
            bad_mkv.plan,
            Some(&hevc),
            None
        ),
        Decision::OfferFallback {
            reason: FallbackReason::UnsupportedVideoCodec("hevc".to_string())
        }
    );
}

#[test]
fn precise_fallback_reason_names_real_container_without_placeholder() {
    let mkv = assess(
        "http://127.0.0.1:3347/Batman.Gotham.By.Gaslight.2018.1080p.mkv",
        None,
    );
    assert_eq!(mkv.plan, EmbedPlan::RemuxCandidate);
    let mkv_reason = mkv
        .precise_fallback_reason()
        .expect("unprobed remux candidate names its container");
    assert_eq!(
        mkv_reason,
        FallbackReason::UnsupportedContainer("mkv".to_string())
    );
    assert_eq!(
        mkv_reason.to_string(),
        "the container (mkv) can't be played by the integrated player"
    );

    let avi = assess("http://127.0.0.1:3347/film.avi", None);
    assert_eq!(avi.plan, EmbedPlan::ExternalOnly);
    assert_eq!(
        avi.precise_fallback_reason(),
        Some(FallbackReason::UnsupportedContainer("avi".to_string()))
    );

    let unknown = assess("http://127.0.0.1:3347/stream", None);
    assert_eq!(
        unknown.precise_fallback_reason(),
        Some(FallbackReason::UnsupportedContainer(
            "unknown format".to_string()
        ))
    );

    let direct = assess("http://127.0.0.1:3347/film.mp4", None);
    assert_eq!(
        direct.precise_fallback_reason(),
        None,
        "an unprobed direct container is not presumed unplayable"
    );
    assert!(!mkv_reason.to_string().contains("this container"));
}

#[test]
fn precise_fallback_reason_preserves_probed_codec_reasons() {
    let hevc = probe(Some("hevc"), &["aac"]);
    assert_eq!(
        assess("/films/film.mkv", Some(&hevc)).precise_fallback_reason(),
        Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string()))
    );
    let ac3 = probe(Some("h264"), &["ac3"]);
    assert_eq!(
        assess("/films/film.mkv", Some(&ac3)).precise_fallback_reason(),
        Some(FallbackReason::UnsupportedAudioCodec("ac3".to_string()))
    );
    let eligible = probe(Some("h264"), &["aac"]);
    assert_eq!(
        assess("/films/film.mkv", Some(&eligible)).precise_fallback_reason(),
        Some(FallbackReason::UnsupportedContainer("mkv".to_string())),
        "declining an eligible remux candidate still names its container"
    );
}

#[test]
fn refine_decision_reason_replaces_generic_placeholder_container() {
    let avi = assess("/films/film.avi", None);
    let fallback = decide(PlaybackMode::IntegratedFallback, avi.plan, None, None);
    assert_eq!(
        avi.refine_decision_reason(fallback),
        Decision::OfferFallback {
            reason: FallbackReason::UnsupportedContainer("avi".to_string())
        }
    );
    let only = decide(PlaybackMode::IntegratedOnly, avi.plan, None, None);
    assert_eq!(
        avi.refine_decision_reason(only),
        Decision::IntegratedFailed {
            reason: FallbackReason::UnsupportedContainer("avi".to_string())
        }
    );
    let mkv = assess("/films/film.mkv", None);
    let remux = decide(PlaybackMode::IntegratedFallback, mkv.plan, None, None);
    assert_eq!(
        mkv.refine_decision_reason(remux),
        Decision::RemuxThenIntegrate,
        "an actionable local remux decision stays unchanged"
    );
}
