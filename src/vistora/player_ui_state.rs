//! Pure player UI state and transport helpers (issue #99).
//!
//! Extracted from `pages::player`: this module owns [`PlayerUiState`],
//! [`PlayerCommand`], and the window-free seek/loop/volume/speed/audio
//! math the page renders from, so the state can be unit-tested without
//! a GPUI window. No GPUI import lives here; GPUI interaction
//! (the seek-drag gesture capture, control rendering) stays in
//! `pages::player`, which forwards drags as [`PlayerCommand::SeekDrag`]
//! against the shell-owned [`PlayerUiState::seek_drag`] slot (#87).

/// Transport command emitted by the player controls (shell executes it).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PlayerCommand {
    /// Play when paused, pause when playing.
    TogglePlay,
    /// Seek to this absolute position, in seconds.
    SeekTo(f64),
    /// Seek-bar drag gesture (#87): shell reduces against
    /// `PlayerUiState::seek_drag` at current duration; `Seek` outcome
    /// seeks, `Preview`/`None` only repaint.
    SeekDrag(SeekDragEvent),
    /// Set volume, normalized to `0.0..=1.0`.
    SetVolume(f32),
    /// Mute or unmute.
    ToggleMute,
    /// Toggle fullscreen for the video area.
    Fullscreen,
    /// Leave the player and return to the previous page.
    Back,
    /// Escape key semantics: exit fullscreen if fullscreen, otherwise
    /// no-op; NEVER leaves the player — that is Back (button).
    Escape,
    /// Open the current media in the external player.
    OpenExternal,
    /// Retry loading/playing after a temporary failure (the error
    /// panel shown while `error_note` is set).
    Retry,
    /// Show or hide the embedded subtitle track.
    ToggleSubtitles,
    /// Shift subtitle cues by this delta in seconds (the shell
    /// clamps/snaps to ±10s in 0.5s steps).
    AdjustSubtitleOffset(f64),
    /// Cycle the subtitle text size (100% → 125% → 150%).
    CycleSubtitleSize,
    /// Cycle playback speed (1.0 → 1.25 → 1.5 → 2.0 → 0.5 → 1.0).
    CycleSpeed,
    /// Cycle to the next audio track (only when more than one exists).
    CycleAudioTrack,
    /// Play the verified next episode (only for episode items with a
    /// verified next in the loaded/resolved list).
    NextEpisode,
    /// Play the verified previous episode (same verified-list rule).
    PrevEpisode,
    /// Expand the mini-player back to the full Player page (issue
    /// #34). The shell only changes the page — the same WebView
    /// session keeps playing at the same position, no reload.
    Expand,
    /// Cancel the pending Up-Next countdown (issue #67): stay on the
    /// completed episode; the verified next episode is not played.
    CancelUpNext,
    /// Play the pending Up-Next episode now (issue #67), skipping the
    /// rest of the countdown. Only valid while a countdown is armed
    /// for the current session generation.
    PlayUpNextNow,
    /// Toggle the chapter list row (issue #67): only meaningful
    /// when the shell probed chapters for this play (local/remuxed
    /// files); with no chapters the shell ignores it and no chapter
    /// UI is ever shown.
    ToggleChapterList,
    /// Set loop point A at the current position (issue #67).
    /// Rejected (state unchanged) when it would not stay strictly
    /// before an existing B.
    SetLoopA,
    /// Set loop point B at the current position (issue #67).
    /// Rejected when it would not stay strictly after an existing A.
    SetLoopB,
    /// Clear both A–B loop points (issue #67).
    ClearLoop,
    /// Close the mini-player (issue #34): stop playback and end the
    /// session (history recorded by the shell's `close_player`
    /// rules) while *staying on the current page*. Unlike [`Self::Back`]
    /// this never navigates — the #38 return-page logic applies only
    /// to the full player's Back/OpenExternal.
    Close,
}

/// Up-Next countdown card content (issue #67): the verified next
/// episode the shell armed, with whole seconds left on the countdown.
/// Rendered as a layout row (never over the native video surface);
/// `None` in [`PlayerUiState`] means no card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UpNextCard {
    /// Clean series title of the next episode.
    pub title: String,
    /// `SxxExx` label of the next episode, when known.
    pub episode_label: Option<String>,
    /// Whole seconds remaining (ceiling), updated by the shell poll.
    pub remaining_secs: u32,
}

/// Up-Next card headline: `Up next: Dark · S01E03 — 10s` (episode
/// segment omitted when the label is unknown). Pure.
#[must_use]
pub(crate) fn up_next_label(card: &UpNextCard) -> String {
    card.episode_label
        .as_deref()
        .filter(|label| !label.trim().is_empty())
        .map_or_else(
            || format!("Up next: {} — {}s", card.title, card.remaining_secs),
            |label| {
                format!(
                    "Up next: {} · {} — {}s",
                    card.title, label, card.remaining_secs
                )
            },
        )
}

/// One probed chapter for display (issue #67): start time and title
/// as reported by `ffprobe` for local/remuxed files. Empty in
/// [`PlayerUiState`] means no chapter UI at all (remote/served
/// streams, chapter-less files, failed probes) — never faked.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ChapterUi {
    /// Chapter start time in seconds.
    pub start_secs: f64,
    /// Chapter title (`Chapter N` fallback applied by the parser).
    pub title: String,
}

