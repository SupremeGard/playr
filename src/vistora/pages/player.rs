//! Embedded-player page: dumb always-visible transport bar over the video surface.
//! Renders [`PlayerUiState`], forwards interactions as [`PlayerCommand`] via
//! [`PlayerHandler`]; shell owns WebView, session, and key/action bindings
//! ([`PLAYER_CONTEXT`]).
//!
//! Seek is custom, not pinned gpui-kit 0.13.0 `Slider`:
//! `Slider::new(&Entity<SliderState>)` offers no range/value/on_change builder, and the
//! retained entity's mutators (`&mut Window` + owner `Context`) and change events
//! (`subscribe_in`) cannot be driven from [`render`], which gets only `&mut App`. The
//! one active drag is therefore the shell-owned [`PlayerUiState::seek_drag`] slot
//! (#87), forwarded as [`PlayerCommand::SeekDrag`].
//!
//! Keyboard layering: root context is palette-while-open, else [`PLAYER_CONTEXT`] on
//! this page — Esc (`PlayerCommand::Escape` via `PlayerBack`) dismisses Up-Next, else
//! exits fullscreen only, never leaves the player (Back's job), and
//! notifications-popover Esc must not steal it here.
//!
//! Details:
//! - Drag: hit-area div captures bounds (`on_children_prepainted`); press seeks
//!   (`SeekTo`), move with left button held previews fill + time label only,
//!   release commits one `SeekTo`,
//!   leave/release-outside cancels; pure
//!   [`crate::vistora::player_ui_state::reduce_seek_drag`] decides, shell clears
//!   the slot on release/cancel.
//! - Precise/volume: keyboard-focusable −10s/+10s `Button`s emit `SeekTo`; volume is
//!   buttons only (mute, −/+) emitting `SetVolume`. A future shell-owned `SliderState`
//!   could replace the track without changing [`PlayerCommand`].
//! - Surface: video area uses theme `background` (no black token, so the Back
//!   overlay and buffering label keep contrast in both themes); control bar sits
//!   on solid `PLAYER_BAR_SCRIM` with `border_t`.
//! - Shortcuts (#67): ↑/↓ volume, `</>` speed, `n`/`p` episodes, digits 1–9 seek, wired
//!   in shell GPUI actions/digit keydown and bridge JS keydown (host-owned deduped; see
//!   `stream_format_service`); no `?` overlay — the native surface would occlude it, so
//!   keys are named in tooltips.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::StyledImage as _;
use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::{
    AnyElement, App, Bounds, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, StatefulInteractiveElement as _,
    Styled as _, Window, div, px, relative, rgb,
};

use crate::vistora::components::states::{empty_state, empty_state_with_icon};
use crate::vistora::player_ui_state::{
    PlayerCommand, PlayerUiState, SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_STEP_SECS,
    SeekDragEvent, UpNextCard, clamp_volume, current_chapter_index, display_fraction,
    display_position_secs, format_audio_track_label, format_clock, format_speed_label,
    format_subtitle_offset, next_chapter_target, prev_chapter_target, seek_controls_enabled,
    seek_fraction, seek_target, up_next_label,
};
use crate::vistora::theme::PLAYER_BAR_SCRIM;

/// Key context the shell binds player actions under (see module docs).
pub(crate) const PLAYER_CONTEXT: &str = "VistoraPlayer";
/// Callback invoked for every [`PlayerCommand`] (owned by the shell).
pub(crate) type PlayerHandler = Rc<dyn Fn(PlayerCommand, &mut Window, &mut App)>;
/// Fraction of the painted track at window x `x`, from the bounds slot
/// captured at prepaint; `None` before the first paint.
fn track_fraction(slot: &Rc<RefCell<Option<Bounds<Pixels>>>>, x: Pixels) -> Option<f32> {
    slot.borrow().and_then(|bounds| {
        seek_fraction(
            f32::from(x),
            f32::from(bounds.origin.x),
            f32::from(bounds.size.width),
        )
    })
}

/// Icon for the current loudness: nothing audible shows the muted glyph.
fn volume_icon(volume: f32, muted: bool) -> IconName {
    if muted || volume <= 0.0 {
        IconName::VolumeX
    } else if volume < 0.5 {
        IconName::Volume1
    } else {
        IconName::Volume2
    }
}

