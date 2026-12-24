use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, rems, rgb,
};

use crate::state::player_ui_state::{
    PlayerCommand, PlayerUiState, SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL,
    SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_STEP_SECS, SUBTITLE_SIZE_LABEL,
    current_chapter_index, format_clock, format_subtitle_offset, format_subtitle_size_percent,
    next_chapter_target, prev_chapter_target,
};
use crate::theme::PLAYER_BAR_SCRIM;

use crate::pages::player::{PlayerControlDensity, PlayerHandler};
use crate::pages::player_seek::seek_bar;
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
        .tooltip(if enabled {
            "Subtitles on — hide them"
        } else {
            "Subtitles off — show them"
        })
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
            .tooltip(SUBTITLE_EARLIER_LABEL)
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
            .tooltip(SUBTITLE_LATER_LABEL)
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
            .tooltip(SUBTITLE_SIZE_LABEL)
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
            .tooltip("Previous chapter")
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
            .tooltip("Next chapter")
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
            .tooltip("Chapter list")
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
                .tooltip("Seek to this chapter")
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
            .tooltip("Set loop start at the current position")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                set_a_handler(PlayerCommand::SetLoopA, window, cx);
            })
            .into_any_element(),
        Button::new("player-loop-set-b")
            .ghost()
            .small()
            .label("SET B")
            .tooltip("Set loop end at the current position")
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
            .tooltip("Clear the A–B loop points")
            .disabled(!transport_enabled || (state.loop_a.is_none() && state.loop_b.is_none()))
            .on_click(move |_, window, cx| {
                clear_handler(PlayerCommand::ClearLoop, window, cx);
            })
            .into_any_element(),
    );
    controls
}

pub(crate) fn control_bar(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    control_density: PlayerControlDensity,
    cx: &mut App,
) -> impl IntoElement + gpui_kit::Styled {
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
        .border_color(cx.theme().border)
        .child(seek_bar(state, on_command, cx));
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
