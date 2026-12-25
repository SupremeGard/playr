use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, px, relative, rems,
    rgb,
};

use crate::pages::player::{
    PlayerControlDensity, PlayerHandler, PlayerOverlayPresentation, PlayerPresentation,
};
use crate::pages::player_menus;
use crate::pages::player_seek::{SeekHoverInput, seek_bar};
use crate::pages::player_transport::{right_controls, transport_controls};
use crate::state::player_ui_state::{
    PlayerUiState, display_fraction, seek_controls_enabled, seek_preview_text,
};
use crate::theme::PLAYER_BAR_SCRIM;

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
    let content = player_menus::active_menu_row(state, on_command, cx).unwrap_or_else(|| {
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