/// Clickable-and-draggable-to-seek track: border-token bar with a primary fill
/// sized to the elapsed (or previewed) fraction, inside a taller
/// (`py_2`) hit area (see module docs for why this is not a `Slider`).
/// Press seeks immediately; dragging previews without seeking; release
/// commits once (see [`reduce_seek_drag`]); with an unknown/invalid
/// duration (or when embedding is unavailable, mirroring the ±10s
/// buttons) every pointer event is a no-op.
fn seek_bar(state: &PlayerUiState, on_command: &PlayerHandler, cx: &mut App) -> impl IntoElement {
    seek_bar_with_id(state, on_command, cx, "player-seek-bar")
}

/// [`seek_bar`] parameterized by element id, so the mini strip's
/// bar (issue #67) mounts under its own id while driving the same
/// drag reducer and `SeekTo` commands on the same session.
fn seek_bar_with_id(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
    bar_id: &'static str,
) -> impl IntoElement {
    let seek_enabled = seek_controls_enabled(state);
    let fraction = if seek_enabled {
        display_fraction(state, state.seek_drag)
    } else {
        display_fraction(state, None)
    };
    // Track bounds captured at prepaint (children[0] below) and read by
    // the mouse handlers from the same render's element tree.
    let bounds_slot: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    let prepaint_slot = Rc::clone(&bounds_slot);
    let down_slot = Rc::clone(&bounds_slot);
    let move_slot = Rc::clone(&bounds_slot);
    let up_slot = Rc::clone(&bounds_slot);
    let down_handler = on_command.clone();
    let move_handler = on_command.clone();
    let up_handler = on_command.clone();
    let up_out_handler = on_command.clone();
    let hover_handler = on_command.clone();
    let mut hit_div = div().w_full().py_2();
    if seek_enabled {
        hit_div = hit_div.cursor_pointer();
    }
    // `on_children_prepainted` is a `Div` method, so it is attached
    // before `.id()` makes the div stateful for `on_hover`.
    hit_div
        .on_children_prepainted(move |children, _window, _cx| {
            *prepaint_slot.borrow_mut() = children.first().copied();
        })
        .id(bar_id)
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                if !seek_enabled {
                    return;
                }
                let frac = track_fraction(&down_slot, event.position.x);
                down_handler(
                    PlayerCommand::SeekDrag(SeekDragEvent::Down(frac)),
                    window,
                    cx,
                );
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            // `on_mouse_move` fires bubble-phase over the hit area only;
            // leaving the area mid-drag stops these and cancels via
            // `on_hover` below instead.
            if !event.dragging() {
                // Clear a stale drag whose release was never delivered
                // (e.g. released outside the window); no-op normally.
                move_handler(PlayerCommand::SeekDrag(SeekDragEvent::Cancel), window, cx);
                return;
            }
            let frac = track_fraction(&move_slot, event.position.x);
            move_handler(
                PlayerCommand::SeekDrag(SeekDragEvent::Move(frac)),
                window,
                cx,
            );
        })
        .on_mouse_up(
            MouseButton::Left,
            move |event: &MouseUpEvent, window, cx| {
                let frac = track_fraction(&up_slot, event.position.x);
                up_handler(PlayerCommand::SeekDrag(SeekDragEvent::Up(frac)), window, cx);
            },
        )
        .on_mouse_up_out(
            MouseButton::Left,
            // Released outside the hit area: cancel, never commit.
            move |_event: &MouseUpEvent, window, cx| {
                up_out_handler(PlayerCommand::SeekDrag(SeekDragEvent::Cancel), window, cx);
            },
        )
        .on_hover(move |hovered: &bool, window, cx| {
            // Left the hit area mid-drag: revert the preview.
            if !*hovered {
                hover_handler(PlayerCommand::SeekDrag(SeekDragEvent::Cancel), window, cx);
            }
        })
        .child(seek_track(state, fraction, cx))
}

