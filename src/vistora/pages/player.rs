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
//! the same way in gpui-component's `bubble.rs:134`) is clickable-to-seek —
//! an outer hit-area `div` captures the track's bounds in
//! `Div::on_children_prepainted` and turns a left `on_mouse_down` into a
//! [`PlayerCommand::SeekTo`] at the clicked fraction. Drag-scrubbing is
//! still not implemented (it needs retained pointer/`SliderState` plumbing),
//! and precise seeking is still offered through keyboard-focusable
//! −10s/+10s `Button`s emitting `PlayerCommand::SeekTo`. Volume follows the
//! button-only pattern (mute toggle plus −/+ `Button`s emitting
//! `PlayerCommand::SetVolume`). If the shell later owns `SliderState`
//! entities and subscriptions, a real `Slider` (with drag) can replace the
//! track without changing the [`PlayerCommand`] surface.
//!
//! The video area uses the theme `background` token (the closest theme-side
//! surface to black; the theme color set has no black token), so the Back
//! overlay and buffering label keep theme contrast in both light and dark
//! themes, and the control bar sits on the `secondary` token.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, StyledExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, px, relative, AnyElement, App, Bounds, InteractiveElement as _, IntoElement, MouseButton,
    MouseDownEvent, ParentElement as _, Pixels, Styled as _, Window,
};

use crate::vistora::components::states::empty_state;

/// Key context the shell binds player actions under (see module docs).
pub const PLAYER_CONTEXT: &str = "VistoraPlayer";

/// Transport command emitted by the player controls (shell executes it).
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerCommand {
    /// Play when paused, pause when playing.
    TogglePlay,
    /// Seek to this absolute position, in seconds.
    SeekTo(f64),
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
}

/// Callback invoked for every [`PlayerCommand`] (owned by the shell).
pub type PlayerHandler = Rc<dyn Fn(PlayerCommand, &mut Window, &mut App)>;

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
        }
    }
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

/// Absolute seek target (seconds) at `frac` of a `duration_secs` media.
/// `None` when the duration is non-finite/non-positive or `frac` is
/// non-finite; the result clamps to `[0.0, duration_secs]`.
fn seek_target_for_fraction(frac: f32, duration_secs: f64) -> Option<f64> {
    if !frac.is_finite() || !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    Some((f64::from(frac) * duration_secs).clamp(0.0, duration_secs))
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

/// Clickable-to-seek track: muted bar with a primary fill sized to the
/// elapsed fraction, inside a taller (`py_2`) hit area (see module docs
/// for why this is not a `Slider`, and why drag is not implemented).
/// A left click seeks to the clicked fraction; with an unknown/invalid
/// duration (or when embedding is unavailable, mirroring the ±10s
/// buttons) the click is a no-op.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "elapsed fraction for a relative-width fill; precision is irrelevant"
)]
fn seek_bar(state: &PlayerUiState, on_command: &PlayerHandler, cx: &mut App) -> impl IntoElement {
    let fraction = if state.duration_secs.is_finite() && state.duration_secs > 0.0 {
        let position = if state.position_secs.is_finite() {
            state.position_secs
        } else {
            0.0
        };
        (position / state.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let seek_enabled =
        state.can_embed && state.duration_secs.is_finite() && state.duration_secs > 0.0;
    let duration_secs = state.duration_secs;
    // Track bounds captured at prepaint (children[0] below) and read by
    // the mouse handler from the same render's element tree.
    let bounds_slot: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    let prepaint_slot = Rc::clone(&bounds_slot);
    let click_handler = on_command.clone();
    let mut hit_area = div().w_full().py_2();
    if seek_enabled {
        hit_area = hit_area.cursor_pointer();
    }
    hit_area
        .on_children_prepainted(move |children, _window, _cx| {
            *prepaint_slot.borrow_mut() = children.first().copied();
        })
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                if !seek_enabled {
                    return;
                }
                let Some(bounds) = *bounds_slot.borrow() else {
                    return;
                };
                let Some(frac) = seek_fraction(
                    f32::from(event.position.x),
                    f32::from(bounds.origin.x),
                    f32::from(bounds.size.width),
                ) else {
                    return;
                };
                if let Some(target) = seek_target_for_fraction(frac, duration_secs) {
                    click_handler(PlayerCommand::SeekTo(target), window, cx);
                }
            },
        )
        .child(
            div()
                .relative()
                .w_full()
                .h_1p5()
                .rounded_full()
                .bg(cx.theme().muted)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(relative(fraction))
                        .rounded_full()
                        .bg(cx.theme().primary),
                ),
        )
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
        .child(empty_state("This title can't be embedded", &body, cx));
    // The external offer exists only where the mode allows fallback
    // (`external_allowed`) and a genuine failure was latched
    // (`fallback_reason` set by the shell) — Integrated-only mode
    // shows the explanation with no VLC button anywhere.
    if state.external_allowed && state.fallback_reason.is_some() {
        panel = panel.child(
            Button::new("player-open-external-embed")
                .primary()
                .icon(IconName::ExternalLink)
                .label("Open in external player")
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
                    .label("Try again")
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

/// Always-visible transport bar: seek track, times, title, and controls.
fn control_bar(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    v_flex()
        .gap_2()
        .px_4()
        .py_3()
        .bg(cx.theme().secondary)
        .border_t_1()
        .border_color(cx.theme().border)
        .child(seek_bar(state, on_command, cx))
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .children(transport_controls(state, on_command, cx))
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
    let seek_enabled =
        transport_enabled && state.duration_secs.is_finite() && state.duration_secs > 0.0;
    let back_handler = on_command.clone();
    let play_handler = on_command.clone();
    let seek_back_handler = on_command.clone();
    let seek_forward_handler = on_command.clone();
    let seek_back = seek_target(state.position_secs, -10.0, state.duration_secs);
    let seek_forward = seek_target(state.position_secs, 10.0, state.duration_secs);

    vec![
        Button::new("player-back-bar")
            .ghost()
            .small()
            .icon(IconName::ArrowLeft)
            .label("Back")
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
            .label(if state.playing { "Pause" } else { "Play" })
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
            .child(format_clock(state.position_secs))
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
    ]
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
            .tooltip("Volume down")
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
            .tooltip("Volume up")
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
                .label("Open in external player")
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
        video = video.child(not_embeddable(state, &on_command, cx));
    }
    let chrome = state.chrome_progress.clamp(0.0, 1.0);
    if chrome > 0.0 {
        video = video.child(
            div().absolute().top_4().left_4().opacity(chrome).child(
                Button::new("player-back")
                    .ghost()
                    .icon(IconName::ArrowLeft)
                    .label("Back")
                    .on_click(move |_, window, cx| {
                        back_handler(PlayerCommand::Back, window, cx);
                    }),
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

/// Natural height of the transport control bar in pixels, used to
/// animate its collapse (height × progress, overflow hidden). A
/// little above the measured content height (seek track + button
/// row + padding) so nothing clips at progress 1.
const CONTROL_BAR_HEIGHT: f32 = 76.0;

#[cfg(test)]
mod tests {
    use super::{format_clock, seek_fraction, seek_target_for_fraction, PlayerUiState};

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
    fn clock_clamps_unusable_input_to_zero() {
        assert_eq!(format_clock(-1.0), "0:00");
        assert_eq!(format_clock(f64::NAN), "0:00");
        assert_eq!(format_clock(f64::INFINITY), "0:00");
        assert_eq!(format_clock(f64::NEG_INFINITY), "0:00");
    }
}
