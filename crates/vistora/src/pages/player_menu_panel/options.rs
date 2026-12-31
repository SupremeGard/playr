use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, App, Role};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::{
    FrameStepDirection, PlayerCommand, PlayerMenuModel, PlayerMenuSleepTimerChoice,
    PlayerMenuSpeedPreset,
};

use super::{
    ActionRowSpec, HeaderSpec, MenuNoteSpec, MenuNoteTone, MenuPlacement, action_row, letter_badge,
    menu_icon, menu_note_box, panel_header, panel_root, row_label_text, section_label, separator,
    value_text,
};

enum LoopMarker {
    A,
    B,
}

pub(super) fn options_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    cx: &App,
) -> AnyElement {
    let capture = capture_options_rows(model, on_command, cx);
    let has_capture = !capture.is_empty();
    let mut children = vec![panel_header(
        HeaderSpec {
            title: "Playback options",
            icon: IconName::SlidersHorizontal,
            meta: None,
            close_id: "player-options-close",
            close_label: "Close playback options",
            on_command,
        },
        cx,
    )];
    children.extend(capture);
    if has_capture {
        children.push(separator(cx));
    }
    children.extend(loop_options_rows(model, on_command, cx));
    children.extend(sleep_timer_options_rows(model, on_command, cx));
    children.extend(speed_options_rows(model, on_command, cx));
    children.extend(transport_options_rows(model, on_command, cx));
    panel_root(
        "player-options-panel",
        "Playback options",
        placement,
        children,
        cx,
    )
}

fn loop_options_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    vec![
        section_label("A–B loop", cx),
        loop_marker_row(model, on_command, LoopMarker::A, cx),
        loop_marker_row(model, on_command, LoopMarker::B, cx),
        loop_clear_row(model, on_command, cx),
        loop_status_box(model, cx),
    ]
}

fn sleep_timer_options_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    if !model.sleep_timer_available {
        return Vec::new();
    }
    let mut children = vec![
        separator(cx),
        section_label("Sleep timer", cx),
        sleep_timer_action_row(model, on_command, cx),
    ];
    for choice in &model.sleep_timer_choices {
        children.push(sleep_timer_choice_row(choice, model, on_command, cx));
    }
    children.push(sleep_timer_clear_row(model, on_command, cx));
    children.push(sleep_timer_status_box(model, cx));
    children
}

fn speed_options_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    if !model.can_embed || model.speed_presets.is_empty() {
        return Vec::new();
    }
    let mut children = vec![separator(cx), section_label("Speed", cx)];
    for preset in &model.speed_presets {
        children.push(speed_preset_row(preset, model, on_command, cx));
    }
    if model.repeat_file_available {
        children.push(repeat_file_row(model, on_command, cx));
    }
    children
}

fn transport_options_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let show_transport = model.frame_step_available
        || model.chapter_navigation_available
        || model.go_to_time_available;
    if !show_transport {
        return Vec::new();
    }
    let mut children = vec![separator(cx), section_label("Transport", cx)];
    if model.frame_step_available {
        children.push(frame_step_row(
            model,
            on_command,
            FrameStepDirection::Back,
            cx,
        ));
        children.push(frame_step_row(
            model,
            on_command,
            FrameStepDirection::Forward,
            cx,
        ));
    }
    if model.chapter_navigation_available {
        children.push(chapter_nav_row(model, on_command, ChapterNav::Previous, cx));
        children.push(chapter_nav_row(model, on_command, ChapterNav::Next, cx));
    }
    if model.go_to_time_available {
        children.push(goto_time_row(model, on_command, cx));
    }
    if model.shuttle_available {
        children.push(transport_hint_row(cx));
    }
    children
}

fn capture_options_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let has_capture_controls =
        model.screenshot_available || model.clipboard_available || model.recording_available;
    if !has_capture_controls && model.capture_note.is_none() {
        return Vec::new();
    }
    let mut children = vec![section_label("Capture", cx)];
    if model.screenshot_available {
        children.push(capture_screenshot_row(model, on_command, cx));
    }
    if model.clipboard_available {
        children.push(capture_clipboard_row(model, on_command, cx));
    }
    if model.recording_available {
        children.push(capture_recording_row(model, on_command, cx));
    }
    if let Some(note) = model.capture_note.as_deref() {
        children.push(capture_menu_note_row(note, model.capture_note_error, cx));
    }
    children
}

