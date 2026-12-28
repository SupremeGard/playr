use super::{
    CompatStatus, Decision, FallbackReason, MediaErrorKind, PlaybackMode, SourceAssessment, assess,
    classify_webview_error, container_label, decide, reason_for_browser_decode, reason_for_probe,
};
use crate::services::remux_service::{CodecProbe, is_copy_remux_eligible};
use crate::services::stream_format_service::EmbedPlan;

fn probe(video: Option<&str>, audio: &[&str]) -> CodecProbe {
    CodecProbe {
        video: video.map(ToString::to_string),
        audio: audio.iter().map(|codec| (*codec).to_string()).collect(),
    }
}

const MODES: [PlaybackMode; 3] = [
    PlaybackMode::IntegratedOnly,
    PlaybackMode::IntegratedFallback,
    PlaybackMode::AlwaysExternal,
];

const PLANS: [EmbedPlan; 4] = [
    EmbedPlan::Direct,
    EmbedPlan::RemuxCandidate,
    EmbedPlan::ExternalOnly,
    EmbedPlan::Unknown,
];

const ALL_KINDS: [MediaErrorKind; 5] = [
    MediaErrorKind::Aborted,
    MediaErrorKind::TemporaryNetwork,
    MediaErrorKind::DecoderFailure,
    MediaErrorKind::UnsupportedMedia,
    MediaErrorKind::Unknown,
];

mod assess;
mod core;
mod decide;
