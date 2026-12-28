//! Pure clock, seek-target, seek-drag, and volume math and state.

use super::PlayerUiState;

/// Format `secs` as `m:ss`, or `h:mm:ss` at an hour or more.
///
/// Sub-second parts floor, so `9.9` is `0:09`. Negative and non-finite
/// inputs (unknown position/duration) render as `0:00`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "guarded finite and > 0 before floor() as u64, so sign-loss/truncation cannot occur; sub-second parts floor for m:ss display (non-finite/negative render 0:00)"
)]
pub(crate) fn format_clock(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "0:00".to_string();
    }
    let total = secs.floor() as u64;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[must_use]
pub(crate) fn seek_preview_chapter(state: &PlayerUiState, time_secs: f64) -> Option<String> {
    let index = super::current_chapter_index(&state.chapters, time_secs)?;
    let title = state.chapters.get(index)?.title.trim();
    (!title.is_empty()).then(|| title.to_string())
}

#[must_use]
pub(crate) fn preview_caption(time_secs: f64, chapter: Option<&str>) -> String {
    let mut label = format_clock(time_secs);
    if let Some(title) = chapter.map(str::trim).filter(|title| !title.is_empty()) {
        label.push_str(" · ");
        label.push_str(title);
    }
    label
}

pub(crate) fn seek_preview_text(
    state: &PlayerUiState,
    time_secs: f64,
    include_chapter: bool,
) -> String {
    let chapter = include_chapter
        .then(|| seek_preview_chapter(state, time_secs))
        .flatten();
    preview_caption(time_secs, chapter.as_deref())
}

/// Whether a finite, positive duration is known. Chunked progressive
/// streams report `Infinity` sent as `0`, so unknown duration must
/// never render as a misleading `0:00` total or enable seeking.
pub(crate) fn duration_known(duration_secs: f64) -> bool {
    duration_secs.is_finite() && duration_secs > 0.0
}

/// Whether seek controls (full-player bar, mini bar, seek-step buttons)
/// are live: the format must be embeddable and the duration known
/// and positive. Shared by the full player and the mini strip
/// so both enable/disable identically.
pub(crate) fn seek_controls_enabled(state: &PlayerUiState) -> bool {
    state.can_embed && duration_known(state.duration_secs)
}

/// Fraction of the track at window x `position_x`, given the track's
/// `origin_x` and `width` (all in pixels). `None` when `width` is
/// non-positive or any input is non-finite; clicks outside the track
/// clamp to `0.0` / `1.0`.
pub(crate) fn seek_fraction(position_x: f32, origin_x: f32, width: f32) -> Option<f32> {
    if !position_x.is_finite() || !origin_x.is_finite() || !width.is_finite() || width <= 0.0 {
        return None;
    }
    Some(((position_x - origin_x) / width).clamp(0.0, 1.0))
}

/// Absolute seek target (seconds) at `frac` of a `duration_secs` media.
/// `None` when the duration is non-finite/non-positive or `frac` is
/// non-finite; the result clamps to `[0.0, duration_secs]`.
pub(super) fn seek_target_for_fraction(frac: f32, duration_secs: f64) -> Option<f64> {
    if !frac.is_finite() || !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    Some((f64::from(frac) * duration_secs).clamp(0.0, duration_secs))
}

/// One in-flight seek-bar drag: the fraction sought on press and, once
/// the pointer moves, the fraction currently being previewed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeekDragState {
    /// Fraction (clamped to `0.0..=1.0`) already sought on mouse-down.
    pub down_fraction: f32,
    /// Fraction being previewed, or `None` until the first move.
    pub preview_fraction: Option<f32>,
}

/// Pointer events fed to [`reduce_seek_drag`]. Fractions are `None` when
/// the track geometry was unavailable (e.g. bounds not yet painted);
/// the caller sends `Move` only while the left button is held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SeekDragEvent {
    /// Left press on the track (seek immediately, then preview moves).
    Down(Option<f32>),
    /// Left-button move over the track (preview only, never seeks).
    Move(Option<f32>),
    /// Left release; `Some` is the fraction under the pointer at release.
    Up(Option<f32>),
    /// Pointer left the hit area or was released outside it: revert the
    /// preview to the current position and commit nothing.
    Cancel,
}

/// What a [`SeekDragEvent`] should do next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SeekDragOutcome {
    /// Nothing: no command, no visible change.
    None,
    /// Issue one `SeekTo` at these seconds (press, or release-commit).
    Seek(f64),
    /// Show this preview position; issue no seek.
    Preview(f64),
}

/// Clamp `frac` to the track; non-finite input has no usable fraction.
const fn clamped_fraction(frac: f32) -> Option<f32> {
    if frac.is_finite() {
        Some(frac.clamp(0.0, 1.0))
    } else {
        None
    }
}

