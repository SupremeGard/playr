use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, rems,
};

use crate::state::player_ui_state::{
    AudioEffectsCommand, OPEN_EXTERNAL_PLAYER_LABEL, PlayerCommand, PlayerMenu, PlayerUiState,
    clamp_speed, clamp_volume, display_position_secs, duration_known, format_clock,
    format_speed_label, play_pause_label, seek_controls_enabled,
};

use crate::pages::player::{PlayerControlDensity, PlayerHandler};
use crate::pages::player_seek::{volume_icon, volume_slider};
use crate::services::playback::player_keymap::ShortcutAction;
use crate::state::player_shortcuts::ShortcutHints;
use crate::theme::HIT_TARGET_MIN_PX;

fn hit_target(button: Button) -> Button {
    button.w(px(HIT_TARGET_MIN_PX)).h(px(HIT_TARGET_MIN_PX))
}

fn hit_target_size(button: Button) -> Button {
    button
        .min_w(px(HIT_TARGET_MIN_PX))
        .min_h(px(HIT_TARGET_MIN_PX))
}

fn middle_slot(
    state: &PlayerUiState,
    control_density: PlayerControlDensity,
    cx: &mut App,
) -> AnyElement {
    let slot = div().flex_1().min_w_0();
    if control_density == PlayerControlDensity::Compact {
        slot.into_any_element()
    } else {
        slot.text_sm()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .line_clamp(1)
            .child(state.title.clone())
            .into_any_element()
    }
}

pub(crate) fn transport_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    control_density: PlayerControlDensity,
    hints: &ShortcutHints,
    cx: &mut App,
) -> Vec<AnyElement> {
    let back_handler = on_command.clone();

    let mut controls = vec![
        hit_target(
            Button::new("player-back")
                .ghost()
                .small()
                .icon(IconName::ArrowLeft)
                .accessibility_label("Back")
                .tooltip("Back (Esc)")
                .on_click(move |_, window, cx| {
                    back_handler(PlayerCommand::Back, window, cx);
                }),
        )
        .into_any_element(),
    ];
    if let Some(button) = prev_episode_button(state, on_command, hints) {
        controls.push(button);
    }
    controls.push(full_play_pause_button(state, on_command, hints));
    if let Some(button) = next_episode_button(state, on_command, hints) {
        controls.push(button);
    }
    controls.push(seek_back_button(
        "player-seek-back",
        state,
        on_command,
        hints,
    ));
    controls.push(seek_forward_button(
        "player-seek-forward",
        state,
        on_command,
        hints,
    ));
    controls.push(time_display_slot(state, cx));
    controls.push(middle_slot(state, control_density, cx));
    controls
}

fn play_pause_button_builder(
    id: &'static str,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Button {
    let handler = on_command.clone();
    let label = play_pause_label(state.playing);
    hit_target(
        Button::new(id)
            .primary()
            .small()
            .icon(if state.playing {
                IconName::Pause
            } else {
                IconName::Play
            })
            .accessibility_label(label)
            .tooltip(hints.tooltip(label, ShortcutAction::TogglePlay))
            .disabled(!state.can_embed)
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::TogglePlay, window, cx);
            }),
    )
}

pub(crate) fn play_pause_button(
    id: &'static str,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> AnyElement {
    play_pause_button_builder(id, state, on_command, hints).into_any_element()
}

fn full_play_pause_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> AnyElement {
    let press_handler = on_command.clone();
    let cancel_handler = on_command.clone();
    play_pause_button_builder("player-toggle-play", state, on_command, hints)
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            press_handler(PlayerCommand::HoldSpeedPress, window, cx);
        })
        .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
            cancel_handler(PlayerCommand::HoldSpeedCancel, window, cx);
        })
        .w(px(HIT_TARGET_MIN_PX))
        .h(px(HIT_TARGET_MIN_PX))
        .rounded_full()
        .into_any_element()
}

pub(crate) fn seek_back_button(
    id: &'static str,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> AnyElement {
    let handler = on_command.clone();
    let step = state.effective_playback_extras().seek_step_secs;
    let label = format!("Back {step} seconds");
    hit_target(
        Button::new(id)
            .ghost()
            .small()
            .icon(IconName::RotateCcw)
            .accessibility_label(label.clone())
            .tooltip(hints.tooltip(&label, ShortcutAction::SeekBack))
            .disabled(!seek_controls_enabled(state))
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::SeekBy(-f64::from(step)), window, cx);
            }),
    )
    .into_any_element()
}

