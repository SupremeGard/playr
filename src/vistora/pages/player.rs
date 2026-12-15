//! Embedded-player page: the video surface supplied by the integrator plus
//! an always-visible, Netflix-style transport bar.
//!
//! The page is dumb on purpose: it renders a [`PlayerUiState`] DTO and
//! forwards every interaction as a [`PlayerCommand`] through a
//! [`PlayerHandler`]. Owning the WebView, the backend player session, and
//! keyboard/action bindings is the shell's job — this module only exports
//! [`PLAYER_CONTEXT`] so the shell can bind player keys under that context.
//!
//! ## Seek-bar decision (Slider investigated, not used)
//!
//! Verified against the pinned registry sources (gpui-kit 0.13.0):
//!
//! - `gpui-component-0.13.0/src/slider.rs:115` — `Slider::new` takes
//!   `&Entity<SliderState>`; the element has no `.range()` / `.value()` /
//!   `.on_change()` builder (only `horizontal` / `disabled` /
//!   `accessibility_label` / `reverse` / `tab_stop` / `tab_index`).
//! - `gpui-base-0.13.0/src/slider.rs:163,191,205,295` — range and value live
//!   on the retained `SliderState` entity (`SliderState::new().min(..)
//!   .max(..).step(..).default_value(..)`), mutated after construction via
//!   `set_value` / `set_min` / `set_max` (`gpui-base-0.13.0/src/slider.rs:
//!   302-344`), every one of which needs `&mut Window` plus a
//!   `Context<SliderState>`.
//! - `gpui-base-0.13.0/src/slider.rs:20-26` — changes are entity events
//!   (`SliderEvent::Change` / `SliderEvent::Release`), so an owning view must
//!   `cx.subscribe_in` on the entity and translate them (this is how
//!   gpui-base's own color picker consumes it, `color_picker.rs:226`).
//!
//! [`render`] receives only `&mut App` — no `Window`, no owner `Context` —
//! so it cannot create/sync an `Entity<SliderState>` from
//! `position_secs` / `duration_secs`, nor subscribe to its events, without
//! new shell-side plumbing beyond this page's DTO. That limitation is now
//! only partly binding: the seek bar (a fill `div` sized with
//! `gpui_kit::relative(frac)`, verified:
//! `pub const fn relative(fraction: f32) -> DefiniteLength` in
//! `gpui-pre-0.3.16/src/geometry.rs:3818`, and `.max_w(relative(..))` is used
//! the same way in gpui-component's `bubble.rs:134`) is clickable-to-seek
//! and drag-scrubbable without a retained `SliderState`: an outer hit-area
//! `div` captures the track's bounds in `Div::on_children_prepainted`, a
//! left `on_mouse_down` seeks immediately to the clicked fraction
//! ([`PlayerCommand::SeekTo`], as before), subsequent `on_mouse_move`s
//! with the left button held (`MouseMoveEvent::dragging()`, verified in
//! `gpui-pre-0.3.16/src/interactive.rs`) update only a preview (fill +
//! time label, no seek command per move), and the left `on_mouse_up`
//! commits one final `SeekTo`. Leaving the hit area mid-drag
//! (`on_hover(false)`) or releasing outside it (`on_mouse_up_out`)
//! cancels the preview without committing. The press/move/release
//! decision is the pure `reduce_seek_drag` reducer; the one active
//! drag lives in the shell-owned [`PlayerUiState::seek_drag`] slot
//! (#87), cleared on release/cancel when the shell reduces the
//! forwarded [`PlayerCommand::SeekDrag`] event. Precise seeking
//! is still offered through keyboard-focusable
//! −10s/+10s `Button`s emitting `PlayerCommand::SeekTo`. Volume follows the
//! button-only pattern (mute toggle plus −/+ `Button`s emitting
//! `PlayerCommand::SetVolume`). If the shell later owns `SliderState`
//! entities and subscriptions, a real `Slider` (with drag) can replace the
//! track without changing the [`PlayerCommand`] surface.
//!
//! The video area uses the theme `background` token (the closest theme-side
//! surface to black; the theme color set has no black token), so the Back
//! overlay and buffering label keep theme contrast in both light and dark
//! themes, and the control bar sits on the solid `PLAYER_BAR_SCRIM` band
//! (issue #80 B7f) with the usual `border_t` separator.
//!
//! Keyboard (issue #67): the extra shortcuts (↑/↓ volume, `</>`
//! speed, `n`/`p` episodes, digits 1–9 seek) are wired in both
//! delivery layers — GPUI actions/digit keydown in the shell and
//! the bridge's JS keydown — with dedup for the host-owned ones
//! (see `stream_format_service`). A `?` help overlay is deliberately
//! skipped: any overlay over the native video surface would be
//! occluded by it, and the palette's layout-row model (shrinking
//! the video bounds) is not trivial to reuse for a transient help
//! card; the shortcut keys are instead named in the relevant
//! button tooltips.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, StyledExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::StyledImage as _;
use gpui_kit::{
    div, px, relative, rgb, AnyElement, App, Bounds, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels,
    StatefulInteractiveElement as _, Styled as _, Window,
};

use crate::vistora::components::states::{empty_state, empty_state_with_icon};
use crate::vistora::theme::PLAYER_BAR_SCRIM;

/// Key context the shell binds player actions under (see module docs).
pub const PLAYER_CONTEXT: &str = "VistoraPlayer";

