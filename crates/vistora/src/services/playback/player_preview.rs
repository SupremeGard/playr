use std::path::Path;
use std::time::{Duration, Instant};

use super::stream_format_service::local_path_from_file_url;

pub(crate) const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(120);

pub(crate) fn validate_local_preview_source(source: &str) -> Result<String, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("preview source is empty".to_string());
    }
    if trimmed.chars().any(char::is_control) {
        return Err("preview source contains control characters".to_string());
    }
    if trimmed
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("file://"))
    {
        let Some(path) = local_path_from_file_url(trimmed) else {
            return Err("preview source is not a local file URL".to_string());
        };
        return validate_local_preview_file(&path);
    }
    if has_uri_scheme(trimmed) {
        return Err("preview source is not a local file".to_string());
    }
    validate_local_preview_file(trimmed)
}

fn has_uri_scheme(source: &str) -> bool {
    let Some(colon) = source.find(':') else {
        return false;
    };
    if colon == 0 {
        return false;
    }
    let scheme = &source[..colon];
    let bytes = scheme.as_bytes();
    if bytes
        .first()
        .is_none_or(|first| !first.is_ascii_alphabetic())
    {
        return false;
    }
    if scheme.len() == 1 {
        // A single letter before ':' is a Windows drive prefix, not a URI.
        return false;
    }
    bytes
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
}