/// Advance the seek-bar drag state machine by one pointer event.
///
/// - `Down` seeks immediately (today's click-to-seek) and starts a drag.
/// - `Move` only updates the preview; it never seeks.
/// - `Up` commits exactly one seek at the final fraction (the release
///   fraction, else the last preview), unless that fraction is the one
///   already sought on `Down` — a plain click therefore seeks once in
///   total, and dragging back to the press point does not re-seek.
/// - `Cancel` (leave/release-outside) drops the preview and never seeks.
///
/// Unusable fractions/durations are no-ops that leave any active drag
/// untouched (except `Up`/`Cancel`, which always end it).
pub(crate) fn reduce_seek_drag(
    active: &mut Option<SeekDragState>,
    event: SeekDragEvent,
    duration_secs: f64,
) -> SeekDragOutcome {
    match event {
        SeekDragEvent::Down(frac) => {
            let Some(frac) = frac.and_then(clamped_fraction) else {
                return SeekDragOutcome::None;
            };
            let Some(target) = seek_target_for_fraction(frac, duration_secs) else {
                return SeekDragOutcome::None;
            };
            *active = Some(SeekDragState {
                down_fraction: frac,
                preview_fraction: None,
            });
            SeekDragOutcome::Seek(target)
        }
        SeekDragEvent::Move(frac) => {
            let Some(drag) = active.as_mut() else {
                return SeekDragOutcome::None;
            };
            let Some(frac) = frac.and_then(clamped_fraction) else {
                return SeekDragOutcome::None;
            };
            drag.preview_fraction = Some(frac);
            seek_target_for_fraction(frac, duration_secs)
                .map_or(SeekDragOutcome::None, SeekDragOutcome::Preview)
        }
        SeekDragEvent::Up(frac) => {
            let Some(drag) = active.take() else {
                return SeekDragOutcome::None;
            };
            let final_fraction = frac
                .and_then(clamped_fraction)
                .or(drag.preview_fraction)
                .unwrap_or(drag.down_fraction);
            #[expect(
                clippy::float_cmp,
                reason = "exact equality is the point: final_fraction and drag.down_fraction come from the same pixel arithmetic, so an unchanged pointer yields a bit-identical fraction and only a real move re-seeks"
            )]
            if final_fraction == drag.down_fraction {
                return SeekDragOutcome::None;
            }
            seek_target_for_fraction(final_fraction, duration_secs)
                .map_or(SeekDragOutcome::None, SeekDragOutcome::Seek)
        }
        SeekDragEvent::Cancel => {
            *active = None;
            SeekDragOutcome::None
        }
    }
}

/// Fill fraction to render: the drag preview while scrubbing, else the
/// elapsed fraction (the pre-drag behavior). Unknown/invalid duration
/// renders an empty track, preview or not.
#[expect(
    clippy::cast_possible_truncation,
    reason = "elapsed fraction for a relative-width fill; precision is irrelevant"
)]
pub(crate) fn display_fraction(state: &PlayerUiState, drag: Option<SeekDragState>) -> f32 {
    if !state.duration_secs.is_finite() || state.duration_secs <= 0.0 {
        return 0.0;
    }
    if let Some(frac) = drag
        .and_then(|d| d.preview_fraction)
        .and_then(clamped_fraction)
    {
        return frac;
    }
    let position = if state.position_secs.is_finite() {
        state.position_secs
    } else {
        0.0
    };
    (position / state.duration_secs).clamp(0.0, 1.0) as f32
}

/// Position (seconds) for the time label: the drag preview while
/// scrubbing, else the playback position.
pub(crate) fn display_position_secs(state: &PlayerUiState, drag: Option<SeekDragState>) -> f64 {
    drag.and_then(|d| d.preview_fraction)
        .and_then(|frac| seek_target_for_fraction(frac, state.duration_secs))
        .unwrap_or(state.position_secs)
}

/// Volume after a ±step (↑/↓ keys and the −/+ buttons'
/// arithmetic): the current volume is clamped first, a non-finite
/// delta counts as no step, and the result clamps to `0.0..=1.0`.
/// Pure.
#[must_use]
pub(crate) fn volume_after_step(current: f32, delta: f32) -> f32 {
    let step = if delta.is_finite() { delta } else { 0.0 };
    clamp_volume(clamp_volume(current) + step)
}

/// Fraction for digit keys `1`-`9`: digit 1 → 10% …
/// digit 9 → 90%. `0` and `10+` are not seeks. Pure.
#[must_use]
pub(crate) const fn digit_seek_fraction(digit: u32) -> Option<f32> {
    match digit {
        1 => Some(0.1),
        2 => Some(0.2),
        3 => Some(0.3),
        4 => Some(0.4),
        5 => Some(0.5),
        6 => Some(0.6),
        7 => Some(0.7),
        8 => Some(0.8),
        9 => Some(0.9),
        _ => None,
    }
}

/// Absolute seek target for a digit key: that fraction
/// of a known duration, clamped to the media. `None` when the digit
/// is not `1`-`9` or the duration is non-finite/non-positive. Pure.
#[must_use]
pub(crate) fn percent_seek_target(digit: u32, duration_secs: f64) -> Option<f64> {
    let fraction = f64::from(super::digit_seek_fraction(digit)?);
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    Some((fraction * duration_secs).clamp(0.0, duration_secs))
}

/// Volume clamped to `0.0..=1.0`; non-finite input is silence.
pub(crate) const fn clamp_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    }
}
