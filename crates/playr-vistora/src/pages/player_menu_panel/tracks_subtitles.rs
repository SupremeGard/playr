use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::{
    PlayerCommand, PlayerMenuModel, PlayerMenuSubtitleTrack, SUBTITLE_EARLIER_LABEL,
    SUBTITLE_LATER_LABEL, SUBTITLE_OFFSET_STEP_SECS,
};

use super::style;
use super::{
    ActionRowSpec, IconButtonSpec, action_row, icon_button, menu_icon, pill, row_label_text,
    section_label, static_row, value_text,
};

pub(super) fn tracks_subtitle_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    if model.subtitle_tracks.is_empty() && !model.subtitle_available {
        let children = vec![
            menu_icon(IconName::CaptionsOff, cx.theme().muted_foreground),
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(1)
                .text_color(cx.theme().muted_foreground)
                .child("No subtitles for this video.")
                .into_any_element(),
        ];
        let mut rows = vec![static_row(
            "player-subtitles-unavailable",
            "No subtitles for this video.",
            children,
            cx,
        )];
        if let Some(note) = model.subtitle_note.as_deref() {
            rows.push(subtitle_note_row(note, cx));
        }
        return rows;
    }
    let mut rows = Vec::new();
    if !model.subtitle_tracks.is_empty() {
        rows.push(subtitle_off_row(model, on_command, cx));
        for track in &model.subtitle_tracks {
            rows.push(subtitle_track_row(track, model, on_command, cx));
        }
    }
    rows.push(subtitles_toggle_row(model, on_command, cx));
    rows.push(subtitle_delay_row(model, on_command, cx));
    rows.push(subtitle_size_row(model, on_command, cx));
    rows.push(section_label("Subtitle style", cx));
    rows.extend(subtitle_style_rows(model, on_command, cx));
    if !model.secondary_subtitle_tracks.is_empty() {
        rows.push(section_label("Second subtitle", cx));
        rows.push(secondary_subtitle_off_row(model, on_command, cx));
        for track in &model.secondary_subtitle_tracks {
            rows.push(secondary_subtitle_track_row(track, model, on_command, cx));
        }
    }
    if let Some(note) = model.subtitle_note.as_deref() {
        rows.push(subtitle_note_row(note, cx));
    }
    rows
}

fn subtitle_off_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let selected = model.subtitle_off_selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::CaptionsOff, icon_color),
        row_label_text("Off", selected, cx),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: "player-subtitle-off".into(),
            aria_label: "Subtitles off".to_string(),
            command: PlayerCommand::SelectSubtitleTrack(None),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_track_row_content(track: &PlayerMenuSubtitleTrack, cx: &App) -> Vec<AnyElement> {
    let selected = track.selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::Captions, icon_color),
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
    children
}

fn subtitle_track_aria_label(track: &PlayerMenuSubtitleTrack) -> String {
    if track.detail.is_empty() {
        track.label.clone()
    } else {
        format!("{} · {}", track.label, track.detail)
    }
}