/// Render state for the embedded player.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent transport/UI flags (can_embed/external_allowed, playing, muted, buffering, subtitle available+enabled, has_next/prev_episode, show_chapters), not a state machine"
)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlayerUiState {
    /// Title shown in the control bar.
    pub title: String,
    /// Whether the format can play in the embedded surface at all.
    pub can_embed: bool,
    /// Why embedding is unavailable (shown when `can_embed` is false).
    pub embed_note: Option<String>,
    /// Human-readable reason the integrated player gave up on this
    /// media (shown with the fallback/external-player offer when
    /// `can_embed` is false); `None` while embedding is viable.
    pub fallback_reason: Option<String>,
    /// Temporary loading failure text, shown with a Retry button
    /// while `can_embed` is still true. Distinct from `embed_note`:
    /// a temporary failure does not claim the media is unsupported.
    pub error_note: Option<String>,
    /// Whether "Open in external player" may be shown at all:
    /// false in Integrated-player-only mode (no VLC offer anywhere),
    /// true otherwise. The failure-offer panel additionally requires
    /// `fallback_reason.is_some()`.
    pub external_allowed: bool,
    /// Transport-chrome show/hide progress: `1.0` fully shown,
    /// `0.0` fully hidden, animated in between. The shell drops it
    /// after a few idle seconds during fullscreen playback so the
    /// video fills the window; always `1.0` outside fullscreen.
    pub chrome_progress: f32,
    /// Whether playback is currently running (Play/Pause icon state).
    pub playing: bool,
    /// Playback position in seconds.
    pub position_secs: f64,
    /// Total duration in seconds (`0.0` while unknown).
    pub duration_secs: f64,
    /// Volume in `0.0..=1.0`.
    pub volume: f32,
    /// Whether output is muted (independent of `volume`).
    pub muted: bool,
    /// Whether the surface is buffering (centered spinner).
    pub buffering: bool,
    /// Whether this play carries a subtitle track (controls show
    /// only then).
    pub subtitle_available: bool,
    /// Whether subtitles are currently shown.
    pub subtitles_enabled: bool,
    /// Current subtitle cue offset in seconds (`±10`, 0.5 steps).
    pub subtitle_offset_secs: f64,
    /// Current subtitle size percent (100/125/150 cycle).
    pub subtitle_size_percent: u32,
    /// Non-fatal subtitle load/conversion failure note, shown in the
    /// control bar while playback continues without subtitles.
    pub subtitle_note: Option<String>,
    /// Playback speed (issue #36), seeded by the shell from settings at
    /// session start and reconciled from the page's reported rate.
    pub speed: f32,
    /// Audio-track count from the bridge (`-1` unknown/unsupported:
    /// WebKitGTK may not expose `audioTracks`); the Audio button shows
    /// only when `> 1`.
    pub audio_track_count: i32,
    /// Active (enabled) audio-track index, when the bridge reports one.
    pub audio_active: Option<usize>,
    /// Whether a verified next episode exists (set by the shell at
    /// session start from the verified episode list; `false` while
    /// unknown, so Next is hidden rather than guessed).
    pub has_next_episode: bool,
    /// Whether a verified previous episode exists (same rule as next).
    pub has_prev_episode: bool,
    /// Pending Up-Next countdown card (issue #67), `None` when no
    /// verified next episode is counting down. Player-page only:
    /// autoplay already required the Player page, so mini-player
    /// completion never arms a card (documented limitation).
    pub up_next: Option<UpNextCard>,
    /// Probed chapters for this play (issue #67), sorted by start;
    /// empty unless `ffprobe` reported chapters for a local (or
    /// locally remuxed) file. Drives seek-bar ticks, the chapter
    /// prev/next buttons, and the chapter list.
    pub chapters: Vec<ChapterUi>,
    /// Whether the chapter list row is shown (issue #67).
    /// Session-only view state, reset with every new session.
    pub show_chapters: bool,
    /// A–B loop start in seconds (issue #67), `None` when unset.
    /// Pure player-side state: the bridge repeats `loop_a..loop_b`
    /// on `timeupdate`; markers never persist across sessions.
    pub loop_a: Option<f64>,
    /// A–B loop end in seconds (issue #67), `None` when unset.
    /// A valid loop always has `loop_a < loop_b` (see
    /// [`ab_marker_after_set`]).
    pub loop_b: Option<f64>,
    /// In-flight seek-bar drag (#87): `Some` between press and
    /// release/cancel; shell-owned single slot, page forwards pointer
    /// events as [`PlayerCommand::SeekDrag`].
    pub seek_drag: Option<SeekDragState>,
}

impl PlayerUiState {
    /// A player for `title`, embeddable, paused at 0:00, full volume.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            can_embed: true,
            embed_note: None,
            fallback_reason: None,
            error_note: None,
            external_allowed: true,
            chrome_progress: 1.0,
            playing: false,
            position_secs: 0.0,
            duration_secs: 0.0,
            volume: 1.0,
            muted: false,
            buffering: false,
            subtitle_available: false,
            subtitles_enabled: true,
            subtitle_offset_secs: 0.0,
            subtitle_size_percent: 100,
            subtitle_note: None,
            speed: 1.0,
            audio_track_count: -1,
            audio_active: None,
            has_next_episode: false,
            has_prev_episode: false,
            up_next: None,
            chapters: Vec::new(),
            show_chapters: false,
            loop_a: None,
            loop_b: None,
            seek_drag: None,
        }
    }

    /// Latch the unsupported-media failure page: embedding is dead
    /// for this session (#84: moved from the shell; the shell
    /// computes `offer` from `playback_mode`, and the external
    /// offer/reason are present only when it is true).
    pub fn latch_embed_failure(&mut self, offer: bool, note: String, reason: Option<String>) {
        self.can_embed = false;
        self.embed_note = Some(note);
        self.external_allowed = offer;
        self.fallback_reason = if offer { reason } else { None };
        self.error_note = None;
        self.buffering = false;
    }

    /// Toggle play/pause (#84 slice 28): flip `playing`, clear
    /// `buffering`, and return the new playing state.
    pub const fn toggle_play(&mut self) -> bool {
        let to_play = !self.playing;
        self.playing = to_play;
        self.buffering = false;
        to_play
    }

    /// Record a seek to `secs` as the current position (#84 slice 28).
    pub const fn seek_to(&mut self, secs: f64) {
        self.position_secs = secs;
    }

    /// Set the volume and unmute (#84 slice 28).
    pub const fn apply_volume(&mut self, volume: f32) {
        self.volume = volume;
        self.muted = false;
    }

    /// Flip the muted flag (#84 slice 28).
    pub const fn toggle_mute(&mut self) {
        self.muted = !self.muted;
    }

    /// Toggle the chapter list, only when chapters exist (#84 slice 28).
    pub const fn toggle_chapter_list(&mut self) {
        if !self.chapters.is_empty() {
            self.show_chapters = !self.show_chapters;
        }
    }

    /// Set loop marker A (`is_b == false`) or B at the current
    /// position (#84 slice 28), validated by
    /// [`ab_marker_after_set`]; returns the resulting markers.
    pub fn set_loop_marker(&mut self, is_b: bool) -> (Option<f64>, Option<f64>) {
        let (a, b) = ab_marker_after_set(
            self.loop_a,
            self.loop_b,
            self.position_secs,
            self.duration_secs,
            is_b,
        );
        self.loop_a = a;
        self.loop_b = b;
        (a, b)
    }

    /// Clear both A–B loop markers (#84 slice 28).
    pub const fn clear_loop(&mut self) {
        self.loop_a = None;
        self.loop_b = None;
    }

    /// Clear the temporary error note for a retry and show buffering
    /// again (#84 slice 28).
    pub fn clear_error_for_retry(&mut self) {
        self.error_note = None;
        self.buffering = true;
    }
}

/// Subtitle delay step and limit, in seconds (issue #35).
pub(crate) const SUBTITLE_OFFSET_STEP_SECS: f64 = 0.5;
/// Maximum absolute subtitle offset, in seconds.
pub(crate) const SUBTITLE_OFFSET_MAX_SECS: f64 = 10.0;
/// Next subtitle offset after applying `delta` to `current`:
/// snapped to the 0.5s grid and clamped to `±10s`; non-finite
/// inputs count as `0.0`. Pure.
#[must_use]
pub(crate) fn next_subtitle_offset(current: f64, delta: f64) -> f64 {
    let base = if current.is_finite() { current } else { 0.0 };
    let step = if delta.is_finite() { delta } else { 0.0 };
    let snapped = ((base + step) / SUBTITLE_OFFSET_STEP_SECS).round() * SUBTITLE_OFFSET_STEP_SECS;
    snapped.clamp(-SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_MAX_SECS)
}

