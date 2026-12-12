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
//! new shell-side plumbing beyond this page's DTO. The seek bar is therefore
//! a display-only track (a fill `div` sized with `gpui_kit::relative(frac)`,
//! verified: `pub const fn relative(fraction: f32) -> DefiniteLength` in
//! `gpui-pre-0.3.16/src/geometry.rs:3818`, and `.max_w(relative(..))` is used
//! the same way in gpui-component's `bubble.rs:134`), and seeking is offered
//! through keyboard-focusable −10s/+10s `Button`s that emit
//! `PlayerCommand::SeekTo`. Volume follows the same pattern (mute toggle plus
//! −/+ `Button`s emitting `PlayerCommand::SetVolume`): media controls stay
//! `Button`s, never clickable `div`s. If the shell later owns
//! `SliderState` entities and subscriptions, a real `Slider` can replace the
//! track without changing the [`PlayerCommand`] surface.
//!
//! The video area uses the theme `background` token (the closest theme-side
//! surface to black; the theme color set has no black token), so the Back
//! overlay and buffering label keep theme contrast in both light and dark
//! themes, and the control bar sits on the `secondary` token.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex, StyledExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    div, relative, AnyElement, App, IntoElement, ParentElement as _, Styled as _, Window,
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
    /// Open the current media in the external player.
    OpenExternal,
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

/// Display-only seek track: muted bar with a primary fill sized to the
/// elapsed fraction (see module docs for why this is not a `Slider`).
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "elapsed fraction for a relative-width fill; precision is irrelevant"
)]
fn seek_bar(state: &PlayerUiState, cx: &mut App) -> impl IntoElement {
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
    div().absolute().inset_0().child(
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .child(empty_state("This title can't be embedded", &body, cx))
            .child(
                Button::new("player-open-external-embed")
                    .primary()
                    .icon(IconName::ExternalLink)
                    .label("Open in external player")
                    .on_click(move |_, window, cx| {
                        handler(PlayerCommand::OpenExternal, window, cx);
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
        .child(seek_bar(state, cx))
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

    vec![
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
        Button::new("player-open-external")
            .ghost()
            .small()
            .icon(IconName::ExternalLink)
            .label("Open in external player")
            .on_click(move |_, window, cx| {
                external_handler(PlayerCommand::OpenExternal, window, cx);
            })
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
    ]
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
        if state.buffering {
            video = video.child(buffering_indicator(cx));
        }
    } else {
        video = video.child(not_embeddable(state, &on_command, cx));
    }
    video = video.child(
        div().absolute().top_4().left_4().child(
            Button::new("player-back")
                .ghost()
                .icon(IconName::ArrowLeft)
                .label("Back")
                .on_click(move |_, window, cx| {
                    back_handler(PlayerCommand::Back, window, cx);
                }),
        ),
    );

    v_flex()
        .flex_1()
        .h_full()
        .min_h_0()
        .w_full()
        .bg(cx.theme().background)
        .child(video)
        .child(control_bar(state, &on_command, cx))
}

#[cfg(test)]
mod tests {
    use super::format_clock;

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
    fn clock_clamps_unusable_input_to_zero() {
        assert_eq!(format_clock(-1.0), "0:00");
        assert_eq!(format_clock(f64::NAN), "0:00");
        assert_eq!(format_clock(f64::INFINITY), "0:00");
        assert_eq!(format_clock(f64::NEG_INFINITY), "0:00");
    }
}