/// Transport command emitted by the player controls (shell executes it).
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerCommand {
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

/// Callback invoked for every [`PlayerCommand`] (owned by the shell).
pub type PlayerHandler = Rc<dyn Fn(PlayerCommand, &mut Window, &mut App)>;

/// Up-Next countdown card content (issue #67): the verified next
/// episode the shell armed, with whole seconds left on the countdown.
/// Rendered as a layout row (never over the native video surface);
/// `None` in [`PlayerUiState`] means no card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpNextCard {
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
pub fn up_next_label(card: &UpNextCard) -> String {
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
pub struct ChapterUi {
    /// Chapter start time in seconds.
    pub start_secs: f64,
    /// Chapter title (`Chapter N` fallback applied by the parser).
    pub title: String,
}

/// Render state for the embedded player.
// The four bools are independent transport/UI flags (embeddable,
// playing, muted, buffering), not a state machine.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerUiState {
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
pub const SUBTITLE_OFFSET_STEP_SECS: f64 = 0.5;
/// Maximum absolute subtitle offset, in seconds.
pub const SUBTITLE_OFFSET_MAX_SECS: f64 = 10.0;
/// Subtitle size cycle, in percent.
pub const SUBTITLE_SIZE_CYCLE: [u32; 3] = [100, 125, 150];

/// Next subtitle offset after applying `delta` to `current`:
/// snapped to the 0.5s grid and clamped to `±10s`; non-finite
/// inputs count as `0.0`. Pure.
#[must_use]
pub fn next_subtitle_offset(current: f64, delta: f64) -> f64 {
    let base = if current.is_finite() { current } else { 0.0 };
    let step = if delta.is_finite() { delta } else { 0.0 };
    let snapped = ((base + step) / SUBTITLE_OFFSET_STEP_SECS).round() * SUBTITLE_OFFSET_STEP_SECS;
    snapped.clamp(-SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_MAX_SECS)
}

/// Next subtitle size percent in the 100 → 125 → 150 cycle; unknown
/// current values restart at 100. Pure.
#[must_use]
pub const fn next_subtitle_size(current: u32) -> u32 {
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
pub fn format_subtitle_offset(secs: f64) -> String {
    let normalized = next_subtitle_offset(secs, 0.0);
    if normalized == 0.0 {
        "0.0s".to_string()
    } else {
        format!("{normalized:+.1}s")
    }
}

/// Playback-speed cycle (issue #36), in button-press order.
pub const SPEED_CYCLE: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 0.5];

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
pub fn next_speed(current: f32) -> f32 {
    SPEED_CYCLE
        .iter()
        .position(|speed| *speed == current)
        .map_or(1.0, |index| SPEED_CYCLE[(index + 1) % SPEED_CYCLE.len()])
}

/// Playback speed clamped to the bridge range `0.25..=4.0`;
/// non-finite input is `1.0`. Pure.
#[must_use]
pub const fn clamp_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(0.25, 4.0)
    } else {
        1.0
    }
}