/// Next subtitle size percent in the 100 → 125 → 150 cycle; unknown
/// current values restart at 100. Pure.
#[must_use]
pub(crate) const fn next_subtitle_size(current: u32) -> u32 {
    match current {
        100 => 125,
        125 => 150,
        _ => 100,
    }
}

/// Human-readable subtitle offset: `0.0s`, `+0.5s`, `-1.0s`.
#[must_use]
#[allow(
    clippy::float_cmp,
    reason = "the snapped offset is exactly 0.0 when no step has accumulated"
)]
pub(crate) fn format_subtitle_offset(secs: f64) -> String {
    let normalized = next_subtitle_offset(secs, 0.0);
    if normalized == 0.0 {
        "0.0s".to_string()
    } else {
        format!("{normalized:+.1}s")
    }
}

/// Playback-speed cycle (issue #36), in button-press order.
pub(crate) const SPEED_CYCLE: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 0.5];

/// Next speed in [`SPEED_CYCLE`] after `current`:
/// 1.0 → 1.25 → 1.5 → 2.0 → 0.5 → 1.0. Unknown/off-cycle or
/// non-finite currents restart at `1.0`. Pure. Matching is exact:
/// every cycle value is exactly representable in binary floating
/// point, and the page only ever reports values the bridge clamped
/// from this cycle or the seeded settings value.
#[must_use]
#[allow(
    clippy::float_cmp,
    reason = "cycle values are exactly representable; equality is the cycle lookup"
)]
pub(crate) fn next_speed(current: f32) -> f32 {
    SPEED_CYCLE
        .iter()
        .position(|speed| *speed == current)
        .map_or(1.0, |index| SPEED_CYCLE[(index + 1) % SPEED_CYCLE.len()])
}

/// Playback speed clamped to the bridge range `0.25..=4.0`;
/// non-finite input is `1.0`. Pure.
#[must_use]
pub(crate) const fn clamp_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(0.25, 4.0)
    } else {
        1.0
    }
}

/// Speed button label: `1x`, `1.25x`, `0.5x` (trailing zeros trimmed;
/// the value is clamped first). Pure.
#[must_use]
pub(crate) fn format_speed_label(speed: f32) -> String {
    let clamped = clamp_speed(speed);
    let text = format!("{clamped:.2}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    format!("{trimmed}x")
}

/// Next audio-track index to select when cycling `count` tracks from
/// `active`: `(active + 1) % count`, with a missing/out-of-range
/// active restarting at `0`. `None` when there is nothing to cycle
/// (`count <= 1`, including `-1` unknown). Pure.
#[must_use]
pub(crate) fn next_audio_track(count: i32, active: Option<usize>) -> Option<usize> {
    let count = usize::try_from(count).ok().filter(|count| *count > 1)?;
    Some(match active {
        Some(index) if index < count => (index + 1) % count,
        _ => 0,
    })
}

/// Audio button label (`Audio 1/2`, 1-based active index), or `None`
/// when the button must hide: fewer than two tracks or unknown count
/// (`-1`). An unreported active index renders as `?` rather than
/// guessing. Pure.
#[must_use]
pub(crate) fn format_audio_track_label(count: i32, active: Option<usize>) -> Option<String> {
    let count = usize::try_from(count).ok().filter(|count| *count > 1)?;
    let current = active
        .filter(|index| *index < count)
        .map_or_else(|| "?".to_string(), |index| (index + 1).to_string());
    Some(format!("Audio {current}/{count}"))
}

impl Default for PlayerUiState {
    /// Untitled player; see [`PlayerUiState::new`] for the defaults.
    fn default() -> Self {
        Self::new(String::new())
    }
}

/// Format `secs` as `m:ss`, or `h:mm:ss` at an hour or more.
///
/// Sub-second parts floor, so `9.9` is `0:09`. Negative and non-finite
/// inputs (unknown position/duration) render as `0:00`.
#[allow(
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

/// Whether seek controls (full-player bar, mini bar, ±10s buttons)
/// are live: the format must be embeddable and the duration known
/// and positive. Shared by the full player and the mini strip
/// (issue #67) so both enable/disable identically.
pub(crate) fn seek_controls_enabled(state: &PlayerUiState) -> bool {
    state.can_embed && state.duration_secs.is_finite() && state.duration_secs > 0.0
}

/// How far into the current chapter (seconds) Prev still means
/// "restart this chapter" rather than "previous chapter" (issue
/// #67): strictly more than this presumed-intent threshold
/// restarts; at or under it, Prev steps back one chapter.
pub(crate) const CHAPTER_PREV_RESTART_SECS: f64 = 3.0;

/// Chapter-prev seek target (issue #67): if more than
/// [`CHAPTER_PREV_RESTART_SECS`] into the current chapter, that
/// chapter's start; otherwise the previous chapter's start (or the
/// current chapter's when it is the first). Before the first
/// chapter, the first chapter's start. `None` when there are no
/// chapters. A non-finite position counts as `0.0`. Pure (chapters
/// are kept sorted by the parser; unsorted input still resolves
/// by scan order — callers pass probed, sorted chapters).
#[must_use]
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

/// Chapter-next seek target (issue #67): the first chapter starting
/// strictly after `position_secs`; `None` at/after the last chapter
/// (or with no chapters). A non-finite position counts as `0.0`.
/// Pure.
#[must_use]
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
/// or before it), for list highlighting (issue #67); `None` before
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

/// A–B loop crossing check (issue #67): `Some(a)` when playback at
/// `position_secs` has reached/crossed B (the bridge seeks back to
/// A), else `None`. Only a valid range (`a < b`, all finite) loops;
/// seeking backwards past A never loops because `position < a < b`
/// fails the crossing test. This pure fn mirrors the bridge's
/// `timeupdate` check exactly. Pure.
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) fn ab_loop_target(a: Option<f64>, b: Option<f64>, position_secs: f64) -> Option<f64> {
    let (a, b) = (a?, b?);
    if a.is_finite() && b.is_finite() && position_secs.is_finite() && a < b && position_secs >= b {
        Some(a)
    } else {
        None
    }
}

/// New loop markers after setting A (`is_b == false`) or B at
/// `position_secs` (issue #67). Rules: a non-finite or negative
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

/// Bridge JS that installs loop markers (issue #67): `setLoop` with
/// `null` for an unset side, or `clearLoop()` when both are unset/
/// unusable. Non-finite markers count as unset (the shell's setter
/// already guarantees finite, this is belt-and-braces). Pure.
#[must_use]
pub(crate) fn ab_loop_js(a: Option<f64>, b: Option<f64>) -> String {
    let usable = |marker: Option<f64>| marker.filter(|value| value.is_finite());
    match (usable(a), usable(b)) {
        (None, None) => "window.__vistora?.clearLoop()".to_string(),
        (Some(start), end) => format!(
            "window.__vistora?.setLoop({start:.3},{})",
            end.map_or_else(|| "null".to_string(), |value| format!("{value:.3}"))
        ),
        (None, Some(end)) => format!("window.__vistora?.setLoop(null,{end:.3})"),
    }
}

