use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, relative, rems,
    rgb,
};

use crate::state::player_ui_state::{
    PlayerCommand, PlayerUiState, SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL,
    SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_STEP_SECS, SUBTITLE_SIZE_LABEL,
    current_chapter_index, display_fraction, format_audio_track_label, format_clock,
    format_subtitle_offset, format_subtitle_size_percent, next_chapter_target, prev_chapter_target,
    seek_controls_enabled, seek_preview_text,
};
use crate::theme::PLAYER_BAR_SCRIM;

use crate::pages::player::{
    PlayerControlDensity, PlayerHandler, PlayerOverlayPresentation, PlayerPresentation,
};
use crate::pages::player_seek::{SeekHoverInput, seek_bar};
use crate::pages::player_transport::{right_controls, transport_controls};

fn group_label(text: &'static str, cx: &mut App) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}

fn subtitle_options_group(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Option<AnyElement> {
    if !state.subtitle_available {
        return None;
    }
    let transport_enabled = state.can_embed;
    let enabled = state.subtitles_enabled;
    let at_min = state.subtitle_offset_secs <= -SUBTITLE_OFFSET_MAX_SECS;
    let at_max = state.subtitle_offset_secs >= SUBTITLE_OFFSET_MAX_SECS;
    let earlier_handler = on_command.clone();
    let later_handler = on_command.clone();
    let size_handler = on_command.clone();
    Some(
        h_flex()
            .items_center()
            .gap_1()
            .child(group_label("Subtitles", cx))
            .child(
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
            )
            .child(
                div()
                    .min_w(px(38.))
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format_subtitle_offset(state.subtitle_offset_secs)),
            )
            .child(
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
            )
            .child(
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
            )
            .into_any_element(),
    )
}

fn audio_options_group(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Option<AnyElement> {
    let label = format_audio_track_label(state.audio_track_count, state.audio_active)?;
    let short = label.strip_prefix("Audio ").unwrap_or(&label).to_string();
    let handler = on_command.clone();
    let transport_enabled = state.can_embed;
    Some(
        h_flex()
            .items_center()
            .gap_1()
            .child(group_label("Audio", cx))
            .child(
                Button::new("player-cycle-audio-track")
                    .ghost()
                    .small()
                    .icon(IconName::AudioLines)
                    .label(short)
                    .accessibility_label("Audio track")
                    .disabled(!transport_enabled)
                    .on_click(move |_, window, cx| {
                        handler(PlayerCommand::CycleAudioTrack, window, cx);
                    })
                    .into_any_element(),
            )
            .into_any_element(),
    )
}

fn loop_options_group(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> AnyElement {
    let transport_enabled = state.can_embed;
    let set_a_handler = on_command.clone();
    let set_b_handler = on_command.clone();
    let clear_handler = on_command.clone();
    let status = match (state.loop_a, state.loop_b) {
        (Some(a), Some(b)) => Some(format!("Loop A–B {}–{}", format_clock(a), format_clock(b))),
        (Some(a), None) => Some(format!("A {} · B unset", format_clock(a))),
        (None, Some(b)) => Some(format!("A unset · B {}", format_clock(b))),
        (None, None) => None,
    };
    let mut group = h_flex()
        .items_center()
        .gap_1()
        .child(group_label("Loop", cx))
        .child(
            Button::new("player-loop-set-a")
                .ghost()
                .small()
                .label("A")
                .accessibility_label("Set loop A")
                .disabled(!transport_enabled)
                .on_click(move |_, window, cx| {
                    set_a_handler(PlayerCommand::SetLoopA, window, cx);
                })
                .into_any_element(),
        )
        .child(
            Button::new("player-loop-set-b")
                .ghost()
                .small()
                .label("B")
                .accessibility_label("Set loop B")
                .disabled(!transport_enabled)
                .on_click(move |_, window, cx| {
                    set_b_handler(PlayerCommand::SetLoopB, window, cx);
                })
                .into_any_element(),
        );
    if let Some(status) = status {
        group = group.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(status),
        );
    }
    group
        .child(
            Button::new("player-loop-clear")
                .ghost()
                .small()
                .icon(IconName::X)
                .accessibility_label("Clear loop")
                .disabled(!transport_enabled || (state.loop_a.is_none() && state.loop_b.is_none()))
                .on_click(move |_, window, cx| {
                    clear_handler(PlayerCommand::ClearLoop, window, cx);
                })
                .into_any_element(),
        )
        .into_any_element()
}

pub(crate) fn options_panel(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut groups: Vec<AnyElement> = Vec::new();
    if let Some(group) = subtitle_options_group(state, on_command, cx) {
        groups.push(group);
    }
    if let Some(group) = audio_options_group(state, on_command, cx) {
        groups.push(group);
    }
    groups.push(loop_options_group(state, on_command, cx));
    v_flex()
        .id("player-options-panel")
        .test_support()
        .w_full()
        .gap_2()
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_x_4()
                .gap_y_2()
                .children(groups),
        )
}

pub(crate) fn chapter_list(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let current = current_chapter_index(&state.chapters, state.position_secs);
    let transport_enabled = state.can_embed;
    let prev_target = prev_chapter_target(&state.chapters, state.position_secs);
    let next_target = next_chapter_target(&state.chapters, state.position_secs);
    let prev_handler = on_command.clone();
    let next_handler = on_command.clone();
    let header = h_flex()
        .items_center()
        .gap_1()
        .px_4()
        .pt_2()
        .child(
            Button::new("player-prev-chapter")
                .ghost()
                .small()
                .icon(IconName::ChevronUp)
                .accessibility_label("Previous chapter")
                .disabled(!transport_enabled || prev_target.is_none())
                .on_click(move |_, window, cx| {
                    if let Some(target) = prev_target {
                        prev_handler(PlayerCommand::SeekTo(target), window, cx);
                    }
                })
                .into_any_element(),
        )
        .child(
            Button::new("player-next-chapter")
                .ghost()
                .small()
                .icon(IconName::ChevronDown)
                .accessibility_label("Next chapter")
                .disabled(!transport_enabled || next_target.is_none())
                .on_click(move |_, window, cx| {
                    if let Some(target) = next_target {
                        next_handler(PlayerCommand::SeekTo(target), window, cx);
                    }
                })
                .into_any_element(),
        );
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
    v_flex()
        .id("player-chapter-list")
        .test_support()
        .max_h(px(160.))
        .overflow_scroll()
        .bg(cx.theme().secondary)
        .border_t_1()
        .border_color(cx.theme().border)
        .text_color(cx.theme().foreground)
        .child(header)
        .child(list)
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
    if state.show_options {
        card = card.child(options_panel(state, on_command, cx));
    }
    if state.show_chapters && !state.chapters.is_empty() {
        card = card.child(chapter_list(state, on_command, cx));
    }
    if let Some(note) = &state.subtitle_note {
        card = card.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(note.clone()),
        );
    }
    card = card.child(seek_bar(
        state,
        on_command,
        SeekHoverInput::Preview(presentation.overlay.seek_hover),
        cx,
    ));
    card = card.child(
        h_flex()
            .w_full()
            .items_center()
            .gap_x_0p5()
            .gap_y_2()
            .flex_wrap()
            .children(transport_controls(
                state,
                on_command,
                control_density,
                &presentation.overlay,
                cx,
            ))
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
            osd: None,
            seek_hover: Some(0.75),
            seek_preview_fallback: true,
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