/// Speed button label: `1x`, `1.25x`, `0.5x` (trailing zeros trimmed;
/// the value is clamped first). Pure.
#[must_use]
pub fn format_speed_label(speed: f32) -> String {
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
pub fn next_audio_track(count: i32, active: Option<usize>) -> Option<usize> {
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
pub fn format_audio_track_label(count: i32, active: Option<usize>) -> Option<String> {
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
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn format_clock(secs: f64) -> String {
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
pub fn seek_controls_enabled(state: &PlayerUiState) -> bool {
    state.can_embed && state.duration_secs.is_finite() && state.duration_secs > 0.0
}

/// How far into the current chapter (seconds) Prev still means
/// "restart this chapter" rather than "previous chapter" (issue
/// #67): strictly more than this presumed-intent threshold
/// restarts; at or under it, Prev steps back one chapter.
pub const CHAPTER_PREV_RESTART_SECS: f64 = 3.0;

/// Chapter-prev seek target (issue #67): if more than
/// [`CHAPTER_PREV_RESTART_SECS`] into the current chapter, that
/// chapter's start; otherwise the previous chapter's start (or the
/// current chapter's when it is the first). Before the first
/// chapter, the first chapter's start. `None` when there are no
/// chapters. A non-finite position counts as `0.0`. Pure (chapters
/// are kept sorted by the parser; unsorted input still resolves
/// by scan order — callers pass probed, sorted chapters).
#[must_use]
pub fn prev_chapter_target(chapters: &[ChapterUi], position_secs: f64) -> Option<f64> {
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
pub fn next_chapter_target(chapters: &[ChapterUi], position_secs: f64) -> Option<f64> {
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
pub fn current_chapter_index(chapters: &[ChapterUi], position_secs: f64) -> Option<usize> {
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
pub fn ab_loop_target(a: Option<f64>, b: Option<f64>, position_secs: f64) -> Option<f64> {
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
pub fn ab_marker_after_set(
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
pub fn ab_loop_js(a: Option<f64>, b: Option<f64>) -> String {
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
fn seek_target(position_secs: f64, delta_secs: f64, duration_secs: f64) -> f64 {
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
fn seek_fraction(position_x: f32, origin_x: f32, width: f32) -> Option<f32> {
    if !position_x.is_finite() || !origin_x.is_finite() || !width.is_finite() || width <= 0.0 {
        return None;
    }
    Some(((position_x - origin_x) / width).clamp(0.0, 1.0))
}

/// Fraction of the painted track at window x `x`, from the bounds slot
/// captured at prepaint; `None` before the first paint.
fn track_fraction(slot: &Rc<RefCell<Option<Bounds<Pixels>>>>, x: Pixels) -> Option<f32> {
    slot.borrow().and_then(|bounds| {
        seek_fraction(
            f32::from(x),
            f32::from(bounds.origin.x),
            f32::from(bounds.size.width),
        )
    })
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
pub enum SeekDragEvent {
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
pub enum SeekDragOutcome {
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
pub fn reduce_seek_drag(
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
            // Exact equality is the point: fractions come from the same
            // pixel arithmetic, so an unchanged pointer position yields a
            // bit-identical fraction, and only a real move re-seeks.
            #[allow(clippy::float_cmp)]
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
fn display_fraction(state: &PlayerUiState, drag: Option<SeekDragState>) -> f32 {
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
fn display_position_secs(state: &PlayerUiState, drag: Option<SeekDragState>) -> f64 {
    drag.and_then(|d| d.preview_fraction)
        .and_then(|frac| seek_target_for_fraction(frac, state.duration_secs))
        .unwrap_or(state.position_secs)
}

/// Volume after a ±step (issue #67 ↑/↓ keys and the −/+ buttons'
/// arithmetic): the current volume is clamped first, a non-finite
/// delta counts as no step, and the result clamps to `0.0..=1.0`.
/// Pure.
#[must_use]
pub fn volume_after_step(current: f32, delta: f32) -> f32 {
    let step = if delta.is_finite() { delta } else { 0.0 };
    clamp_volume(clamp_volume(current) + step)
}

/// Fraction for digit keys `1`-`9` (issue #67): digit 1 → 10% …
/// digit 9 → 90%. `0` and `10+` are not seeks. Pure.
#[must_use]
pub const fn digit_seek_fraction(digit: u32) -> Option<f32> {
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
pub fn percent_seek_target(digit: u32, duration_secs: f64) -> Option<f64> {
    let fraction = f64::from(digit_seek_fraction(digit)?);
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    Some((fraction * duration_secs).clamp(0.0, duration_secs))
}

/// Volume clamped to `0.0..=1.0`; non-finite input is silence.
const fn clamp_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Icon for the current loudness: nothing audible shows the muted glyph.
fn volume_icon(volume: f32, muted: bool) -> IconName {
    if muted || volume <= 0.0 {
        IconName::VolumeX
    } else if volume < 0.5 {
        IconName::Volume1
    } else {
        IconName::Volume2
    }
}

/// Clickable-and-draggable-to-seek track: border-token bar with a primary fill
/// sized to the elapsed (or previewed) fraction, inside a taller
/// (`py_2`) hit area (see module docs for why this is not a `Slider`).
/// Press seeks immediately; dragging previews without seeking; release
/// commits once (see [`reduce_seek_drag`]); with an unknown/invalid
/// duration (or when embedding is unavailable, mirroring the ±10s
/// buttons) every pointer event is a no-op.
fn seek_bar(state: &PlayerUiState, on_command: &PlayerHandler, cx: &mut App) -> impl IntoElement {
    seek_bar_with_id(state, on_command, cx, "player-seek-bar")
}

/// [`seek_bar`] parameterized by element id, so the mini strip's
/// bar (issue #67) mounts under its own id while driving the same
/// drag reducer and `SeekTo` commands on the same session.
fn seek_bar_with_id(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
    bar_id: &'static str,
) -> impl IntoElement {
    let seek_enabled = seek_controls_enabled(state);
    let fraction = if seek_enabled {
        display_fraction(state, state.seek_drag)
    } else {
        display_fraction(state, None)
    };
    // Track bounds captured at prepaint (children[0] below) and read by
    // the mouse handlers from the same render's element tree.
    let bounds_slot: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    let prepaint_slot = Rc::clone(&bounds_slot);
    let down_slot = Rc::clone(&bounds_slot);
    let move_slot = Rc::clone(&bounds_slot);
    let up_slot = Rc::clone(&bounds_slot);
    let down_handler = on_command.clone();
    let move_handler = on_command.clone();
    let up_handler = on_command.clone();
    let up_out_handler = on_command.clone();
    let hover_handler = on_command.clone();
    let mut hit_div = div().w_full().py_2();
    if seek_enabled {
        hit_div = hit_div.cursor_pointer();
    }
    // `on_children_prepainted` is a `Div` method, so it is attached
    // before `.id()` makes the div stateful for `on_hover`.
    hit_div
        .on_children_prepainted(move |children, _window, _cx| {
            *prepaint_slot.borrow_mut() = children.first().copied();
        })
        .id(bar_id)
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                if !seek_enabled {
                    return;
                }
                let frac = track_fraction(&down_slot, event.position.x);
                down_handler(
                    PlayerCommand::SeekDrag(SeekDragEvent::Down(frac)),
                    window,
                    cx,
                );
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            // `on_mouse_move` fires bubble-phase over the hit area only;
            // leaving the area mid-drag stops these and cancels via
            // `on_hover` below instead.
            if !event.dragging() {
                // Clear a stale drag whose release was never delivered
                // (e.g. released outside the window); no-op normally.
                move_handler(PlayerCommand::SeekDrag(SeekDragEvent::Cancel), window, cx);
                return;
            }
            let frac = track_fraction(&move_slot, event.position.x);
            move_handler(
                PlayerCommand::SeekDrag(SeekDragEvent::Move(frac)),
                window,
                cx,
            );
        })
        .on_mouse_up(
            MouseButton::Left,
            move |event: &MouseUpEvent, window, cx| {
                let frac = track_fraction(&up_slot, event.position.x);
                up_handler(PlayerCommand::SeekDrag(SeekDragEvent::Up(frac)), window, cx);
            },
        )
        .on_mouse_up_out(
            MouseButton::Left,
            // Released outside the hit area: cancel, never commit.
            move |_event: &MouseUpEvent, window, cx| {
                up_out_handler(PlayerCommand::SeekDrag(SeekDragEvent::Cancel), window, cx);
            },
        )
        .on_hover(move |hovered: &bool, window, cx| {
            // Left the hit area mid-drag: revert the preview.
            if !*hovered {
                hover_handler(PlayerCommand::SeekDrag(SeekDragEvent::Cancel), window, cx);
            }
        })
        .child(seek_track(state, fraction, cx))
}

/// The visible track inside the seek hit area: border-token bar with a primary
/// fill sized to `fraction` (elapsed, or the drag preview while scrubbing),
/// plus chapter ticks (issue #67) — thin foreground marks at each
/// probed chapter start strictly inside the track. No chapters
/// (the common case) renders exactly the pre-#67 track. The mini
/// seek bar shares this track, so it shows the same ticks.
#[allow(
    clippy::cast_possible_truncation,
    reason = "tick position is a relative-width fraction; precision is irrelevant"
)]
fn seek_track(state: &PlayerUiState, fraction: f32, cx: &mut App) -> impl IntoElement {
    let mut track = div()
        .relative()
        .w_full()
        .h_1p5()
        .rounded_full()
        // Remainder uses the border token, not muted: in this theme
        // muted equals the secondary bar background (#17191F, theme.rs),
        // which would make the unfilled track invisible against the bar.
        .bg(cx.theme().border)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(fraction))
                .rounded_full()
                .bg(cx.theme().primary),
        );
    if seek_controls_enabled(state) {
        for chapter in &state.chapters {
            let tick = (chapter.start_secs / state.duration_secs) as f32;
            if tick > 0.0 && tick < 1.0 {
                track = track.child(
                    div()
                        .absolute()
                        .left(relative(tick))
                        .top_0()
                        .h_full()
                        .w(px(2.))
                        .bg(cx.theme().foreground),
                );
            }
        }
    }
    track
}

/// Centered material for the video area when the format cannot embed.
fn not_embeddable(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let body = state.embed_note.clone().unwrap_or_else(|| {
        "This format can't be played in the embedded player. \
         Open it in your external player instead."
            .to_string()
    });
    let handler = on_command.clone();
    let mut panel = v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .p_6()
        .child(empty_state_with_icon(
            "This title can't be embedded",
            &body,
            IconName::MonitorX,
            None,
            cx,
        ));
    // The external offer exists only where the mode allows fallback
    // (`external_allowed`) and a genuine failure was latched
    // (`fallback_reason` set by the shell) — Integrated-only mode
    // shows the explanation with no VLC button anywhere.
    if state.external_allowed && state.fallback_reason.is_some() {
        panel = panel.child(
            Button::new("player-open-external-embed")
                .primary()
                .icon(IconName::ExternalLink)
                .label("OPEN IN EXTERNAL PLAYER")
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::OpenExternal, window, cx);
                }),
        );
    }
    div().absolute().inset_0().child(panel)
}

/// Centered panel for a temporary loading failure: the media itself
/// is not claimed unsupported, so the offer is Retry ([`PlayerCommand::Retry`]),
/// not the external player. Mirrors [`not_embeddable`]'s layout; the
/// transport bar stays visible underneath (see [`render`]).
fn temporary_error_panel(note: &str, on_command: &PlayerHandler, cx: &mut App) -> impl IntoElement {
    let handler = on_command.clone();
    div().absolute().inset_0().child(
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .child(empty_state("The stream is having trouble", note, cx))
            .child(
                Button::new("player-retry")
                    .primary()
                    .icon(IconName::RotateCw)
                    .label("TRY AGAIN")
                    .on_click(move |_, window, cx| {
                        handler(PlayerCommand::Retry, window, cx);
                    }),
            ),
    )
}

/// Centered buffering indicator over the video area.
fn buffering_indicator(cx: &mut App) -> impl IntoElement {
    div().absolute().inset_0().child(
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(Spinner::new())
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Buffering…"),
            ),
    )
}

/// Up-Next countdown card (issue #67): a layout row above the
/// transport bar (never over the native video surface, which would
/// occlude it). Cancel dismisses without playing; Play now skips the
/// rest of the countdown. Esc dismisses via the shell's Escape arm.
fn up_next_card(card: &UpNextCard, on_command: &PlayerHandler, cx: &mut App) -> impl IntoElement {
    let cancel_handler = on_command.clone();
    let play_handler = on_command.clone();
    h_flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_2()
        .bg(cx.theme().secondary)
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .line_clamp(1)
                .child(up_next_label(card)),
        )
        .child(
            Button::new("player-up-next-cancel")
                .ghost()
                .small()
                .label("CANCEL")
                .tooltip("Don't play the next episode")
                .on_click(move |_, window, cx| {
                    cancel_handler(PlayerCommand::CancelUpNext, window, cx);
                }),
        )
        .child(
            Button::new("player-up-next-play-now")
                .primary()
                .small()
                .label("PLAY NOW")
                .tooltip("Play the next episode now")
                .on_click(move |_, window, cx| {
                    play_handler(PlayerCommand::PlayUpNextNow, window, cx);
                }),
        )
}

/// Subtitle cluster (empty unless this play has a track): CC
/// toggle, −/+ delay in 0.5s steps with the current offset label,
/// and the size-cycle button. Delay/size apply only while subtitles
/// are shown.
fn subtitle_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    if !state.subtitle_available {
        return Vec::new();
    }
    let transport_enabled = state.can_embed;
    let enabled = state.subtitles_enabled;
    let at_min = state.subtitle_offset_secs <= -SUBTITLE_OFFSET_MAX_SECS;
    let at_max = state.subtitle_offset_secs >= SUBTITLE_OFFSET_MAX_SECS;
    let toggle_handler = on_command.clone();
    let earlier_handler = on_command.clone();
    let later_handler = on_command.clone();
    let size_handler = on_command.clone();
    // CC on-state (issue #80 B7f, B6 A12): `.selected(true)` is the
    // crate's pressed-style API (rail precedent in
    // `components/sidebar.rs`); the instance `text_color(primary)`
    // refinement replays inside the selected style (pinned
    // gpui-component `button.rs` render), so the on-state reads amber
    // text on the selected fill. `.toggled(enabled)` carries the
    // pressed state to assistive tech (`aria_toggled`), and the
    // accessibility name states on/off dynamically; the tooltip
    // keeps its longer action wording.
    let cc_enabled = enabled;
    let primary = cx.theme().primary;
    let mut cc_button = Button::new("player-toggle-subtitles")
        .ghost()
        .small()
        .label("CC")
        .selected(cc_enabled)
        .toggled(cc_enabled)
        .tooltip(if enabled {
            "Subtitles on — hide them"
        } else {
            "Subtitles off — show them"
        })
        .accessibility_label(if enabled {
            "Subtitles on"
        } else {
            "Subtitles off"
        })
        .disabled(!transport_enabled)
        .on_click(move |_, window, cx| {
            toggle_handler(PlayerCommand::ToggleSubtitles, window, cx);
        });
    if cc_enabled {
        cc_button = cc_button.text_color(primary);
    }
    vec![
        cc_button.into_any_element(),
        Button::new("player-sub-offset-earlier")
            .ghost()
            .small()
            .icon(IconName::Minus)
            .tooltip("Subtitles earlier (0.5s)")
            .disabled(!transport_enabled || !enabled || at_min)
            .on_click(move |_, window, cx| {
                earlier_handler(
                    PlayerCommand::AdjustSubtitleOffset(-SUBTITLE_OFFSET_STEP_SECS),
                    window,
                    cx,
                );
            })
            .into_any_element(),
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(format_subtitle_offset(state.subtitle_offset_secs))
            .into_any_element(),
        Button::new("player-sub-offset-later")
            .ghost()
            .small()
            .icon(IconName::Plus)
            .tooltip("Subtitles later (0.5s)")
            .disabled(!transport_enabled || !enabled || at_max)
            .on_click(move |_, window, cx| {
                later_handler(
                    PlayerCommand::AdjustSubtitleOffset(SUBTITLE_OFFSET_STEP_SECS),
                    window,
                    cx,
                );
            })
            .into_any_element(),
        Button::new("player-sub-size")
            .ghost()
            .small()
            .label(format!("{}%", state.subtitle_size_percent))
            .tooltip("Subtitle size")
            .disabled(!transport_enabled || !enabled)
            .on_click(move |_, window, cx| {
                size_handler(PlayerCommand::CycleSubtitleSize, window, cx);
            })
            .into_any_element(),
    ]
}

/// Chapter cluster (issue #67): prev/next chapter (targets computed
/// from the current position by the pure nav fns, like the ±10s
/// buttons) and the list toggle. Empty unless the shell probed
/// chapters for this play — no chapters, no buttons, ever.
fn chapter_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    if state.chapters.is_empty() {
        return Vec::new();
    }
    let transport_enabled = state.can_embed;
    let prev_target = prev_chapter_target(&state.chapters, state.position_secs);
    let next_target = next_chapter_target(&state.chapters, state.position_secs);
    let prev_handler = on_command.clone();
    let next_handler = on_command.clone();
    let toggle_handler = on_command.clone();
    vec![
        Button::new("player-prev-chapter")
            .ghost()
            .small()
            .label("PREV CHAPTER")
            .tooltip("Previous chapter")
            .disabled(!transport_enabled || prev_target.is_none())
            .on_click(move |_, window, cx| {
                if let Some(target) = prev_target {
                    prev_handler(PlayerCommand::SeekTo(target), window, cx);
                }
            })
            .into_any_element(),
        Button::new("player-next-chapter")
            .ghost()
            .small()
            .label("NEXT CHAPTER")
            .tooltip("Next chapter")
            .disabled(!transport_enabled || next_target.is_none())
            .on_click(move |_, window, cx| {
                if let Some(target) = next_target {
                    next_handler(PlayerCommand::SeekTo(target), window, cx);
                }
            })
            .into_any_element(),
        Button::new("player-toggle-chapters")
            .ghost()
            .small()
            .label(if state.show_chapters {
                "HIDE CHAPTERS"
            } else {
                "CHAPTERS"
            })
            .tooltip("Chapter list")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                toggle_handler(PlayerCommand::ToggleChapterList, window, cx);
            })
            .into_any_element(),
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(format!("{} chapters", state.chapters.len()))
            .into_any_element(),
    ]
}

/// Chapter list row (issue #67): one button per probed chapter
/// (start clock + title, current chapter marked), click seeks.
/// Scrolls internally so a long chapter list cannot push the
/// transport bar off-screen. Only called with chapters present.
fn chapter_list(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let current = current_chapter_index(&state.chapters, state.position_secs);
    let mut list = v_flex().gap_1().px_4().py_2();
    for (index, chapter) in state.chapters.iter().enumerate() {
        let handler = on_command.clone();
        let start = chapter.start_secs;
        let marker = if current == Some(index) { "• " } else { "" };
        list = list.child(
            Button::new(format!("player-chapter-{index}"))
                .ghost()
                .small()
                .label(format!(
                    "{marker}{}  {}",
                    format_clock(start),
                    chapter.title
                ))
                .tooltip("Seek to this chapter")
                .disabled(!state.can_embed)
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::SeekTo(start), window, cx);
                }),
        );
    }
    div()
        .id("player-chapter-list")
        .max_h(px(160.))
        .overflow_scroll()
        .bg(cx.theme().secondary)
        .border_t_1()
        .border_color(cx.theme().border)
        .child(list)
        .text_color(cx.theme().foreground)
}