/// Seek target `delta_secs` from `position_secs`, clamped to the media.
pub(crate) fn seek_target(position_secs: f64, delta_secs: f64, duration_secs: f64) -> f64 {
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return 0.0;
    }
    let position = if position_secs.is_finite() {
        position_secs
    } else {
        0.0
    };
    (position + delta_secs).clamp(0.0, duration_secs)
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
fn seek_target_for_fraction(frac: f32, duration_secs: f64) -> Option<f64> {
    if !frac.is_finite() || !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    Some((f64::from(frac) * duration_secs).clamp(0.0, duration_secs))
}

/// One in-flight seek-bar drag: the fraction sought on press and, once
/// the pointer moves, the fraction currently being previewed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SeekDragState {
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
            #[allow(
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
#[allow(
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

/// Volume after a ±step (issue #67 ↑/↓ keys and the −/+ buttons'
/// arithmetic): the current volume is clamped first, a non-finite
/// delta counts as no step, and the result clamps to `0.0..=1.0`.
/// Pure.
#[must_use]
pub(crate) fn volume_after_step(current: f32, delta: f32) -> f32 {
    let step = if delta.is_finite() { delta } else { 0.0 };
    clamp_volume(clamp_volume(current) + step)
}

/// Fraction for digit keys `1`-`9` (issue #67): digit 1 → 10% …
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

