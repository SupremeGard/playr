use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::{
    AUDIO_DELAY_STEP_SECS, AUDIO_EARLIER_LABEL, AUDIO_LATER_LABEL, AudioOutputDeviceSelection,
    PlayerCommand, PlayerMenuAudioDevice, PlayerMenuAudioTrack, PlayerMenuModel,
};

use super::style;
use super::{
    ActionRowSpec, IconButtonSpec, action_row, icon_button, menu_icon, row_label_text, static_row,
    value_text,
};

pub(super) fn tracks_audio_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let Some(label) = model.audio_label.as_deref() else {
        let children = vec![
            menu_icon(IconName::AudioLines, cx.theme().muted_foreground),
            row_label_text("Default audio track", false, cx),
            menu_icon(IconName::Check, cx.theme().primary),
        ];
        return static_row("player-audio-default", "Default audio track", children, cx);
    };
    let children = vec![
        menu_icon(IconName::AudioLines, cx.theme().muted_foreground),
        row_label_text("Audio track", false, cx),
        value_text("player-audio-track-value", label.to_string(), false, cx),
        menu_icon(IconName::ChevronRight, cx.theme().muted_foreground),
    ];
    action_row(
        ActionRowSpec {
            id: "player-cycle-audio-track".into(),
            aria_label: "Audio track".to_string(),
            command: PlayerCommand::CycleAudioTrack,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

pub(super) fn audio_track_row(
    track: &PlayerMenuAudioTrack,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let selected = track.selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::AudioLines, icon_color),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(if selected {
                        cx.theme().primary
                    } else {
                        cx.theme().foreground
                    })
                    .child(track.label.clone())
                    .into_any_element(),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child(track.detail.clone())
                    .into_any_element(),
            )
            .into_any_element(),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-audio-track-{}", track.id.0).into(),
            aria_label: track.aria_label(),
            command: PlayerCommand::SelectAudioTrack(track.index),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

pub(super) fn tracks_audio_detail_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let mut rows = Vec::new();
    if model.audio_delay_available {
        rows.push(audio_delay_row(model, on_command, cx));
    }
    if model.audio_device_available {
        rows.push(audio_device_row(model, on_command, cx));
        if model.audio_device_picker_open {
            if let Some(message) = model.audio_device_message.as_deref() {
                rows.push(audio_device_message_row(message, cx));
            }
            for option in &model.audio_device_options {
                rows.push(audio_device_option_row(option, model, on_command, cx));
            }
        }
    }
    if model.volume_ceiling_available {
        rows.push(audio_cycle_row(
            AudioCycleSpec {
                id: "player-audio-volume-ceiling",
                label: "Volume ceiling",
                aria_label: "Volume ceiling",
                value_id: "player-audio-volume-ceiling-value",
                value: &model.volume_ceiling_label,
                icon: IconName::Volume2,
                command: PlayerCommand::CycleVolumeCeiling,
            },
            model,
            on_command,
            cx,
        ));
    }
    if model.replay_gain_available {
        rows.push(audio_cycle_row(
            AudioCycleSpec {
                id: "player-audio-replay-gain",
                label: "ReplayGain",
                aria_label: "ReplayGain",
                value_id: "player-audio-replay-gain-value",
                value: &model.replay_gain_label,
                icon: IconName::SlidersHorizontal,
                command: PlayerCommand::CycleReplayGain,
            },
            model,
            on_command,
            cx,
        ));
    }
    if model.channel_layout_available {
        rows.push(audio_cycle_row(
            AudioCycleSpec {
                id: "player-audio-channels",
                label: "Channels",
                aria_label: "Audio channels",
                value_id: "player-audio-channels-value",
                value: &model.channel_layout_label,
                icon: IconName::SlidersHorizontal,
                command: PlayerCommand::CycleAudioChannels,
            },
            model,
            on_command,
            cx,
        ));
    }
    if model.passthrough_available {
        rows.push(audio_cycle_row(
            AudioCycleSpec {
                id: "player-audio-passthrough",
                label: "Passthrough",
                aria_label: "Audio passthrough",
                value_id: "player-audio-passthrough-value",
                value: &model.passthrough_label,
                icon: IconName::AudioLines,
                command: PlayerCommand::CycleAudioPassthrough,
            },
            model,
            on_command,
            cx,
        ));
    }
    if model.external_audio_available {
        rows.push(load_audio_row(model, on_command, cx));
    }
    if let Some(note) = model.audio_note.as_deref() {
        rows.push(audio_note_row(note, cx));
    }
    rows
}

