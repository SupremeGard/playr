use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div};

use crate::state::player_ui_state::{
    OPEN_EXTERNAL_PLAYER_LABEL, PlayerCommand, PlayerUiState, SEEK_BACK_LABEL, SEEK_FORWARD_LABEL,
    clamp_volume, display_position_secs, duration_known, format_audio_track_label, format_clock,
    format_speed_label, play_pause_label, seek_controls_enabled, seek_target,
};

use crate::pages::player::{PlayerControlDensity, PlayerHandler};
use crate::pages::player_seek::volume_icon;

pub(crate) fn transport_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    let back_handler = on_command.clone();

    let mut controls = vec![
        Button::new("player-back")
            .ghost()
            .small()
            .icon(IconName::ArrowLeft)
            .label("BACK")
            .on_click(move |_, window, cx| {
                back_handler(PlayerCommand::Back, window, cx);
            })
            .into_any_element(),
        play_pause_button("player-toggle-play", state, on_command),
        seek_back_button("player-seek-back", state, on_command),
        seek_forward_button("player-seek-forward", state, on_command),
    ];
    controls.extend(time_display_controls(state, cx));
    controls.push(
        div()
            .flex_1()
            .min_w_0()
            .text_sm()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .line_clamp(1)
            .child(state.title.clone())
            .into_any_element(),
    );
    let mut nav = episode_nav_buttons(state, on_command).into_iter();
    if state.has_prev_episode
        && let Some(button) = nav.next()
    {
        controls.insert(1, button);
    }
    if state.has_next_episode {
        let at = if state.has_prev_episode { 3 } else { 2 };
        if let Some(button) = nav.next() {
            controls.insert(at, button);
        }
    }
    controls
}

pub(crate) fn play_pause_button(
    id: &'static str,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> AnyElement {
    let handler = on_command.clone();
    Button::new(id)
        .primary()
        .small()
        .icon(if state.playing {
            IconName::Pause
        } else {
            IconName::Play
        })
        .label(play_pause_label(state.playing))
        .disabled(!state.can_embed)
        .on_click(move |_, window, cx| {
            handler(PlayerCommand::TogglePlay, window, cx);
        })
        .into_any_element()
}

pub(crate) fn seek_back_button(
    id: &'static str,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> AnyElement {
    let handler = on_command.clone();
    let target = seek_target(state.position_secs, -10.0, state.duration_secs);
    Button::new(id)
        .ghost()
        .small()
        .icon(IconName::RotateCcw)
        .tooltip(SEEK_BACK_LABEL)
        .disabled(!seek_controls_enabled(state))
        .on_click(move |_, window, cx| {
            handler(PlayerCommand::SeekTo(target), window, cx);
        })
        .into_any_element()
}

pub(crate) fn seek_forward_button(
    id: &'static str,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> AnyElement {
    let handler = on_command.clone();
    let target = seek_target(state.position_secs, 10.0, state.duration_secs);
    Button::new(id)
        .ghost()
        .small()
        .icon(IconName::RotateCw)
        .tooltip(SEEK_FORWARD_LABEL)
        .disabled(!seek_controls_enabled(state))
        .on_click(move |_, window, cx| {
            handler(PlayerCommand::SeekTo(target), window, cx);
        })
        .into_any_element()
}

pub(crate) fn time_display_controls(state: &PlayerUiState, cx: &mut App) -> Vec<AnyElement> {
    let mut controls = vec![
        div()
            .text_sm()
            .text_color(cx.theme().foreground)
            .child(format_clock(display_position_secs(state, state.seek_drag)))
            .into_any_element(),
    ];
    if duration_known(state.duration_secs) {
        controls.push(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("/")
                .into_any_element(),
        );
        controls.push(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format_clock(state.duration_secs))
                .into_any_element(),
        );
    }
    controls
}

pub(crate) fn episode_nav_buttons(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> Vec<AnyElement> {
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

pub(crate) fn playback_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    _cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let speed_handler = on_command.clone();
    let audio_handler = on_command.clone();
    let mut controls = vec![
        Button::new("player-cycle-speed")
            .ghost()
            .small()
            .label(format_speed_label(state.speed))
            .tooltip("Playback speed (comma/period keys)")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                speed_handler(PlayerCommand::CycleSpeed, window, cx);
            })
            .into_any_element(),
    ];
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

pub(crate) fn right_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    control_density: PlayerControlDensity,
    cx: &mut App,
) -> impl IntoElement {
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
    if state.external_allowed {
        let external_button = Button::new("player-open-external")
            .ghost()
            .small()
            .icon(IconName::ExternalLink);
        let external_button = match control_density {
            PlayerControlDensity::Compact => external_button
                .tooltip(OPEN_EXTERNAL_PLAYER_LABEL)
                .accessibility_label(OPEN_EXTERNAL_PLAYER_LABEL),
            PlayerControlDensity::Regular => external_button.label(OPEN_EXTERNAL_PLAYER_LABEL),
        };
        controls.insert(
            controls.len() - 1,
            external_button
                .on_click(move |_, window, cx| {
                    external_handler(PlayerCommand::OpenExternal, window, cx);
                })
                .into_any_element(),
        );
    }
    h_flex()
        .items_center()
        .gap_2()
        .flex_shrink_0()
        .flex_nowrap()
        .children(controls)
}