/// The visible track inside the seek hit area: border-token bar with a primary
/// fill sized to `fraction` (elapsed, or the drag preview while scrubbing),
/// plus chapter ticks (issue #67) — thin foreground marks at each
/// probed chapter start strictly inside the track. No chapters
/// (the common case) renders exactly the pre-#67 track. The mini
/// seek bar shares this track, so it shows the same ticks.
#[expect(
    clippy::cast_possible_truncation,
    reason = "tick position is a relative-width fraction; precision is irrelevant"
)]
fn seek_track(state: &PlayerUiState, fraction: f32, cx: &mut App) -> impl IntoElement {
    let mut track = div()
        .relative()
        .w_full()
        .h_1p5()
        .rounded_full()
        // Remainder uses the border token, not muted: in this theme
        // muted equals the secondary bar background (#17191F, theme.rs),
        // which would make the unfilled track invisible against the bar.
        .bg(cx.theme().border)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(fraction))
                .rounded_full()
                .bg(cx.theme().primary),
        );
    if seek_controls_enabled(state) {
        for chapter in &state.chapters {
            let tick = (chapter.start_secs / state.duration_secs) as f32;
            if tick > 0.0 && tick < 1.0 {
                track = track.child(
                    div()
                        .absolute()
                        .left(relative(tick))
                        .top_0()
                        .h_full()
                        .w(px(2.))
                        .bg(cx.theme().foreground),
                );
            }
        }
    }
    track
}

/// Centered material for the video area when the format cannot embed.
fn not_embeddable(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let body = state.embed_note.clone().unwrap_or_else(|| {
        "This format can't be played in the embedded player. \
         Open it in your external player instead."
            .to_string()
    });
    let handler = on_command.clone();
    let mut panel = v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .p_6()
        .child(empty_state_with_icon(
            "This title can't be embedded",
            &body,
            IconName::MonitorX,
            None,
            cx,
        ));
    // The external offer exists only where the mode allows fallback
    // (`external_allowed`) and a genuine failure was latched
    // (`fallback_reason` set by the shell) — Integrated-only mode
    // shows the explanation with no VLC button anywhere.
    if state.external_allowed && state.fallback_reason.is_some() {
        panel = panel.child(
            Button::new("player-open-external-embed")
                .primary()
                .icon(IconName::ExternalLink)
                .label("OPEN IN EXTERNAL PLAYER")
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::OpenExternal, window, cx);
                }),
        );
    }
    div().absolute().inset_0().child(panel)
}

/// Centered panel for a temporary loading failure: the media itself
/// is not claimed unsupported, so the offer is Retry ([`PlayerCommand::Retry`]),
/// not the external player. Mirrors [`not_embeddable`]'s layout; the
/// transport bar stays visible underneath (see [`render`]).
fn temporary_error_panel(note: &str, on_command: &PlayerHandler, cx: &mut App) -> impl IntoElement {
    let handler = on_command.clone();
    div().absolute().inset_0().child(
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .child(empty_state("The stream is having trouble", note, cx))
            .child(
                Button::new("player-retry")
                    .primary()
                    .icon(IconName::RotateCw)
                    .label("TRY AGAIN")
                    .on_click(move |_, window, cx| {
                        handler(PlayerCommand::Retry, window, cx);
                    }),
            ),
    )
}

/// Centered buffering indicator over the video area.
fn buffering_indicator(cx: &mut App) -> impl IntoElement {
    div().absolute().inset_0().child(
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(Spinner::new())
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child("Buffering…"),
            ),
    )
}

/// Up-Next countdown card (issue #67): a layout row above the
/// transport bar (never over the native video surface, which would
/// occlude it). Cancel dismisses without playing; Play now skips the
/// rest of the countdown. Esc dismisses via the shell's Escape arm.
fn up_next_card(card: &UpNextCard, on_command: &PlayerHandler, cx: &mut App) -> impl IntoElement {
    let cancel_handler = on_command.clone();
    let play_handler = on_command.clone();
    h_flex()
        .items_center()
        .gap_2()
        .px_4()
        .py_2()
        .bg(cx.theme().secondary)
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .line_clamp(1)
                .child(up_next_label(card)),
        )
        .child(
            Button::new("player-up-next-cancel")
                .ghost()
                .small()
                .label("CANCEL")
                .tooltip("Don't play the next episode")
                .on_click(move |_, window, cx| {
                    cancel_handler(PlayerCommand::CancelUpNext, window, cx);
                }),
        )
        .child(
            Button::new("player-up-next-play-now")
                .primary()
                .small()
                .label("PLAY NOW")
                .tooltip("Play the next episode now")
                .on_click(move |_, window, cx| {
                    play_handler(PlayerCommand::PlayUpNextNow, window, cx);
                }),
        )
}

