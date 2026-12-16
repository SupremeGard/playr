//! Pure playback decisions: which player path to take for a target.
//!
//! This module is the single decision point other tracks consume. It is
//! deliberately pure — no `GPUI`, no I/O, no subprocesses — so every
//! function is safe on the UI thread and trivially unit-testable. Callers
//! supply the facts they already have:
//!
//! * a [`PlaybackMode`] (the user's persisted preference, see
//!   [`PlaybackMode::as_str`]/[`PlaybackMode::parse`] for the stored
//!   string forms),
//! * an [`EmbedPlan`] from `stream_format_service::embed_plan`,
//! * optionally a [`CodecProbe`] from the remux service, and
//! * optionally a [`MediaErrorKind`] classified from a web-view media
//!   error via [`classify_webview_error`].
//!
//! [`assess`] is the single compatibility contract over those facts:
//! it composes `embed_plan` with the probe reasons below into a
//! [`SourceAssessment`], so unprobed (e.g. remote/served) sources are
//! reported [`CompatStatus::Unchecked`] rather than verified — while
//! their lexical `plan` still feeds [`decide`] unchanged.
//!
//! [`decide`] turns those facts into a [`Decision`]. Two contracts are
//! worth stating explicitly:
//!
//! * **Never auto-launch.** [`Decision::OfferFallback`] only *offers*
//!   the external player in the UI; `decide` never launches anything.
//!   [`Decision::ExternalNow`] is reserved for the
//!   [`PlaybackMode::AlwaysExternal`] preference (or an equivalent
//!   legacy external path at the call site).
//! * **Two-phase remux.** For [`EmbedPlan::RemuxCandidate`] with
//!   `probe: None` (not probed yet), `decide` returns
//!   [`Decision::RemuxThenIntegrate`]: the manager attempts the remux
//!   and probes during that attempt. If the probe turns out ineligible,
//!   the manager calls `decide` **again** with `probe: Some(..)` (or
//!   uses [`reason_for_probe`] directly in its remux-failure path) so
//!   the user sees the precise codec reason instead of a generic
//!   failure.
//!
//! [`EmbedPlan::Unknown`] needs a note: it means the target string does
//! not reveal a container (magnet, web page, bare title, extensionless
//! stream). Managers route web-page URLs through external resolution
//! (e.g. `yt-dlp`) *before* calling `decide`, so the `Unknown` branch
//! here is for extensionless direct streams that reach this point. It
//! is treated as an unsupported container (`"unknown format"`), offered
//! as a fallback only where the mode allows one.
//!
//! [`CodecProbe`]: super::super::remux_service::CodecProbe
//! [`EmbedPlan`]: super::super::stream_format_service::EmbedPlan

use std::fmt;

use super::super::remux_service::{CodecProbe, is_copy_remux_eligible};
use super::super::stream_format_service::{EmbedPlan, embed_plan, known_container_token};

/// How the user wants media played back: integrated web-view player
/// only, integrated with an external-player fallback offer, or always
/// the external (`VLC`) player.
///
/// Persisted by the settings service using the `snake_case` strings from
/// [`PlaybackMode::as_str`] (`"integrated_only"`,
/// `"integrated_fallback"`, `"always_external"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum PlaybackMode {
    /// Never use an external player. Unsupported media shows an error
    /// page without an external button ([`Decision::IntegratedFailed`]).
    IntegratedOnly,
    /// Play integrated; when integrated playback is impossible, offer
    /// the external player (never launch it automatically).
    #[default]
    IntegratedFallback,
    /// Always use the external player, whatever the format.
    AlwaysExternal,
}

