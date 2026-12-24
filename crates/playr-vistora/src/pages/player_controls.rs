use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, relative, rems,
    rgb,
};

use crate::player_shell::PlayerOsdView;
use crate::state::player_ui_state::{
    PlayerCommand, PlayerUiState, SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL,
    SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_STEP_SECS, SUBTITLE_SIZE_LABEL,
    current_chapter_index, display_fraction, format_clock, format_subtitle_offset,
    format_subtitle_size_percent, next_chapter_target, prev_chapter_target, seek_controls_enabled,
};
use crate::theme::PLAYER_BAR_SCRIM;

use crate::pages::player::{
    PlayerControlDensity, PlayerHandler, PlayerOverlayPresentation, PlayerPresentation,
};
use crate::pages::player_seek::{SeekHoverInput, seek_bar};
use crate::pages::player_transport::{playback_controls, right_controls, transport_controls};

pub(crate) fn subtitle_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    if !state.subtitle_available {
        return Vec::new();
    }
    let transport_enabled = state.can_embed;
    let enabled = state.subtitles_enabled;
    let at_min = state.subtitle_offset_secs <= -SUBTITLE_OFFSET_MAX_SECS;
    let at_max = state.subtitle_offset_secs >= SUBTITLE_OFFSET_MAX_SECS;
    let toggle_handler = on_command.clone();
    let earlier_handler = on_command.clone();
    let later_handler = on_command.clone();
    let size_handler = on_command.clone();
    let cc_enabled = enabled;
    let primary = cx.theme().primary;
    let mut cc_button = Button::new("player-toggle-subtitles")
        .ghost()
        .small()
        .label("CC")
        .selected(cc_enabled)
        .toggled(cc_enabled)
        .accessibility_label(if enabled {
            "Subtitles on"
        } else {
            "Subtitles off"
        })
        .disabled(!transport_enabled)
        .on_click(move |_, window, cx| {
            toggle_handler(PlayerCommand::ToggleSubtitles, window, cx);
        });
    if cc_enabled {
        cc_button = cc_button.text_color(primary);
    }
    vec![
        cc_button.into_any_element(),
        Button::new("player-sub-offset-earlier")
            .ghost()
            .small()
            .icon(IconName::Minus)
            .accessibility_label(SUBTITLE_EARLIER_LABEL)
            .disabled(!transport_enabled || !enabled || at_min)
            .on_click(move |_, window, cx| {
                earlier_handler(
                    PlayerCommand::AdjustSubtitleOffset(-SUBTITLE_OFFSET_STEP_SECS),
                    window,
                    cx,
                );
            })
            .into_any_element(),
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(format_subtitle_offset(state.subtitle_offset_secs))
            .into_any_element(),
        Button::new("player-sub-offset-later")
            .ghost()
            .small()
            .icon(IconName::Plus)
            .accessibility_label(SUBTITLE_LATER_LABEL)
            .disabled(!transport_enabled || !enabled || at_max)
            .on_click(move |_, window, cx| {
                later_handler(
                    PlayerCommand::AdjustSubtitleOffset(SUBTITLE_OFFSET_STEP_SECS),
                    window,
                    cx,
                );
            })
            .into_any_element(),
        Button::new("player-sub-size")
            .ghost()
            .small()
            .label(format_subtitle_size_percent(state.subtitle_size_percent))
            .accessibility_label(SUBTITLE_SIZE_LABEL)
            .disabled(!transport_enabled || !enabled)
            .on_click(move |_, window, cx| {
                size_handler(PlayerCommand::CycleSubtitleSize, window, cx);
            })
            .into_any_element(),
    ]
}