/// Subtitle cluster (empty unless this play has a track): CC
/// toggle, −/+ delay in 0.5s steps with the current offset label,
/// and the size-cycle button. Delay/size apply only while subtitles
/// are shown.
fn subtitle_controls(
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
fn chapter_controls(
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
fn chapter_list(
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
fn loop_controls(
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
fn control_bar(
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

/// Back, play/pause, ±10s seek, times, and the (flexible) title. The
/// in-bar Back duplicates the video overlay Back because a native
/// WebView surface occludes GPUI overlays on Windows.
fn transport_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let seek_enabled = seek_controls_enabled(state);
    let back_handler = on_command.clone();
    let play_handler = on_command.clone();
    let seek_back_handler = on_command.clone();
    let seek_forward_handler = on_command.clone();
    let seek_back = seek_target(state.position_secs, -10.0, state.duration_secs);
    let seek_forward = seek_target(state.position_secs, 10.0, state.duration_secs);

    let mut controls = vec![
        Button::new("player-back-bar")
            .ghost()
            .small()
            .icon(IconName::ArrowLeft)
            .label("BACK")
            .on_click(move |_, window, cx| {
                back_handler(PlayerCommand::Back, window, cx);
            })
            .into_any_element(),
        Button::new("player-toggle-play")
            .primary()
            .small()
            .icon(if state.playing {
                IconName::Pause
            } else {
                IconName::Play
            })
            .label(if state.playing { "PAUSE" } else { "PLAY" })
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                play_handler(PlayerCommand::TogglePlay, window, cx);
            })
            .into_any_element(),
        Button::new("player-seek-back")
            .ghost()
            .small()
            .icon(IconName::RotateCcw)
            .tooltip("Back 10 seconds")
            .disabled(!seek_enabled)
            .on_click(move |_, window, cx| {
                seek_back_handler(PlayerCommand::SeekTo(seek_back), window, cx);
            })
            .into_any_element(),
        Button::new("player-seek-forward")
            .ghost()
            .small()
            .icon(IconName::RotateCw)
            .tooltip("Forward 10 seconds")
            .disabled(!seek_enabled)
            .on_click(move |_, window, cx| {
                seek_forward_handler(PlayerCommand::SeekTo(seek_forward), window, cx);
            })
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().foreground)
            .child(format_clock(display_position_secs(state, state.seek_drag)))
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("/")
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(format_clock(state.duration_secs))
            .into_any_element(),
        div()
            .flex_1()
            .min_w_0()
            .text_sm()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .line_clamp(1)
            .child(state.title.clone())
            .into_any_element(),
    ];
    // Episode navigation (issue #36): Back, Prev?, Play, Next?, …
    let mut nav = episode_nav_buttons(state, on_command).into_iter();
    if state.has_prev_episode
        && let Some(button) = nav.next()
    {
        controls.insert(1, button);
    }
    if state.has_next_episode {
        let at = if state.has_prev_episode { 3 } else { 2 };
        if let Some(button) = nav.next() {
            controls.insert(at, button);
        }
    }
    controls
}

/// Prev/Next episode buttons (issue #36), in that order and each only
/// when the shell verified that neighbour (`has_*` seeded at session
/// start from the verified episode list); unknown neighbours hide
/// the buttons entirely — never guessed.
fn episode_nav_buttons(state: &PlayerUiState, on_command: &PlayerHandler) -> Vec<AnyElement> {
    let mut buttons = Vec::new();
    if state.has_prev_episode {
        let handler = on_command.clone();
        buttons.push(
            Button::new("player-prev-episode")
                .ghost()
                .small()
                .label("PREV")
                .tooltip("Previous episode (p)")
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::PrevEpisode, window, cx);
                })
                .into_any_element(),
        );
    }
    if state.has_next_episode {
        let handler = on_command.clone();
        buttons.push(
            Button::new("player-next-episode")
                .ghost()
                .small()
                .label("NEXT")
                .tooltip("Next episode (n)")
                .on_click(move |_, window, cx| {
                    handler(PlayerCommand::NextEpisode, window, cx);
                })
                .into_any_element(),
        );
    }
    buttons
}