/// Absolute seek target for a digit key (issue #67): that fraction
/// of a known duration, clamped to the media. `None` when the digit
/// is not `1`-`9` or the duration is non-finite/non-positive. Pure.
#[must_use]
pub(crate) fn percent_seek_target(digit: u32, duration_secs: f64) -> Option<f64> {
    let fraction = f64::from(digit_seek_fraction(digit)?);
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

#[cfg(test)]
mod tests {
    use super::{
        PlayerUiState, SeekDragEvent, SeekDragOutcome, SeekDragState, display_fraction,
        display_position_secs, format_clock, reduce_seek_drag, seek_fraction,
        seek_target_for_fraction,
    };

    #[test]
    fn clock_is_minutes_and_seconds_under_an_hour() {
        assert_eq!(format_clock(0.0), "0:00");
        assert_eq!(format_clock(9.0), "0:09");
        assert_eq!(format_clock(59.0), "0:59");
        assert_eq!(format_clock(60.0), "1:00");
        assert_eq!(format_clock(65.0), "1:05");
        assert_eq!(format_clock(600.0), "10:00");
        assert_eq!(format_clock(3599.0), "59:59");
    }

    #[test]
    fn clock_is_hours_minutes_and_seconds_at_an_hour() {
        assert_eq!(format_clock(3600.0), "1:00:00");
        assert_eq!(format_clock(3661.0), "1:01:01");
        assert_eq!(format_clock(36000.0), "10:00:00");
    }

    #[test]
    fn clock_floors_sub_seconds() {
        assert_eq!(format_clock(9.9), "0:09");
        assert_eq!(format_clock(59.99), "0:59");
        assert_eq!(format_clock(3599.9), "59:59");
    }

    #[test]
    fn subtitle_offset_steps_snaps_and_clamps() {
        use super::{format_subtitle_offset, next_subtitle_offset};
        assert_eq!(next_subtitle_offset(0.0, 0.5), 0.5);
        assert_eq!(next_subtitle_offset(0.5, 0.5), 1.0);
        assert_eq!(next_subtitle_offset(0.5, -0.5), 0.0);
        assert_eq!(next_subtitle_offset(0.0, -0.5), -0.5);
        // Off-grid inputs snap to the nearest 0.5 step.
        assert_eq!(next_subtitle_offset(0.24, 0.0), 0.0);
        assert_eq!(next_subtitle_offset(0.26, 0.0), 0.5);
        // Clamped at ±10s.
        assert_eq!(next_subtitle_offset(10.0, 0.5), 10.0);
        assert_eq!(next_subtitle_offset(9.5, 5.0), 10.0);
        assert_eq!(next_subtitle_offset(-10.0, -0.5), -10.0);
        assert_eq!(next_subtitle_offset(-9.5, -5.0), -10.0);
        // Non-finite input counts as zero.
        assert_eq!(next_subtitle_offset(f64::NAN, 0.5), 0.5);
        assert_eq!(next_subtitle_offset(1.0, f64::INFINITY), 1.0);
        assert_eq!(format_subtitle_offset(0.0), "0.0s");
        assert_eq!(format_subtitle_offset(0.5), "+0.5s");
        assert_eq!(format_subtitle_offset(-1.5), "-1.5s");
        assert_eq!(format_subtitle_offset(99.0), "+10.0s");
    }

    #[test]
    fn subtitle_size_cycles_and_defaults_are_trackless() {
        use super::next_subtitle_size;
        assert_eq!(next_subtitle_size(100), 125);
        assert_eq!(next_subtitle_size(125), 150);
        assert_eq!(next_subtitle_size(150), 100);
        assert_eq!(next_subtitle_size(0), 100);
        let state = PlayerUiState::new("Sintel");
        assert!(!state.subtitle_available);
        assert!(state.subtitles_enabled);
        assert_eq!(state.subtitle_offset_secs, 0.0);
        assert_eq!(state.subtitle_size_percent, 100);
        assert_eq!(state.subtitle_note, None);
    }

    #[test]
    fn new_state_has_no_error_or_fallback_notes() {
        let state = PlayerUiState::new("Sintel");
        assert!(state.can_embed);
        assert_eq!(state.embed_note, None);
        assert_eq!(state.fallback_reason, None);
        assert_eq!(state.error_note, None);
        assert!(state.external_allowed);
        assert!(!state.buffering);
        assert!(!state.playing);
        let default = PlayerUiState::default();
        assert_eq!(default.fallback_reason, None);
        assert_eq!(default.error_note, None);
    }

    #[test]
    fn latch_embed_failure_with_offer_keeps_reason_and_external_player() {
        let mut state = PlayerUiState {
            error_note: Some("temporary".to_string()),
            buffering: true,
            ..PlayerUiState::default()
        };

        state.latch_embed_failure(true, "note".to_string(), Some("reason".to_string()));

        assert!(!state.can_embed);
        assert_eq!(state.embed_note.as_deref(), Some("note"));
        assert!(state.external_allowed);
        assert_eq!(state.fallback_reason.as_deref(), Some("reason"));
        assert_eq!(state.error_note, None);
        assert!(!state.buffering);
    }

    #[test]
    fn latch_embed_failure_without_offer_drops_reason_and_external_player() {
        let mut state = PlayerUiState {
            error_note: Some("temporary".to_string()),
            buffering: true,
            ..PlayerUiState::default()
        };

        state.latch_embed_failure(false, "note".to_string(), Some("reason".to_string()));

        assert!(!state.can_embed);
        assert_eq!(state.embed_note.as_deref(), Some("note"));
        assert!(!state.external_allowed);
        assert_eq!(state.fallback_reason, None);
        assert_eq!(state.error_note, None);
        assert!(!state.buffering);
    }

    #[test]
    fn toggle_play_flips_playing_clears_buffering_and_returns_new_state() {
        let mut state = PlayerUiState {
            playing: false,
            buffering: true,
            ..PlayerUiState::default()
        };
        assert!(state.toggle_play());
        assert!(state.playing);
        assert!(!state.buffering);
        state.buffering = true;
        assert!(!state.toggle_play());
        assert!(!state.playing);
        assert!(!state.buffering);
    }

    #[test]
    fn seek_to_sets_position() {
        let mut state = PlayerUiState::default();
        state.seek_to(42.5);
        assert_eq!(state.position_secs, 42.5);
    }

    #[test]
    fn apply_volume_sets_volume_and_unmutes() {
        let mut state = PlayerUiState {
            volume: 1.0,
            muted: true,
            ..PlayerUiState::default()
        };
        state.apply_volume(0.4);
        assert_eq!(state.volume, 0.4);
        assert!(!state.muted);
    }

    #[test]
    fn toggle_mute_flips_muted() {
        let mut state = PlayerUiState::default();
        assert!(!state.muted);
        state.toggle_mute();
        assert!(state.muted);
        state.toggle_mute();
        assert!(!state.muted);
    }

    #[test]
    fn toggle_chapter_list_is_noop_without_chapters_and_flips_with_them() {
        use super::ChapterUi;
        let mut state = PlayerUiState::default();
        state.toggle_chapter_list();
        assert!(!state.show_chapters);
        state.chapters = vec![ChapterUi {
            start_secs: 0.0,
            title: "Opening".to_string(),
        }];
        state.toggle_chapter_list();
        assert!(state.show_chapters);
        state.toggle_chapter_list();
        assert!(!state.show_chapters);
    }

    #[test]
    fn set_loop_marker_accepts_valid_and_rejects_invalid_ranges() {
        let mut state = PlayerUiState {
            position_secs: 15.0,
            duration_secs: 120.0,
            ..PlayerUiState::default()
        };
        assert_eq!(state.set_loop_marker(false), (Some(15.0), None));
        assert_eq!(state.loop_a, Some(15.0));
        assert_eq!(state.loop_b, None);
        state.position_secs = 20.0;
        assert_eq!(state.set_loop_marker(true), (Some(15.0), Some(20.0)));
        assert_eq!(state.loop_a, Some(15.0));
        assert_eq!(state.loop_b, Some(20.0));
        // Rejected: B at/before the existing A leaves markers unchanged.
        state.position_secs = 10.0;
        assert_eq!(state.set_loop_marker(true), (Some(15.0), Some(20.0)));
        assert_eq!(state.loop_a, Some(15.0));
        assert_eq!(state.loop_b, Some(20.0));
        // Rejected: A at/after the existing B leaves markers unchanged.
        state.position_secs = 25.0;
        assert_eq!(state.set_loop_marker(false), (Some(15.0), Some(20.0)));
        assert_eq!(state.loop_a, Some(15.0));
        assert_eq!(state.loop_b, Some(20.0));
    }

    #[test]
    fn clear_loop_clears_both_markers() {
        let mut state = PlayerUiState {
            loop_a: Some(10.0),
            loop_b: Some(20.0),
            ..PlayerUiState::default()
        };
        state.clear_loop();
        assert_eq!(state.loop_a, None);
        assert_eq!(state.loop_b, None);
    }

    #[test]
    fn clear_error_for_retry_clears_note_and_sets_buffering() {
        let mut state = PlayerUiState {
            error_note: Some("temporary".to_string()),
            buffering: false,
            ..PlayerUiState::default()
        };
        state.clear_error_for_retry();
        assert_eq!(state.error_note, None);
        assert!(state.buffering);
    }

    #[test]
    fn seek_fraction_maps_the_middle_of_the_track() {
        assert_eq!(seek_fraction(50.0, 0.0, 100.0), Some(0.5));
        assert_eq!(seek_fraction(25.0, 0.0, 100.0), Some(0.25));
        assert_eq!(seek_fraction(0.0, 0.0, 100.0), Some(0.0));
        assert_eq!(seek_fraction(100.0, 0.0, 100.0), Some(1.0));
        // Non-zero origin: (35 - 10) / 100.
        assert_eq!(seek_fraction(35.0, 10.0, 100.0), Some(0.25));
    }

    #[test]
    fn seek_fraction_clamps_outside_the_track() {
        assert_eq!(seek_fraction(-10.0, 0.0, 100.0), Some(0.0));
        assert_eq!(seek_fraction(5.0, 10.0, 100.0), Some(0.0));
        assert_eq!(seek_fraction(150.0, 0.0, 100.0), Some(1.0));
        assert_eq!(seek_fraction(210.0, 10.0, 100.0), Some(1.0));
    }

    #[test]
    fn seek_fraction_rejects_unusable_geometry() {
        assert_eq!(seek_fraction(50.0, 0.0, 0.0), None);
        assert_eq!(seek_fraction(50.0, 0.0, -100.0), None);
        assert_eq!(seek_fraction(f32::NAN, 0.0, 100.0), None);
        assert_eq!(seek_fraction(50.0, f32::NAN, 100.0), None);
        assert_eq!(seek_fraction(50.0, 0.0, f32::NAN), None);
        assert_eq!(seek_fraction(f32::INFINITY, 0.0, 100.0), None);
        assert_eq!(seek_fraction(50.0, 0.0, f32::INFINITY), None);
    }

    #[test]
    fn seek_target_for_fraction_scales_and_clamps() {
        assert_eq!(seek_target_for_fraction(0.0, 120.0), Some(0.0));
        assert_eq!(seek_target_for_fraction(0.5, 120.0), Some(60.0));
        assert_eq!(seek_target_for_fraction(0.25, 120.0), Some(30.0));
        assert_eq!(seek_target_for_fraction(1.0, 120.0), Some(120.0));
        assert_eq!(seek_target_for_fraction(1.5, 120.0), Some(120.0));
        assert_eq!(seek_target_for_fraction(-0.5, 120.0), Some(0.0));
    }

    #[test]
    fn seek_target_for_fraction_rejects_unusable_input() {
        assert_eq!(seek_target_for_fraction(0.5, 0.0), None);
        assert_eq!(seek_target_for_fraction(0.5, -10.0), None);
        assert_eq!(seek_target_for_fraction(0.5, f64::NAN), None);
        assert_eq!(seek_target_for_fraction(0.5, f64::INFINITY), None);
        assert_eq!(seek_target_for_fraction(f32::NAN, 120.0), None);
        assert_eq!(seek_target_for_fraction(f32::INFINITY, 120.0), None);
    }

    #[test]
    fn default_state_is_unseekable_and_otherwise_unchanged() {
        let state = PlayerUiState::default();
        assert_eq!(state.title, "");
        assert_eq!(state.position_secs, 0.0);
        assert_eq!(state.duration_secs, 0.0);
        assert_eq!(state.volume, 1.0);
        assert!(!state.muted);
        assert_eq!(state.chrome_progress, 1.0);
        // Unknown duration: a seek-bar click computes no target.
        assert_eq!(seek_target_for_fraction(0.5, state.duration_secs), None);
    }

    #[test]
    fn fresh_player_state_has_no_seek_drag_and_reset_clears_it() {
        assert_eq!(PlayerUiState::new("Sintel").seek_drag, None);
        let mut state = PlayerUiState::default();
        assert_eq!(state.seek_drag, None);
        state.seek_drag = Some(SeekDragState {
            down_fraction: 0.5,
            preview_fraction: Some(0.75),
        });
        state = PlayerUiState::default();
        assert_eq!(state.seek_drag, None);
    }

    #[test]
    fn two_titles_cannot_share_drag_state() {
        // #87: drag state lives in each PlayerUiState's own slot, never
        // a title-keyed global, so one title's drag cannot leak into
        // (or be mutated through) another title's player.
        let mut a = PlayerUiState::new("Film A");
        let mut b = PlayerUiState::new("Film B");
        let outcome = reduce_seek_drag(&mut a.seek_drag, SeekDragEvent::Down(Some(0.5)), 120.0);
        assert_eq!(outcome, SeekDragOutcome::Seek(60.0));
        assert!(a.seek_drag.is_some());
        assert_eq!(b.seek_drag, None);
        let a_drag = a.seek_drag;
        assert_eq!(
            reduce_seek_drag(&mut b.seek_drag, SeekDragEvent::Move(Some(0.75)), 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(b.seek_drag, None);
        assert_eq!(a.seek_drag, a_drag);
    }

    #[test]
    fn drag_down_seeks_immediately_and_starts_the_drag() {
        let mut active = None;
        let outcome = reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 120.0);
        assert_eq!(outcome, SeekDragOutcome::Seek(60.0));
        assert_eq!(
            active,
            Some(SeekDragState {
                down_fraction: 0.5,
                preview_fraction: None,
            })
        );
    }

    #[test]
    fn drag_down_clamps_the_fraction_to_the_track() {
        let mut active = None;
        let outcome = reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(1.5)), 120.0);
        assert_eq!(outcome, SeekDragOutcome::Seek(120.0));
        assert_eq!(active.map(|d| d.down_fraction), Some(1.0));
        let outcome = reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(-0.5)), 120.0);
        assert_eq!(outcome, SeekDragOutcome::Seek(0.0));
        assert_eq!(active.map(|d| d.down_fraction), Some(0.0));
    }

    #[test]
    fn drag_down_without_usable_geometry_or_duration_is_a_noop() {
        let mut active = None;
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Down(None), 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(f32::NAN)), 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 0.0),
            SeekDragOutcome::None
        );
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), f64::NAN),
            SeekDragOutcome::None
        );
        assert_eq!(active, None);
    }

    #[test]
    fn drag_move_updates_the_preview_without_seeking() {
        let mut active = None;
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0),
            SeekDragOutcome::Seek(30.0)
        );
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0),
            SeekDragOutcome::Preview(60.0)
        );
        assert_eq!(
            active,
            Some(SeekDragState {
                down_fraction: 0.25,
                preview_fraction: Some(0.5),
            })
        );
    }

    #[test]
    fn drag_move_clamps_outside_the_track() {
        let mut active = None;
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 120.0);
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(2.0)), 120.0),
            SeekDragOutcome::Preview(120.0)
        );
        assert_eq!(active.map(|d| d.preview_fraction), Some(Some(1.0)));
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(-1.0)), 120.0),
            SeekDragOutcome::Preview(0.0)
        );
        assert_eq!(active.map(|d| d.preview_fraction), Some(Some(0.0)));
    }

    #[test]
    fn drag_move_without_an_active_drag_or_geometry_is_a_noop() {
        let mut active = None;
        // Hover/dragging-in from elsewhere never starts a scrub.
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0),
            SeekDragOutcome::None
        );
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
        // Unusable geometry keeps the last preview.
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Move(None), 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(active.map(|d| d.preview_fraction), Some(Some(0.5)));
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(f32::NAN)), 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(active.map(|d| d.preview_fraction), Some(Some(0.5)));
    }

    #[test]
    fn drag_release_after_a_move_commits_once_at_the_final_fraction() {
        let mut active = None;
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.75)), 120.0),
            SeekDragOutcome::Seek(90.0)
        );
        assert_eq!(active, None);
        // A second release commits nothing.
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.75)), 120.0),
            SeekDragOutcome::None
        );
    }

    #[test]
    fn drag_release_without_geometry_commits_the_last_preview() {
        let mut active = None;
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Up(None), 120.0),
            SeekDragOutcome::Seek(60.0)
        );
        assert_eq!(active, None);
    }

    #[test]
    fn drag_plain_click_seeks_once_in_total() {
        // Down already sought to the clicked fraction (today's
        // click-seek); releasing there must not repeat the seek.
        let mut active = None;
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 120.0),
            SeekDragOutcome::Seek(60.0)
        );
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.5)), 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(active, None);
    }

    #[test]
    fn drag_release_back_at_the_down_fraction_does_not_reseek() {
        let mut active = None;
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.5)), 120.0);
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.75)), 120.0);
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.5)), 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(active, None);
    }

    #[test]
    fn drag_release_without_an_active_drag_is_a_noop() {
        let mut active = None;
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.5)), 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(active, None);
    }

    #[test]
    fn drag_cancel_clears_the_preview_and_never_seeks() {
        let mut active = None;
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Cancel, 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(active, None);
        // After a cancel, neither a late release nor a late move seeks
        // or previews: the displayed position reverts to the playback
        // position the down-seek produced.
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.75)), 120.0),
            SeekDragOutcome::None
        );
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.75)), 120.0),
            SeekDragOutcome::None
        );
    }

    #[test]
    fn drag_second_down_restarts_the_drag() {
        let mut active = None;
        reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0);
        reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0);
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.75)), 120.0),
            SeekDragOutcome::Seek(90.0)
        );
        assert_eq!(
            active,
            Some(SeekDragState {
                down_fraction: 0.75,
                preview_fraction: None,
            })
        );
    }

    #[test]
    fn drag_display_uses_preview_for_fill_and_label() {
        let mut state = PlayerUiState::new("Sintel");
        state.position_secs = 30.0;
        state.duration_secs = 120.0;
        let drag = SeekDragState {
            down_fraction: 0.25,
            preview_fraction: Some(0.5),
        };
        assert_eq!(display_fraction(&state, Some(drag)), 0.5);
        assert_eq!(display_position_secs(&state, Some(drag)), 60.0);
        assert_eq!(
            format_clock(display_position_secs(&state, Some(drag))),
            "1:00"
        );
        // No drag (or a press that has not moved yet): today's values.
        assert_eq!(display_fraction(&state, None), 0.25);
        assert_eq!(display_position_secs(&state, None), 30.0);
        let pressed = SeekDragState {
            down_fraction: 0.75,
            preview_fraction: None,
        };
        assert_eq!(display_fraction(&state, Some(pressed)), 0.25);
        assert_eq!(display_position_secs(&state, Some(pressed)), 30.0);
    }

    #[test]
    fn drag_display_falls_back_when_duration_is_unusable() {
        let mut state = PlayerUiState::new("Sintel");
        state.position_secs = 30.0;
        state.duration_secs = 0.0;
        let drag = SeekDragState {
            down_fraction: 0.25,
            preview_fraction: Some(0.5),
        };
        assert_eq!(display_fraction(&state, Some(drag)), 0.0);
        assert_eq!(display_position_secs(&state, Some(drag)), 30.0);
    }

    #[test]
    fn speed_cycle_table_wraps_and_restarts_on_unknown() {
        use super::next_speed;
        assert_eq!(next_speed(1.0), 1.25);
        assert_eq!(next_speed(1.25), 1.5);
        assert_eq!(next_speed(1.5), 2.0);
        assert_eq!(next_speed(2.0), 0.5);
        assert_eq!(next_speed(0.5), 1.0);
        // Unknown / off-cycle values restart at 1.0, never panic.
        assert_eq!(next_speed(1.75), 1.0);
        assert_eq!(next_speed(0.0), 1.0);
        assert_eq!(next_speed(f32::NAN), 1.0);
    }

    #[test]
    fn speed_label_and_clamp() {
        use super::{clamp_speed, format_speed_label};
        assert_eq!(format_speed_label(1.0), "1x");
        assert_eq!(format_speed_label(1.25), "1.25x");
        assert_eq!(format_speed_label(1.5), "1.5x");
        assert_eq!(format_speed_label(2.0), "2x");
        assert_eq!(format_speed_label(0.5), "0.5x");
        assert_eq!(clamp_speed(0.1), 0.25);
        assert_eq!(clamp_speed(9.0), 4.0);
        assert_eq!(clamp_speed(1.25), 1.25);
        assert_eq!(clamp_speed(f32::NAN), 1.0);
    }

    #[test]
    fn audio_track_cycle_and_label_hide_when_single_or_unknown() {
        use super::{format_audio_track_label, next_audio_track};
        assert_eq!(next_audio_track(2, Some(0)), Some(1));
        assert_eq!(next_audio_track(2, Some(1)), Some(0));
        assert_eq!(next_audio_track(3, Some(2)), Some(0));
        assert_eq!(next_audio_track(2, None), Some(0));
        assert_eq!(next_audio_track(2, Some(9)), Some(0));
        assert_eq!(next_audio_track(1, Some(0)), None);
        assert_eq!(next_audio_track(0, None), None);
        assert_eq!(next_audio_track(-1, None), None);
        assert_eq!(
            format_audio_track_label(2, Some(0)).as_deref(),
            Some("Audio 1/2")
        );
        assert_eq!(
            format_audio_track_label(2, Some(1)).as_deref(),
            Some("Audio 2/2")
        );
        assert_eq!(format_audio_track_label(1, Some(0)), None);
        assert_eq!(format_audio_track_label(-1, None), None);
        assert_eq!(format_audio_track_label(0, None), None);
    }

    #[test]
    fn new_state_defaults_for_speed_audio_and_episode_nav() {
        let state = PlayerUiState::new("Sintel");
        assert_eq!(state.speed, 1.0);
        assert_eq!(state.audio_track_count, -1);
        assert_eq!(state.audio_active, None);
        assert!(!state.has_next_episode);
        assert!(!state.has_prev_episode);
        let default = PlayerUiState::default();
        assert_eq!(default.speed, 1.0);
        assert_eq!(default.audio_track_count, -1);
        assert!(!default.has_next_episode);
        assert!(!default.has_prev_episode);
    }

    #[test]
    fn up_next_card_defaults_absent_and_labels_the_countdown() {
        use super::{PlayerCommand, UpNextCard, up_next_label};
        // No card until the shell arms a verified next episode.
        let state = PlayerUiState::new("Sintel");
        assert_eq!(state.up_next, None);
        assert_ne!(PlayerCommand::CancelUpNext, PlayerCommand::PlayUpNextNow);
        let card = UpNextCard {
            title: "Dark".to_string(),
            episode_label: Some("S01E03".to_string()),
            remaining_secs: 10,
        };
        assert_eq!(up_next_label(&card), "Up next: Dark · S01E03 — 10s");
        let bare = UpNextCard {
            title: "Dark".to_string(),
            episode_label: None,
            remaining_secs: 0,
        };
        assert_eq!(up_next_label(&bare), "Up next: Dark — 0s");
    }

    #[test]
    fn seek_controls_enabled_requires_embed_and_known_duration() {
        use super::seek_controls_enabled;
        // Issue #67 mini seek: the mini strip shares the full
        // player's seek enablement (embeddable + known duration).
        let mut state = PlayerUiState::new("Sintel");
        assert!(!seek_controls_enabled(&state), "unknown duration");
        state.duration_secs = 120.0;
        assert!(seek_controls_enabled(&state));
        state.can_embed = false;
        assert!(!seek_controls_enabled(&state), "not embeddable");
        state.can_embed = true;
        state.duration_secs = f64::NAN;
        assert!(!seek_controls_enabled(&state));
        state.duration_secs = f64::INFINITY;
        assert!(!seek_controls_enabled(&state));
    }

    #[test]
    fn mini_seek_drag_reuses_the_full_player_reducer() {
        // The mini seek bar (issue #67) drives the same
        // `reduce_seek_drag` machine as the full player: press
        // seeks, moves preview, release commits once.
        let mut active = None;
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Down(Some(0.25)), 120.0),
            SeekDragOutcome::Seek(30.0)
        );
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Move(Some(0.5)), 120.0),
            SeekDragOutcome::Preview(60.0)
        );
        assert_eq!(
            reduce_seek_drag(&mut active, SeekDragEvent::Up(Some(0.75)), 120.0),
            SeekDragOutcome::Seek(90.0)
        );
        assert_eq!(active, None);
    }

    #[test]
    fn extra_shortcut_volume_and_digit_seek_math() {
        use super::{digit_seek_fraction, percent_seek_target, volume_after_step};
        // Volume steps (issue #67 ↑/↓): ±0.1 clamped to 0..=1.
        assert!((volume_after_step(0.5, 0.1) - 0.6).abs() < 1e-6);
        assert!((volume_after_step(0.5, -0.1) - 0.4).abs() < 1e-6);
        assert_eq!(volume_after_step(0.95, 0.1), 1.0);
        assert_eq!(volume_after_step(0.05, -0.1), 0.0);
        assert_eq!(volume_after_step(f32::NAN, 0.1), 0.1);
        assert_eq!(volume_after_step(0.5, f32::INFINITY), 0.5);
        // Digits 1-9 seek to 10%..90%; 0 and 10+ are not seeks.
        assert_eq!(digit_seek_fraction(1), Some(0.1));
        assert_eq!(digit_seek_fraction(5), Some(0.5));
        assert_eq!(digit_seek_fraction(9), Some(0.9));
        assert_eq!(digit_seek_fraction(0), None);
        assert_eq!(digit_seek_fraction(10), None);
        assert_eq!(percent_seek_target(5, 120.0), Some(60.0));
        // f32 fraction precision: within a microsecond of exact.
        assert!((percent_seek_target(1, 120.0).unwrap() - 12.0).abs() < 1e-4);
        assert!((percent_seek_target(9, 120.0).unwrap() - 108.0).abs() < 1e-4);
        // Only when the duration is known.
        assert_eq!(percent_seek_target(5, 0.0), None);
        assert_eq!(percent_seek_target(5, f64::NAN), None);
        assert_eq!(percent_seek_target(5, f64::INFINITY), None);
        assert_eq!(percent_seek_target(0, 120.0), None);
    }

    #[test]
    fn chapter_prev_next_navigation_math() {
        use super::{ChapterUi, next_chapter_target, prev_chapter_target};
        let chapters = vec![
            ChapterUi {
                start_secs: 0.0,
                title: "Opening".to_string(),
            },
            ChapterUi {
                start_secs: 600.0,
                title: "Main".to_string(),
            },
            ChapterUi {
                start_secs: 1200.0,
                title: "Finale".to_string(),
            },
        ];
        // Prev: >3s into a chapter restarts it; within 3s of its
        // start (or exactly at it) goes to the previous chapter;
        // the first chapter restarts at its own start.
        assert_eq!(prev_chapter_target(&chapters, 650.0), Some(600.0));
        assert_eq!(prev_chapter_target(&chapters, 602.0), Some(0.0));
        assert_eq!(prev_chapter_target(&chapters, 600.0), Some(0.0));
        assert_eq!(prev_chapter_target(&chapters, 2.0), Some(0.0));
        assert_eq!(prev_chapter_target(&chapters, 0.0), Some(0.0));
        assert_eq!(prev_chapter_target(&chapters, 1300.0), Some(1200.0));
        // Next: the first chapter starting strictly after position.
        assert_eq!(next_chapter_target(&chapters, 0.0), Some(600.0));
        assert_eq!(next_chapter_target(&chapters, 599.0), Some(600.0));
        assert_eq!(next_chapter_target(&chapters, 600.0), Some(1200.0));
        assert_eq!(next_chapter_target(&chapters, 1200.0), None);
        assert_eq!(next_chapter_target(&chapters, 1300.0), None);
        // No chapters: no targets (callers show no chapter UI).
        assert_eq!(prev_chapter_target(&[], 10.0), None);
        assert_eq!(next_chapter_target(&[], 10.0), None);
        // Position before the first chapter start: prev/next both
        // land on that first chapter.
        let offset = vec![ChapterUi {
            start_secs: 10.0,
            title: "Late".to_string(),
        }];
        assert_eq!(prev_chapter_target(&offset, 5.0), Some(10.0));
        assert_eq!(next_chapter_target(&offset, 5.0), Some(10.0));
        // Defaults: no chapters, list closed — never faked UI.
        let state = PlayerUiState::new("Sintel");
        assert_eq!(state.chapters, Vec::<ChapterUi>::new());
        assert!(!state.show_chapters);
    }

    #[test]
    fn ab_loop_crossing_detection() {
        use super::ab_loop_target;
        // Inside the loop: no seek until B is crossed.
        assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 19.9), None);
        assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 10.0), None);
        // At/past B: loop back to A.
        assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 20.0), Some(10.0));
        assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 25.0), Some(10.0));
        // Seeking backwards past A does not loop (position < A < B).
        assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 5.0), None);
        assert_eq!(ab_loop_target(Some(10.0), Some(20.0), 0.0), None);
        // Unset or invalid ranges never loop.
        assert_eq!(ab_loop_target(None, Some(20.0), 25.0), None);
        assert_eq!(ab_loop_target(Some(10.0), None, 25.0), None);
        assert_eq!(ab_loop_target(None, None, 25.0), None);
        assert_eq!(ab_loop_target(Some(20.0), Some(10.0), 25.0), None);
        assert_eq!(ab_loop_target(Some(10.0), Some(10.0), 10.0), None);
        assert_eq!(ab_loop_target(Some(10.0), Some(20.0), f64::NAN), None);
        assert_eq!(ab_loop_target(Some(f64::NAN), Some(20.0), 25.0), None);
    }

    #[test]
    fn ab_marker_setting_rejects_invalid_ranges() {
        use super::{ab_loop_js, ab_marker_after_set};
        // Set A (is_b=false), no B yet: accepted, clamped to a known
        // duration; rejected unchanged outside usable positions.
        assert_eq!(
            ab_marker_after_set(None, None, 15.0, 120.0, false),
            (Some(15.0), None)
        );
        assert_eq!(
            ab_marker_after_set(None, None, 130.0, 120.0, false),
            (Some(120.0), None)
        );
        assert_eq!(
            ab_marker_after_set(None, None, -5.0, 120.0, false),
            (None, None)
        );
        assert_eq!(
            ab_marker_after_set(None, None, f64::NAN, 120.0, false),
            (None, None)
        );
        // Unknown duration (0): no clamp invented.
        assert_eq!(
            ab_marker_after_set(None, None, 15.0, 0.0, false),
            (Some(15.0), None)
        );
        // Set B: must be strictly after A.
        assert_eq!(
            ab_marker_after_set(Some(10.0), None, 20.0, 120.0, true),
            (Some(10.0), Some(20.0))
        );
        assert_eq!(
            ab_marker_after_set(Some(10.0), None, 10.0, 120.0, true),
            (Some(10.0), None)
        );
        assert_eq!(
            ab_marker_after_set(Some(10.0), None, 5.0, 120.0, true),
            (Some(10.0), None)
        );
        // Set B without A is allowed (A can be set later, before B).
        assert_eq!(
            ab_marker_after_set(None, None, 20.0, 120.0, true),
            (None, Some(20.0))
        );
        // Set A must stay strictly before an existing B.
        assert_eq!(
            ab_marker_after_set(None, Some(20.0), 15.0, 120.0, false),
            (Some(15.0), Some(20.0))
        );
        assert_eq!(
            ab_marker_after_set(None, Some(20.0), 20.0, 120.0, false),
            (None, Some(20.0))
        );
        assert_eq!(
            ab_marker_after_set(None, Some(20.0), 25.0, 120.0, false),
            (None, Some(20.0))
        );
        // Re-setting a marker replaces it (still range-checked).
        assert_eq!(
            ab_marker_after_set(Some(10.0), Some(20.0), 12.0, 120.0, false),
            (Some(12.0), Some(20.0))
        );
        assert_eq!(
            ab_marker_after_set(Some(10.0), Some(20.0), 18.0, 120.0, true),
            (Some(10.0), Some(18.0))
        );
        // JS bridge call formatting (null clears a side bridge-side).
        assert_eq!(
            ab_loop_js(Some(10.0), Some(20.0)),
            "window.__vistora?.setLoop(10.000,20.000)"
        );
        assert_eq!(
            ab_loop_js(Some(10.0), None),
            "window.__vistora?.setLoop(10.000,null)"
        );
        assert_eq!(ab_loop_js(None, None), "window.__vistora?.clearLoop()");
    }

    #[test]
    fn clock_clamps_unusable_input_to_zero() {
        assert_eq!(format_clock(-1.0), "0:00");
        assert_eq!(format_clock(f64::NAN), "0:00");
        assert_eq!(format_clock(f64::INFINITY), "0:00");
        assert_eq!(format_clock(f64::NEG_INFINITY), "0:00");
    }
}