fn speed_preset_row(
    preset: &PlayerMenuSpeedPreset,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let mut children = vec![
        menu_icon(IconName::Gauge, cx.theme().muted_foreground),
        row_label_text(preset.label.clone(), preset.selected, cx),
    ];
    if preset.selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-speed-{}", preset.slug).into(),
            aria_label: preset.aria_label.clone(),
            command: PlayerCommand::SetSpeed(preset.speed),
            selected: preset.selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn repeat_file_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let selected = model.repeat_file;
    let mut children = vec![
        menu_icon(
            if selected {
                IconName::Repeat
            } else {
                IconName::RepeatOff
            },
            if selected {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            },
        ),
        row_label_text("Repeat file", selected, cx),
        value_text(
            "player-repeat-file-value",
            model.repeat_file_label.clone(),
            selected,
            cx,
        ),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: "player-repeat-file".into(),
            aria_label: format!("Repeat file {}", model.repeat_file_label),
            command: PlayerCommand::ToggleRepeatFile,
            selected,
            toggle: true,
            enabled: model.can_embed && model.repeat_file_available,
            on_command,
        },
        children,
        cx,
    )
}

fn frame_step_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    direction: FrameStepDirection,
    cx: &App,
) -> AnyElement {
    let (id, label, aria_label, icon) = match direction {
        FrameStepDirection::Back => (
            "player-frame-back",
            "Frame back",
            "Previous frame",
            IconName::SkipBack,
        ),
        FrameStepDirection::Forward => (
            "player-frame-forward",
            "Frame forward",
            "Next frame",
            IconName::SkipForward,
        ),
    };
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command: PlayerCommand::FrameStep(direction),
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.frame_step_available,
            on_command,
        },
        children,
        cx,
    )
}

enum ChapterNav {
    Previous,
    Next,
}

fn chapter_nav_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    nav: ChapterNav,
    cx: &App,
) -> AnyElement {
    let (id, label, aria_label, icon, disabled, command) = match nav {
        ChapterNav::Previous => (
            "player-chapter-prev",
            "Previous chapter",
            "Previous chapter",
            IconName::ChevronLeft,
            model.prev_chapter_disabled,
            PlayerCommand::PrevChapter,
        ),
        ChapterNav::Next => (
            "player-chapter-next",
            "Next chapter",
            "Next chapter",
            IconName::ChevronRight,
            model.next_chapter_disabled,
            PlayerCommand::NextChapter,
        ),
    };
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.chapter_navigation_available && !disabled,
            on_command,
        },
        children,
        cx,
    )
}

fn goto_time_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Clock, cx.theme().muted_foreground),
        row_label_text("Go to time…", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-open-goto-time".into(),
            aria_label: "Go to time".to_string(),
            command: PlayerCommand::OpenGoToTime,
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.go_to_time_available,
            on_command,
        },
        children,
        cx,
    )
}

fn transport_hint_row(cx: &App) -> AnyElement {
    menu_note_box(
        MenuNoteSpec::new(
            "player-transport-hint",
            Role::Note,
            MenuNoteTone::Hint,
            "J slower · K pause & 1× · L faster · Shift+←/→ frames · PgUp/PgDn chapters · Shift+B bookmark",
        )
        .aria_label(
            "J slower, K pause and normal speed, L faster; Shift+Left or Shift+Right frames; Page Up or Page Down chapters; Shift+B adds a bookmark",
        )
        .line_clamp(3),
        cx,
    )
}

fn capture_screenshot_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Camera, cx.theme().muted_foreground),
        row_label_text("Save screenshot", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-save-screenshot".into(),
            aria_label: "Save screenshot".to_string(),
            command: PlayerCommand::TakeScreenshot,
            selected: false,
            toggle: false,
            enabled: model.screenshot_available,
            on_command,
        },
        children,
        cx,
    )
}

fn capture_clipboard_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Copy, cx.theme().muted_foreground),
        row_label_text("Copy frame", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-copy-frame".into(),
            aria_label: "Copy frame to clipboard".to_string(),
            command: PlayerCommand::CopyFrame,
            selected: false,
            toggle: false,
            enabled: model.clipboard_available,
            on_command,
        },
        children,
        cx,
    )
}

fn capture_recording_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let active = model.recording_active;
    let icon_color = if active {
        cx.theme().danger
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(
            if active {
                IconName::Square
            } else {
                IconName::Circle
            },
            icon_color,
        ),
        row_label_text(model.recording_toggle_label.clone(), active, cx),
    ];
    if let Some(label) = model.recording_label.as_deref() {
        children.push(value_text(
            "player-recording-status",
            label.to_string(),
            active,
            cx,
        ));
    }
    action_row(
        ActionRowSpec {
            id: "player-menu-toggle-recording".into(),
            aria_label: model.recording_toggle_label.clone(),
            command: PlayerCommand::ToggleRecording,
            selected: active,
            toggle: true,
            enabled: model.recording_can_toggle,
            on_command,
        },
        children,
        cx,
    )
}

