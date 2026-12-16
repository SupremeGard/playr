//! Extracted from `player.rs` (issue #126); see `player` module docs.

use gpui_kit::assets::IconName;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, rgb,
};

use crate::vistora::state::player_ui_state::{
    PlayerCommand, PlayerUiState, SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_STEP_SECS,
    current_chapter_index, format_clock, format_subtitle_offset, next_chapter_target,
    prev_chapter_target,
};
use crate::vistora::theme::PLAYER_BAR_SCRIM;

use crate::vistora::pages::player::PlayerHandler;
use crate::vistora::pages::player_seek::seek_bar;
use crate::vistora::pages::player_transport::{
    playback_controls, right_controls, transport_controls,
};

/// Subtitle cluster (empty unless this play has a track): CC
/// toggle, −/+ delay in 0.5s steps with the current offset label,
/// and the size-cycle button. Delay/size apply only while subtitles
/// are shown.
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
    // CC on-state (issue #80 B7f, B6 A12): `.selected(true)` is the
    // crate's pressed-style API (rail precedent in
    // `components/sidebar.rs`); the instance `text_color(primary)`
    // refinement replays inside the selected style (pinned
    // gpui-component `button.rs` render), so the on-state reads amber
    // text on the selected fill. `.toggled(enabled)` carries the
    // pressed state to assistive tech (`aria_toggled`), and the
    // accessibility name states on/off dynamically; the tooltip
    // keeps its longer action wording.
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
            .tooltip("Subtitles earlier (0.5s)")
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
            .tooltip("Subtitles later (0.5s)")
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
            .label(format!("{}%", state.subtitle_size_percent))
            .tooltip("Subtitle size")
            .disabled(!transport_enabled || !enabled)
            .on_click(move |_, window, cx| {
                size_handler(PlayerCommand::CycleSubtitleSize, window, cx);
            })
            .into_any_element(),
    ]
}

/// Chapter cluster (issue #67): prev/next chapter (targets computed
/// from the current position by the pure nav fns, like the ±10s
/// buttons) and the list toggle. Empty unless the shell probed
/// chapters for this play — no chapters, no buttons, ever.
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

/// Chapter list row (issue #67): one button per probed chapter
/// (start clock + title, current chapter marked), click seeks.
/// Scrolls internally so a long chapter list cannot push the
/// transport bar off-screen. Only called with chapters present.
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

/// A–B loop cluster (issue #67): Set A / Set B at the current
/// position, the honest status label (`Loop A–B …` only when both
/// markers form a valid range; the unset side named otherwise),
/// and Clear (disabled until a marker exists — never a fake
/// control). Works on any embedded source: the bridge repeats the
/// range on `timeupdate`.
pub(crate) fn loop_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let set_a_handler = on_command.clone();
    let set_b_handler = on_command.clone();
    let clear_handler = on_command.clone();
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
            .label("CLEAR LOOP")
            .tooltip("Clear the A–B loop points")
            .disabled(!transport_enabled || (state.loop_a.is_none() && state.loop_b.is_none()))
            .on_click(move |_, window, cx| {
                clear_handler(PlayerCommand::ClearLoop, window, cx);
            })
            .into_any_element(),
    );
    controls
}

/// Always-visible transport bar: seek track, times, title, and controls.
/// The buttons row wraps (`flex_wrap`) instead of overflowing when
/// every cluster is present (approved V3 auto-height wrap): the seek
/// row and any chapter-list row stay where they are, and the bar
/// grows to its natural wrapped height (see [`CONTROL_BAR_HEIGHT`]).
pub(crate) fn control_bar(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    // Solid near-black band (issue #80 B7f, B6 A11): layout bar, not
    // an overlay — the native WebView occludes GPUI overlays. Token
    // `PLAYER_BAR_SCRIM` from B7a; seek row, chapter list and the
    // `flex_wrap` button row keep their positions unchanged.
    let mut bar = v_flex()
        .gap_2()
        .px_4()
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
            .gap_2()
            .flex_wrap()
            .children(transport_controls(state, on_command, cx))
            .children(subtitle_controls(state, on_command, cx))
            .children(playback_controls(state, on_command, cx))
            .children(chapter_controls(state, on_command, cx))
            .children(loop_controls(state, on_command, cx))
            .children(right_controls(state, on_command, cx)),
    )
}