fn subtitle_track_row(
    track: &PlayerMenuSubtitleTrack,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    action_row(
        ActionRowSpec {
            id: format!("player-subtitle-track-{}", track.id.0).into(),
            aria_label: subtitle_track_aria_label(track),
            command: PlayerCommand::SelectSubtitleTrack(Some(track.id)),
            selected: track.selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        subtitle_track_row_content(track, cx),
        cx,
    )
}

fn secondary_subtitle_off_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let selected = model.secondary_subtitle_off_selected;
    let icon_color = if selected {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let mut children = vec![
        menu_icon(IconName::CaptionsOff, icon_color),
        row_label_text("Off", selected, cx),
    ];
    if selected {
        children.push(menu_icon(IconName::Check, cx.theme().primary));
    }
    action_row(
        ActionRowSpec {
            id: "player-secondary-subtitle-off".into(),
            aria_label: "Second subtitle off".to_string(),
            command: PlayerCommand::SelectSecondarySubtitleTrack(None),
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn secondary_subtitle_track_row(
    track: &PlayerMenuSubtitleTrack,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let aria_label = format!("Second subtitle {}", subtitle_track_aria_label(track));
    action_row(
        ActionRowSpec {
            id: format!("player-secondary-subtitle-track-{}", track.id.0).into(),
            aria_label,
            command: PlayerCommand::SelectSecondarySubtitleTrack(Some(track.id)),
            selected: track.selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        subtitle_track_row_content(track, cx),
        cx,
    )
}

fn subtitles_toggle_row(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let enabled = model.subtitles_enabled;
    let aria_label = if enabled {
        "Subtitles on"
    } else {
        "Subtitles off"
    };
    let icon_color = if enabled {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let children = vec![
        menu_icon(IconName::Captions, icon_color),
        row_label_text("Subtitles", enabled, cx),
        pill("player-subtitles-state", enabled, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-toggle-subtitles".into(),
            aria_label: aria_label.to_string(),
            command: PlayerCommand::ToggleSubtitles,
            selected: enabled,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_delay_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let offset_value = div()
        .id("player-sub-offset-value")
        .role(Role::Label)
        .aria_label(model.subtitle_offset_label.clone())
        .flex_shrink_0()
        .min_w(rems(style::MENU_DELAY_VALUE_MIN_WIDTH_REMS))
        .text_center()
        .text_size(rems(style::MENU_VALUE_TEXT_REMS))
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(model.subtitle_offset_label.clone())
        .test_support()
        .into_any_element();
    let earlier = icon_button(
        IconButtonSpec {
            id: "player-sub-offset-earlier".into(),
            icon: IconName::Minus,
            aria_label: SUBTITLE_EARLIER_LABEL.to_string(),
            command: PlayerCommand::AdjustSubtitleOffset(-SUBTITLE_OFFSET_STEP_SECS),
            enabled: !model.subtitle_offset_earlier_disabled,
            on_command,
        },
        cx,
    );
    let later = icon_button(
        IconButtonSpec {
            id: "player-sub-offset-later".into(),
            icon: IconName::Plus,
            aria_label: SUBTITLE_LATER_LABEL.to_string(),
            command: PlayerCommand::AdjustSubtitleOffset(SUBTITLE_OFFSET_STEP_SECS),
            enabled: !model.subtitle_offset_later_disabled,
            on_command,
        },
        cx,
    );
    let children = vec![
        row_label_text("Subtitle delay", false, cx),
        offset_value,
        earlier,
        later,
    ];
    static_row("player-subtitle-delay", "Subtitle delay", children, cx)
}

fn subtitle_size_row(model: &PlayerMenuModel, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let children = vec![
        menu_icon(IconName::Type, cx.theme().muted_foreground),
        row_label_text("Text size", false, cx),
        value_text(
            "player-sub-size-value",
            model.subtitle_size_label.clone(),
            false,
            cx,
        ),
    ];
    action_row(
        ActionRowSpec {
            id: "player-sub-size".into(),
            aria_label: "Subtitle size".to_string(),
            command: PlayerCommand::CycleSubtitleSize,
            selected: false,
            toggle: false,
            enabled: model.can_embed && model.subtitles_enabled,
            on_command,
        },
        children,
        cx,
    )
}

struct StyleRowSpec<'a> {
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    value: &'a str,
    icon: IconName,
    command: PlayerCommand,
    enabled: bool,
}

fn subtitle_style_row(spec: StyleRowSpec<'_>, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    let StyleRowSpec {
        id,
        label,
        aria_label,
        value_id,
        value,
        icon,
        command,
        enabled,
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
            enabled,
            on_command,
        },
        children,
        cx,
    )
}

fn subtitle_style_rows(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let enabled = model.can_embed && model.subtitles_enabled;
    let specs = [
        (
            "player-sub-text-color",
            "Text color",
            "Subtitle text color",
            "player-sub-text-color-value",
            model.subtitle_text_color_label.as_str(),
            IconName::Type,
            PlayerCommand::CycleSubtitleTextColor,
        ),
        (
            "player-sub-background",
            "Background",
            "Subtitle background",
            "player-sub-background-value",
            model.subtitle_background_label.as_str(),
            IconName::Type,
            PlayerCommand::CycleSubtitleBackground,
        ),
        (
            "player-sub-position",
            "Position",
            "Subtitle position",
            "player-sub-position-value",
            model.subtitle_position_label.as_str(),
            IconName::SlidersHorizontal,
            PlayerCommand::CycleSubtitlePosition,
        ),
        (
            "player-sub-outline",
            "Outline",
            "Subtitle outline",
            "player-sub-outline-value",
            model.subtitle_outline_label.as_str(),
            IconName::SlidersHorizontal,
            PlayerCommand::CycleSubtitleOutline,
        ),
        (
            "player-sub-shadow",
            "Shadow",
            "Subtitle shadow",
            "player-sub-shadow-value",
            model.subtitle_shadow_label.as_str(),
            IconName::SlidersHorizontal,
            PlayerCommand::CycleSubtitleShadow,
        ),
        (
            "player-sub-ass-override",
            "ASS override",
            "Subtitle ASS override",
            "player-sub-ass-override-value",
            model.subtitle_ass_override_label.as_str(),
            IconName::Type,
            PlayerCommand::CycleSubtitleAssOverride,
        ),
    ];
    let mut rows: Vec<AnyElement> = specs
        .into_iter()
        .map(|(id, label, aria_label, value_id, value, icon, command)| {
            subtitle_style_row(
                StyleRowSpec {
                    id,
                    label,
                    aria_label,
                    value_id,
                    value,
                    icon,
                    command,
                    enabled,
                },
                on_command,
                cx,
            )
        })
        .collect();
    let reset_children = vec![
        menu_icon(IconName::SlidersHorizontal, cx.theme().muted_foreground),
        row_label_text("Reset style", false, cx),
    ];
    rows.push(action_row(
        ActionRowSpec {
            id: "player-sub-style-reset".into(),
            aria_label: "Reset subtitle style".to_string(),
            command: PlayerCommand::ResetSubtitleStyle,
            selected: false,
            toggle: false,
            enabled: enabled && model.subtitle_style_reset_enabled,
            on_command,
        },
        reset_children,
        cx,
    ));
    rows
}

fn subtitle_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-subtitle-note")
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

pub(super) fn subtitle_search_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-subtitle-search-note")
        .role(Role::Note)
        .aria_label(note.to_string())
        .flex_shrink_0()
        .mt(rems(style::MENU_NOTE_TOP_REMS))
        .mx(rems(style::MENU_NOTE_SIDE_REMS))
        .px(rems(style::MENU_NOTE_PADDING_X_REMS))
        .py(rems(style::MENU_NOTE_PADDING_Y_REMS))
        .rounded(rems(style::MENU_ROW_RADIUS_REMS))
        .bg(cx.theme().primary.alpha(style::MENU_SELECTED_ALPHA))
        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
        .text_color(cx.theme().primary)
        .child(note.to_string())
        .test_support()
        .into_any_element()
}
