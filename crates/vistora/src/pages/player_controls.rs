use std::rc::Rc;

use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, TestSupportExt as _, anchored,
    deferred, div, point, px, rems,
};

use crate::components::no_vpn::no_vpn_badge;
use crate::pages::player::{
    PlayerControlDensity, PlayerHandler, PlayerOverlayPresentation, PlayerPresentation,
    PlayerSeekPreviewCard,
};
use crate::pages::player_preview::{
    PREVIEW_CARD_CAPTION_HEIGHT_REMS, PREVIEW_CARD_FRAME_HEIGHT_REMS, PREVIEW_CARD_WIDTH_REMS,
    PREVIEW_TEXT_HEIGHT_PX, PREVIEW_TEXT_WIDTH_PX, PreviewCardMetrics, PreviewPosition,
    PreviewRect, PreviewSize, preview_overlay_position,
};
use crate::pages::player_seek::{SeekHoverInput, seek_bar};
use crate::pages::player_transport::{right_controls, transport_controls};
use crate::state::player_ui_state::{
    PlayerUiState, display_fraction, seek_controls_enabled, seek_preview_text,
};
use crate::theme::{PLAYER_BAR_SCRIM, RADIUS_CARD_REMS, REM_BASE_PX};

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

fn anchored_overlay(position: PreviewPosition, child: impl IntoElement) -> AnyElement {
    deferred(
        anchored()
            .position(point(px(position.left_px), px(position.top_px)))
            .child(child),
    )
    .with_priority(1)
    .into_any_element()
}

fn seek_preview_bubble(label: String, opacity: f32, cx: &mut App) -> impl IntoElement {
    div()
        .id("player-seek-preview")
        .test_support()
        .role(Role::Status)
        .aria_label(label.clone())
        .w(px(PREVIEW_TEXT_WIDTH_PX))
        .h(px(PREVIEW_TEXT_HEIGHT_PX))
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
        .opacity(opacity)
        .child(div().min_w_0().line_clamp(1).child(label))
}

fn seek_preview_card(card: &PlayerSeekPreviewCard, opacity: f32, cx: &mut App) -> impl IntoElement {
    let label = card.label.clone();
    v_flex()
        .id("player-seek-preview-card")
        .test_support()
        .role(Role::Status)
        .aria_label(label.clone())
        .w(rems(PREVIEW_CARD_WIDTH_REMS))
        .h(rems(
            PREVIEW_CARD_FRAME_HEIGHT_REMS + PREVIEW_CARD_CAPTION_HEIGHT_REMS,
        ))
        .overflow_hidden()
        .rounded(rems(RADIUS_CARD_REMS))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .text_color(cx.theme().foreground)
        .opacity(opacity)
        .child(
            gpui_kit::img(card.image.clone())
                .w_full()
                .h(rems(PREVIEW_CARD_FRAME_HEIGHT_REMS))
                .object_fit(gpui_kit::ObjectFit::Cover),
        )
        .child(
            h_flex()
                .w_full()
                .h(rems(PREVIEW_CARD_CAPTION_HEIGHT_REMS))
                .items_center()
                .px(rems(0.5))
                .text_xs()
                .font_semibold()
                .child(div().min_w_0().line_clamp(1).child(label)),
        )
}

pub(crate) fn seek_preview_overlay(
    state: &PlayerUiState,
    presentation: &PlayerPresentation,
    cx: &mut App,
) -> Option<AnyElement> {
    if !seek_controls_enabled(state) {
        return None;
    }
    let fraction = seek_preview_fraction(state, &presentation.overlay)?;
    let seek_bounds = presentation.seek_bar_bounds.get()?;
    let viewport = presentation.viewport_size;
    let viewport_size = PreviewSize {
        width: f32::from(viewport.width),
        height: f32::from(viewport.height),
    };
    let seek_rect = PreviewRect {
        x: f32::from(seek_bounds.origin.x),
        y: f32::from(seek_bounds.origin.y),
        width: f32::from(seek_bounds.size.width),
    };
    let metrics = PreviewCardMetrics::from_rem_base(REM_BASE_PX);
    let opacity = state.chrome_progress.clamp(0.0, 1.0);
    if let Some(card) = &presentation.overlay.seek_preview_card {
        let position = preview_overlay_position(
            fraction,
            seek_rect,
            viewport_size,
            metrics.card,
            metrics.margin_px,
            metrics.gap_px,
        )?;
        return Some(anchored_overlay(
            position,
            seek_preview_card(card, opacity, cx),
        ));
    }
    if !presentation.overlay.seek_preview_fallback {
        return None;
    }
    let label = seek_preview_label(state, presentation.control_density, fraction);
    let position = preview_overlay_position(
        fraction,
        seek_rect,
        viewport_size,
        metrics.text,
        metrics.margin_px,
        metrics.gap_px,
    )?;
    Some(anchored_overlay(
        position,
        seek_preview_bubble(label, opacity, cx),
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
        .bg(gpui_kit::rgb(PLAYER_BAR_SCRIM))
        .border_1()
        .border_color(cx.theme().border)
        .px(horizontal)
        .py(vertical)
        .gap_2();
    if presentation.no_vpn {
        card = card.child(h_flex().w_full().items_center().child(no_vpn_badge(
            "player-no-vpn",
            Role::Status,
            cx,
        )));
    }
    card = card.child(seek_bar(
        state,
        on_command,
        SeekHoverInput::Preview(presentation.overlay.seek_hover),
        Rc::clone(&presentation.seek_bar_bounds),
        cx,
    ));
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
            seek_preview_card: None,
        };
        assert_eq!(seek_preview_fraction(&state, &overlay), Some(0.75));
        state.seek_drag = Some(SeekDragState {
            down_fraction: 0.5,
            preview_fraction: Some(0.4),
        });
        assert_eq!(seek_preview_fraction(&state, &overlay), Some(0.4));
    }
}