impl PlaybackMode {
    /// The persisted `snake_case` string form of this mode.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IntegratedOnly => "integrated_only",
            Self::IntegratedFallback => "integrated_fallback",
            Self::AlwaysExternal => "always_external",
        }
    }

    /// Parse a persisted string form back into a mode.
    ///
    /// Trimming and case-insensitive matching are applied, but only the
    /// `snake_case` forms produced by [`PlaybackMode::as_str`] are
    /// accepted — labels, hyphenated, or otherwise decorated strings
    /// return `None`.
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

    /// The human-readable label shown in the settings UI.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::IntegratedOnly => "Integrated player only",
            Self::IntegratedFallback => "Integrated player + VLC fallback",
            Self::AlwaysExternal => "Always use external player (VLC)",
        }
    }

    /// The next mode in the settings-UI cycle:
    /// `IntegratedOnly` → `IntegratedFallback` → `AlwaysExternal` →
    /// `IntegratedOnly`.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::IntegratedOnly => Self::IntegratedFallback,
            Self::IntegratedFallback => Self::AlwaysExternal,
            Self::AlwaysExternal => Self::IntegratedOnly,
        }
    }

    /// Whether this mode may offer the external player as a fallback.
    ///
    /// `true` only for [`PlaybackMode::IntegratedFallback`];
    /// [`PlaybackMode::IntegratedOnly`] must never offer it and
    /// [`PlaybackMode::AlwaysExternal`] goes straight external instead.
    #[must_use]
    pub const fn allows_fallback_offer(self) -> bool {
        matches!(self, Self::IntegratedFallback)
    }
}

/// Why integrated playback is not possible, for display in fallback /
/// failure UI. The `String` payloads are container or codec tokens as
/// reported by the classifier/probe (e.g. `"mkv"`, `"hevc"`, `"dts"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FallbackReason {
    /// The container/extension cannot be played by the integrated
    /// player, e.g. `"mkv"` (or `"unknown format"` / `"this
    /// container"` when no token is available).
    UnsupportedContainer(String),
    /// The video codec cannot be decoded by the integrated player,
    /// e.g. `"hevc"`.
    UnsupportedVideoCodec(String),
    /// An audio codec cannot be decoded by the integrated player,
    /// e.g. `"dts"`.
    UnsupportedAudioCodec(String),
    /// The web view / engine could not be built or started.
    DecoderInitFailed,
    /// The media itself is not supported (runtime
    /// `MEDIA_ERR_SRC_NOT_SUPPORTED` / decode error), or no video
    /// stream was found by the probe.
    UnsupportedMedia,
}

impl fmt::Display for FallbackReason {
    /// Renders a human sentence fragment, e.g.
    /// `the video codec (hevc) can't be decoded by the integrated
    /// player`. Blank tokens degrade to a tokenless phrasing rather
    /// than printing empty parentheses.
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

/// Classification of a web-view media playback error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaErrorKind {
    /// Playback was aborted (`MEDIA_ERR_ABORTED`): treat as a
    /// temporary failure, not as unsupported media.
    Aborted,
    /// A network error interrupted loading (`MEDIA_ERR_NETWORK`):
    /// treat as a temporary failure.
    TemporaryNetwork,
    /// Decoding failed (`MEDIA_ERR_DECODE`).
    DecoderFailure,
    /// The source is not supported (`MEDIA_ERR_SRC_NOT_SUPPORTED`).
    UnsupportedMedia,
    /// Any other (or unknown) error code. Treated conservatively as a
    /// temporary failure so unsupported media is never claimed on
    /// speculation.
    Unknown,
}

/// Classify an `HTMLMediaElement.error.code` value: `1` =
/// `MEDIA_ERR_ABORTED`, `2` = `MEDIA_ERR_NETWORK`, `3` =
/// `MEDIA_ERR_DECODE`, `4` = `MEDIA_ERR_SRC_NOT_SUPPORTED`. Anything
/// else maps to [`MediaErrorKind::Unknown`].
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

/// What the playback manager should do next. Total: every combination
/// of mode, plan, probe, and runtime error maps to exactly one
/// decision, and [`decide`] never panics on weird probe values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Play directly in the integrated web view.
    PlayIntegrated,
    /// Copy-remux the local file (`H.264`/`AAC`) first, then play the
    /// result integrated. See the module docs for the two-phase probe
    /// contract.
    RemuxThenIntegrate,
    /// Show offer UI for the external player with this reason. NEVER
    /// launch the external player automatically from this decision.
    OfferFallback {
        /// Why integrated playback is not possible.
        reason: FallbackReason,
    },
    /// Integrated playback failed in a mode that forbids the external
    /// player: show an error page WITHOUT an external button.
    IntegratedFailed {
        /// Why integrated playback is not possible.
        reason: FallbackReason,
    },
    /// Use the external player now (mode
    /// [`PlaybackMode::AlwaysExternal`], or an equivalent legacy
    /// external path at the call site).
    ExternalNow,
    /// Network stall / abort / unknown runtime error: show
    /// loading/retry UI. Do NOT present this as an unsupported-media
    /// failure and do not offer the external player for it.
    TemporaryFailure,
}

