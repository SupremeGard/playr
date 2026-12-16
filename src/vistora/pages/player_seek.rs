//! Extracted from `player.rs` (issue #126); see `player` module docs.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::assets::IconName;

use gpui_kit::component::ActiveTheme as _;

use gpui_kit::{
    App, Bounds, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled as _, div,
    px, relative,
};

use crate::vistora::state::player_ui_state::{
    PlayerCommand, PlayerUiState, SeekDragEvent, display_fraction, seek_controls_enabled,
    seek_fraction,
};

use crate::vistora::pages::player::PlayerHandler;

/// Fraction of the painted track at window x `x`, from the bounds slot
/// captured at prepaint; `None` before the first paint.
pub(crate) fn track_fraction(slot: &Rc<RefCell<Option<Bounds<Pixels>>>>, x: Pixels) -> Option<f32> {
    slot.borrow().and_then(|bounds| {
        seek_fraction(
            f32::from(x),
            f32::from(bounds.origin.x),
            f32::from(bounds.size.width),
        )
    })
}

/// Icon for the current loudness: nothing audible shows the muted glyph.
pub(crate) fn volume_icon(volume: f32, muted: bool) -> IconName {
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
pub(crate) fn seek_bar(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> impl IntoElement {
    seek_bar_with_id(state, on_command, cx, "player-seek-bar")
}

/// [`seek_bar`] parameterized by element id, so the mini strip's
/// bar (issue #67) mounts under its own id while driving the same
/// drag reducer and `SeekTo` commands on the same session.
pub(crate) fn seek_bar_with_id(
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
pub(crate) fn seek_track(state: &PlayerUiState, fraction: f32, cx: &mut App) -> impl IntoElement {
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