fn validate_local_preview_file(path: &str) -> Result<String, String> {
    let path_ref = Path::new(path);
    let metadata = std::fs::metadata(path_ref).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            "preview source was not found".to_string()
        } else {
            format!("preview source cannot be read: {error}")
        }
    })?;
    if !metadata.is_file() {
        return Err("preview source is not a regular file".to_string());
    }
    std::fs::File::open(path_ref)
        .map_err(|error| format!("preview source cannot be read: {error}"))?;
    Ok(path.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewEligibility {
    Frame,
    TextOnly,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewHoverTarget {
    pub(crate) fraction: f32,
    pub(crate) time_secs: f64,
    pub(crate) chapter: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewRequest {
    pub(crate) generation: u64,
    pub(crate) time_secs: f64,
    pub(crate) chapter: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreviewFrame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels_bgra: Vec<u8>,
}

#[cfg(any(test, feature = "native-player"))]
impl PreviewFrame {
    pub(crate) fn pixel_len(width: u32, height: u32) -> Option<usize> {
        usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)
    }

    pub(crate) fn is_valid(&self) -> bool {
        Self::pixel_len(self.width, self.height)
            .is_some_and(|expected| expected == self.pixels_bgra.len())
    }
}

#[cfg(any(test, feature = "native-player"))]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DecodedPreview {
    pub(crate) generation: u64,
    pub(crate) time_secs: f64,
    pub(crate) frame: PreviewFrame,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewResult {
    pub(crate) generation: u64,
    pub(crate) time_secs: f64,
    pub(crate) chapter: Option<String>,
    pub(crate) frame: PreviewFrame,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PreviewStatus {
    #[default]
    Idle,
    Pending,
    Requested,
    #[cfg(any(test, feature = "native-player"))]
    Ready,
    Failed,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PreviewDebounce {
    pub(crate) generation: u64,
    pub(crate) delay: Duration,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PreviewTransition {
    pub(crate) changed: bool,
    pub(crate) cancel_debounce: bool,
    pub(crate) dispose_worker: bool,
    pub(crate) schedule_debounce: Option<PreviewDebounce>,
    pub(crate) dispatch: Option<PreviewRequest>,
}

#[cfg(any(test, feature = "native-player"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewDecodeOutcome {
    Accepted,
    Dropped,
}

#[derive(Clone, Debug, PartialEq)]
struct PreviewHover {
    target: PreviewHoverTarget,
    eligibility: PreviewEligibility,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct TimelinePreviewState {
    generation: u64,
    hover: Option<PreviewHover>,
    status: PreviewStatus,
    deadline: Option<Instant>,
    in_flight: Option<PreviewRequest>,
    #[cfg(test)]
    last_request: Option<PreviewRequest>,
    card: Option<PreviewResult>,
}

impl TimelinePreviewState {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub(crate) const fn status(&self) -> PreviewStatus {
        self.status
    }

    #[cfg(test)]
    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) const fn card(&self) -> Option<&PreviewResult> {
        self.card.as_ref()
    }

    #[cfg(test)]
    pub(crate) const fn last_request(&self) -> Option<&PreviewRequest> {
        self.last_request.as_ref()
    }

    pub(crate) fn hover(
        &mut self,
        target: PreviewHoverTarget,
        eligibility: PreviewEligibility,
        now: Instant,
    ) -> PreviewTransition {
        if !target.fraction.is_finite() || !target.time_secs.is_finite() || target.time_secs < 0.0 {
            return self.cancel();
        }
        let target = PreviewHoverTarget {
            fraction: target.fraction.clamp(0.0, 1.0),
            time_secs: target.time_secs,
            chapter: target
                .chapter
                .map(|chapter| chapter.trim().to_string())
                .filter(|chapter| !chapter.is_empty()),
        };
        if let Some(current) = &self.hover
            && current.eligibility == eligibility
            && current.target == target
        {
            return PreviewTransition::default();
        }
        self.generation = next_generation(self.generation);
        self.card = None;
        self.in_flight = None;
        self.deadline = None;
        self.hover = Some(PreviewHover {
            target,
            eligibility,
        });
        match eligibility {
            PreviewEligibility::Frame => {
                self.status = PreviewStatus::Pending;
                self.deadline = Some(now + PREVIEW_DEBOUNCE);
                PreviewTransition {
                    changed: true,
                    cancel_debounce: true,
                    dispose_worker: false,
                    schedule_debounce: Some(PreviewDebounce {
                        generation: self.generation,
                        delay: PREVIEW_DEBOUNCE,
                    }),
                    dispatch: None,
                }
            }
            PreviewEligibility::TextOnly => {
                self.status = PreviewStatus::Unavailable;
                PreviewTransition {
                    changed: true,
                    cancel_debounce: true,
                    dispose_worker: true,
                    schedule_debounce: None,
                    dispatch: None,
                }
            }
        }
    }

    pub(crate) fn debounce_elapsed(&mut self, generation: u64, now: Instant) -> PreviewTransition {
        let Some(hover) = self.hover.as_ref() else {
            return PreviewTransition::default();
        };
        let Some(deadline) = self.deadline else {
            return PreviewTransition::default();
        };
        if generation != self.generation || self.status != PreviewStatus::Pending || now < deadline
        {
            return PreviewTransition::default();
        }
        let request = PreviewRequest {
            generation,
            time_secs: hover.target.time_secs,
            chapter: hover.target.chapter.clone(),
        };
        self.deadline = None;
        self.status = PreviewStatus::Requested;
        self.in_flight = Some(request.clone());
        #[cfg(test)]
        {
            self.last_request = Some(request.clone());
        }
        PreviewTransition {
            dispatch: Some(request),
            ..PreviewTransition::default()
        }
    }

    #[cfg(any(test, feature = "native-player"))]
    pub(crate) fn accept_decoded(
        &mut self,
        decoded: DecodedPreview,
    ) -> (PreviewDecodeOutcome, PreviewTransition) {
        let matches = decoded.generation == self.generation
            && decoded.time_secs.is_finite()
            && self.status == PreviewStatus::Requested
            && self
                .in_flight
                .as_ref()
                .is_some_and(|request| request.generation == decoded.generation)
            && self.hover.is_some()
            && decoded.frame.is_valid();
        if !matches {
            return (PreviewDecodeOutcome::Dropped, PreviewTransition::default());
        }
        let request = self
            .in_flight
            .take()
            .expect("in-flight request checked before accepting preview");
        self.card = Some(PreviewResult {
            generation: request.generation,
            time_secs: request.time_secs,
            chapter: request.chapter,
            frame: decoded.frame,
        });
        self.status = PreviewStatus::Ready;
        (
            PreviewDecodeOutcome::Accepted,
            PreviewTransition {
                changed: true,
                ..PreviewTransition::default()
            },
        )
    }

    pub(crate) fn record_failure(&mut self, generation: u64) -> PreviewTransition {
        if generation != self.generation {
            return PreviewTransition::default();
        }
        let requested = self.status == PreviewStatus::Requested;
        #[cfg(any(test, feature = "native-player"))]
        let ready = self.status == PreviewStatus::Ready
            && self
                .card
                .as_ref()
                .is_some_and(|card| card.generation == generation);
        #[cfg(not(any(test, feature = "native-player")))]
        let ready = false;
        if !requested && !ready {
            return PreviewTransition::default();
        }
        if ready {
            self.card = None;
        }
        self.in_flight = None;
        self.deadline = None;
        self.status = PreviewStatus::Failed;
        PreviewTransition::default()
    }

    /// Fail the current hover when its decoder worker exits unexpectedly.
    #[cfg(any(test, feature = "native-player"))]
    pub(crate) fn worker_failed(&mut self) -> PreviewTransition {
        if self.hover.is_none()
            || !matches!(
                self.status,
                PreviewStatus::Pending | PreviewStatus::Requested
            )
        {
            return PreviewTransition::default();
        }
        self.in_flight = None;
        self.deadline = None;
        self.status = PreviewStatus::Failed;
        PreviewTransition {
            cancel_debounce: true,
            ..PreviewTransition::default()
        }
    }

    pub(crate) fn cancel(&mut self) -> PreviewTransition {
        let active = self.hover.is_some()
            || self.card.is_some()
            || self.in_flight.is_some()
            || self.status != PreviewStatus::Idle;
        self.generation = next_generation(self.generation);
        self.hover = None;
        self.card = None;
        self.in_flight = None;
        self.deadline = None;
        self.status = PreviewStatus::Idle;
        PreviewTransition {
            changed: active,
            cancel_debounce: true,
            dispose_worker: true,
            schedule_debounce: None,
            dispatch: None,
        }
    }
}

const fn next_generation(current: u64) -> u64 {
    let next = current.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(fraction: f32, time_secs: f64, chapter: Option<&str>) -> PreviewHoverTarget {
        PreviewHoverTarget {
            fraction,
            time_secs,
            chapter: chapter.map(str::to_string),
        }
    }

    fn frame(width: u32, height: u32, fill: u8) -> PreviewFrame {
        let len = PreviewFrame::pixel_len(width, height).expect("test frame length");
        PreviewFrame {
            width,
            height,
            pixels_bgra: vec![fill; len],
        }
    }

    #[test]
    fn local_preview_source_accepts_readable_local_files_and_rejects_remotes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let clip = dir.path().join("clip one.mkv");
        std::fs::write(&clip, b"fixture").expect("write clip");
        let clip_text = clip.to_string_lossy().into_owned();
        let clip_url = super::super::stream_format_service::file_url_for_path(&clip_text);

        assert_eq!(
            validate_local_preview_source(&format!("  {clip_text}  ")),
            Ok(clip_text.clone())
        );
        assert_eq!(
            validate_local_preview_source(&clip_url),
            Ok(clip_text.clone())
        );
        assert_eq!(
            validate_local_preview_source("   "),
            Err("preview source is empty".to_string())
        );
        assert_eq!(
            validate_local_preview_source("/tmp/does-not-exist-preview.mkv"),
            Err("preview source was not found".to_string())
        );
        assert_eq!(
            validate_local_preview_source(&dir.path().to_string_lossy()),
            Err("preview source is not a regular file".to_string())
        );
        for remote in [
            "https://example.com/movie.mp4",
            "http://127.0.0.1:4123/stream.mp4",
            "rtsp://example.com/live",
            "magnet:?xt=urn:btih:abc",
            "torrent:abc",
            "file://remote-host/films/clip.mkv",
        ] {
            assert!(
                validate_local_preview_source(remote).is_err(),
                "remote or stream source must be rejected: {remote}"
            );
        }
        assert!(
            validate_local_preview_source("/tmp/bad\u{0000}.mkv")
                .expect_err("control character rejected")
                .contains("control")
        );
        assert!(has_uri_scheme("magnet:?xt=abc"));
        assert!(!has_uri_scheme("C:\\films\\clip.mkv"));
    }

    #[test]
    fn preview_state_debounces_newest_hover_and_drops_stale_results() {
        let start = Instant::now();
        let mut state = TimelinePreviewState::new();
        let first = target(0.25, 150.0, Some("Act Two"));
        let transition = state.hover(first.clone(), PreviewEligibility::Frame, start);
        assert!(transition.changed);
        assert!(transition.cancel_debounce);
        assert_eq!(
            transition.schedule_debounce,
            Some(PreviewDebounce {
                generation: 1,
                delay: PREVIEW_DEBOUNCE,
            })
        );
        assert!(transition.dispatch.is_none());
        assert_eq!(state.generation(), 1);
        assert_eq!(state.status(), PreviewStatus::Pending);
        assert!(state.card().is_none());

        assert_eq!(
            state.hover(
                first,
                PreviewEligibility::Frame,
                start + Duration::from_millis(10)
            ),
            PreviewTransition::default(),
            "repeating the same hover target does not reset the debounce"
        );

        let moved_at = start + Duration::from_millis(20);
        let moved = state.hover(
            target(0.75, 450.0, Some("Act Three")),
            PreviewEligibility::Frame,
            moved_at,
        );
        assert_eq!(
            moved.schedule_debounce.map(|debounce| debounce.generation),
            Some(2)
        );
        assert_eq!(state.generation(), 2);
        assert!(
            state
                .debounce_elapsed(1, start + PREVIEW_DEBOUNCE)
                .dispatch
                .is_none(),
            "superseded generation cannot dispatch"
        );
        assert!(
            state
                .debounce_elapsed(2, moved_at + Duration::from_millis(50))
                .dispatch
                .is_none(),
            "debounce waits for its delay"
        );
        let due = state.debounce_elapsed(2, moved_at + PREVIEW_DEBOUNCE);
        let request = due.dispatch.expect("newest debounced request");
        assert_eq!(request.generation, 2);
        assert_eq!(request.time_secs, 450.0);
        assert_eq!(request.chapter.as_deref(), Some("Act Three"));
        assert_eq!(state.status(), PreviewStatus::Requested);
        assert_eq!(state.last_request(), Some(&request));

        let (stale_outcome, stale_transition) = state.accept_decoded(DecodedPreview {
            generation: 1,
            time_secs: 150.0,
            frame: frame(4, 4, 10),
        });
        assert_eq!(stale_outcome, PreviewDecodeOutcome::Dropped);
        assert_eq!(stale_transition, PreviewTransition::default());
        assert!(state.card().is_none());

        let (outcome, accepted) = state.accept_decoded(DecodedPreview {
            generation: 2,
            time_secs: 450.0,
            frame: frame(4, 4, 20),
        });
        assert_eq!(outcome, PreviewDecodeOutcome::Accepted);
        assert!(accepted.changed);
        assert_eq!(state.status(), PreviewStatus::Ready);
        let card = state.card().expect("accepted card");
        assert_eq!(card.generation, 2);
        assert_eq!(card.time_secs, 450.0);
        assert_eq!(card.chapter.as_deref(), Some("Act Three"));
        assert_eq!(card.frame, frame(4, 4, 20));

        let refreshed = state.hover(
            target(0.5, 300.0, None),
            PreviewEligibility::Frame,
            moved_at + PREVIEW_DEBOUNCE,
        );
        assert!(refreshed.changed);
        assert_eq!(state.generation(), 3);
        assert!(
            state.card().is_none(),
            "a new hover time invalidates the old frame while pending"
        );
    }

    #[test]
    fn preview_state_rejects_invalid_frames_and_stale_failures() {
        let start = Instant::now();
        let mut state = TimelinePreviewState::new();
        state.hover(target(0.5, 60.0, None), PreviewEligibility::Frame, start);
        state.debounce_elapsed(1, start + PREVIEW_DEBOUNCE);

        let mut invalid = frame(2, 2, 1);
        invalid.pixels_bgra.pop();
        let (outcome, transition) = state.accept_decoded(DecodedPreview {
            generation: 1,
            time_secs: 60.0,
            frame: invalid,
        });
        assert_eq!(outcome, PreviewDecodeOutcome::Dropped);
        assert!(!transition.changed);
        assert_eq!(state.status(), PreviewStatus::Requested);

        let stale_failure = state.record_failure(99);
        assert_eq!(stale_failure, PreviewTransition::default());
        assert_eq!(state.status(), PreviewStatus::Requested);
        state.record_failure(1);
        assert_eq!(state.status(), PreviewStatus::Failed);
        let (after_failure, _) = state.accept_decoded(DecodedPreview {
            generation: 1,
            time_secs: 60.0,
            frame: frame(2, 2, 1),
        });
        assert_eq!(after_failure, PreviewDecodeOutcome::Dropped);
    }

    #[test]
    fn preview_state_text_only_fallback_and_cancel_release_the_worker() {
        let start = Instant::now();
        let mut state = TimelinePreviewState::new();
        let fallback = state.hover(
            target(0.4, 100.0, Some("Opening")),
            PreviewEligibility::TextOnly,
            start,
        );
        assert!(fallback.changed);
        assert!(fallback.cancel_debounce);
        assert!(fallback.dispose_worker);
        assert!(fallback.schedule_debounce.is_none());
        assert_eq!(state.status(), PreviewStatus::Unavailable);
        assert!(
            state
                .debounce_elapsed(state.generation(), start + PREVIEW_DEBOUNCE)
                .dispatch
                .is_none()
        );

        let cancel = state.cancel();
        assert!(cancel.cancel_debounce);
        assert!(cancel.dispose_worker);
        assert!(cancel.changed);
        assert_eq!(state.status(), PreviewStatus::Idle);
        let second_cancel = state.cancel();
        assert!(!second_cancel.changed);
        assert!(
            second_cancel.dispose_worker,
            "cancelling an idle preview still disposes any worker"
        );

        state.hover(target(0.2, 30.0, None), PreviewEligibility::Frame, start);
        state.debounce_elapsed(state.generation(), start + PREVIEW_DEBOUNCE);
        let generation = state.generation();
        state.cancel();
        let (late, _) = state.accept_decoded(DecodedPreview {
            generation,
            time_secs: 30.0,
            frame: frame(2, 2, 3),
        });
        assert_eq!(late, PreviewDecodeOutcome::Dropped);
    }

    #[test]
    fn preview_state_clears_ready_card_when_conversion_or_worker_fails() {
        let start = Instant::now();
        let mut state = TimelinePreviewState::new();
        state.hover(target(0.5, 60.0, None), PreviewEligibility::Frame, start);
        state.debounce_elapsed(1, start + PREVIEW_DEBOUNCE);
        let (accepted, _) = state.accept_decoded(DecodedPreview {
            generation: 1,
            time_secs: 60.0,
            frame: frame(2, 2, 9),
        });
        assert_eq!(accepted, PreviewDecodeOutcome::Accepted);
        assert_eq!(state.status(), PreviewStatus::Ready);
        state.record_failure(1);
        assert_eq!(state.status(), PreviewStatus::Failed);
        assert!(
            state.card().is_none(),
            "a failed image conversion clears the stale ready card"
        );
        assert_eq!(
            state.record_failure(1),
            PreviewTransition::default(),
            "repeated failure does not change state again"
        );

        let mut pending = TimelinePreviewState::new();
        let hovered = pending.hover(target(0.4, 40.0, None), PreviewEligibility::Frame, start);
        assert!(hovered.schedule_debounce.is_some());
        let failed = pending.worker_failed();
        assert!(
            failed.cancel_debounce,
            "engine failure cancels the debounce"
        );
        assert_eq!(pending.status(), PreviewStatus::Failed);
        assert!(
            pending
                .debounce_elapsed(pending.generation(), start + PREVIEW_DEBOUNCE)
                .dispatch
                .is_none(),
            "a failed worker does not dispatch a pending debounce"
        );
    }
}
