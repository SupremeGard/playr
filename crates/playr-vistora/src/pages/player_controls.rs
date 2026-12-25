use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Selectable as _, Sizable as _, ThemeStyled as _,
};
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, relative, rems,
    rgb,
};

use crate::pages::player::{
    PlayerControlDensity, PlayerHandler, PlayerOverlayPresentation, PlayerPresentation,
};
use crate::pages::player_seek::{SeekHoverInput, seek_bar};
use crate::pages::player_transport::{right_controls, transport_controls};
use crate::state::player_ui_state::{
    PlayerCommand, PlayerUiState, SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL,
    SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_STEP_SECS, SUBTITLE_SIZE_LABEL,
    current_chapter_index, display_fraction, format_audio_track_label, format_clock,
    format_subtitle_offset, format_subtitle_size_percent, next_chapter_target, prev_chapter_target,
    seek_controls_enabled, seek_preview_text,
};
use crate::theme::PLAYER_BAR_SCRIM;

fn strip_row() -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .items_center()
        .flex_wrap()
        .gap_x(rems(0.5))
        .gap_y(rems(0.25))
        .min_h(rems(1.75))
        .px(rems(0.25))
}

fn strip_label(text: &'static str, cx: &App) -> Div {
    div()
        .flex_shrink_0()
        .px(rems(0.25))
        .text_xs()
        .font_semibold()
        .whitespace_nowrap()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

fn strip_divider(cx: &App) -> Div {
    div()
        .w(px(1.))
        .h(rems(1.0))
        .flex_shrink_0()
        .bg(cx.theme().border)
}

fn ghost_pill(id: impl Into<gpui_kit::ElementId>, cx: &App) -> Button {
    Button::new(id).ghost().small().rounded_full_style(cx)
}

fn close_strip_button(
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
        .min_w_0()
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
        let count = state.audio_track_count;
        let active_label = format_audio_track_label(count, state.audio_active)
            .and_then(|label| label.strip_prefix("Audio ").map(str::to_owned))
            .unwrap_or_else(|| "?/?".to_string());
        let handler = on_command.clone();
        return ghost_pill("player-cycle-audio-track", cx)
            .icon(IconName::AudioLines)
            .label(active_label)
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
        button = button.text_color(cx.theme().primary);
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
        .p(rems(0.125))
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
        button = button.text_color(cx.theme().foreground);
    }
    button
}

fn load_subtitle_button(state: &PlayerUiState, on_command: &PlayerHandler, cx: &App) -> Button {
    let handler = on_command.clone();
    ghost_pill("player-load-subtitle", cx)
        .icon(IconName::FolderOpen)
        .label("Load subtitle file…")
        .accessibility_label("Load subtitle file")
        .disabled(!state.can_embed)
        .on_click(move |_, window, cx| {
            handler(PlayerCommand::PickSubtitleFile, window, cx);
        })
}

fn subtitle_note_row(note: &str, cx: &App) -> AnyElement {
    div()
        .id("player-subtitle-note")
        .role(Role::Label)
        .aria_label(note.to_owned())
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
        .child(note.to_owned())
        .into_any_element()
}