/// A short human label for an [`EmbedPlan`], for UI copy / diagnostics.
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) const fn container_label(plan: EmbedPlan) -> &'static str {
    match plan {
        EmbedPlan::Direct => "browser-playable container",
        EmbedPlan::RemuxCandidate => "remux candidate container",
        EmbedPlan::ExternalOnly => "unsupported container",
        EmbedPlan::Unknown => "unknown format",
    }
}

/// The reason a probe cannot be copy-remuxed into the integrated
/// player, or `None` when it is eligible. Companion to
/// `remux_service::is_copy_remux_eligible`: for canonical (lowercased,
/// trimmed) probes the two agree exactly — eligible iff `None`.
///
/// Precedence and robustness rules:
///
/// * No (or blank) video codec → [`FallbackReason::UnsupportedMedia`],
///   whether or not audio streams are present.
/// * A non-`h264` video codec → [`FallbackReason::UnsupportedVideoCodec`]
///   carrying the (trimmed) probed token. This takes precedence over
///   any audio problem.
/// * `h264` video with a bad audio stream →
///   [`FallbackReason::UnsupportedAudioCodec`] carrying the first
///   offending (trimmed) token; `aac`/`mp3` (and no audio, and blank
///   entries, which are treated as absent) are fine.
///
/// Codec comparison is case-insensitive and whitespace-trimmed, so
/// hand-built probes such as `" H264 "`/`"AAC"` or empty-string entries
/// behave as their canonical forms instead of panicking or spuriously
/// failing. The reason payload preserves the trimmed original token.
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
    // Normalized-eligible (case/whitespace/blank-entry differences
    // only): consistent with the canonical eligibility answer above.
    None
}

/// Video codecs the integrated (WebView/GStreamer) player can
/// actually decode on typical desktop installs. Anything else in a
/// nominally embeddable container (`.mp4` carrying HEVC, `.mov`
/// carrying ProRes, …) tends to produce audio with a black picture
/// — or no picture at all — instead of a media error.
const BROWSER_VIDEO_CODECS: &[&str] = &["h264", "vp8", "vp9", "av1", "theora"];

/// Audio codecs the integrated player can decode. The first entry is
/// also what an unsupported-audio reason reports.
const BROWSER_AUDIO_CODECS: &[&str] = &["aac", "mp3", "opus", "vorbis", "flac", "alac"];

/// Why a probed file still cannot play *visually* in the integrated
/// player even though its container is embeddable, or `None` when
/// its codecs are browser-decodable.
///
/// This is stricter than [`reason_for_probe`] in a different
/// direction: remux eligibility requires exactly `h264`+`aac`/`mp3`
/// (what an MP4 copy-remux can carry), while direct integrated
/// playback accepts the wider browser sets above (VP9/AV1 video,
/// Opus/Vorbis/FLAC audio, PCM via the `pcm` prefix). Audio-only
/// probes (no video stream) are `None` — playing audio is correct
/// there. Video problems take precedence over audio problems, and
/// when audio is present but *every* stream is unsupported the first
/// such codec is reported; one supported stream is enough (the
/// player picks it).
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

/// How compatible a target is with the integrated player, as judged
/// by [`assess`]. This is the single honesty contract for
/// compatibility verdicts: a lexically embeddable container is never
/// reported as verified without a codec probe behind it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CompatStatus {
    /// The container is lexically embeddable but no codec probe was
    /// supplied, so its codecs are unverified. Callers still attempt
    /// integrated playback (runtime detection remains the backstop),
    /// exactly as they did when the lexical plan was the only signal;
    /// only the *label* differs from a verified verdict.
    Unchecked,
    /// A probe was supplied and [`reason_for_browser_decode`] passes:
    /// the codecs are verified browser-decodable in this container.
    Embeddable,
    /// The container is a copy-remux candidate (Matroska/MPEG-TS
    /// family). With `probe: None` this is only the candidate
    /// *class* — eligibility is unverified; with a probe it means the
    /// probe is copy-remux eligible (see [`reason_for_probe`]).
    /// [`SourceAssessment::probed`] distinguishes the two.
    Remuxable,
    /// Integrated playback is impossible: either a known container
    /// that is neither embeddable nor a remux candidate, or a probed
    /// file whose codecs fail (see [`SourceAssessment::reason`] for
    /// the precise container/codec reason).
    ExternalOnly,
    /// The target string reveals no known container (magnet, web
    /// page, bare title, extensionless or unrecognised extension).
    Unknown,
}