fn capture_menu_note_row(note: &str, is_error: bool, cx: &App) -> AnyElement {
    let (role, tone) = if is_error {
        (Role::Note, MenuNoteTone::Danger)
    } else {
        (Role::Status, MenuNoteTone::Info)
    };
    menu_note_box(
        MenuNoteSpec::new("player-capture-menu-note", role, tone, note),
        cx,
    )
}

fn loop_marker_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    marker: LoopMarker,
    cx: &App,
) -> AnyElement {
    let (id, letter, label, aria_label, value_id, value, selected, command) = match marker {
        LoopMarker::A => (
            "player-loop-set-a",
            "A",
            "Set A",
            "Set loop A",
            "player-loop-a-value",
            model.loop_a_label.clone(),
            model.loop_a.is_some(),
            PlayerCommand::SetLoopA,
        ),
        LoopMarker::B => (
            "player-loop-set-b",
            "B",
            "Set B",
            "Set loop B",
            "player-loop-b-value",
            model.loop_b_label.clone(),
            model.loop_b.is_some(),
            PlayerCommand::SetLoopB,
        ),
    };
    let mut children = vec![
        letter_badge(letter, selected, cx),
        row_label_text(label, selected, cx),
    ];
    if let Some(value) = value {
        children.push(value_text(value_id, value, selected, cx));
    }
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn loop_clear_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::X, cx.theme().muted_foreground),
        row_label_text("Clear loop", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-loop-clear".into(),
            aria_label: "Clear loop".to_string(),
            command: PlayerCommand::ClearLoop,
            selected: false,
            toggle: false,
            enabled: model.can_embed && (model.loop_a.is_some() || model.loop_b.is_some()),
            on_command,
        },
        children,
        cx,
    )
}

fn loop_status_box(model: &PlayerMenuModel, cx: &App) -> AnyElement {
    let text = model
        .loop_status
        .as_deref()
        .unwrap_or("Set A, then B, to repeat a section.");
    let tone = if model.loop_status.is_some() {
        MenuNoteTone::Active
    } else {
        MenuNoteTone::Inactive
    };
    menu_note_box(
        MenuNoteSpec::new("player-loop-status", Role::Status, tone, text),
        cx,
    )
}

fn sleep_timer_action_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::AlarmClock, cx.theme().muted_foreground),
        row_label_text("When timer ends", false, cx),
        value_text(
            "player-sleep-timer-action-value",
            model.sleep_timer_action_label.clone(),
            false,
            cx,
        ),
    ];
    action_row(
        ActionRowSpec {
            id: "player-sleep-timer-action".into(),
            aria_label: format!("Sleep timer action {}", model.sleep_timer_action_label),
            command: PlayerCommand::CycleSleepTimerAction,
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.sleep_timer_available,
            on_command,
        },
        children,
        cx,
    )
}

fn sleep_timer_choice_row(
    choice: &PlayerMenuSleepTimerChoice,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let selected = choice.selected;
    let mut children = vec![
        menu_icon(
            IconName::AlarmClock,
            if selected {
                cx.theme().primary
            } else {
                cx.theme().muted_foreground
            },
        ),
        row_label_text(choice.label.clone(), selected, cx),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: format!("player-sleep-timer-{}", choice.slug).into(),
            aria_label: choice.aria_label.clone(),
            command: PlayerCommand::SetSleepTimer(choice.choice),
            selected,
            toggle: true,
            enabled: model.can_embed && model.sleep_timer_available,
            on_command,
        },
        children,
        cx,
    )
}

fn sleep_timer_clear_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let children = vec![
        menu_icon(IconName::X, cx.theme().muted_foreground),
        row_label_text("Clear timer", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-sleep-timer-clear".into(),
            aria_label: "Clear sleep timer".to_string(),
            command: PlayerCommand::ClearSleepTimer,
            selected: false,
            toggle: false,
            enabled: model.can_embed
                && model.sleep_timer_available
                && model.sleep_timer_clear_enabled,
            on_command,
        },
        children,
        cx,
    )
}

fn sleep_timer_status_box(model: &PlayerMenuModel, cx: &App) -> AnyElement {
    let text = model.sleep_timer_status.as_str();
    let tone = if model.sleep_timer_active {
        MenuNoteTone::Active
    } else {
        MenuNoteTone::Inactive
    };
    menu_note_box(
        MenuNoteSpec::new("player-sleep-timer-status", Role::Status, tone, text),
        cx,
    )
}