/// A–B loop cluster (issue #67): Set A / Set B at the current
/// position, the honest status label (`Loop A–B …` only when both
/// markers form a valid range; the unset side named otherwise),
/// and Clear (disabled until a marker exists — never a fake
/// control). Works on any embedded source: the bridge repeats the
/// range on `timeupdate`.
fn loop_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let set_a_handler = on_command.clone();
    let set_b_handler = on_command.clone();
    let clear_handler = on_command.clone();
    let mut controls = vec![
        Button::new("player-loop-set-a")
            .ghost()
            .small()
            .label("SET A")
            .tooltip("Set loop start at the current position")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                set_a_handler(PlayerCommand::SetLoopA, window, cx);
            })
            .into_any_element(),
        Button::new("player-loop-set-b")
            .ghost()
            .small()
            .label("SET B")
            .tooltip("Set loop end at the current position")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                set_b_handler(PlayerCommand::SetLoopB, window, cx);
            })
            .into_any_element(),
    ];
    let status = match (state.loop_a, state.loop_b) {
        (Some(a), Some(b)) => Some(format!("Loop A–B {}–{}", format_clock(a), format_clock(b))),
        (Some(a), None) => Some(format!("A {} · B unset", format_clock(a))),
        (None, Some(b)) => Some(format!("A unset · B {}", format_clock(b))),
        (None, None) => None,
    };
    if let Some(status) = status {
        controls.push(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(status)
                .into_any_element(),
        );
    }
    controls.push(
        Button::new("player-loop-clear")
            .ghost()
            .small()
            .label("CLEAR LOOP")
            .tooltip("Clear the A–B loop points")
            .disabled(!transport_enabled || (state.loop_a.is_none() && state.loop_b.is_none()))
            .on_click(move |_, window, cx| {
                clear_handler(PlayerCommand::ClearLoop, window, cx);
            })
            .into_any_element(),
    );
    controls
}