/// The one compatibility verdict for a target: container, lexical
/// plan, probed-or-not compatibility, and (where integrated playback
/// is impossible) the reason. Produced by [`assess`]; see its docs
/// for the precedence rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SourceAssessment {
    /// Lowercased container token from the target's extension
    /// (`"mp4"`, `"mkv"`, …) when the container is known, else `None`.
    pub container: Option<String>,
    /// The compatibility verdict.
    pub compat: CompatStatus,
    /// Why integrated playback is impossible, when
    /// [`CompatStatus::ExternalOnly`] or [`CompatStatus::Unknown`]:
    /// a codec/media reason for probed failures, a container reason
    /// for lexical failures (carrying the container token when known,
    /// `"unknown format"` when not). `None` when integrated playback
    /// is possible or merely unverified.
    pub reason: Option<FallbackReason>,
    /// The lexical [`EmbedPlan`] for the target — the input
    /// [`decide`] has always consumed. Preserved verbatim so feeding
    /// it to `decide` (with the same probe) reproduces the pre-`assess`
    /// decisions exactly; note `decide` renders its own generic
    /// container tokens for `ExternalOnly`/`Unknown` plans, while
    /// [`SourceAssessment::reason`] carries the precise token.
    pub plan: EmbedPlan,
    /// Whether a codec probe backed this assessment.
    pub probed: bool,
}

impl SourceAssessment {
    /// Whether compatibility is *verified* embeddable — a probe was
    /// supplied and passed [`reason_for_browser_decode`]. Unprobed
    /// lexically-embeddable containers are
    /// [`CompatStatus::Unchecked`], never this.
    #[must_use]
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used only by this module's unit tests")
    )]
    pub const fn is_verified_embeddable(&self) -> bool {
        matches!(self.compat, CompatStatus::Embeddable)
    }
}

/// Assess one target's compatibility with the integrated player from
/// its string and an optional codec probe. Pure composition of the
/// existing contracts — [`embed_plan`] for the container class,
/// [`reason_for_browser_decode`] for direct playback,
/// [`reason_for_probe`] (copy-remux eligibility) for remux
/// candidates — with no duplicated tables.
///
/// Semantics by lexical plan:
///
/// * [`EmbedPlan::Direct`] + no probe → [`CompatStatus::Unchecked`]:
///   the container is embeddable but the codecs inside it are
///   unverified (the common remote/served case). This is the honesty
///   fix: such sources were previously indistinguishable from probed
///   local files. Playback routing is unchanged — callers still
///   attempt integrated playback via `decide(.., assessment.plan, ..)`
///   and rely on runtime detection.
/// * [`EmbedPlan::Direct`] + probe → [`CompatStatus::Embeddable`]
///   iff [`reason_for_browser_decode`] passes, else
///   [`CompatStatus::ExternalOnly`] with that codec reason. Audio-only
///   probes mirror `reason_for_browser_decode` (no video to lose).
/// * [`EmbedPlan::RemuxCandidate`] with no probe →
///   [`CompatStatus::Remuxable`] (candidate class only, unverified);
///   with a probe → `Remuxable` iff copy-remux eligible
///   ([`reason_for_probe`] is `None`), else `ExternalOnly` with the
///   remux codec reason — even for browser-decodable codecs such as
///   VP9, whose MKV container still cannot play directly.
/// * [`EmbedPlan::ExternalOnly`] → [`CompatStatus::ExternalOnly`]
///   with a container reason, probe or not.
/// * [`EmbedPlan::Unknown`] → [`CompatStatus::Unknown`] with
///   `container: None` and an `"unknown format"` container reason.
///
/// `container` is the extension token when the container is known
/// (see `stream_format_service::known_container_token`).
///
/// Placement: this module already depends on
/// `stream_format_service::EmbedPlan` and owns the codec-reason
/// helpers and [`FallbackReason`], so composing them here keeps
/// `stream_format_service` purely lexical and avoids a dependency
/// cycle (putting `assess` there would make the lexical module
/// depend on the decision module that depends on it).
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