fn audio_delay_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let value = div()
        .id("player-audio-delay-value")
        .role(Role::Label)
        .aria_label(model.audio_delay_label.clone())
        .flex_shrink_0()
        .min_w(rems(style::MENU_DELAY_VALUE_MIN_WIDTH_REMS))
        .text_center()
        .text_size(rems(style::MENU_VALUE_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(model.audio_delay_label.clone())
        .test_support()
        .into_any_element();
    let earlier = icon_button(
        IconButtonSpec {
            id: "player-audio-delay-earlier".into(),
            icon: IconName::Minus,
            aria_label: AUDIO_EARLIER_LABEL.to_string(),
            command: PlayerCommand::AdjustAudioDelay(-AUDIO_DELAY_STEP_SECS),
            enabled: !model.audio_delay_earlier_disabled,
            on_command,
        },
        cx,
    );
    let later = icon_button(
        IconButtonSpec {
            id: "player-audio-delay-later".into(),
            icon: IconName::Plus,
            aria_label: AUDIO_LATER_LABEL.to_string(),
            command: PlayerCommand::AdjustAudioDelay(AUDIO_DELAY_STEP_SECS),
            enabled: !model.audio_delay_later_disabled,
            on_command,
        },
        cx,
    );
    let children = vec![
        row_label_text("Audio delay", false, cx),
        value,
        earlier,
        later,
    ];
    static_row("player-audio-delay", "Audio delay", children, cx)
}

fn audio_device_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let selected = model.audio_device_picker_open;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let children = vec![
        menu_icon(IconName::Volume2, icon_color),
        row_label_text("Output device", selected, cx),
        value_text(
            "player-audio-device-value",
            model.audio_device_label.clone(),
            selected,
            cx,
        ),
        menu_icon(IconName::ChevronRight, cx.theme().muted_foreground),
    ];
    action_row(
        ActionRowSpec {
            id: "player-audio-device".into(),
            aria_label: "Output device".to_string(),
            command: PlayerCommand::ToggleAudioDevicePicker,
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn audio_device_message_row(message: &str, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::VolumeX, cx.theme().muted_foreground),
        div()
            .flex_1()
            .min_w_0()
            .text_color(cx.theme().muted_foreground)
            .child(message.to_string())
            .into_any_element(),
    ];
    static_row("player-audio-device-message", message, children, cx)
}

fn audio_device_option_row(
    option: &PlayerMenuAudioDevice,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let selected = option.selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::Volume2, icon_color),
        row_label_text(option.label.clone(), selected, cx),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    let id = match &option.selection {
        AudioOutputDeviceSelection::Auto => "player-audio-device-auto".to_string(),
        AudioOutputDeviceSelection::Named(name) => {
            format!("player-audio-device-{name}")
        }
    };
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: format!("Output device {}", option.label),
            command: PlayerCommand::SelectAudioDevice(option.selection.clone()),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

struct AudioCycleSpec<'a> {
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    value: &'a str,
    icon: IconName,
    command: PlayerCommand,
}

fn audio_cycle_row(
    spec: AudioCycleSpec<'_>,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let AudioCycleSpec {
        id,
        label,
        aria_label,
        value_id,
        value,
        icon,
        command,
    } = spec;
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
        value_text(value_id, value.to_string(), false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn load_audio_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::FolderOpen, cx.theme().muted_foreground),
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
            .child(
                div()
                    .line_clamp(1)
                    .text_color(cx.theme().foreground)
                    .child("Load audio file…"),
            )
            .child(
                div()
                    .line_clamp(1)
                    .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                    .text_color(cx.theme().muted_foreground)
                    .child("MP3, AAC, FLAC, AC3, or DTS"),
            )
            .into_any_element(),
    ];
    action_row(
        ActionRowSpec {
            id: "player-load-audio".into(),
            aria_label: "Load audio file".to_string(),
            command: PlayerCommand::PickAudioFile,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn audio_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-audio-note")
        .role(Role::Note)
        .aria_label(note.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().danger.alpha(style::MENU_DANGER_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().danger)
        .child(note.to_string())
        .test_support()
        .into_any_element()
}