/// Always-visible transport bar: seek track, times, title, and controls.
/// The buttons row wraps (`flex_wrap`) instead of overflowing when
/// every cluster is present (approved V3 auto-height wrap): the seek
/// row and any chapter-list row stay where they are, and the bar
/// grows to its natural wrapped height (see [`CONTROL_BAR_HEIGHT`]).
fn control_bar(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    // Solid near-black band (issue #80 B7f, B6 A11): layout bar, not
    // an overlay — the native WebView occludes GPUI overlays. Token
    // `PLAYER_BAR_SCRIM` from B7a; seek row, chapter list and the
    // `flex_wrap` button row keep their positions unchanged.
    let mut bar = v_flex()
        .gap_2()
        .px_4()
        .py_3()
        .bg(rgb(PLAYER_BAR_SCRIM))
        .border_t_1()
        .border_color(cx.theme().border)
        .child(seek_bar(state, on_command, cx));
    if let Some(note) = &state.subtitle_note {
        bar = bar.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(note.clone()),
        );
    }
    if state.show_chapters && !state.chapters.is_empty() {
        bar = bar.child(chapter_list(state, on_command, cx));
    }
    bar.child(
        h_flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .children(transport_controls(state, on_command, cx))
            .children(subtitle_controls(state, on_command, cx))
            .children(playback_controls(state, on_command, cx))
            .children(chapter_controls(state, on_command, cx))
            .children(loop_controls(state, on_command, cx))
            .children(right_controls(state, on_command, cx)),
    )
}

