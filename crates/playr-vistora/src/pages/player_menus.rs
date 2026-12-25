use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, ThemeStyled as _,
};
use gpui_kit::{
    AnyElement, App, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, div, px,
    rems,
};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::{
    PlayerCommand, PlayerMenu, PlayerUiState, SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL,
    SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_STEP_SECS, SUBTITLE_SIZE_LABEL,
    current_chapter_index, format_audio_track_label, format_clock, format_subtitle_offset,
    format_subtitle_size_percent, next_chapter_target, prev_chapter_target,
};

const TRACKS_TITLE: &str = "Audio & subtitles";
const OPTIONS_TITLE: &str = "Playback options";
const CHAPTERS_TITLE: &str = "Chapters";

fn menu_surface<T: Styled>(container: T, cx: &App) -> T {
    container
        .w_full()
        .min_w_0()
        .rounded(rems(0.875))
        .bg(cx.theme().secondary.alpha(0.38))
        .border_1()
        .border_color(cx.theme().border)
        .px(rems(0.75))
        .py(rems(0.375))
}

fn menu_row() -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .flex_wrap()
        .gap_x(rems(0.5))
        .gap_y(rems(0.25))
}

fn menu_identity(title: &'static str, icon: IconName, cx: &App) -> Div {
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(rems(0.375))
        .child(
            h_flex()
                .size(rems(1.5))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(cx.theme().radius)
                .bg(cx.theme().primary.alpha(0.14))
                .child(Icon::new(icon).small().text_color(cx.theme().primary)),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .font_semibold()
                .whitespace_nowrap()
                .text_color(cx.theme().foreground)
                .child(title),
        )
}

fn strip_divider(cx: &App) -> Div {
    div()
        .w(px(1.))
        .h(rems(1.0))
        .flex_shrink_0()
        .bg(cx.theme().border)
}

fn ghost_pill(id: impl Into<ElementId>, cx: &App) -> Button {
    Button::new(id).ghost().small().rounded_full_style(cx)
}

fn close_menu_button(
    id: &'static str,
    accessibility_label: &'static str,
    command: PlayerCommand,
    on_command: &PlayerHandler,
    cx: &App,
) -> Button {
    let handler = on_command.clone();
    ghost_pill(id, cx)
        .icon(IconName::X)
        .accessibility_label(accessibility_label)
        .on_click(move |_, window, cx| {
            handler(command.clone(), window, cx);
        })
        .ml_auto()
}

fn inset_status_pill(
    id: &'static str,
    accessible: &'static str,
    icon: IconName,
    label: &'static str,
    cx: &App,
) -> AnyElement {
    h_flex()
        .id(id)
        .role(Role::Label)
        .aria_label(accessible)
        .test_support()
        .flex_shrink_0()
        .items_center()
        .gap(rems(0.375))
        .px(rems(0.5))
        .h(rems(1.5))
        .rounded_full_style(cx)
        .bg(cx.theme().secondary.alpha(0.55))
        .border_1()
        .border_color(cx.theme().border)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).small().flex_shrink_0())
        .child(
            div()
                .min_w_0()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(label),
        )
        .into_any_element()
}

fn audio_control(state: &PlayerUiState, on_command: &PlayerHandler, cx: &App) -> AnyElement {
    if state.audio_track_count > 1 {
        let label = format_audio_track_label(state.audio_track_count, state.audio_active)
            .unwrap_or_else(|| format!("Audio ?/{}", state.audio_track_count));
        let handler = on_command.clone();
        return ghost_pill("player-cycle-audio-track", cx)
            .icon(IconName::AudioLines)
            .label(label)
            .accessibility_label("Audio track")
            .disabled(!state.can_embed)
            .on_click(move |_, window, cx| {
                handler(PlayerCommand::CycleAudioTrack, window, cx);
            })
            .into_any_element();
    }
    inset_status_pill(
        "player-audio-default",
        "Default audio track",
        IconName::AudioLines,
        "Default audio track",
        cx,
    )
}