/// Map an "integrated playback is impossible" reason to the mode's
/// consequence: an offer where allowed, a buttonless failure in
/// integrated-only mode, and straight-external in always-external mode
/// (unreachable from [`decide`], which handles that mode first, but
/// kept total so this helper has no hidden precondition).
fn fallback_or_failed(mode: PlaybackMode, reason: FallbackReason) -> Decision {
    match mode {
        PlaybackMode::IntegratedFallback => Decision::OfferFallback { reason },
        PlaybackMode::IntegratedOnly => Decision::IntegratedFailed { reason },
        PlaybackMode::AlwaysExternal => Decision::ExternalNow,
    }
}

/// Decide the playback path from the mode, plan, optional probe, and
/// optional runtime error. See the module docs for the two-phase remux
/// contract and the [`EmbedPlan::Unknown`] note.
///
/// Decision order:
///
/// 1. [`PlaybackMode::AlwaysExternal`] → [`Decision::ExternalNow`],
///    regardless of everything (a runtime error is irrelevant).
/// 2. A runtime error dominates the plan: aborted / temporary-network
///    / unknown → [`Decision::TemporaryFailure`]; decoder-failure /
///    unsupported-media → [`Decision::OfferFallback`] with
///    [`FallbackReason::UnsupportedMedia`] where the mode allows an
///    offer, else [`Decision::IntegratedFailed`] with the same reason.
/// 3. Pre-flight, by plan: [`EmbedPlan::Direct`] →
///    [`Decision::PlayIntegrated`]; [`EmbedPlan::Unknown`] and
///    [`EmbedPlan::ExternalOnly`] → offer/failed with an
///    [`FallbackReason::UnsupportedContainer`] (the plan carries no
///    container token, so the generic tokens `"unknown format"` /
///    `"this container"` are used — callers that know the extension
///    may substitute their own reason when presenting UI);
///    [`EmbedPlan::RemuxCandidate`] consults the probe per
///    [`reason_for_probe`] (`None` probe → attempt the remux).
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
        // `probe: None` (not probed yet) and an eligible probe both
        // collapse to `None` here -> attempt the remux (two-phase
        // contract, see module docs); only an ineligible probe yields
        // a reason to present.
        EmbedPlan::RemuxCandidate => probe
            .and_then(reason_for_probe)
            .map_or(Decision::RemuxThenIntegrate, |reason| {
                fallback_or_failed(mode, reason)
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CompatStatus, Decision, FallbackReason, MediaErrorKind, PlaybackMode, SourceAssessment,
        assess, classify_webview_error, container_label, decide, reason_for_browser_decode,
        reason_for_probe,
    };
    use crate::vistora::services::remux_service::{CodecProbe, is_copy_remux_eligible};
    use crate::vistora::services::stream_format_service::EmbedPlan;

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
            // Garbage / near-misses: snake forms only.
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
        // Full cycle returns to the start.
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
            // Blank / whitespace tokens degrade gracefully (no "()").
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
        // The exact phrasing from the agreed API example.
        assert_eq!(
            FallbackReason::UnsupportedVideoCodec("hevc".to_string()).to_string(),
            "the video codec (hevc) can't be decoded by the integrated player"
        );
    }

    #[test]
    fn reason_for_probe_table_and_agrees_with_eligibility_on_canonical_probes() {
        let cases: &[(CodecProbe, Option<FallbackReason>)] = &[
            // Eligible.
            (probe(Some("h264"), &[]), None),
            (probe(Some("h264"), &["aac"]), None),
            (probe(Some("h264"), &["mp3"]), None),
            (probe(Some("h264"), &["aac", "mp3"]), None),
            // Bad video takes precedence over bad audio.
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
            // h264 video, bad audio: first offending stream wins.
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
            // No video stream at all -> UnsupportedMedia (with or
            // without audio; blank counts as no video).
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
            // Weird-but-normalizable values: blanks ignored, case and
            // surrounding whitespace normalized for the comparison,
            // trimmed original preserved in the reason payload.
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
        // For canonical (lowercase, trimmed, non-blank) probes,
        // eligible iff reason is None.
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
        // Direct-playable codec sets (wider than copy-remux eligibility).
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
        // Audio-only probes are fine (no video to lose).
        assert_eq!(reason_for_browser_decode(&probe(None, &["aac"])), None);
        // One supported audio stream is enough.
        assert_eq!(
            reason_for_browser_decode(&probe(Some("h264"), &["dts", "aac"])),
            None
        );
        // Unsupported video beats unsupported audio.
        assert_eq!(
            reason_for_browser_decode(&probe(Some("hevc"), &["dts"])),
            Some(FallbackReason::UnsupportedVideoCodec("hevc".to_string()))
        );
        assert_eq!(
            reason_for_browser_decode(&probe(Some("prores"), &["aac"])),
            Some(FallbackReason::UnsupportedVideoCodec("prores".to_string()))
        );
        // Every audio stream unsupported -> first offender reported.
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

    #[test]
    fn decide_preflight_direct_and_unknown_and_external_only() {
        let eligible = probe(Some("h264"), &["aac"]);
        // Direct plays integrated in both integrated modes, probe
        // irrelevant.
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
        // Unknown: offer where allowed, buttonless failure otherwise.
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
        // ExternalOnly: plan carries no token, generic container reason.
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
        // Phase 1: not probed yet -> attempt remux, in both modes.
        for mode in [
            PlaybackMode::IntegratedOnly,
            PlaybackMode::IntegratedFallback,
        ] {
            assert_eq!(
                decide(mode, EmbedPlan::RemuxCandidate, None, None),
                Decision::RemuxThenIntegrate,
                "{mode:?} unprobed remux"
            );
            // Phase 2, eligible -> still remux-then-integrate.
            assert_eq!(
                decide(mode, EmbedPlan::RemuxCandidate, Some(&eligible), None),
                Decision::RemuxThenIntegrate,
                "{mode:?} eligible remux"
            );
        }
        // Phase 2, ineligible video -> offer / failed per mode.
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
        // Phase 2, h264 video but bad audio.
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
        // Phase 2, no video stream at all.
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
            // Temporary classes: never an offer/failure claim.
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
            // Unsupported classes: offer where allowed, failed where not.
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
        // Every combination class yields a decision (no panic), and
        // integrated-only mode never produces an offer, integrated
        // modes never produce ExternalNow without a runtime override.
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
                    // Unprobed variant is total too.
                    let _ = decide(mode, plan, None, error);
                }
            }
        }
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one table covering every plan x probe class; shrink tracked by the size-budget.toml ratchet (scripts/size-budget.py)"
    )]
    fn assess_table() {
        // (target, probe, compat, container, reason, lexical plan)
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
            // Unprobed embeddable containers are Unchecked, never
            // Embeddable — remote and local alike: without a probe the
            // codecs inside the container are unknown.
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
            // Probed direct containers: browser-decodable codecs are
            // verified Embeddable; anything else is ExternalOnly with
            // the precise codec reason.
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
            // Browser sets are wider than copy-remux eligibility.
            (
                "/home/user/film.webm",
                Some(probe(Some("vp9"), &["opus"])),
                Embeddable,
                Some("webm"),
                None,
                EmbedPlan::Direct,
            ),
            // Remux candidates: unprobed is the Remuxable *class*
            // (candidate, not verified eligible); probed eligible is
            // Remuxable; probed ineligible is ExternalOnly with the
            // remux codec reason, even when the codecs would decode
            // if the container were playable (VP9 in MKV).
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
            // Known non-remux containers stay ExternalOnly whether or
            // not a probe happens to be supplied.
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
            // Unknown targets carry no container token.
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
            // Audio mirrors reason_for_browser_decode: audio-only
            // probes have no video to lose.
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
            // Honesty invariant: verified Embeddable requires a probe.
            if candidate.is_none() {
                assert_ne!(
                    assessment.compat,
                    CompatStatus::Embeddable,
                    "unprobed must never verify: {target:?}"
                );
            }
        }
    }

    #[test]
    fn assess_unprobed_direct_is_unchecked_and_decide_still_plays_integrated() {
        // Behavior preservation: the honesty delta is the compat
        // label only. Feeding the lexical plan to decide() exactly as
        // before still attempts integrated playback for unprobed
        // embeddable containers (runtime detection remains the
        // backstop), and probed local verdicts still round-trip to
        // the same decisions the pre-assess call sites produced.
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
}