/// Back, play/pause, ±10s seek, times, and the (flexible) title. The
/// in-bar Back duplicates the video overlay Back because a native
/// WebView surface occludes GPUI overlays on Windows.
fn transport_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let seek_enabled = seek_controls_enabled(state);
    let back_handler = on_command.clone();
    let play_handler = on_command.clone();
    let seek_back_handler = on_command.clone();
    let seek_forward_handler = on_command.clone();
    let seek_back = seek_target(state.position_secs, -10.0, state.duration_secs);
    let seek_forward = seek_target(state.position_secs, 10.0, state.duration_secs);

    let mut controls = vec![
        Button::new("player-back-bar")
            .ghost()
            .small()
            .icon(IconName::ArrowLeft)
            .label("BACK")
            .on_click(move |_, window, cx| {
                back_handler(PlayerCommand::Back, window, cx);
            })
            .into_any_element(),
        Button::new("player-toggle-play")
            .primary()
            .small()
            .icon(if state.playing {
                IconName::Pause
            } else {
                IconName::Play
            })
            .label(if state.playing { "PAUSE" } else { "PLAY" })
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                play_handler(PlayerCommand::TogglePlay, window, cx);
            })
            .into_any_element(),
        Button::new("player-seek-back")
            .ghost()
            .small()
            .icon(IconName::RotateCcw)
            .tooltip("Back 10 seconds")
            .disabled(!seek_enabled)
            .on_click(move |_, window, cx| {
                seek_back_handler(PlayerCommand::SeekTo(seek_back), window, cx);
            })
            .into_any_element(),
        Button::new("player-seek-forward")
            .ghost()
            .small()
            .icon(IconName::RotateCw)
            .tooltip("Forward 10 seconds")
            .disabled(!seek_enabled)
            .on_click(move |_, window, cx| {
                seek_forward_handler(PlayerCommand::SeekTo(seek_forward), window, cx);
            })
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().foreground)
            .child(format_clock(display_position_secs(state, state.seek_drag)))
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("/")
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(format_clock(state.duration_secs))
            .into_any_element(),
        div()
            .flex_1()
            .min_w_0()
            .text_sm()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .line_clamp(1)
            .child(state.title.clone())
            .into_any_element(),
    ];
    // Episode navigation (issue #36): Back, Prev?, Play, Next?, …
    let mut nav = episode_nav_buttons(state, on_command).into_iter();
    if state.has_prev_episode {
        if let Some(button) = nav.next() {
            controls.insert(1, button);
        }
    }
    if state.has_next_episode {
        let at = if state.has_prev_episode { 3 } else { 2 };
        if let Some(button) = nav.next() {
            controls.insert(at, button);
        }
    }
    controls
}

/// Prev/Next episode buttons (issue #36), in that order and each only
/// when the shell verified that neighbour (`has_*` seeded at session
/// start from the verified episode list); unknown neighbours hide
/// the buttons entirely — never guessed.
fn episode_nav_buttons(state: &PlayerUiState, on_command: &PlayerHandler) -> Vec<AnyElement> {
    let mut buttons = Vec::new();
    if state.has_prev_episode {
        let handler = on_command.clone();
        buttons.push(
            Button::new("player-prev-episode")
                .ghost()
                .small()
                .label("PREV")
                .tooltip("Previous episode (p)")
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::PrevEpisode, window, cx);
                })
                .into_any_element(),
        );
    }
    if state.has_next_episode {
        let handler = on_command.clone();
        buttons.push(
            Button::new("player-next-episode")
                .ghost()
                .small()
                .label("NEXT")
                .tooltip("Next episode (n)")
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::NextEpisode, window, cx);
                })
                .into_any_element(),
        );
    }
    buttons
}

/// Speed-cycle button (always, showing the current rate) and the
/// audio-track cycle button (only when the bridge reported more than
/// one audio track; hidden when the count is unknown — WebKitGTK may
/// not expose `audioTracks` at all).
fn playback_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    _cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let speed_handler = on_command.clone();
    let audio_handler = on_command.clone();
    let mut controls = vec![Button::new("player-cycle-speed")
        .ghost()
        .small()
        .label(format_speed_label(state.speed))
        .tooltip("Playback speed (comma/period keys)")
        .disabled(!transport_enabled)
        .on_click(move |_, window, cx| {
            speed_handler(PlayerCommand::CycleSpeed, window, cx);
        })
        .into_any_element()];
    if let Some(label) = format_audio_track_label(state.audio_track_count, state.audio_active) {
        controls.push(
            Button::new("player-cycle-audio-track")
                .ghost()
                .small()
                .label(label.to_uppercase())
                .tooltip("Audio track")
                .disabled(!transport_enabled)
                .on_click(move |_, window, cx| {
                    audio_handler(PlayerCommand::CycleAudioTrack, window, cx);
                })
                .into_any_element(),
        );
    }
    controls
}