/// Speed-cycle button (always, showing the current rate) and the
/// audio-track cycle button (only when the bridge reported more than
/// one audio track; hidden when the count is unknown — WebKitGTK may
/// not expose `audioTracks` at all).
fn playback_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    _cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let speed_handler = on_command.clone();
    let audio_handler = on_command.clone();
    let mut controls = vec![
        Button::new("player-cycle-speed")
            .ghost()
            .small()
            .label(format_speed_label(state.speed))
            .tooltip("Playback speed (comma/period keys)")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                speed_handler(PlayerCommand::CycleSpeed, window, cx);
            })
            .into_any_element(),
    ];
    if let Some(label) = format_audio_track_label(state.audio_track_count, state.audio_active) {
        controls.push(
            Button::new("player-cycle-audio-track")
                .ghost()
                .small()
                .label(label.to_uppercase())
                .tooltip("Audio track")
                .disabled(!transport_enabled)
                .on_click(move |_, window, cx| {
                    audio_handler(PlayerCommand::CycleAudioTrack, window, cx);
                })
                .into_any_element(),
        );
    }
    controls
}

/// Volume cluster, external-player shortcut, and fullscreen.
fn right_controls(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    let transport_enabled = state.can_embed;
    let volume = clamp_volume(state.volume);
    let volume_down_handler = on_command.clone();
    let mute_handler = on_command.clone();
    let volume_up_handler = on_command.clone();
    let external_handler = on_command.clone();
    let fullscreen_handler = on_command.clone();
    let volume_down = clamp_volume(volume - 0.1);
    let volume_up = clamp_volume(volume + 0.1);
    let volume_label = if state.muted {
        "Muted".to_string()
    } else {
        format!("{:.0}%", volume * 100.0)
    };

    let mut controls = vec![
        Button::new("player-volume-down")
            .ghost()
            .small()
            .icon(IconName::Minus)
            .tooltip("Volume down (Down arrow)")
            .disabled(!transport_enabled || volume <= 0.0)
            .on_click(move |_, window, cx| {
                volume_down_handler(PlayerCommand::SetVolume(volume_down), window, cx);
            })
            .into_any_element(),
        Button::new("player-toggle-mute")
            .ghost()
            .small()
            .icon(volume_icon(volume, state.muted))
            .tooltip(if state.muted { "Unmute" } else { "Mute" })
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                mute_handler(PlayerCommand::ToggleMute, window, cx);
            })
            .into_any_element(),
        Button::new("player-volume-up")
            .ghost()
            .small()
            .icon(IconName::Plus)
            .tooltip("Volume up (Up arrow)")
            .disabled(!transport_enabled || volume >= 1.0)
            .on_click(move |_, window, cx| {
                volume_up_handler(PlayerCommand::SetVolume(volume_up), window, cx);
            })
            .into_any_element(),
        div()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(volume_label)
            .into_any_element(),
        Button::new("player-fullscreen")
            .ghost()
            .small()
            .icon(IconName::Maximize)
            .tooltip("Fullscreen")
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                fullscreen_handler(PlayerCommand::Fullscreen, window, cx);
            })
            .into_any_element(),
    ];
    // Manual external escape hatch: present only where fallback is
    // allowed (hidden entirely in Integrated-player-only mode). It
    // stays available during successful integrated playback in
    // fallback mode as a user choice; automatic fallback happens
    // only via the failure offer panel.
    if state.external_allowed {
        controls.insert(
            controls.len() - 1,
            Button::new("player-open-external")
                .ghost()
                .small()
                .icon(IconName::ExternalLink)
                .label("OPEN IN EXTERNAL PLAYER")
                .on_click(move |_, window, cx| {
                    external_handler(PlayerCommand::OpenExternal, window, cx);
                })
                .into_any_element(),
        );
    }
    controls
}

