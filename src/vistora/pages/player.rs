//! Embedded-player page: dumb always-visible transport bar over the video surface.
//! Renders [`PlayerUiState`], forwards interactions as [`PlayerCommand`] via
//! [`PlayerHandler`]; shell owns WebView, session, and key/action bindings
//! ([`PLAYER_CONTEXT`]).
//!
//! Seek is a custom drag track (not gpui-kit `Slider`, which `render` cannot
//! drive): the one active drag is the shell-owned [`PlayerUiState::seek_drag`]
//! slot, decided by `reduce_seek_drag`. Esc exits fullscreen only (or dismisses
//! Up-Next), never leaves the player — leaving is Back's job. Rationale for
//! the drag, surface colours, and shortcut layering: `docs/vistora-architecture.md`
//! ("Embedded playback").

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, Window, div, px};

use crate::vistora::state::player_ui_state::{PlayerCommand, PlayerUiState};

pub(crate) use super::player_mini::render_mini;

use super::player_controls::control_bar;
use super::player_panels::{
    buffering_indicator, not_embeddable, temporary_error_panel, up_next_card,
};

/// Key context the shell binds player actions under (see module docs).
pub(crate) const PLAYER_CONTEXT: &str = "VistoraPlayer";
/// Callback invoked for every [`PlayerCommand`] (owned by the shell).
pub(crate) type PlayerHandler = Rc<dyn Fn(PlayerCommand, &mut Window, &mut App)>;

/// Render the embedded player: full-height video area (Back overlay,
/// buffering spinner, or the not-embeddable empty state) over the transport
/// bar. `video_slot` is the integrator's surface element, used as given.
pub(crate) fn render(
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
pub(crate) const MINI_VIDEO_WIDTH: f32 = 320.0;
pub(crate) const MINI_VIDEO_HEIGHT: f32 = 180.0;
