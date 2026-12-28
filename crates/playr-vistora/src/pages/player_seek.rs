use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::assets::IconName;

use gpui_kit::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;

use gpui_kit::{
    App, Bounds, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, StatefulInteractiveElement as _, Styled as _, div,
    px, relative, rems,
};

use crate::pages::player::{PlayerControlDensity, PlayerHandler};

use crate::state::player_ui_state::{
    PlayerCommand, PlayerUiState, SeekDragEvent, clamp_volume, display_fraction,
    seek_controls_enabled, seek_fraction,
};

const VOLUME_SLIDER_WIDTH_COMPACT: f32 = 3.5;
const VOLUME_SLIDER_WIDTH_REGULAR: f32 = 5.0;

pub(crate) fn track_fraction(slot: &Rc<RefCell<Option<Bounds<Pixels>>>>, x: Pixels) -> Option<f32> {
    slot.borrow().and_then(|bounds| {
        seek_fraction(
            f32::from(x),
            f32::from(bounds.origin.x),
            f32::from(bounds.size.width),
        )
    })
}

pub(crate) fn volume_icon(volume: f32, muted: bool) -> IconName {
    if muted || volume <= 0.0 {
        IconName::VolumeX
    } else if volume < 0.5 {
        IconName::Volume1
    } else {
        IconName::Volume2
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum SeekHoverInput {
    Disabled,
    Preview(Option<f32>),
}

impl SeekHoverInput {
    fn preview_fraction(self) -> Option<f32> {
        match self {
            Self::Preview(fraction) => fraction
                .filter(|value| value.is_finite())
                .map(|value| value.clamp(0.0, 1.0)),
            Self::Disabled => None,
        }
    }
}

struct SeekBarSpec {
    bar_id: &'static str,
    hover: SeekHoverInput,
    bounds_out: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
}

pub(crate) fn seek_bar(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    hover: SeekHoverInput,
    bounds_out: Rc<Cell<Option<Bounds<Pixels>>>>,
    cx: &mut App,
) -> impl IntoElement {
    seek_bar_inner(
        state,
        on_command,
        cx,
        SeekBarSpec {
            bar_id: "player-seek-bar",
            hover,
            bounds_out: Some(bounds_out),
        },
    )
}

pub(crate) fn seek_bar_with_id(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
    bar_id: &'static str,
    hover: SeekHoverInput,
) -> impl IntoElement {
    seek_bar_inner(
        state,
        on_command,
        cx,
        SeekBarSpec {
            bar_id,
            hover,
            bounds_out: None,
        },
    )
}

fn seek_bar_inner(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    cx: &mut App,
    spec: SeekBarSpec,
) -> impl IntoElement {
    let SeekBarSpec {
        bar_id,
        hover,
        bounds_out,
    } = spec;
    let seek_enabled = seek_controls_enabled(state);
    let fraction = if seek_enabled {
        display_fraction(state, state.seek_drag)
    } else {
        display_fraction(state, None)
    };
    let emit_hover = seek_enabled && matches!(hover, SeekHoverInput::Preview(_));
    let hover_fraction = hover.preview_fraction();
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
    hit_div
        .on_children_prepainted(move |children, _window, _cx| {
            let track_bounds = children.first().copied();
            *prepaint_slot.borrow_mut() = track_bounds;
            if let (Some(bounds), Some(out)) = (track_bounds, bounds_out.as_ref()) {
                out.set(Some(bounds));
            }
        })
        .id(bar_id)
        .test_support()
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                let frac = track_fraction(&down_slot, event.position.x);
                if emit_hover && let Some(frac) = frac {
                    down_handler(PlayerCommand::SeekHover(Some(frac)), window, cx);
                }
                if !seek_enabled {
                    return;
                }
                down_handler(
                    PlayerCommand::SeekDrag(SeekDragEvent::Down(frac)),
                    window,
                    cx,
                );
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            if !event.dragging() {
                if emit_hover && let Some(frac) = track_fraction(&move_slot, event.position.x) {
                    move_handler(PlayerCommand::SeekHover(Some(frac)), window, cx);
                }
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
            move |_event: &MouseUpEvent, window, cx| {
                up_out_handler(PlayerCommand::SeekDrag(SeekDragEvent::Cancel), window, cx);
            },
        )
        .on_hover(move |hovered: &bool, window, cx| {
            if !*hovered {
                if emit_hover {
                    hover_handler(PlayerCommand::SeekHover(None), window, cx);
                }
                hover_handler(PlayerCommand::SeekDrag(SeekDragEvent::Cancel), window, cx);
            }
        })
        .child(seek_track(state, fraction, hover_fraction, cx))
}

pub(crate) fn volume_slider(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    control_density: PlayerControlDensity,
    cx: &mut App,
) -> impl IntoElement {
    let enabled = state.can_embed;
    let fraction = if state.muted {
        0.0
    } else {
        clamp_volume(state.volume)
    };
    let width = match control_density {
        PlayerControlDensity::Compact => rems(VOLUME_SLIDER_WIDTH_COMPACT),
        PlayerControlDensity::Regular => rems(VOLUME_SLIDER_WIDTH_REGULAR),
    };
    let bounds_slot: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    let prepaint_slot = Rc::clone(&bounds_slot);
    let down_slot = Rc::clone(&bounds_slot);
    let move_slot = Rc::clone(&bounds_slot);
    let up_slot = Rc::clone(&bounds_slot);
    let down_handler = on_command.clone();
    let move_handler = on_command.clone();
    let up_handler = on_command.clone();
    let mut slider = div()
        .on_children_prepainted(move |children, _window, _cx| {
            *prepaint_slot.borrow_mut() = children.first().copied();
        })
        .id("player-volume-slider")
        .test_support()
        .w(width)
        .flex_shrink_0()
        .py_2()
        .flex()
        .items_center();
    if enabled {
        slider = slider.cursor_pointer();
    } else {
        slider = slider.opacity(0.5);
    }
    slider
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                if !enabled {
                    return;
                }
                if let Some(frac) = track_fraction(&down_slot, event.position.x) {
                    down_handler(PlayerCommand::SetVolume(frac), window, cx);
                }
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            if !enabled || !event.dragging() {
                return;
            }
            if let Some(frac) = track_fraction(&move_slot, event.position.x) {
                move_handler(PlayerCommand::SetVolume(frac), window, cx);
            }
        })
        .on_mouse_up(
            MouseButton::Left,
            move |event: &MouseUpEvent, window, cx| {
                if !enabled {
                    return;
                }
                if let Some(frac) = track_fraction(&up_slot, event.position.x) {
                    up_handler(PlayerCommand::SetVolume(frac), window, cx);
                }
            },
        )
        .child(volume_track(fraction, cx))
}

