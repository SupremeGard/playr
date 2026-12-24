use std::rc::Rc;

use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _,
    TestSupportExt as _, Window, div, px,
};

use crate::state::player_ui_state::{PlayerCommand, PlayerUiState};

use super::player_controls::control_bar;
use super::player_panels::{
    buffering_indicator, not_embeddable, temporary_error_panel, up_next_card,
};

pub(crate) const PLAYER_CONTEXT: &str = "VistoraPlayer";
pub(crate) type PlayerHandler = Rc<dyn Fn(PlayerCommand, &mut Window, &mut App)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VideoBackdrop {
    Paint,
    NativeUnderlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayerChromePlacement {
    Reserved,
    Overlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayerControlDensity {
    Regular,
    Compact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlayerPresentation {
    pub(crate) backdrop: VideoBackdrop,
    pub(crate) chrome_placement: PlayerChromePlacement,
    pub(crate) control_density: PlayerControlDensity,
}

pub(crate) fn render(
    state: &PlayerUiState,
    video_slot: AnyElement,
    on_command: PlayerHandler,
    presentation: PlayerPresentation,
    cx: &mut App,
) -> impl IntoElement {
    let PlayerPresentation {
        backdrop,
        chrome_placement,
        control_density,
    } = presentation;
    let video = video_area(state, video_slot, &on_command, backdrop, cx);
    let mut page = v_flex().relative().flex_1().h_full().min_h_0().w_full();
    if backdrop == VideoBackdrop::Paint {
        page = page.bg(cx.theme().background);
    }
    match chrome_placement {
        PlayerChromePlacement::Reserved => {
            let mut page = page.child(video);
            if let Some(card) = &state.up_next {
                page = page.child(up_next_card(card, &on_command, cx));
            }
            if let Some(chrome) = chrome_layer(state, &on_command, control_density, true, cx) {
                page = page.child(chrome);
            }
            page
        }
        PlayerChromePlacement::Overlay => {
            let mut overlay = v_flex().absolute().bottom_0().left_0().right_0();
            if let Some(card) = &state.up_next {
                overlay = overlay.child(up_next_card(card, &on_command, cx));
            }
            if let Some(chrome) = chrome_layer(state, &on_command, control_density, false, cx) {
                overlay = overlay.child(chrome);
            }
            page.child(video).child(overlay)
        }
    }
}

fn video_area(
    state: &PlayerUiState,
    video_slot: AnyElement,
    on_command: &PlayerHandler,
    backdrop: VideoBackdrop,
    cx: &mut App,
) -> AnyElement {
    let mut video = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden();
    if backdrop == VideoBackdrop::Paint {
        video = video.bg(cx.theme().background);
    }
    if state.can_embed {
        video = video.child(video_slot);
        if let Some(note) = &state.error_note {
            video = video.child(temporary_error_panel(note, on_command, cx));
        } else if state.buffering {
            video = video.child(buffering_indicator(cx));
        }
    } else {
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
        video = video.child(not_embeddable(state, on_command, cx));
    }
    video.id("player-video").test_support().into_any_element()
}

fn chrome_layer(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    control_density: PlayerControlDensity,
    reserve_hidden: bool,
    cx: &mut App,
) -> Option<AnyElement> {
    let chrome = state.chrome_progress.clamp(0.0, 1.0);
    if chrome >= 1.0 {
        Some(control_bar(state, on_command, control_density, cx).into_any_element())
    } else if chrome > 0.0 {
        Some(
            control_bar(state, on_command, control_density, cx)
                .opacity(chrome)
                .into_any_element(),
        )
    } else if reserve_hidden {
        Some(
            control_bar(state, on_command, control_density, cx)
                .invisible()
                .into_any_element(),
        )
    } else {
        None
    }
}

pub(crate) const MINI_VIDEO_WIDTH: f32 = 320.0;
pub(crate) const MINI_VIDEO_HEIGHT: f32 = 180.0;