/// Volume cluster, external-player shortcut, and fullscreen.
fn right_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let volume = clamp_volume(state.volume);
    let volume_down_handler = on_command.clone();
    let mute_handler = on_command.clone();
    let volume_up_handler = on_command.clone();
    let external_handler = on_command.clone();
    let fullscreen_handler = on_command.clone();
    let volume_down = clamp_volume(volume - 0.1);
    let volume_up = clamp_volume(volume + 0.1);
    let volume_label = if state.muted {
        "Muted".to_string()
    } else {
        format!("{:.0}%", volume * 100.0)
    };

    let mut controls = vec![
        Button::new("player-volume-down")
            .ghost()
            .small()
            .icon(IconName::Minus)
            .tooltip("Volume down (Down arrow)")
            .disabled(!transport_enabled || volume <= 0.0)
            .on_click(move |_, window, cx| {
                volume_down_handler(PlayerCommand::SetVolume(volume_down), window, cx);
            })
            .into_any_element(),
        Button::new("player-toggle-mute")
            .ghost()
            .small()
            .icon(volume_icon(volume, state.muted))
            .tooltip(if state.muted { "Unmute" } else { "Mute" })
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                mute_handler(PlayerCommand::ToggleMute, window, cx);
            })
            .into_any_element(),
        Button::new("player-volume-up")
            .ghost()
            .small()
            .icon(IconName::Plus)
            .tooltip("Volume up (Up arrow)")
            .disabled(!transport_enabled || volume >= 1.0)
            .on_click(move |_, window, cx| {
                volume_up_handler(PlayerCommand::SetVolume(volume_up), window, cx);
            })
            .into_any_element(),
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(volume_label)
            .into_any_element(),
        Button::new("player-fullscreen")
            .ghost()
            .small()
            .icon(IconName::Maximize)
            .tooltip("Fullscreen")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                fullscreen_handler(PlayerCommand::Fullscreen, window, cx);
            })
            .into_any_element(),
    ];
    // Manual external escape hatch: present only where fallback is
    // allowed (hidden entirely in Integrated-player-only mode). It
    // stays available during successful integrated playback in
    // fallback mode as a user choice; automatic fallback happens
    // only via the failure offer panel.
    if state.external_allowed {
        controls.insert(
            controls.len() - 1,
            Button::new("player-open-external")
                .ghost()
                .small()
                .icon(IconName::ExternalLink)
                .label("OPEN IN EXTERNAL PLAYER")
                .on_click(move |_, window, cx| {
                    external_handler(PlayerCommand::OpenExternal, window, cx);
                })
                .into_any_element(),
        );
    }
    controls
}

/// Render the embedded player: full-height video area (Back overlay,
/// buffering spinner, or the not-embeddable empty state) over the transport
/// bar. `video_slot` is the integrator's surface element, used as given.
pub fn render(
    state: &PlayerUiState,
    video_slot: AnyElement,
    on_command: PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let back_handler = on_command.clone();
    let mut video = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .bg(cx.theme().background);
    if state.can_embed {
        video = video.child(video_slot);
        if let Some(note) = &state.error_note {
            // Temporary failure takes precedence over the spinner:
            // buffering is cleared when the note is set, but guard
            // anyway so the Retry panel is never hidden behind it.
            video = video.child(temporary_error_panel(note, &on_command, cx));
        } else if state.buffering {
            video = video.child(buffering_indicator(cx));
        }
    } else {
        // Keep the WebView entity mounted (zero-size, hidden) even on
        // the failure/offer page: gpui-webview prepaints it with empty
        // bounds, which hides the native surface while preserving the
        // loaded document — an element omitted from the tree would
        // leave its last native bounds on screen (Windows). See
        // `render_mini` and the shell's mount invariant (issue #34).
        video = video.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .w(px(0.))
                .h(px(0.))
                .overflow_hidden()
                .child(video_slot),
        );
        video = video.child(not_embeddable(state, &on_command, cx));
    }
    let chrome = state.chrome_progress.clamp(0.0, 1.0);
    if chrome > 0.0 {
        // Scrim behind the ghost Back button (T9f): a translucent
        // background fill so the button stays legible over bright video
        // frames. `Hsla::alpha` is gpui-pre 0.3.16 `color.rs:667`;
        // the theme background token is an Hsla, so this sets its
        // alpha absolutely (crate code uses the sibling
        // `.opacity(..)` multiplier idiom on theme tokens).
        video = video.child(
            div().absolute().top_4().left_4().opacity(chrome).child(
                div()
                    .rounded_lg()
                    .bg(cx.theme().background.alpha(0.7))
                    .child(
                        Button::new("player-back")
                            .ghost()
                            .icon(IconName::ArrowLeft)
                            .label("BACK")
                            .on_click(move |_, window, cx| {
                                back_handler(PlayerCommand::Back, window, cx);
                            }),
                    ),
            ),
        );
    }

    let mut page = v_flex()
        .flex_1()
        .h_full()
        .min_h_0()
        .w_full()
        .bg(cx.theme().background)
        .child(video);
    if let Some(card) = &state.up_next {
        page = page.child(up_next_card(card, &on_command, cx));
    }
    if chrome >= 1.0 {
        page = page.child(control_bar(state, &on_command, cx));
    } else if chrome > 0.0 {
        // Mid-animation: shrink + fade the bar so the video grows
        // smoothly into the freed space instead of jumping.
        page = page.child(
            div()
                .h(px(chrome * CONTROL_BAR_HEIGHT))
                .overflow_hidden()
                .opacity(chrome)
                .child(control_bar(state, &on_command, cx)),
        );
    }
    page
}

/// Reference height of the transport control bar in pixels, measured
/// from the approved `figma/redesign/player.svg` frame at 1280px wide
/// (bar rect y790 h110: `py_3` 24 + seek hit 22 + gap 8 + two 24px
/// button rows with an 8px gap). Used only to scale the mid-fade
/// collapse in [`render`] (height = chrome × this reference, overflow
/// hidden): at chrome >= 1 the bar renders at its natural wrapped
/// height, unclipped. No measured-height animation is attempted (no
/// GPUI measure API is assumed), so a wrapped bar taller than this
/// reference clips during the fade until fully shown.
const CONTROL_BAR_HEIGHT: f32 = 110.0;