fn subtitle_toggle_button(state: &PlayerUiState, on_command: &PlayerHandler, cx: &App) -> Button {
    let enabled = state.subtitles_enabled;
    let handler = on_command.clone();
    let mut button = ghost_pill("player-toggle-subtitles", cx)
        .icon(if enabled {
            IconName::Captions
        } else {
            IconName::CaptionsOff
        })
        .label(if enabled { "On" } else { "Off" })
        .selected(enabled)
        .toggled(enabled)
        .accessibility_label(if enabled {
            "Subtitles on"
        } else {
            "Subtitles off"
        })
        .disabled(!state.can_embed)
        .on_click(move |_, window, cx| {
            handler(PlayerCommand::ToggleSubtitles, window, cx);
        });
    if enabled {
        button = button
            .text_color(cx.theme().primary)
            .bg(cx.theme().primary.alpha(0.14));
    }
    button
}

#[derive(Clone, Copy)]
struct SubtitleOffsetAction {
    id: &'static str,
    icon: IconName,
    accessibility_label: &'static str,
    delta_secs: f64,
}

const SUBTITLE_EARLIER: SubtitleOffsetAction = SubtitleOffsetAction {
    id: "player-sub-offset-earlier",
    icon: IconName::Minus,
    accessibility_label: SUBTITLE_EARLIER_LABEL,
    delta_secs: -SUBTITLE_OFFSET_STEP_SECS,
};
const SUBTITLE_LATER: SubtitleOffsetAction = SubtitleOffsetAction {
    id: "player-sub-offset-later",
    icon: IconName::Plus,
    accessibility_label: SUBTITLE_LATER_LABEL,
    delta_secs: SUBTITLE_OFFSET_STEP_SECS,
};

fn subtitle_offset_button(
    action: SubtitleOffsetAction,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &App,
) -> Button {
    let handler = on_command.clone();
    let active = state.can_embed && state.subtitles_enabled;
    let at_limit = if action.delta_secs < 0.0 {
        state.subtitle_offset_secs <= -SUBTITLE_OFFSET_MAX_SECS
    } else {
        state.subtitle_offset_secs >= SUBTITLE_OFFSET_MAX_SECS
    };
    ghost_pill(action.id, cx)
        .icon(action.icon)
        .accessibility_label(action.accessibility_label)
        .disabled(!active || at_limit)
        .on_click(move |_, window, cx| {
            handler(
                PlayerCommand::AdjustSubtitleOffset(action.delta_secs),
                window,
                cx,
            );
        })
}

fn subtitle_delay_group(state: &PlayerUiState, on_command: &PlayerHandler, cx: &App) -> Div {
    let active = state.can_embed && state.subtitles_enabled;
    let value_color = if active {
        cx.theme().foreground
    } else {
        cx.theme().muted_foreground
    };
    h_flex()
        .flex_shrink_0()
        .items_center()
        .gap(rems(0.125))
        .px(rems(0.125))
        .rounded_full_style(cx)
        .bg(cx.theme().secondary.alpha(0.55))
        .border_1()
        .border_color(cx.theme().border)
        .child(subtitle_offset_button(
            SUBTITLE_EARLIER,
            state,
            on_command,
            cx,
        ))
        .child(
            div()
                .min_w(rems(3.25))
                .text_center()
                .text_xs()
                .font_semibold()
                .whitespace_nowrap()
                .text_color(value_color)
                .child(format_subtitle_offset(state.subtitle_offset_secs)),
        )
        .child(subtitle_offset_button(
            SUBTITLE_LATER,
            state,
            on_command,
            cx,
        ))
}

fn subtitle_size_button(state: &PlayerUiState, on_command: &PlayerHandler, cx: &App) -> Button {
    let active = state.can_embed && state.subtitles_enabled;
    let handler = on_command.clone();
    let mut button = ghost_pill("player-sub-size", cx)
        .label(format_subtitle_size_percent(state.subtitle_size_percent))
        .accessibility_label(SUBTITLE_SIZE_LABEL)
        .disabled(!active)
        .on_click(move |_, window, cx| {
            handler(PlayerCommand::CycleSubtitleSize, window, cx);
        });
    if active {
        button = button
            .text_color(cx.theme().primary)
            .bg(cx.theme().secondary.alpha(0.55))
            .border_1()
            .border_color(cx.theme().border);
    }
    button
}