/// Render the embedded player: full-height video area (Back overlay,
/// buffering spinner, or the not-embeddable empty state) over the transport
/// bar. `video_slot` is the integrator's surface element, used as given.
pub(crate) fn render(
    state: &PlayerUiState,
    video_slot: AnyElement,
    on_command: PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let back_handler = on_command.clone();
    let mut video = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .bg(cx.theme().background);
    if state.can_embed {
        video = video.child(video_slot);
        if let Some(note) = &state.error_note {
            // Temporary failure takes precedence over the spinner:
            // buffering is cleared when the note is set, but guard
            // anyway so the Retry panel is never hidden behind it.
            video = video.child(temporary_error_panel(note, &on_command, cx));
        } else if state.buffering {
            video = video.child(buffering_indicator(cx));
        }
    } else {
        // Keep the WebView entity mounted (zero-size, hidden) even on
        // the failure/offer page: gpui-webview prepaints it with empty
        // bounds, which hides the native surface while preserving the
        // loaded document — an element omitted from the tree would
        // leave its last native bounds on screen (Windows). See
        // `render_mini` and the shell's mount invariant (issue #34).
        video = video.child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .w(px(0.))
                .h(px(0.))
                .overflow_hidden()
                .child(video_slot),
        );
        video = video.child(not_embeddable(state, &on_command, cx));
    }
    let chrome = state.chrome_progress.clamp(0.0, 1.0);
    if chrome > 0.0 {
        // Scrim behind the ghost Back button (T9f): a translucent
        // background fill so the button stays legible over bright video
        // frames. `Hsla::alpha` is gpui-pre 0.3.16 `color.rs:667`;
        // the theme background token is an Hsla, so this sets its
        // alpha absolutely (crate code uses the sibling
        // `.opacity(..)` multiplier idiom on theme tokens).
        video = video.child(
            div().absolute().top_4().left_4().opacity(chrome).child(
                div()
                    .rounded_lg()
                    .bg(cx.theme().background.alpha(0.7))
                    .child(
                        Button::new("player-back")
                            .ghost()
                            .icon(IconName::ArrowLeft)
                            .label("BACK")
                            .on_click(move |_, window, cx| {
                                back_handler(PlayerCommand::Back, window, cx);
                            }),
                    ),
            ),
        );
    }

    let mut page = v_flex()
        .flex_1()
        .h_full()
        .min_h_0()
        .w_full()
        .bg(cx.theme().background)
        .child(video);
    if let Some(card) = &state.up_next {
        page = page.child(up_next_card(card, &on_command, cx));
    }
    if chrome >= 1.0 {
        page = page.child(control_bar(state, &on_command, cx));
    } else if chrome > 0.0 {
        // Mid-animation: shrink + fade the bar so the video grows
        // smoothly into the freed space instead of jumping.
        page = page.child(
            div()
                .h(px(chrome * CONTROL_BAR_HEIGHT))
                .overflow_hidden()
                .opacity(chrome)
                .child(control_bar(state, &on_command, cx)),
        );
    }
    page
}

/// Reference height of the transport control bar in pixels, measured
/// from the approved `figma/redesign/player.svg` frame at 1280px wide
/// (bar rect y790 h110: `py_3` 24 + seek hit 22 + gap 8 + two 24px
/// button rows with an 8px gap). Used only to scale the mid-fade
/// collapse in [`render`] (height = chrome × this reference, overflow
/// hidden): at chrome >= 1 the bar renders at its natural wrapped
/// height, unclipped. No measured-height animation is attempted (no
/// GPUI measure API is assumed), so a wrapped bar taller than this
/// reference clips during the fade until fully shown.
const CONTROL_BAR_HEIGHT: f32 = 110.0;

/// Mini-player video box size (issue #34): 16:9 at 320×180. The
/// embed page's video fills its viewport, so the wry surface simply
/// re-renders smaller when gpui-webview prepaints these bounds.
const MINI_VIDEO_WIDTH: f32 = 320.0;
const MINI_VIDEO_HEIGHT: f32 = 180.0;

/// Render the mini-player strip (issue #34): the live video surface
/// at mini size beside a compact transport (poster/title, seek bar
/// (issue #67), play-pause, ±10s, episode neighbours when verified,
/// Expand, Close). Shares the full player's [`PlayerUiState`] and
/// [`PlayerCommand`] surface — no second player state.
///
/// Layout rule (gpui-webview 0.13.0): without window composition the
/// native view covers GPUI content *inside its bounds* (and on
/// Windows can only clip to them), so no GPUI control may overlap
/// the video box. The transport therefore sits beside the surface,
/// never over it — the same reason the full player's Back is
/// duplicated in its bar. Fullscreen is deliberately not offered
/// here: the shell's OS-fullscreen layout is Player-page-only, so
/// Expand (then Fullscreen there) is the path.
pub(crate) fn render_mini(
    state: &PlayerUiState,
    poster_path: Option<&std::path::Path>,
    video_slot: AnyElement,
    on_command: PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .items_stretch()
        .bg(cx.theme().secondary)
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .relative()
                .flex_shrink_0()
                .w(px(MINI_VIDEO_WIDTH))
                .h(px(MINI_VIDEO_HEIGHT))
                .overflow_hidden()
                .bg(cx.theme().background)
                .child(video_slot),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .justify_center()
                .gap_2()
                .px_4()
                .py_3()
                .child(mini_title_row(state, poster_path, &on_command, cx))
                // Mini seek bar (issue #67): the full player's
                // click-to-seek + drag reducer on the same session
                // (no remount/reload), under its own element id.
                .child(seek_bar_with_id(state, &on_command, cx, "mini-seek-bar"))
                .child(mini_transport_row(state, &on_command, cx)),
        )
}