pub(crate) fn tracks_panel(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> AnyElement {
    let mut strip = strip_row()
        .child(strip_label("Audio", cx))
        .child(audio_control(state, on_command, cx))
        .child(strip_divider(cx))
        .child(strip_label("Subtitles", cx));
    if state.subtitle_available {
        strip = strip
            .child(subtitle_toggle_button(state, on_command, cx))
            .child(subtitle_delay_group(state, on_command, cx))
            .child(subtitle_size_button(state, on_command, cx));
    } else {
        strip = strip.child(inset_status_pill(
            "player-subtitles-unavailable",
            "No subtitles for this video.",
            IconName::CaptionsOff,
            "No subtitles for this video.",
            cx,
        ));
    }
    strip = strip
        .child(load_subtitle_button(state, on_command, cx))
        .child(
            close_strip_button(
                "player-tracks-close",
                "Close audio & subtitles",
                PlayerCommand::ToggleTracks,
                on_command,
                cx,
            )
            .ml_auto(),
        );
    let mut panel = v_flex()
        .id("player-tracks-panel")
        .test_support()
        .w_full()
        .min_w_0()
        .gap(rems(0.25))
        .child(strip);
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
    enabled: bool,
    on_command: &PlayerHandler,
    cx: &App,
) -> Button {
    let handler = on_command.clone();
    let command = if marker.set_b {
        PlayerCommand::SetLoopB
    } else {
        PlayerCommand::SetLoopA
    };
    let mut button = ghost_pill(marker.id, cx)
        .label(marker.label)
        .accessibility_label(marker.accessibility_label)
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            handler(command.clone(), window, cx);
        });
    if enabled {
        button = button
            .text_color(cx.theme().foreground)
            .bg(cx.theme().secondary.alpha(0.55))
            .border_1()
            .border_color(cx.theme().border);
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
            .bg(cx.theme().secondary.alpha(0.55))
            .border_1()
            .border_color(cx.theme().border)
            .text_xs()
            .font_semibold()
            .text_color(cx.theme().foreground)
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
    let transport_enabled = state.can_embed;
    strip_row()
        .id("player-options-panel")
        .test_support()
        .child(strip_label("Loop", cx))
        .child(loop_marker_button(
            LOOP_MARKER_A,
            transport_enabled,
            on_command,
            cx,
        ))
        .child(loop_marker_button(
            LOOP_MARKER_B,
            transport_enabled,
            on_command,
            cx,
        ))
        .child(loop_clear_button(state, on_command, cx))
        .child(loop_status_element(loop_status_label(state), cx))
        .child(
            close_strip_button(
                "player-options-close",
                "Close playback options",
                PlayerCommand::ToggleOptions,
                on_command,
                cx,
            )
            .ml_auto(),
        )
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
    let close = close_strip_button(
        "player-chapters-close",
        "Close chapters",
        PlayerCommand::ToggleChapterList,
        on_command,
        cx,
    );
    let mut rail = h_flex()
        .id("player-chapter-rail")
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(rems(0.375))
        .restrict_scroll_to_axis()
        .overflow_x_scroll();
    for index in 0..state.chapters.len() {
        if let Some(chip) = chapter_chip(state, index, current, on_command, cx) {
            rail = rail.child(chip);
        }
    }
    strip_row()
        .id("player-chapter-list")
        .test_support()
        .child(strip_label("Chapters", cx))
        .child(prev)
        .child(next)
        .child(rail)
        .child(close)
        .into_any_element()
}

const SEEK_PREVIEW_WIDTH: f32 = 160.0;
const STATUS_ROW_HEIGHT: f32 = 30.0;

fn seek_preview_fraction(
    state: &PlayerUiState,
    overlay: &PlayerOverlayPresentation,
) -> Option<f32> {
    if state.seek_drag.is_some() {
        Some(display_fraction(state, state.seek_drag))
    } else {
        overlay
            .seek_hover
            .filter(|value| value.is_finite())
            .map(|value| value.clamp(0.0, 1.0))
    }
}

fn seek_preview_label(
    state: &PlayerUiState,
    control_density: PlayerControlDensity,
    fraction: f32,
) -> String {
    let time = f64::from(fraction.clamp(0.0, 1.0)) * state.duration_secs;
    seek_preview_text(
        state,
        time,
        control_density == PlayerControlDensity::Regular,
    )
}

fn seek_preview_row(
    state: &PlayerUiState,
    control_density: PlayerControlDensity,
    fraction: f32,
    cx: &mut App,
) -> gpui_kit::Div {
    let fraction = fraction.clamp(0.0, 1.0);
    let label = seek_preview_label(state, control_density, fraction);
    let mut bubble = div()
        .id("player-seek-preview")
        .test_support()
        .role(Role::Status)
        .aria_label(label.clone())
        .absolute()
        .top(px(1.))
        .left(relative(fraction));
    if fraction > 0.5 {
        bubble = bubble.ml(px(-SEEK_PREVIEW_WIDTH));
    }
    let bubble = bubble
        .w(px(SEEK_PREVIEW_WIDTH))
        .h(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .px_2()
        .rounded_full()
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().foreground)
        .child(div().min_w_0().line_clamp(1).child(label));
    h_flex()
        .relative()
        .w_full()
        .h(px(STATUS_ROW_HEIGHT))
        .child(bubble)
}

