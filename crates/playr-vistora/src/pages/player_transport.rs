use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    TestSupportExt as _, div, rems,
};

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
    control_density: PlayerControlDensity,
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
    ];
    if let Some(button) = prev_episode_button(state, on_command) {
        controls.push(button);
    }
    controls.push(full_play_pause_button(state, on_command));
    if let Some(button) = next_episode_button(state, on_command) {
        controls.push(button);
    }
    if let Some(button) = episodes_chip_button(state, on_command) {
        controls.push(button);
    }
    controls.push(seek_back_button("player-seek-back", state, on_command));
    controls.push(seek_forward_button(
        "player-seek-forward",
        state,
        on_command,
    ));
    controls.push(time_display_slot(state, cx));
    let title = div().flex_1().min_w_0();
    if control_density == PlayerControlDensity::Compact {
        controls.push(title.into_any_element());
    } else {
        controls.push(
            title
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .line_clamp(1)
                .child(state.title.clone())
                .into_any_element(),
        );
    }
    controls
}

fn play_pause_button_builder(
    id: &'static str,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> Button {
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
}

pub(crate) fn play_pause_button(
    id: &'static str,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> AnyElement {
    play_pause_button_builder(id, state, on_command).into_any_element()
}

fn full_play_pause_button(state: &PlayerUiState, on_command: &PlayerHandler) -> AnyElement {
    play_pause_button_builder("player-toggle-play", state, on_command)
        .w(rems(4.75))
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
        time_text(
            format_clock(display_position_secs(state, state.seek_drag)),
            cx.theme().foreground,
        )
        .into_any_element(),
    ];
    if duration_known(state.duration_secs) {
        controls.extend(time_separator_and_duration(state, cx));
    }
    controls
}

fn time_text(text: String, color: gpui_kit::Hsla) -> impl IntoElement {
    div().text_sm().text_color(color).child(text)
}

fn time_separator_and_duration(state: &PlayerUiState, cx: &mut App) -> Vec<AnyElement> {
    vec![
        time_text("/".to_string(), cx.theme().muted_foreground).into_any_element(),
        time_text(
            format_clock(state.duration_secs),
            cx.theme().muted_foreground,
        )
        .into_any_element(),
    ]
}

pub(crate) fn time_display_slot(state: &PlayerUiState, cx: &mut App) -> AnyElement {
    let mut slot = h_flex()
        .id("player-time-display")
        .test_support()
        .w(rems(6.0))
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .whitespace_nowrap()
        .child(time_text(
            format_clock(display_position_secs(state, state.seek_drag)),
            cx.theme().foreground,
        ));
    if duration_known(state.duration_secs) {
        slot = slot.children(time_separator_and_duration(state, cx));
    }
    slot.into_any_element()
}

struct EpisodeNavButton {
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    accessibility_label: &'static str,
    command: PlayerCommand,
}

fn episode_nav_button(spec: EpisodeNavButton, on_command: &PlayerHandler) -> AnyElement {
    let EpisodeNavButton {
        id,
        icon,
        tooltip,
        accessibility_label,
        command,
    } = spec;
    let handler = on_command.clone();
    Button::new(id)
        .ghost()
        .small()
        .icon(icon)
        .tooltip(tooltip)
        .accessibility_label(accessibility_label)
        .on_click(move |_, window, cx| {
            handler(command.clone(), window, cx);
        })
        .into_any_element()
}

pub(crate) fn prev_episode_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> Option<AnyElement> {
    state.has_prev_episode.then(|| {
        episode_nav_button(
            EpisodeNavButton {
                id: "player-prev-episode",
                icon: IconName::SkipBack,
                tooltip: "Previous episode (p)",
                accessibility_label: "Previous episode",
                command: PlayerCommand::PrevEpisode,
            },
            on_command,
        )
    })
}

pub(crate) fn next_episode_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> Option<AnyElement> {
    state.has_next_episode.then(|| {
        episode_nav_button(
            EpisodeNavButton {
                id: "player-next-episode",
                icon: IconName::SkipForward,
                tooltip: "Next episode (n)",
                accessibility_label: "Next episode",
                command: PlayerCommand::NextEpisode,
            },
            on_command,
        )
    })
}

pub(crate) fn episodes_chip_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> Option<AnyElement> {
    let label = state.episode_label.as_deref()?;
    let handler = on_command.clone();
    Some(
        Button::new("player-episodes-button")
            .ghost()
            .small()
            .icon(IconName::ListVideo)
            .label(format!("{label} · Episodes"))
            .tooltip("Browse episodes and seasons")
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::OpenEpisodes, window, cx);
            })
            .into_any_element(),
    )
}

pub(crate) fn episodes_icon_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> Option<AnyElement> {
    state.episode_label.as_ref()?;
    let handler = on_command.clone();
    Some(
        Button::new("player-episodes-button")
            .ghost()
            .small()
            .icon(IconName::ListVideo)
            .tooltip("Episodes")
            .accessibility_label("Episodes")
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::OpenEpisodes, window, cx);
            })
            .into_any_element(),
    )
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
        .gap_1()
        .flex_shrink_0()
        .flex_nowrap()
        .children(controls)
}