/// Mini title row: poster thumbnail (when the played media has
/// cached artwork), the title, and the Close (stop) button.
fn mini_title_row(
    state: &PlayerUiState,
    poster_path: Option<&std::path::Path>,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let close_handler = on_command.clone();
    let mut title_row = h_flex().items_center().gap_2();
    if let Some(path) = poster_path {
        title_row = title_row.child(
            gpui_kit::img(path.to_path_buf())
                .w(px(28.))
                .h(px(42.))
                .rounded_sm()
                .object_fit(gpui_kit::ObjectFit::Cover)
                .flex_shrink_0(),
        );
    }
    title_row = title_row
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .line_clamp(1)
                .child(state.title.clone()),
        )
        .child(
            Button::new("mini-player-close")
                .ghost()
                .small()
                .icon(IconName::X)
                .tooltip("Stop playback and close mini-player")
                .on_click(move |_, window, cx| {
                    close_handler(PlayerCommand::Close, window, cx);
                }),
        );
    title_row
}

/// Mini transport row: play/pause, ±10s, times, verified episode
/// neighbours, buffering note, and Expand. Mirrors the full
/// player's disabled rules (`can_embed`, known duration).
fn mini_transport_row(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    let transport_enabled = state.can_embed;
    let seek_enabled = seek_controls_enabled(state);
    let seek_back = seek_target(state.position_secs, -10.0, state.duration_secs);
    let seek_forward = seek_target(state.position_secs, 10.0, state.duration_secs);
    let play_handler = on_command.clone();
    let seek_back_handler = on_command.clone();
    let seek_forward_handler = on_command.clone();
    let expand_handler = on_command.clone();

    let mut transport_row = h_flex().items_center().gap_2().children(vec![
        Button::new("mini-toggle-play")
            .primary()
            .small()
            .icon(if state.playing {
                IconName::Pause
            } else {
                IconName::Play
            })
            .label(if state.playing { "PAUSE" } else { "PLAY" })
            .disabled(!transport_enabled)
            .on_click(move |_, window, cx| {
                play_handler(PlayerCommand::TogglePlay, window, cx);
            })
            .into_any_element(),
        Button::new("mini-seek-back")
            .ghost()
            .small()
            .icon(IconName::RotateCcw)
            .tooltip("Back 10 seconds")
            .disabled(!seek_enabled)
            .on_click(move |_, window, cx| {
                seek_back_handler(PlayerCommand::SeekTo(seek_back), window, cx);
            })
            .into_any_element(),
        Button::new("mini-seek-forward")
            .ghost()
            .small()
            .icon(IconName::RotateCw)
            .tooltip("Forward 10 seconds")
            .disabled(!seek_enabled)
            .on_click(move |_, window, cx| {
                seek_forward_handler(PlayerCommand::SeekTo(seek_forward), window, cx);
            })
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().foreground)
            .child(format_clock(display_position_secs(state, state.seek_drag)))
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child("/")
            .into_any_element(),
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(format_clock(state.duration_secs))
            .into_any_element(),
    ]);
    // Verified episode neighbours (same rule as the full player:
    // shown only when the shell verified them, never guessed).
    transport_row = transport_row.children(episode_nav_buttons(state, on_command));
    if state.buffering {
        transport_row = transport_row.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Buffering…"),
        );
    }
    transport_row = transport_row.child(div().flex_1().min_w_0()).child(
        Button::new("mini-player-expand")
            .ghost()
            .small()
            .icon(IconName::Maximize)
            .label("EXPAND")
            .tooltip("Open the full player")
            .on_click(move |_, window, cx| {
                expand_handler(PlayerCommand::Expand, window, cx);
            }),
    );
    transport_row
}