fn load_subtitle_button(state: &PlayerUiState, on_command: &PlayerHandler, cx: &App) -> Button {
    let handler = on_command.clone();
    let mut button = ghost_pill("player-load-subtitle", cx)
        .icon(IconName::FolderOpen)
        .label("Load subtitle file…")
        .accessibility_label("Load subtitle file")
        .disabled(!state.can_embed)
        .on_click(move |_, window, cx| {
            handler(PlayerCommand::PickSubtitleFile, window, cx);
        });
    if state.can_embed {
        button = button
            .text_color(cx.theme().foreground)
            .bg(cx.theme().secondary.alpha(0.55))
            .border_1()
            .border_color(cx.theme().border);
    }
    button
}

fn subtitle_note_row(note: &str, cx: &App) -> AnyElement {
    let note: SharedString = note.to_owned().into();
    div()
        .id("player-subtitle-note")
        .role(Role::Label)
        .aria_label(note.clone())
        .test_support()
        .w_full()
        .min_w_0()
        .px(rems(0.5))
        .py(rems(0.125))
        .rounded(cx.theme().radius)
        .bg(cx.theme().danger.alpha(0.12))
        .text_xs()
        .text_color(cx.theme().danger)
        .line_clamp(1)
        .child(note)
        .into_any_element()
}

pub(crate) fn tracks_panel(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> AnyElement {
    let subtitle_controls = if state.subtitle_available {
        h_flex()
            .flex_shrink_0()
            .items_center()
            .flex_wrap()
            .gap_x(rems(0.375))
            .gap_y(rems(0.25))
            .child(subtitle_toggle_button(state, on_command, cx))
            .child(subtitle_delay_group(state, on_command, cx))
            .child(subtitle_size_button(state, on_command, cx))
            .into_any_element()
    } else {
        inset_status_pill(
            "player-subtitles-unavailable",
            "No subtitles for this video.",
            IconName::CaptionsOff,
            "No subtitles for this video.",
            cx,
        )
    };
    let row = menu_row()
        .child(menu_identity(TRACKS_TITLE, IconName::Captions, cx))
        .child(strip_divider(cx))
        .child(audio_control(state, on_command, cx))
        .child(strip_divider(cx))
        .child(subtitle_controls)
        .child(load_subtitle_button(state, on_command, cx))
        .child(close_menu_button(
            "player-tracks-close",
            "Close audio & subtitles",
            PlayerCommand::ToggleTracks,
            on_command,
            cx,
        ));
    let mut panel = menu_surface(
        v_flex()
            .id("player-tracks-panel")
            .role(Role::Group)
            .aria_label(TRACKS_TITLE)
            .test_support()
            .gap(rems(0.25)),
        cx,
    )
    .child(row);
    if let Some(note) = &state.subtitle_note {
        panel = panel.child(subtitle_note_row(note, cx));
    }
    panel.into_any_element()
}

#[derive(Clone, Copy)]
struct LoopMarker {
    id: &'static str,
    label: &'static str,
    accessibility_label: &'static str,
    set_b: bool,
}

const LOOP_MARKER_A: LoopMarker = LoopMarker {
    id: "player-loop-set-a",
    label: "Set A",
    accessibility_label: "Set loop A",
    set_b: false,
};
const LOOP_MARKER_B: LoopMarker = LoopMarker {
    id: "player-loop-set-b",
    label: "Set B",
    accessibility_label: "Set loop B",
    set_b: true,
};

fn loop_status_label(state: &PlayerUiState) -> Option<String> {
    match (state.loop_a, state.loop_b) {
        (Some(a), Some(b)) => Some(format!("Loop A–B {}–{}", format_clock(a), format_clock(b))),
        (Some(a), None) => Some(format!("A {} · B unset", format_clock(a))),
        (None, Some(b)) => Some(format!("A unset · B {}", format_clock(b))),
        (None, None) => None,
    }
}

fn loop_marker_button(
    marker: LoopMarker,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &App,
) -> Button {
    let handler = on_command.clone();
    let command = if marker.set_b {
        PlayerCommand::SetLoopB
    } else {
        PlayerCommand::SetLoopA
    };
    let set = if marker.set_b {
        state.loop_b.is_some()
    } else {
        state.loop_a.is_some()
    };
    let mut button = ghost_pill(marker.id, cx)
        .label(marker.label)
        .accessibility_label(marker.accessibility_label)
        .selected(set)
        .toggled(set)
        .disabled(!state.can_embed)
        .on_click(move |_, window, cx| {
            handler(command.clone(), window, cx);
        });
    if state.can_embed {
        if set {
            button = button
                .text_color(cx.theme().primary)
                .bg(cx.theme().primary.alpha(0.14));
        } else {
            button = button
                .text_color(cx.theme().foreground)
                .bg(cx.theme().secondary.alpha(0.55))
                .border_1()
                .border_color(cx.theme().border);
        }
    }
    button
}

fn loop_clear_button(state: &PlayerUiState, on_command: &PlayerHandler, cx: &App) -> Button {
    let can_clear = state.can_embed && (state.loop_a.is_some() || state.loop_b.is_some());
    let handler = on_command.clone();
    let mut button = ghost_pill("player-loop-clear", cx)
        .icon(IconName::X)
        .accessibility_label("Clear loop")
        .disabled(!can_clear)
        .on_click(move |_, window, cx| {
            handler(PlayerCommand::ClearLoop, window, cx);
        });
    if can_clear {
        button = button
            .text_color(cx.theme().foreground)
            .bg(cx.theme().secondary.alpha(0.55));
    }
    button.border_1().border_color(cx.theme().border)
}

fn loop_status_element(status: Option<String>, cx: &App) -> AnyElement {
    if let Some(status) = status {
        let status: SharedString = status.into();
        return h_flex()
            .id("player-loop-status")
            .role(Role::Label)
            .aria_label(status.clone())
            .test_support()
            .flex_shrink_0()
            .items_center()
            .px(rems(0.5))
            .h(rems(1.5))
            .rounded_full_style(cx)
            .bg(cx.theme().primary.alpha(0.12))
            .border_1()
            .border_color(cx.theme().primary.alpha(0.35))
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().primary)
            .child(status)
            .into_any_element();
    }
    div()
        .min_w_0()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child("Set A, then B, to repeat a section.")
        .into_any_element()
}