/// Mini-player video box size (issue #34): 16:9 at 320×180. The
/// embed page's video fills its viewport, so the wry surface simply
/// re-renders smaller when gpui-webview prepaints these bounds.
const MINI_VIDEO_WIDTH: f32 = 320.0;
const MINI_VIDEO_HEIGHT: f32 = 180.0;

/// Render the mini-player strip (issue #34): the live video surface
/// at mini size beside a compact transport (poster/title, seek bar
/// (issue #67), play-pause, ±10s, episode neighbours when verified,
/// Expand, Close). Shares the full player's [`PlayerUiState`] and
/// [`PlayerCommand`] surface — no second player state.
///
/// Layout rule (gpui-webview 0.13.0): without window composition the
/// native view covers GPUI content *inside its bounds* (and on
/// Windows can only clip to them), so no GPUI control may overlap
/// the video box. The transport therefore sits beside the surface,
/// never over it — the same reason the full player's Back is
/// duplicated in its bar. Fullscreen is deliberately not offered
/// here: the shell's OS-fullscreen layout is Player-page-only, so
/// Expand (then Fullscreen there) is the path.
pub fn render_mini(
    state: &PlayerUiState,
    poster_path: Option<&std::path::Path>,
    video_slot: AnyElement,
    on_command: PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .items_stretch()
        .bg(cx.theme().secondary)
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .relative()
                .flex_shrink_0()
                .w(px(MINI_VIDEO_WIDTH))
                .h(px(MINI_VIDEO_HEIGHT))
                .overflow_hidden()
                .bg(cx.theme().background)
                .child(video_slot),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .justify_center()
                .gap_2()
                .px_4()
                .py_3()
                .child(mini_title_row(state, poster_path, &on_command, cx))
                // Mini seek bar (issue #67): the full player's
                // click-to-seek + drag reducer on the same session
                // (no remount/reload), under its own element id.
                .child(seek_bar_with_id(state, &on_command, cx, "mini-seek-bar"))
                .child(mini_transport_row(state, &on_command, cx)),
        )
}

/// Mini title row: poster thumbnail (when the played media has
/// cached artwork), the title, and the Close (stop) button.
fn mini_title_row(
    state: &PlayerUiState,
    poster_path: Option<&std::path::Path>,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let close_handler = on_command.clone();
    let mut title_row = h_flex().items_center().gap_2();
    if let Some(path) = poster_path {
        title_row = title_row.child(
            gpui_kit::img(path.to_path_buf())
                .w(px(28.))
                .h(px(42.))
                .rounded_sm()
                .object_fit(gpui_kit::ObjectFit::Cover)
                .flex_shrink_0(),
        );
    }
    title_row = title_row
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .line_clamp(1)
                .child(state.title.clone()),
        )
        .child(
            Button::new("mini-player-close")
                .ghost()
                .small()
                .icon(IconName::X)
                .tooltip("Stop playback and close mini-player")
                .on_click(move |_, window, cx| {
                    close_handler(PlayerCommand::Close, window, cx);
                }),
        );
    title_row
}

/// Mini transport row: play/pause, ±10s, times, verified episode
/// neighbours, buffering note, and Expand. Mirrors the full
/// player's disabled rules (`can_embed`, known duration).
fn mini_transport_row(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let transport_enabled = state.can_embed;
    let seek_enabled = seek_controls_enabled(state);
    let seek_back = seek_target(state.position_secs, -10.0, state.duration_secs);
    let seek_forward = seek_target(state.position_secs, 10.0, state.duration_secs);
    let play_handler = on_command.clone();
    let seek_back_handler = on_command.clone();
    let seek_forward_handler = on_command.clone();
    let expand_handler = on_command.clone();

    let mut transport_row = h_flex().items_center().gap_2().children(vec![
        Button::new("mini-toggle-play")
            .primary()
            .small()
            .icon(if state.playing {
                IconName::Pause
            } else {
                IconName::Play
            })
            .label(if state.playing { "PAUSE" } else { "PLAY" })
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                play_handler(PlayerCommand::TogglePlay, window, cx);
            })
            .into_any_element(),
        Button::new("mini-seek-back")
            .ghost()
            .small()
            .icon(IconName::RotateCcw)
            .tooltip("Back 10 seconds")
            .disabled(!seek_enabled)
            .on_click(move |_, window, cx| {
                seek_back_handler(PlayerCommand::SeekTo(seek_back), window, cx);
            })
            .into_any_element(),
        Button::new("mini-seek-forward")
            .ghost()
            .small()
            .icon(IconName::RotateCw)
            .tooltip("Forward 10 seconds")
            .disabled(!seek_enabled)
            .on_click(move |_, window, cx| {
                seek_forward_handler(PlayerCommand::SeekTo(seek_forward), window, cx);
            })
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().foreground)
            .child(format_clock(display_position_secs(state, state.seek_drag)))
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("/")
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(format_clock(state.duration_secs))
            .into_any_element(),
    ]);
    // Verified episode neighbours (same rule as the full player:
    // shown only when the shell verified them, never guessed).
    transport_row = transport_row.children(episode_nav_buttons(state, on_command));
    if state.buffering {
        transport_row = transport_row.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Buffering…"),
        );
    }
    transport_row = transport_row.child(div().flex_1().min_w_0()).child(
        Button::new("mini-player-expand")
            .ghost()
            .small()
            .icon(IconName::Maximize)
            .label("EXPAND")
            .tooltip("Open the full player")
            .on_click(move |_, window, cx| {
                expand_handler(PlayerCommand::Expand, window, cx);
            }),
    );
    transport_row
}

#[cfg(test)]
mod tests {
    use super::{
        display_fraction, display_position_secs, format_clock, reduce_seek_drag, seek_fraction,
        seek_target_for_fraction, PlayerUiState, SeekDragEvent, SeekDragOutcome, SeekDragState,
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
        use super::{up_next_label, PlayerCommand, UpNextCard};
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
        use super::{next_chapter_target, prev_chapter_target, ChapterUi};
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