pub(crate) fn seek_forward_button(
    id: &'static str,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> AnyElement {
    let handler = on_command.clone();
    let step = state.effective_playback_extras().seek_step_secs;
    let label = format!("Forward {step} seconds");
    hit_target(
        Button::new(id)
            .ghost()
            .small()
            .icon(IconName::RotateCw)
            .accessibility_label(label.clone())
            .tooltip(hints.tooltip(&label, ShortcutAction::SeekForward))
            .disabled(!seek_controls_enabled(state))
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::SeekBy(f64::from(step)), window, cx);
            }),
    )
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
    let position = format_clock(display_position_secs(state, state.seek_drag));
    let mut slot = h_flex()
        .id("player-time-display")
        .test_support()
        .w(rems(6.0))
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .whitespace_nowrap()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .aria_label(if duration_known(state.duration_secs) {
            format!("{position} / {}", format_clock(state.duration_secs))
        } else {
            position.clone()
        })
        .child(position);
    if duration_known(state.duration_secs) {
        slot = slot.child("/").child(format_clock(state.duration_secs));
    }
    slot.into_any_element()
}

struct EpisodeNavButton {
    id: &'static str,
    icon: IconName,
    accessibility_label: &'static str,
    command: PlayerCommand,
    action: ShortcutAction,
}

fn episode_nav_button(
    spec: EpisodeNavButton,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> AnyElement {
    let EpisodeNavButton {
        id,
        icon,
        accessibility_label,
        command,
        action,
    } = spec;
    let handler = on_command.clone();
    hit_target(
        Button::new(id)
            .ghost()
            .small()
            .icon(icon)
            .accessibility_label(accessibility_label)
            .tooltip(hints.tooltip(accessibility_label, action))
            .on_click(move |_, window, cx| {
                handler(command.clone(), window, cx);
            }),
    )
    .into_any_element()
}

pub(crate) fn prev_episode_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Option<AnyElement> {
    state.has_prev_episode.then(|| {
        episode_nav_button(
            EpisodeNavButton {
                id: "player-prev-episode",
                icon: IconName::SkipBack,
                accessibility_label: "Previous episode",
                command: PlayerCommand::PrevEpisode,
                action: ShortcutAction::PrevEpisode,
            },
            on_command,
            hints,
        )
    })
}

pub(crate) fn next_episode_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Option<AnyElement> {
    state.has_next_episode.then(|| {
        episode_nav_button(
            EpisodeNavButton {
                id: "player-next-episode",
                icon: IconName::SkipForward,
                accessibility_label: "Next episode",
                command: PlayerCommand::NextEpisode,
                action: ShortcutAction::NextEpisode,
            },
            on_command,
            hints,
        )
    })
}

pub(crate) fn episodes_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
) -> Option<AnyElement> {
    let label = state.episode_label.as_deref()?;
    let handler = on_command.clone();
    let accessibility_label = format!("{label} · Episodes");
    Some(
        hit_target(
            Button::new("player-episodes-button")
                .ghost()
                .small()
                .icon(IconName::ListVideo)
                .accessibility_label(accessibility_label.clone())
                .tooltip(accessibility_label)
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::OpenEpisodes, window, cx);
                }),
        )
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
        hit_target(
            Button::new("player-episodes-button")
                .ghost()
                .small()
                .icon(IconName::ListVideo)
                .accessibility_label("Episodes")
                .tooltip("Episodes")
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::OpenEpisodes, window, cx);
                }),
        )
        .into_any_element(),
    )
}

fn tracks_toggle_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Button {
    let open = state.is_menu_open(PlayerMenu::Tracks);
    let handler = on_command.clone();
    let label = "Audio & subtitles";
    hit_target(
        Button::new("player-toggle-tracks")
            .ghost()
            .small()
            .icon(IconName::Captions)
            .accessibility_label(label)
            .tooltip(hints.tooltip(label, ShortcutAction::ToggleTracks))
            .selected(open)
            .toggled(open)
            .aria_expanded(open)
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::ToggleTracks, window, cx);
            }),
    )
}

fn audio_effects_toggle_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Button {
    let open = state.is_menu_open(PlayerMenu::AudioEffects);
    let handler = on_command.clone();
    let label = "Audio effects";
    hit_target(
        Button::new("player-toggle-audio-effects")
            .ghost()
            .small()
            .icon(IconName::AudioLines)
            .accessibility_label(label)
            .tooltip(hints.tooltip(label, ShortcutAction::ToggleAudioEffects))
            .selected(open)
            .toggled(open)
            .aria_expanded(open)
            .disabled(!state.can_embed)
            .on_click(move |_, window, cx| {
                handler(
                    PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleMenu),
                    window,
                    cx,
                );
            }),
    )
}

fn video_toggle_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Button {
    let open = state.is_menu_open(PlayerMenu::Video);
    let handler = on_command.clone();
    let label = "Video adjustments";
    hit_target(
        Button::new("player-toggle-video")
            .ghost()
            .small()
            .icon(IconName::Clapperboard)
            .accessibility_label(label)
            .tooltip(hints.tooltip(label, ShortcutAction::ToggleVideoAdjustments))
            .selected(open)
            .toggled(open)
            .aria_expanded(open)
            .disabled(!state.can_embed)
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::ToggleVideoAdjustments, window, cx);
            }),
    )
}