fn control_status_row(
    state: &PlayerUiState,
    presentation: &PlayerPresentation,
    cx: &mut App,
) -> Option<gpui_kit::Div> {
    if !presentation.overlay.seek_preview_fallback || !seek_controls_enabled(state) {
        return None;
    }
    let fraction = seek_preview_fraction(state, &presentation.overlay)?;
    Some(seek_preview_row(
        state,
        presentation.control_density,
        fraction,
        cx,
    ))
}

fn active_menu_row(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Option<AnyElement> {
    if state.show_tracks {
        Some(tracks_panel(state, on_command, cx))
    } else if state.show_options {
        Some(options_panel(state, on_command, cx))
    } else if state.show_chapters && !state.chapters.is_empty() {
        Some(chapter_list(state, on_command, cx))
    } else {
        None
    }
}

pub(crate) fn control_bar(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    presentation: &PlayerPresentation,
    cx: &mut App,
) -> impl IntoElement + gpui_kit::Styled {
    let control_density = presentation.control_density;
    let (horizontal, vertical) = match control_density {
        PlayerControlDensity::Compact => (rems(0.75), rems(0.5)),
        PlayerControlDensity::Regular => (rems(1.0), rems(0.75)),
    };
    let mut card = v_flex()
        .id("player-control-pill")
        .test_support()
        .w_full()
        .max_w(rems(60.0))
        .rounded(rems(1.25))
        .bg(rgb(PLAYER_BAR_SCRIM))
        .border_1()
        .border_color(cx.theme().border)
        .px(horizontal)
        .py(vertical)
        .gap_2();
    if let Some(status) = control_status_row(state, presentation, cx) {
        card = card.child(status);
    }
    let content = active_menu_row(state, on_command, cx).unwrap_or_else(|| {
        seek_bar(
            state,
            on_command,
            SeekHoverInput::Preview(presentation.overlay.seek_hover),
            cx,
        )
        .into_any_element()
    });
    card = card.child(content);
    card = card.child(
        h_flex()
            .w_full()
            .items_center()
            .gap_x_0p5()
            .gap_y_2()
            .flex_wrap()
            .children(transport_controls(state, on_command, control_density, cx))
            .child(right_controls(state, on_command, control_density, cx)),
    );
    v_flex()
        .w_full()
        .items_center()
        .px_3()
        .pb_3()
        .child(card)
        .id("player-control-bar")
        .test_support()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::player_ui_state::{ChapterUi, SeekDragState};

    fn state_with_chapter() -> PlayerUiState {
        PlayerUiState {
            duration_secs: 600.0,
            chapters: vec![ChapterUi {
                start_secs: 120.0,
                title: "Act Two".to_string(),
            }],
            ..PlayerUiState::default()
        }
    }

    #[test]
    fn seek_preview_label_adds_chapter_title_only_for_regular_density() {
        let state = state_with_chapter();
        assert_eq!(
            seek_preview_label(&state, PlayerControlDensity::Regular, 0.25),
            "2:30 · Act Two"
        );
        assert_eq!(
            seek_preview_label(&state, PlayerControlDensity::Compact, 0.25),
            "2:30"
        );
        assert_eq!(
            seek_preview_label(&state, PlayerControlDensity::Regular, 0.1),
            "1:00",
            "before the first chapter only the time is shown"
        );
    }

    #[test]
    fn seek_preview_fraction_prefers_drag_preview_over_hover() {
        let mut state = state_with_chapter();
        state.position_secs = 60.0;
        let overlay = PlayerOverlayPresentation {
            seek_hover: Some(0.75),
            seek_preview_fallback: true,
        };
        assert_eq!(seek_preview_fraction(&state, &overlay), Some(0.75));
        state.seek_drag = Some(SeekDragState {
            down_fraction: 0.5,
            preview_fraction: Some(0.4),
        });
        assert_eq!(seek_preview_fraction(&state, &overlay), Some(0.4));
    }
}