pub(crate) fn options_panel(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> AnyElement {
    menu_surface(menu_row(), cx)
        .id("player-options-panel")
        .role(Role::Group)
        .aria_label(OPTIONS_TITLE)
        .test_support()
        .child(menu_identity(
            OPTIONS_TITLE,
            IconName::SlidersHorizontal,
            cx,
        ))
        .child(strip_divider(cx))
        .child(loop_marker_button(LOOP_MARKER_A, state, on_command, cx))
        .child(loop_marker_button(LOOP_MARKER_B, state, on_command, cx))
        .child(loop_clear_button(state, on_command, cx))
        .child(loop_status_element(loop_status_label(state), cx))
        .child(close_menu_button(
            "player-options-close",
            "Close playback options",
            PlayerCommand::ToggleOptions,
            on_command,
            cx,
        ))
        .into_any_element()
}

#[derive(Clone, Copy)]
struct ChapterStep {
    id: &'static str,
    icon: IconName,
    accessibility_label: &'static str,
    forward: bool,
}

const CHAPTER_PREVIOUS: ChapterStep = ChapterStep {
    id: "player-prev-chapter",
    icon: IconName::ChevronUp,
    accessibility_label: "Previous chapter",
    forward: false,
};
const CHAPTER_NEXT: ChapterStep = ChapterStep {
    id: "player-next-chapter",
    icon: IconName::ChevronDown,
    accessibility_label: "Next chapter",
    forward: true,
};

fn chapter_nav_button(
    step: ChapterStep,
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &App,
) -> Button {
    let handler = on_command.clone();
    let target = if step.forward {
        next_chapter_target(&state.chapters, state.position_secs)
    } else {
        prev_chapter_target(&state.chapters, state.position_secs)
    };
    ghost_pill(step.id, cx)
        .icon(step.icon)
        .accessibility_label(step.accessibility_label)
        .disabled(!state.can_embed || target.is_none())
        .on_click(move |_, window, cx| {
            if let Some(target) = target {
                handler(PlayerCommand::SeekTo(target), window, cx);
            }
        })
}

fn chapter_chip(
    state: &PlayerUiState,
    index: usize,
    current: Option<usize>,
    on_command: &PlayerHandler,
    cx: &App,
) -> Option<Button> {
    let chapter = state.chapters.get(index)?;
    let transport_enabled = state.can_embed;
    let start = chapter.start_secs;
    let is_current = current == Some(index);
    let time_color = if is_current && transport_enabled {
        cx.theme().primary
    } else {
        cx.theme().muted_foreground
    };
    let title_color = if is_current && transport_enabled {
        cx.theme().primary
    } else {
        cx.theme().foreground
    };
    let title_text = chapter.title.clone();
    let accessible = format!("{} {}", format_clock(start), chapter.title);
    let handler = on_command.clone();
    let mut title = div()
        .min_w_0()
        .max_w(rems(12.0))
        .text_sm()
        .whitespace_nowrap()
        .text_ellipsis()
        .text_color(title_color)
        .child(title_text);
    title = if is_current {
        title.font_semibold()
    } else {
        title.font_medium()
    };
    let mut chip = ghost_pill(format!("player-chapter-{index}"), cx)
        .flex_shrink_0()
        .selected(is_current)
        .toggled(is_current)
        .accessibility_label(accessible)
        .disabled(!transport_enabled)
        .on_click(move |_, window, cx| {
            handler(PlayerCommand::SeekTo(start), window, cx);
        })
        .child(
            h_flex()
                .items_center()
                .gap(rems(0.5))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .font_semibold()
                        .text_color(time_color)
                        .child(format_clock(start)),
                )
                .child(title),
        );
    if is_current && transport_enabled {
        chip = chip
            .bg(cx.theme().primary.alpha(0.14))
            .text_color(cx.theme().primary);
    }
    Some(chip)
}

