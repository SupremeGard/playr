//! Pure chapter navigation and A-B loop marker helpers.

use super::ChapterUi;

/// How far into the current chapter (seconds) Prev still means
/// "restart this chapter" rather than "previous chapter": strictly
/// more than this presumed-intent threshold restarts; at or under it,
/// Prev steps back one chapter.
#[cfg(test)]
pub(crate) const CHAPTER_PREV_RESTART_SECS: f64 = 3.0;

/// Chapter-prev seek target: if more than
/// [`CHAPTER_PREV_RESTART_SECS`] into the current chapter, that
/// chapter's start; otherwise the previous chapter's start (or the
/// current chapter's when it is the first). Before the first
/// chapter, the first chapter's start. `None` when there are no
/// chapters. A non-finite position counts as `0.0`. Pure (chapters
/// are kept sorted by the parser; unsorted input still resolves
/// by scan order — callers pass probed, sorted chapters).
#[must_use]
#[cfg(test)]
pub(crate) fn prev_chapter_target(chapters: &[ChapterUi], position_secs: f64) -> Option<f64> {
    let position = if position_secs.is_finite() {
        position_secs
    } else {
        0.0
    };
    let Some(current) = chapters
        .iter()
        .rposition(|chapter| chapter.start_secs <= position)
    else {
        return chapters.first().map(|chapter| chapter.start_secs);
    };
    if position - chapters[current].start_secs > CHAPTER_PREV_RESTART_SECS || current == 0 {
        return Some(chapters[current].start_secs);
    }
    Some(chapters[current - 1].start_secs)
}

/// Chapter-next seek target: the first chapter starting
/// strictly after `position_secs`; `None` at/after the last chapter
/// (or with no chapters). A non-finite position counts as `0.0`.
/// Pure.
#[must_use]
#[cfg(test)]
pub(crate) fn next_chapter_target(chapters: &[ChapterUi], position_secs: f64) -> Option<f64> {
    let position = if position_secs.is_finite() {
        position_secs
    } else {
        0.0
    };
    chapters
        .iter()
        .find(|chapter| chapter.start_secs > position)
        .map(|chapter| chapter.start_secs)
}

/// Index of the chapter containing `position_secs` (last start at
/// or before it), for list highlighting; `None` before
/// the first chapter or with none. Pure.
#[must_use]
pub(crate) fn current_chapter_index(chapters: &[ChapterUi], position_secs: f64) -> Option<usize> {
    let position = if position_secs.is_finite() {
        position_secs
    } else {
        0.0
    };
    chapters
        .iter()
        .rposition(|chapter| chapter.start_secs <= position)
}

/// A–B loop crossing check: `Some(a)` when playback at
/// `position_secs` has reached/crossed B (the bridge seeks back to
/// A), else `None`. Only a valid range (`a < b`, all finite) loops;
/// seeking backwards past A never loops because `position < a < b`
/// fails the crossing test. This pure fn mirrors the bridge's
/// `timeupdate` check exactly. Pure.
#[must_use]
#[cfg(test)]
pub(crate) fn ab_loop_target(a: Option<f64>, b: Option<f64>, position_secs: f64) -> Option<f64> {
    let (a, b) = (a?, b?);
    if a.is_finite() && b.is_finite() && position_secs.is_finite() && a < b && position_secs >= b {
        Some(a)
    } else {
        None
    }
}

/// New loop markers after setting A (`is_b == false`) or B at
/// `position_secs`. Rules: a non-finite or negative
/// position is rejected unchanged; a finite position clamps to a
/// known (`> 0`) duration but is not clamped by an unknown one;
/// setting B at/before A, or A at/after B, is rejected unchanged
/// (`B <= A` can never form). Re-setting a marker replaces it when
/// the range stays valid. Pure.
#[must_use]
pub(crate) fn ab_marker_after_set(
    a: Option<f64>,
    b: Option<f64>,
    position_secs: f64,
    duration_secs: f64,
    is_b: bool,
) -> (Option<f64>, Option<f64>) {
    if !position_secs.is_finite() || position_secs < 0.0 {
        return (a, b);
    }
    let mut position = position_secs;
    if duration_secs.is_finite() && duration_secs > 0.0 {
        position = position.min(duration_secs);
    }
    if is_b {
        if a.is_some_and(|start| position <= start) {
            return (a, b);
        }
        (a, Some(position))
    } else {
        if b.is_some_and(|end| position >= end) {
            return (a, b);
        }
        (Some(position), b)
    }
}
