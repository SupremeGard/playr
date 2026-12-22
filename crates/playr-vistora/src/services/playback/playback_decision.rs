use std::fmt;

use super::super::stream_format_service::EmbedPlan;

mod logic;

pub(crate) use logic::{assess, decide};
#[cfg(test)]
pub(crate) use logic::{reason_for_browser_decode, reason_for_probe};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PlaybackMode {
    IntegratedOnly,
    #[default]
    IntegratedFallback,
    AlwaysExternal,
}

impl PlaybackMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IntegratedOnly => "integrated_only",
            Self::IntegratedFallback => "integrated_fallback",
            Self::AlwaysExternal => "always_external",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("integrated_only") {
            Some(Self::IntegratedOnly)
        } else if trimmed.eq_ignore_ascii_case("integrated_fallback") {
            Some(Self::IntegratedFallback)
        } else if trimmed.eq_ignore_ascii_case("always_external") {
            Some(Self::AlwaysExternal)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::IntegratedOnly => "Integrated player only",
            Self::IntegratedFallback => "Integrated player + VLC fallback",
            Self::AlwaysExternal => "Always use external player (VLC)",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::IntegratedOnly => Self::IntegratedFallback,
            Self::IntegratedFallback => Self::AlwaysExternal,
            Self::AlwaysExternal => Self::IntegratedOnly,
        }
    }

    #[must_use]
    pub const fn allows_fallback_offer(self) -> bool {
        matches!(self, Self::IntegratedFallback)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FallbackReason {
    UnsupportedContainer(String),
    UnsupportedVideoCodec(String),
    UnsupportedAudioCodec(String),
    DecoderInitFailed,
    UnsupportedMedia,
}

impl fmt::Display for FallbackReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedContainer(token) => {
                let token = token.trim();
                if token.is_empty() {
                    write!(f, "this container can't be played by the integrated player")
                } else {
                    write!(
                        f,
                        "the container ({token}) can't be played by the integrated player"
                    )
                }
            }
            Self::UnsupportedVideoCodec(token) => {
                let token = token.trim();
                if token.is_empty() {
                    write!(
                        f,
                        "the video codec can't be decoded by the integrated player"
                    )
                } else {
                    write!(
                        f,
                        "the video codec ({token}) can't be decoded by the integrated \
                         player"
                    )
                }
            }
            Self::UnsupportedAudioCodec(token) => {
                let token = token.trim();
                if token.is_empty() {
                    write!(
                        f,
                        "the audio codec can't be decoded by the integrated player"
                    )
                } else {
                    write!(
                        f,
                        "the audio codec ({token}) can't be decoded by the integrated \
                         player"
                    )
                }
            }
            Self::DecoderInitFailed => {
                write!(f, "the integrated player couldn't be started")
            }
            Self::UnsupportedMedia => {
                write!(f, "this media can't be played by the integrated player")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaErrorKind {
    Aborted,
    TemporaryNetwork,
    DecoderFailure,
    UnsupportedMedia,
    Unknown,
}

#[must_use]
pub(crate) const fn classify_webview_error(code: i64) -> MediaErrorKind {
    match code {
        1 => MediaErrorKind::Aborted,
        2 => MediaErrorKind::TemporaryNetwork,
        3 => MediaErrorKind::DecoderFailure,
        4 => MediaErrorKind::UnsupportedMedia,
        _ => MediaErrorKind::Unknown,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Decision {
    PlayIntegrated,
    RemuxThenIntegrate,
    OfferFallback { reason: FallbackReason },
    IntegratedFailed { reason: FallbackReason },
    ExternalNow,
    TemporaryFailure,
}

#[must_use]
#[cfg(test)]
pub(crate) const fn container_label(plan: EmbedPlan) -> &'static str {
    match plan {
        EmbedPlan::Direct => "browser-playable container",
        EmbedPlan::RemuxCandidate => "remux candidate container",
        EmbedPlan::ExternalOnly => "unsupported container",
        EmbedPlan::Unknown => "unknown format",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompatStatus {
    Unchecked,
    Embeddable,
    Remuxable,
    ExternalOnly,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SourceAssessment {
    pub container: Option<String>,
    pub compat: CompatStatus,
    pub reason: Option<FallbackReason>,
    pub plan: EmbedPlan,
    pub probed: bool,
}

impl SourceAssessment {
    #[must_use]
    #[cfg(test)]
    pub const fn is_verified_embeddable(&self) -> bool {
        matches!(self.compat, CompatStatus::Embeddable)
    }

    #[must_use]
    pub(crate) fn precise_fallback_reason(&self) -> Option<FallbackReason> {
        if let Some(reason) = &self.reason {
            return Some(reason.clone());
        }
        matches!(self.plan, EmbedPlan::RemuxCandidate).then(|| {
            FallbackReason::UnsupportedContainer(
                self.container
                    .clone()
                    .unwrap_or_else(|| "unknown format".to_string()),
            )
        })
    }

    #[must_use]
    pub(crate) fn refine_decision_reason(&self, decision: Decision) -> Decision {
        match decision {
            Decision::OfferFallback { reason } => Decision::OfferFallback {
                reason: self.precise_fallback_reason().unwrap_or(reason),
            },
            Decision::IntegratedFailed { reason } => Decision::IntegratedFailed {
                reason: self.precise_fallback_reason().unwrap_or(reason),
            },
            other => other,
        }
    }
}

#[cfg(test)]
mod tests;