fn volume_track(fraction: f32, cx: &mut App) -> impl IntoElement {
    let display = fraction.clamp(0.0, 1.0);
    div()
        .relative()
        .w_full()
        .h_1()
        .rounded_full()
        .bg(cx.theme().border)
        .child(
            div()
                .id("player-volume-fill")
                .test_support()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(display))
                .rounded_full()
                .bg(cx.theme().primary),
        )
        .child(
            div()
                .absolute()
                .left(relative(display))
                .top(px(-2.))
                .ml(px(-4.))
                .size(px(8.))
                .rounded_full()
                .bg(cx.theme().primary),
        )
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "tick position is a relative-width fraction; precision is irrelevant"
)]
pub(crate) fn seek_track(
    state: &PlayerUiState,
    fraction: f32,
    hover: Option<f32>,
    cx: &mut App,
) -> impl IntoElement {
    let display = fraction.clamp(0.0, 1.0);
    let mut track = div()
        .relative()
        .w_full()
        .h_1p5()
        .rounded_full()
        .bg(cx.theme().border)
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(display))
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
        for marker in [state.loop_a, state.loop_b].into_iter().flatten() {
            let tick = (marker / state.duration_secs) as f32;
            if tick.is_finite() && (0.0..=1.0).contains(&tick) {
                track = track.child(
                    div()
                        .absolute()
                        .left(relative(tick))
                        .top(px(-2.))
                        .h(px(10.))
                        .w(px(2.))
                        .bg(cx.theme().primary),
                );
            }
        }
        if let Some(hover) = hover.filter(|value| value.is_finite()) {
            track = track.child(
                div()
                    .absolute()
                    .left(relative(hover.clamp(0.0, 1.0)))
                    .top_0()
                    .h_full()
                    .w(px(2.))
                    .opacity(0.6)
                    .bg(cx.theme().muted_foreground),
            );
        }
        track = track.child(
            div()
                .absolute()
                .left(relative(display))
                .top(px(-2.))
                .ml(px(-5.))
                .size(px(10.))
                .rounded_full()
                .bg(cx.theme().primary),
        );
    }
    track
}