fn info_toggle_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Button {
    let open = state.is_menu_open(PlayerMenu::Info);
    let handler = on_command.clone();
    let label = "Media information";
    hit_target(
        Button::new("player-toggle-info")
            .ghost()
            .small()
            .icon(IconName::Info)
            .accessibility_label(label)
            .tooltip(hints.tooltip(label, ShortcutAction::ToggleInfo))
            .selected(open)
            .toggled(open)
            .aria_expanded(open)
            .disabled(!state.can_embed)
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::ToggleInfo, window, cx);
            }),
    )
}

fn bookmarks_toggle_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Button {
    let open = state.is_menu_open(PlayerMenu::Bookmarks);
    let handler = on_command.clone();
    let label = "Bookmarks";
    hit_target(
        Button::new("player-toggle-bookmarks")
            .ghost()
            .small()
            .icon(IconName::Bookmark)
            .accessibility_label(label)
            .tooltip(hints.tooltip(label, ShortcutAction::ToggleBookmarks))
            .selected(open)
            .toggled(open)
            .aria_expanded(open)
            .disabled(!state.can_embed)
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::ToggleBookmarks, window, cx);
            }),
    )
}

fn options_toggle_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Button {
    let open = state.is_menu_open(PlayerMenu::Options);
    let handler = on_command.clone();
    let label = "Playback options";
    hit_target(
        Button::new("player-toggle-options")
            .ghost()
            .small()
            .icon(IconName::SlidersHorizontal)
            .accessibility_label(label)
            .tooltip(hints.tooltip(label, ShortcutAction::ToggleOptions))
            .selected(open)
            .toggled(open)
            .aria_expanded(open)
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::ToggleOptions, window, cx);
            }),
    )
}

fn screenshot_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Option<AnyElement> {
    if !state.screenshot_controls_available() {
        return None;
    }
    let handler = on_command.clone();
    let label = "Save screenshot";
    Some(
        hit_target(
            Button::new("player-screenshot")
                .ghost()
                .small()
                .icon(IconName::Camera)
                .accessibility_label(label)
                .tooltip(hints.tooltip(label, ShortcutAction::TakeScreenshot))
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::TakeScreenshot, window, cx);
                }),
        )
        .into_any_element(),
    )
}

fn recording_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
    cx: &App,
) -> Option<AnyElement> {
    if !state.recording_controls_available() {
        return None;
    }
    let active = state.recording.is_recording();
    let label = state.recording.toggle_label();
    let handler = on_command.clone();
    let tooltip = hints.tooltip(label, ShortcutAction::ToggleRecording);
    let mut button = hit_target(
        Button::new("player-toggle-recording")
            .ghost()
            .small()
            .icon(if active {
                IconName::Square
            } else {
                IconName::Circle
            })
            .accessibility_label(label)
            .tooltip(tooltip)
            .selected(active)
            .toggled(active)
            .disabled(!state.recording.can_toggle())
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::ToggleRecording, window, cx);
            }),
    );
    if state.recording.is_active() {
        button = button.text_color(cx.theme().danger);
    }
    Some(button.into_any_element())
}

fn recording_indicator(state: &PlayerUiState, cx: &App) -> Option<AnyElement> {
    let label = state.recording.indicator_label()?;
    Some(
        div()
            .id("player-recording-indicator")
            .role(Role::Status)
            .aria_label(label.clone())
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .child(div().size(rems(0.5)).rounded_full().bg(cx.theme().danger))
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().danger)
                    .child(label),
            )
            .test_support()
            .into_any_element(),
    )
}

fn recording_indicator_slot(state: &PlayerUiState, cx: &App) -> Option<AnyElement> {
    if !state.recording_controls_available() {
        return None;
    }
    let slot = div()
        .id("player-recording-indicator-slot")
        .w(rems(5.25))
        .h(rems(1.25))
        .flex_shrink_0()
        .flex()
        .items_center()
        .overflow_hidden()
        .test_support();
    Some(match recording_indicator(state, cx) {
        Some(indicator) => slot.child(indicator).into_any_element(),
        None => slot.into_any_element(),
    })
}

fn chapters_toggle_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
) -> Button {
    let open = state.is_menu_open(PlayerMenu::Chapters);
    let handler = on_command.clone();
    let label = format!("Chapters ({})", state.chapters.len());
    let tooltip = match (
        hints.hint(ShortcutAction::PrevChapter),
        hints.hint(ShortcutAction::NextChapter),
    ) {
        (Some(previous), Some(next)) => format!("{label} ({previous} / {next})"),
        _ => label.clone(),
    };
    hit_target(
        Button::new("player-toggle-chapters")
            .ghost()
            .small()
            .icon(IconName::List)
            .accessibility_label(label)
            .tooltip(tooltip)
            .selected(open)
            .toggled(open)
            .aria_expanded(open)
            .disabled(!state.can_embed)
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::ToggleChapterList, window, cx);
            }),
    )
}

