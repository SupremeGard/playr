use gpui_kit::StyledImage as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div, px};

use crate::state::player_shortcuts::ShortcutHints;
use crate::state::player_ui_state::{BUFFERING_LABEL, PlayerCommand, PlayerUiState};
use crate::theme::HIT_TARGET_MIN_PX;

use crate::pages::player::{MINI_VIDEO_HEIGHT, MINI_VIDEO_WIDTH, PlayerHandler, VideoBackdrop};
use crate::pages::player_seek::{SeekHoverInput, seek_bar_with_id};
use crate::pages::player_transport::{
    episodes_icon_button, next_episode_button, play_pause_button, prev_episode_button,
    seek_back_button, seek_forward_button, time_display_controls,
};

pub(crate) struct MiniRenderInputs<'a> {
    pub(crate) state: &'a PlayerUiState,
    pub(crate) poster_path: Option<&'a std::path::Path>,
    pub(crate) video_slot: AnyElement,
    pub(crate) on_command: PlayerHandler,
    pub(crate) backdrop: VideoBackdrop,
    pub(crate) shortcut_hints: &'a ShortcutHints,
}

pub(crate) fn render_mini(inputs: MiniRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let MiniRenderInputs {
        state,
        poster_path,
        video_slot,
        on_command,
        backdrop,
        shortcut_hints,
    } = inputs;
    let mut video = div()
        .relative()
        .flex_shrink_0()
        .w(px(MINI_VIDEO_WIDTH))
        .h(px(MINI_VIDEO_HEIGHT))
        .overflow_hidden();
    if backdrop == VideoBackdrop::Paint {
        video = video.bg(cx.theme().background);
    }
    h_flex()
        .items_stretch()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(video.child(video_slot))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .justify_center()
                .gap_2()
                .px_4()
                .py_3()
                .bg(cx.theme().secondary)
                .child(mini_title_row(state, poster_path, &on_command, cx))
                .child(seek_bar_with_id(
                    state,
                    &on_command,
                    cx,
                    "mini-seek-bar",
                    SeekHoverInput::Disabled,
                ))
                .child(mini_transport_row(state, &on_command, shortcut_hints, cx)),
        )
}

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
                .accessibility_label("Stop playback and close mini-player")
                .tooltip("Stop playback and close mini-player")
                .w(px(HIT_TARGET_MIN_PX))
                .h(px(HIT_TARGET_MIN_PX))
                .on_click(move |_, window, cx| {
                    close_handler(PlayerCommand::Close, window, cx);
                }),
        );
    title_row
}

pub(crate) fn mini_transport_row(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
    cx: &mut App,
) -> impl IntoElement {
    let expand_handler = on_command.clone();

    let mut children = Vec::new();
    if let Some(button) = prev_episode_button(state, on_command, hints) {
        children.push(button);
    }
    children.push(play_pause_button(
        "mini-toggle-play",
        state,
        on_command,
        hints,
    ));
    if let Some(button) = next_episode_button(state, on_command, hints) {
        children.push(button);
    }
    if let Some(button) = episodes_icon_button(state, on_command) {
        children.push(button);
    }
    children.push(seek_back_button("mini-seek-back", state, on_command, hints));
    children.push(seek_forward_button(
        "mini-seek-forward",
        state,
        on_command,
        hints,
    ));
    children.extend(time_display_controls(state, cx));
    let mut transport_row = h_flex().items_center().gap_2().children(children);
    if state.buffering {
        transport_row = transport_row.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(BUFFERING_LABEL),
        );
    }
    transport_row = transport_row.child(div().flex_1().min_w_0()).child(
        Button::new("mini-player-expand")
            .ghost()
            .small()
            .icon(IconName::Maximize)
            .accessibility_label("Expand player")
            .tooltip("Expand player")
            .w(px(HIT_TARGET_MIN_PX))
            .h(px(HIT_TARGET_MIN_PX))
            .on_click(move |_, window, cx| {
                expand_handler(PlayerCommand::Expand, window, cx);
            }),
    );
    transport_row
}