pub(crate) fn chapter_list(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> AnyElement {
    let current = current_chapter_index(&state.chapters, state.position_secs);
    let prev = chapter_nav_button(CHAPTER_PREVIOUS, state, on_command, cx);
    let next = chapter_nav_button(CHAPTER_NEXT, state, on_command, cx);
    let mut rail = h_flex()
        .id("player-chapter-rail")
        .test_support()
        .flex_1()
        .min_w_0()
        .items_center()
        .flex_nowrap()
        .gap(rems(0.375))
        .restrict_scroll_to_axis()
        .overflow_x_scroll();
    for index in 0..state.chapters.len() {
        if let Some(chip) = chapter_chip(state, index, current, on_command, cx) {
            rail = rail.child(chip);
        }
    }
    menu_surface(menu_row(), cx)
        .id("player-chapter-list")
        .role(Role::Group)
        .aria_label(CHAPTERS_TITLE)
        .test_support()
        .child(menu_identity(CHAPTERS_TITLE, IconName::List, cx))
        .child(strip_divider(cx))
        .child(prev)
        .child(next)
        .child(rail)
        .child(close_menu_button(
            "player-chapters-close",
            "Close chapters",
            PlayerCommand::ToggleChapterList,
            on_command,
            cx,
        ))
        .into_any_element()
}

pub(crate) fn active_menu_row(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Option<AnyElement> {
    match state.active_menu? {
        PlayerMenu::Tracks => Some(tracks_panel(state, on_command, cx)),
        PlayerMenu::Options => Some(options_panel(state, on_command, cx)),
        PlayerMenu::Chapters if !state.chapters.is_empty() => {
            Some(chapter_list(state, on_command, cx))
        }
        PlayerMenu::Chapters => None,
    }
}