fn speed_control_button(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
    cx: &mut App,
) -> AnyElement {
    let transport_enabled = state.can_embed;
    let speed_handler = on_command.clone();
    let fast = (clamp_speed(state.speed) - 1.0).abs() > f32::EPSILON;
    let speed_label = format_speed_label(state.speed);
    let mut speed_button = hit_target_size(
        Button::new("player-cycle-speed")
            .ghost()
            .small()
            .label(speed_label.clone())
            .accessibility_label(format!("Playback speed {speed_label}"))
            .tooltip(hints.tooltip("Playback speed", ShortcutAction::CycleSpeed))
            .selected(fast)
            .toggled(fast)
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                speed_handler(PlayerCommand::CycleSpeed, window, cx);
            }),
    );
    if fast {
        speed_button = speed_button.text_color(cx.theme().primary);
    }
    speed_button.into_any_element()
}

fn menu_toggle_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hints: &ShortcutHints,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut controls = vec![tracks_toggle_button(state, on_command, hints).into_any_element()];
    if state.audio_effects_available() {
        controls.push(audio_effects_toggle_button(state, on_command, hints).into_any_element());
    }
    if state.video_adjust_available {
        controls.push(video_toggle_button(state, on_command, hints).into_any_element());
    }
    if state.bookmarks_available && state.can_embed {
        controls.push(bookmarks_toggle_button(state, on_command, hints).into_any_element());
    }
    controls.push(options_toggle_button(state, on_command, hints).into_any_element());
    if state.media_info_available {
        controls.push(info_toggle_button(state, on_command, hints).into_any_element());
    }
    if !state.chapters.is_empty() {
        controls.push(chapters_toggle_button(state, on_command, hints).into_any_element());
    }
    if let Some(button) = screenshot_button(state, on_command, hints) {
        controls.push(button);
    }
    if let Some(button) = recording_button(state, on_command, hints, cx) {
        controls.push(button);
    }
    if let Some(slot) = recording_indicator_slot(state, cx) {
        controls.push(slot);
    }
    if let Some(button) = episodes_button(state, on_command) {
        controls.push(button);
    }
    controls
}

pub(crate) fn right_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    control_density: PlayerControlDensity,
    hints: &ShortcutHints,
    cx: &mut App,
) -> impl IntoElement {
    let transport_enabled = state.can_embed;
    let volume = clamp_volume(state.volume);
    let mute_handler = on_command.clone();
    let external_handler = on_command.clone();
    let fullscreen_handler = on_command.clone();
    let mut controls = vec![speed_control_button(state, on_command, hints, cx)];
    controls.extend(menu_toggle_controls(state, on_command, hints, cx));
    let mute_label = if state.muted { "Unmute" } else { "Mute" };
    controls.push(
        hit_target(
            Button::new("player-toggle-mute")
                .ghost()
                .small()
                .icon(volume_icon(volume, state.muted))
                .accessibility_label(mute_label)
                .tooltip(hints.tooltip(mute_label, ShortcutAction::ToggleMute))
                .disabled(!transport_enabled)
                .on_click(move |_, window, cx| {
                    mute_handler(PlayerCommand::ToggleMute, window, cx);
                }),
        )
        .into_any_element(),
    );
    controls.push(volume_slider(state, on_command, control_density, cx).into_any_element());
    if state.external_allowed {
        controls.push(
            hit_target(
                Button::new("player-open-external")
                    .ghost()
                    .small()
                    .icon(IconName::ExternalLink)
                    .accessibility_label(OPEN_EXTERNAL_PLAYER_LABEL)
                    .tooltip(OPEN_EXTERNAL_PLAYER_LABEL)
                    .on_click(move |_, window, cx| {
                        external_handler(PlayerCommand::OpenExternal, window, cx);
                    }),
            )
            .into_any_element(),
        );
    }
    controls.push(
        hit_target(
            Button::new("player-fullscreen")
                .ghost()
                .small()
                .icon(IconName::Maximize)
                .accessibility_label("Fullscreen")
                .tooltip(hints.tooltip("Fullscreen", ShortcutAction::ToggleFullscreen))
                .disabled(!transport_enabled)
                .on_click(move |_, window, cx| {
                    fullscreen_handler(PlayerCommand::Fullscreen, window, cx);
                }),
        )
        .into_any_element(),
    );
    h_flex()
        .items_center()
        .gap_1()
        .flex_shrink_0()
        .flex_nowrap()
        .children(controls)
}