pub(crate) fn chapter_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    if state.chapters.is_empty() {
        return Vec::new();
    }
    let transport_enabled = state.can_embed;
    let prev_target = prev_chapter_target(&state.chapters, state.position_secs);
    let next_target = next_chapter_target(&state.chapters, state.position_secs);
    let prev_handler = on_command.clone();
    let next_handler = on_command.clone();
    let toggle_handler = on_command.clone();
    vec![
        Button::new("player-prev-chapter")
            .ghost()
            .small()
            .label("PREV CHAPTER")
            .disabled(!transport_enabled || prev_target.is_none())
            .on_click(move |_, window, cx| {
                if let Some(target) = prev_target {
                    prev_handler(PlayerCommand::SeekTo(target), window, cx);
                }
            })
            .into_any_element(),
        Button::new("player-next-chapter")
            .ghost()
            .small()
            .label("NEXT CHAPTER")
            .disabled(!transport_enabled || next_target.is_none())
            .on_click(move |_, window, cx| {
                if let Some(target) = next_target {
                    next_handler(PlayerCommand::SeekTo(target), window, cx);
                }
            })
            .into_any_element(),
        Button::new("player-toggle-chapters")
            .ghost()
            .small()
            .label(if state.show_chapters {
                "HIDE CHAPTERS"
            } else {
                "CHAPTERS"
            })
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                toggle_handler(PlayerCommand::ToggleChapterList, window, cx);
            })
            .into_any_element(),
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(format!("{} chapters", state.chapters.len()))
            .into_any_element(),
    ]
}

pub(crate) fn chapter_list(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let current = current_chapter_index(&state.chapters, state.position_secs);
    let mut list = v_flex().gap_1().px_4().py_2();
    for (index, chapter) in state.chapters.iter().enumerate() {
        let handler = on_command.clone();
        let start = chapter.start_secs;
        let marker = if current == Some(index) { "• " } else { "" };
        list = list.child(
            Button::new(format!("player-chapter-{index}"))
                .ghost()
                .small()
                .label(format!(
                    "{marker}{}  {}",
                    format_clock(start),
                    chapter.title
                ))
                .disabled(!state.can_embed)
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::SeekTo(start), window, cx);
                }),
        );
    }
    div()
        .id("player-chapter-list")
        .max_h(px(160.))
        .overflow_scroll()
        .bg(cx.theme().secondary)
        .border_t_1()
        .border_color(cx.theme().border)
        .child(list)
        .text_color(cx.theme().foreground)
}

pub(crate) fn loop_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    control_density: PlayerControlDensity,
    cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let set_a_handler = on_command.clone();
    let set_b_handler = on_command.clone();
    let clear_handler = on_command.clone();
    let clear_label = match control_density {
        PlayerControlDensity::Compact => "CLEAR",
        PlayerControlDensity::Regular => "CLEAR LOOP",
    };
    let mut controls = vec![
        Button::new("player-loop-set-a")
            .ghost()
            .small()
            .label("SET A")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                set_a_handler(PlayerCommand::SetLoopA, window, cx);
            })
            .into_any_element(),
        Button::new("player-loop-set-b")
            .ghost()
            .small()
            .label("SET B")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                set_b_handler(PlayerCommand::SetLoopB, window, cx);
            })
            .into_any_element(),
    ];
    let status = match (state.loop_a, state.loop_b) {
        (Some(a), Some(b)) => Some(format!("Loop A–B {}–{}", format_clock(a), format_clock(b))),
        (Some(a), None) => Some(format!("A {} · B unset", format_clock(a))),
        (None, Some(b)) => Some(format!("A unset · B {}", format_clock(b))),
        (None, None) => None,
    };
    if let Some(status) = status {
        controls.push(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(status)
                .into_any_element(),
        );
    }
    controls.push(
        Button::new("player-loop-clear")
            .ghost()
            .small()
            .label(clear_label)
            .accessibility_label("CLEAR LOOP")
            .disabled(!transport_enabled || (state.loop_a.is_none() && state.loop_b.is_none()))
            .on_click(move |_, window, cx| {
                clear_handler(PlayerCommand::ClearLoop, window, cx);
            })
            .into_any_element(),
    );
    controls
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
    let mut label = format_clock(time);
    if control_density == PlayerControlDensity::Regular
        && let Some(index) = current_chapter_index(&state.chapters, time)
        && let Some(chapter) = state.chapters.get(index)
        && !chapter.title.trim().is_empty()
    {
        label.push_str(" · ");
        label.push_str(chapter.title.trim());
    }
    label
}

