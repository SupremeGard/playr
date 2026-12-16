//! Extracted from `player.rs` (issue #126); see `player` module docs.

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, div};

use crate::vistora::state::player_ui_state::{
    PlayerCommand, PlayerUiState, clamp_volume, display_position_secs, format_audio_track_label,
    format_clock, format_speed_label, seek_controls_enabled, seek_target,
};

use crate::vistora::pages::player::PlayerHandler;
use crate::vistora::pages::player_seek::volume_icon;

/// Back, play/pause, ±10s seek, times, and the (flexible) title. The
/// in-bar Back duplicates the video overlay Back because a native
/// WebView surface occludes GPUI overlays on Windows.
pub(crate) fn transport_controls(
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

/// Prev/Next episode buttons (issue #36), in that order and each only
/// when the shell verified that neighbour (`has_*` seeded at session
/// start from the verified episode list); unknown neighbours hide
/// the buttons entirely — never guessed.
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

/// Speed-cycle button (always, showing the current rate) and the
/// audio-track cycle button (only when the bridge reported more than
/// one audio track; hidden when the count is unknown — WebKitGTK may
/// not expose `audioTracks` at all).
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

/// Volume cluster, external-player shortcut, and fullscreen.
pub(crate) fn right_controls(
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
