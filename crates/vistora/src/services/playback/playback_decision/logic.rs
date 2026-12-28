use super::super::remux_service::{CodecProbe, is_copy_remux_eligible};
use super::super::stream_format_service::{EmbedPlan, embed_plan, known_container_token};
use super::{
    CompatStatus, Decision, FallbackReason, MediaErrorKind, PlaybackMode, SourceAssessment,
};

#[must_use]
pub(crate) fn reason_for_probe(probe: &CodecProbe) -> Option<FallbackReason> {
    if is_copy_remux_eligible(probe) {
        return None;
    }
    let video = probe
        .video
        .as_deref()
        .map(str::trim)
        .filter(|token| !token.is_empty());
    let Some(video) = video else {
        return Some(FallbackReason::UnsupportedMedia);
    };
    if !video.eq_ignore_ascii_case("h264") {
        return Some(FallbackReason::UnsupportedVideoCodec(video.to_string()));
    }
    for audio in &probe.audio {
        let audio = audio.trim();
        if audio.is_empty() {
            continue;
        }
        if !audio.eq_ignore_ascii_case("aac") && !audio.eq_ignore_ascii_case("mp3") {
            return Some(FallbackReason::UnsupportedAudioCodec(audio.to_string()));
        }
    }
    None
}

const BROWSER_VIDEO_CODECS: &[&str] = &["h264", "vp8", "vp9", "av1", "theora"];

const BROWSER_AUDIO_CODECS: &[&str] = &["aac", "mp3", "opus", "vorbis", "flac", "alac"];

#[must_use]
pub(crate) fn reason_for_browser_decode(probe: &CodecProbe) -> Option<FallbackReason> {
    let video = probe
        .video
        .as_deref()
        .map(str::trim)
        .filter(|token| !token.is_empty());
    if let Some(video) = video {
        let lower = video.to_ascii_lowercase();
        if !BROWSER_VIDEO_CODECS.contains(&lower.as_str()) {
            return Some(FallbackReason::UnsupportedVideoCodec(video.to_string()));
        }
    }
    let mut first_unsupported: Option<String> = None;
    let mut any_supported = false;
    for audio in &probe.audio {
        let audio = audio.trim();
        if audio.is_empty() {
            continue;
        }
        let lower = audio.to_ascii_lowercase();
        if BROWSER_AUDIO_CODECS.contains(&lower.as_str()) || lower.starts_with("pcm") {
            any_supported = true;
        } else if first_unsupported.is_none() {
            first_unsupported = Some(audio.to_string());
        }
    }
    if !any_supported {
        return first_unsupported.map(FallbackReason::UnsupportedAudioCodec);
    }
    None
}

#[must_use]
pub(crate) fn assess(target: &str, probe: Option<&CodecProbe>) -> SourceAssessment {
    let plan = embed_plan(target);
    let container = known_container_token(target);
    let (compat, reason) = match plan {
        EmbedPlan::Direct => probe.map_or((CompatStatus::Unchecked, None), |probe| {
            reason_for_browser_decode(probe).map_or((CompatStatus::Embeddable, None), |reason| {
                (CompatStatus::ExternalOnly, Some(reason))
            })
        }),
        EmbedPlan::RemuxCandidate => probe.map_or((CompatStatus::Remuxable, None), |probe| {
            reason_for_probe(probe).map_or((CompatStatus::Remuxable, None), |reason| {
                (CompatStatus::ExternalOnly, Some(reason))
            })
        }),
        EmbedPlan::ExternalOnly => (
            CompatStatus::ExternalOnly,
            Some(FallbackReason::UnsupportedContainer(
                container
                    .clone()
                    .unwrap_or_else(|| "this container".to_string()),
            )),
        ),
        EmbedPlan::Unknown => (
            CompatStatus::Unknown,
            Some(FallbackReason::UnsupportedContainer(
                "unknown format".to_string(),
            )),
        ),
    };
    SourceAssessment {
        container,
        compat,
        reason,
        plan,
        probed: probe.is_some(),
    }
}

fn fallback_or_failed(mode: PlaybackMode, reason: FallbackReason) -> Decision {
    match mode {
        PlaybackMode::IntegratedFallback => Decision::OfferFallback { reason },
        PlaybackMode::IntegratedOnly => Decision::IntegratedFailed { reason },
        PlaybackMode::AlwaysExternal => Decision::ExternalNow,
    }
}

#[must_use]
pub(crate) fn decide(
    mode: PlaybackMode,
    plan: EmbedPlan,
    probe: Option<&CodecProbe>,
    runtime_error: Option<MediaErrorKind>,
) -> Decision {
    if mode == PlaybackMode::AlwaysExternal {
        return Decision::ExternalNow;
    }
    if let Some(kind) = runtime_error {
        return match kind {
            MediaErrorKind::Aborted
            | MediaErrorKind::TemporaryNetwork
            | MediaErrorKind::Unknown => Decision::TemporaryFailure,
            MediaErrorKind::DecoderFailure | MediaErrorKind::UnsupportedMedia => {
                fallback_or_failed(mode, FallbackReason::UnsupportedMedia)
            }
        };
    }
    match plan {
        EmbedPlan::Direct => Decision::PlayIntegrated,
        EmbedPlan::Unknown => fallback_or_failed(
            mode,
            FallbackReason::UnsupportedContainer("unknown format".to_string()),
        ),
        EmbedPlan::ExternalOnly => fallback_or_failed(
            mode,
            FallbackReason::UnsupportedContainer("this container".to_string()),
        ),
        EmbedPlan::RemuxCandidate => probe
            .and_then(reason_for_probe)
            .map_or(Decision::RemuxThenIntegrate, |reason| {
                fallback_or_failed(mode, reason)
            }),
    }
}
