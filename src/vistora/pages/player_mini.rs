//! Extracted from `player.rs` (issue #126); see `player` module docs.

use gpui_kit::StyledImage as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, px};

use crate::vistora::state::player_ui_state::{
    PlayerCommand, PlayerUiState, display_position_secs, format_clock, seek_controls_enabled,
    seek_target,
};

use crate::vistora::pages::player::{MINI_VIDEO_HEIGHT, MINI_VIDEO_WIDTH, PlayerHandler};
use crate::vistora::pages::player_seek::seek_bar_with_id;
use crate::vistora::pages::player_transport::episode_nav_buttons;

/// Layout rule (gpui-webview 0.13.0): without window composition the
/// native view covers GPUI content *inside its bounds* (and on
/// Windows can only clip to them), so no GPUI control may overlap
/// the video box. The transport therefore sits beside the surface,
/// never over it — the same reason the full player's Back is
/// duplicated in its bar. Fullscreen is deliberately not offered
/// here: the shell's OS-fullscreen layout is Player-page-only, so
/// Expand (then Fullscreen there) is the path.
pub(crate) fn render_mini(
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
pub(crate) fn mini_title_row(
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
pub(crate) fn mini_transport_row(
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