fn osd_status_row(osd: &PlayerOsdView, cx: &mut App) -> gpui_kit::Div {
    h_flex()
        .w_full()
        .h(px(STATUS_ROW_HEIGHT))
        .items_center()
        .justify_center()
        .child(
            h_flex()
                .id("player-osd")
                .test_support()
                .role(Role::Status)
                .aria_label(osd.text.clone())
                .opacity(osd.alpha)
                .max_w_full()
                .px(px(12.))
                .py(px(4.))
                .rounded_full()
                .bg(cx.theme().popover)
                .border_1()
                .border_color(cx.theme().border)
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(osd.text.clone()),
        )
}

fn speed_hold_status_row(cx: &mut App) -> gpui_kit::Div {
    let color = cx.theme().foreground;
    let arrow = || Icon::new(IconName::Play).size_3().text_color(color);
    h_flex()
        .w_full()
        .h(px(STATUS_ROW_HEIGHT))
        .items_center()
        .justify_center()
        .child(
            h_flex()
                .id("player-speed-hold")
                .test_support()
                .role(Role::Status)
                .aria_label("2x playback while held")
                .max_w_full()
                .items_center()
                .gap_1()
                .px(px(12.))
                .py(px(4.))
                .rounded_full()
                .bg(cx.theme().popover)
                .border_1()
                .border_color(cx.theme().border)
                .text_sm()
                .font_semibold()
                .text_color(color)
                .child("2x")
                .child(
                    h_flex()
                        .items_center()
                        .child(arrow())
                        .child(div().ml(px(-4.)).child(arrow())),
                ),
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
    if presentation.overlay.speed_holding {
        return Some(speed_hold_status_row(cx));
    }
    if let Some(osd) = &presentation.overlay.osd {
        return Some(osd_status_row(osd, cx));
    }
    if !seek_controls_enabled(state) {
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

pub(crate) fn control_bar(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    presentation: &PlayerPresentation,
    cx: &mut App,
) -> impl IntoElement + gpui_kit::Styled {
    let control_density = presentation.control_density;
    let horizontal_padding = match control_density {
        PlayerControlDensity::Compact => rems(0.75),
        PlayerControlDensity::Regular => rems(1.0),
    };
    let mut bar = v_flex()
        .gap_2()
        .px(horizontal_padding)
        .py_3()
        .bg(rgb(PLAYER_BAR_SCRIM))
        .border_t_1()
        .border_color(cx.theme().border);
    if let Some(status) = control_status_row(state, presentation, cx) {
        bar = bar.child(status);
    }
    bar = bar.child(seek_bar(
        state,
        on_command,
        SeekHoverInput::Preview(presentation.overlay.seek_hover),
        cx,
    ));
    if let Some(note) = &state.subtitle_note {
        bar = bar.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(note.clone()),
        );
    }
    if state.show_chapters && !state.chapters.is_empty() {
        bar = bar.child(chapter_list(state, on_command, cx));
    }
    bar.child(
        h_flex()
            .items_center()
            .gap_x_0p5()
            .gap_y_2()
            .flex_wrap()
            .children(transport_controls(state, on_command, control_density, cx))
            .children(subtitle_controls(state, on_command, cx))
            .children(playback_controls(state, on_command, cx))
            .children(chapter_controls(state, on_command, cx))
            .children(loop_controls(state, on_command, control_density, cx))
            .child(right_controls(state, on_command, control_density, cx)),
    )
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
            osd: None,
            seek_hover: Some(0.75),
            speed_holding: false,
        };
        assert_eq!(seek_preview_fraction(&state, &overlay), Some(0.75));
        state.seek_drag = Some(SeekDragState {
            down_fraction: 0.5,
            preview_fraction: Some(0.4),
        });
        assert_eq!(seek_preview_fraction(&state, &overlay), Some(0.4));
    }
}
