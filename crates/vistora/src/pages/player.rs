use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, Entity, Global, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, Role, Size,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, canvas, deferred,
    div, px, rems,
};

use crate::player_backend::MenuPresentation;
use crate::state::player_ui_state::{
    PlayerCommand, PlayerUiState, WHEEL_LINE_PX, duration_known, feedback_animation, format_clock,
};
use crate::theme::{PLAYER_OVERLAY_MAX_WIDTH_REMS, RADIUS_POPOVER_REMS};

use super::player_controls::{control_bar, seek_preview_overlay};
use super::player_menu_panel::menu_elements;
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
pub(crate) enum PlayerControlDensity {
    Regular,
    Compact,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlayerSeekPreviewCard {
    pub(crate) label: String,
    pub(crate) image: Arc<gpui_kit::RenderImage>,
}

#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::struct_field_names,
    reason = "seek overlay fields belong to one preview presentation group"
)]
pub(crate) struct PlayerOverlayPresentation {
    pub(crate) seek_hover: Option<f32>,
    pub(crate) seek_preview_fallback: bool,
    pub(crate) seek_preview_card: Option<PlayerSeekPreviewCard>,
}

#[derive(Clone, Debug)]
pub(crate) struct SubtitleSearchInputs {
    pub(crate) title: Entity<InputState>,
    pub(crate) language: Entity<InputState>,
}

#[derive(Clone, Debug)]
pub(crate) struct AudioEffectsInputs {
    pub(crate) filter: Entity<InputState>,
    pub(crate) preset_name: Entity<InputState>,
}

#[derive(Clone, Debug)]
pub(crate) struct PlayerPresentation {
    pub(crate) backdrop: VideoBackdrop,
    pub(crate) control_density: PlayerControlDensity,
    pub(crate) no_vpn: PlayerNoVpnIndicator,
    pub(crate) chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) page_height: Rc<Cell<Option<Pixels>>>,
    pub(crate) seek_bar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) viewport_size: Size<Pixels>,
    pub(crate) overlay: PlayerOverlayPresentation,
    pub(crate) menu: MenuPresentation,
    pub(crate) subtitle_search_inputs: Option<SubtitleSearchInputs>,
    pub(crate) video_filter_input: Option<Entity<InputState>>,
    pub(crate) audio_effects_inputs: Option<AudioEffectsInputs>,
    pub(crate) goto_time_input: Option<Entity<InputState>>,
    pub(crate) menu_trigger_bounds: PlayerMenuTriggerBounds,
}

pub(crate) fn render(
    state: &PlayerUiState,
    video_slot: AnyElement,
    on_command: PlayerHandler,
    presentation: PlayerPresentation,
    cx: &mut App,
) -> impl IntoElement {
    let chrome_bounds = Rc::clone(&presentation.chrome_bounds);
    let native_menu_model = (presentation.menu == MenuPresentation::GpuiPanel)
        .then(|| state.active_menu_model())
        .flatten();
    let overlay_present =
        state.up_next.is_some() || state.chrome_progress > 0.0 || native_menu_model.is_some();
    if !overlay_present {
        chrome_bounds.set(None);
    }
    let page_height_cell = Rc::clone(&presentation.page_height);
    let video = video_area(state, video_slot, &on_command, &presentation, cx);
    let mut page = v_flex()
        .relative()
        .flex_1()
        .h_full()
        .min_h_0()
        .w_full()
        .child(page_height_probe(page_height_cell));
    if presentation.backdrop == VideoBackdrop::Paint {
        page = page.bg(cx.theme().background);
    }
    page = page.child(video);
    if overlay_present {
        let mut overlay = v_flex()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .child(chrome_bounds_probe(chrome_bounds));
        if let Some(card) = &state.up_next {
            overlay = overlay.child(up_next_card(card, &on_command, cx));
        }
        if let Some(chrome) = chrome_layer(state, &on_command, &presentation, cx) {
            overlay = overlay.child(chrome);
        }
        page = page.child(overlay);
        if let Some(preview) = seek_preview_overlay(state, &presentation, cx) {
            page = page.child(preview);
        }
        if let Some(model) = native_menu_model.as_ref() {
            for element in menu_elements(model, &on_command, &presentation, cx) {
                page = page.child(element);
            }
        }
    }
    if presentation.no_vpn == PlayerNoVpnIndicator::Overlay
        && presentation.menu == MenuPresentation::GpuiPanel
    {
        page = page.child(player_no_vpn_overlay(cx));
    }
    if state.goto_time_open
        && let Some(dialog) = goto_time_dialog(state, &on_command, &presentation, cx)
    {
        page = page.child(dialog);
    }
    page
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlayerNoVpnIndicator {
    Hidden,
    Header,
    Overlay,
}

pub(crate) const fn player_no_vpn_indicator(
    no_vpn_visible: bool,
    header_visible: bool,
) -> PlayerNoVpnIndicator {
    if !no_vpn_visible {
        PlayerNoVpnIndicator::Hidden
    } else if header_visible {
        PlayerNoVpnIndicator::Header
    } else {
        PlayerNoVpnIndicator::Overlay
    }
}

fn player_no_vpn_overlay(cx: &mut App) -> AnyElement {
    div()
        .absolute()
        .top(rems(0.75))
        .left(rems(0.75))
        .flex_none()
        .child(crate::components::no_vpn::no_vpn_badge(
            "player-no-vpn",
            Role::Status,
            cx,
        ))
        .into_any_element()
}

fn goto_time_hint(state: &PlayerUiState) -> String {
    if duration_known(state.duration_secs) {
        format!("Video length {}", format_clock(state.duration_secs))
    } else {
        "Use mm:ss or hh:mm:ss".to_string()
    }
}

fn goto_time_error_note(error: String, cx: &App) -> AnyElement {
    div()
        .id("player-goto-error")
        .role(Role::Note)
        .aria_label(error.clone())
        .text_xs()
        .text_color(cx.theme().danger)
        .child(error)
        .test_support()
        .into_any_element()
}

fn goto_time_actions(on_command: &PlayerHandler) -> AnyElement {
    let close_handler = on_command.clone();
    let submit_handler = on_command.clone();
    h_flex()
        .justify_end()
        .gap_2()
        .child(
            Button::new("player-goto-cancel")
                .ghost()
                .small()
                .label("Cancel")
                .on_click(move |_, window, cx| {
                    close_handler(PlayerCommand::CloseGoToTime, window, cx);
                }),
        )
        .child(
            Button::new("player-goto-submit")
                .primary()
                .small()
                .label("Go")
                .on_click(move |_, window, cx| {
                    submit_handler(PlayerCommand::SubmitGoToTime, window, cx);
                }),
        )
        .into_any_element()
}

fn goto_time_panel(
    state: &PlayerUiState,
    input: &Entity<InputState>,
    on_command: &PlayerHandler,
    cx: &mut App,
) -> AnyElement {
    let mut panel = v_flex()
        .id("player-goto-dialog")
        .test_support()
        .role(Role::Dialog)
        .aria_label("Go to time")
        .w_full()
        .max_w(rems(20.0))
        .gap_2()
        .p_4()
        .rounded(rems(RADIUS_POPOVER_REMS))
        .bg(cx.theme().popover)
        .border_1()
        .border_color(cx.theme().border)
        .shadow_lg()
        .text_color(cx.theme().foreground)
        .occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .id("player-goto-title")
                .test_support()
                .text_sm()
                .font_semibold()
                .child("Go to time"),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(goto_time_hint(state)),
        )
        .child(
            Input::new(input)
                .id("player-goto-input")
                .aria_label("Go to time"),
        );
    if let Some(error) = state.goto_time_error.clone() {
        panel = panel.child(goto_time_error_note(error, cx));
    }
    panel
        .child(goto_time_actions(on_command))
        .into_any_element()
}

fn goto_time_backdrop(on_command: &PlayerHandler) -> AnyElement {
    let backdrop_handler = on_command.clone();
    div()
        .id("player-goto-backdrop")
        .occlude()
        .absolute()
        .inset_0()
        .on_click(move |_, window, cx| {
            backdrop_handler(PlayerCommand::CloseGoToTime, window, cx);
        })
        .test_support()
        .into_any_element()
}

fn goto_time_dialog(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    presentation: &PlayerPresentation,
    cx: &mut App,
) -> Option<AnyElement> {
    let input = presentation.goto_time_input.as_ref()?;
    let panel = goto_time_panel(state, input, on_command, cx);
    let backdrop = goto_time_backdrop(on_command);
    Some(
        deferred(
            div().absolute().inset_0().child(backdrop).child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_4()
                    .child(panel),
            ),
        )
        .with_priority(2)
        .into_any_element(),
    )
}

fn feedback_banner(state: &PlayerUiState, cx: &mut App) -> Option<AnyElement> {
    let feedback = state.feedback.as_ref()?;
    let text = feedback.text.clone();
    let pill = div()
        .id("player-status")
        .role(Role::Status)
        .aria_label(text.clone())
        .px_3()
        .py_1()
        .rounded_full()
        .bg(cx.theme().primary.alpha(0.16))
        .text_sm()
        .font_semibold()
        .text_color(cx.theme().primary)
        .child(text)
        .test_support();
    let pill: AnyElement = match feedback_animation(cx.reduce_motion()) {
        Some(duration) => pill
            .with_animation(
                "player-status-enter",
                Animation::new(duration).with_easing(crate::motion::ease_out),
                gpui_kit::Styled::opacity,
            )
            .into_any_element(),
        None => pill.into_any_element(),
    };
    Some(
        deferred(
            div()
                .absolute()
                .top(rems(0.75))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(pill),
        )
        .with_priority(1)
        .into_any_element(),
    )
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PlayerMenuTriggerBounds {
    tracks: Rc<Cell<Option<Bounds<Pixels>>>>,
    options: Rc<Cell<Option<Bounds<Pixels>>>>,
    chapters: Rc<Cell<Option<Bounds<Pixels>>>>,
    video: Rc<Cell<Option<Bounds<Pixels>>>>,
    audio_effects: Rc<Cell<Option<Bounds<Pixels>>>>,
    info: Rc<Cell<Option<Bounds<Pixels>>>>,
    bookmarks: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Global for PlayerMenuTriggerBounds {}

impl PlayerMenuTriggerBounds {
    pub(crate) fn for_menu(
        &self,
        menu: crate::state::player_ui_state::PlayerMenu,
    ) -> Rc<Cell<Option<Bounds<Pixels>>>> {
        self.for_kind(menu.into())
    }

    pub(crate) fn anchor_center_x(
        &self,
        menu: crate::state::player_ui_state::PlayerMenu,
    ) -> Option<f32> {
        self.for_menu(menu)
            .get()
            .map(|bounds| bounds.center().x.as_f32())
    }

    pub(crate) fn for_kind(
        &self,
        kind: crate::state::player_ui_state::PlayerMenuKind,
    ) -> Rc<Cell<Option<Bounds<Pixels>>>> {
        use crate::state::player_ui_state::PlayerMenuKind;
        match kind {
            PlayerMenuKind::Tracks => &self.tracks,
            PlayerMenuKind::Options => &self.options,
            PlayerMenuKind::Chapters => &self.chapters,
            PlayerMenuKind::Video => &self.video,
            PlayerMenuKind::AudioEffects => &self.audio_effects,
            PlayerMenuKind::Info => &self.info,
            PlayerMenuKind::Bookmarks => &self.bookmarks,
        }
        .clone()
    }
}

fn page_height_probe(page_height: Rc<Cell<Option<Pixels>>>) -> impl IntoElement {
    canvas(
        move |bounds, window, _cx| {
            let height = bounds.size.height;
            if page_height.get() != Some(height) {
                page_height.set(Some(height));
                window.request_animation_frame();
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

fn chrome_bounds_probe(chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>) -> impl IntoElement {
    canvas(
        move |bounds, window, _cx| {
            if chrome_bounds.get() != Some(bounds) {
                chrome_bounds.set(Some(bounds));
                window.request_animation_frame();
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .inset_0()
}

fn video_area(
    state: &PlayerUiState,
    video_slot: AnyElement,
    on_command: &PlayerHandler,
    presentation: &PlayerPresentation,
    cx: &mut App,
) -> AnyElement {
    let bottom_inset = presentation
        .chrome_bounds
        .get()
        .map_or(px(0.), |bounds| bounds.size.height);
    let mut video = div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden();
    if presentation.backdrop == VideoBackdrop::Paint {
        video = video.bg(cx.theme().background);
    }
    if state.can_embed {
        let surface = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(bottom_inset)
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom(-bottom_inset)
                    .child(video_slot),
            );
        video = video.child(surface);
        if let Some(note) = &state.error_note {
            video = video.child(deferred(temporary_error_panel(
                note,
                state.error_action,
                on_command,
                cx,
            )));
        } else if state.buffering {
            video = video.child(deferred(buffering_indicator(cx)));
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
        video = video.child(deferred(not_embeddable(state, on_command, cx)));
    }
    if let Some(feedback) = feedback_banner(state, cx) {
        video = video.child(feedback);
    }
    let wheel_handler = on_command.clone();
    let can_embed = state.can_embed;
    let video = video.id("player-video").test_support();
    let video = if can_embed {
        video.on_scroll(move |event: &gpui_kit::ScrollEvent, window, cx| {
            let delta = event.delta.pixel_delta(px(WHEEL_LINE_PX));
            wheel_handler(
                PlayerCommand::Wheel {
                    delta_x: delta.x.as_f32(),
                    delta_y: delta.y.as_f32(),
                },
                window,
                cx,
            );
            cx.stop_propagation();
        })
    } else {
        video
    };
    video.into_any_element()
}

const CAPTURE_NOTE_BACKDROP_ALPHA: f32 = 0.14;

fn capture_note_banner(state: &PlayerUiState, cx: &mut App) -> Option<AnyElement> {
    let note = state.capture_note.as_ref()?;
    let message = note.message().to_string();
    let is_error = note.is_error();
    let (role, background, foreground) = if is_error {
        (
            Role::Note,
            cx.theme().danger.alpha(CAPTURE_NOTE_BACKDROP_ALPHA),
            cx.theme().danger,
        )
    } else {
        (
            Role::Status,
            cx.theme().primary.alpha(CAPTURE_NOTE_BACKDROP_ALPHA),
            cx.theme().primary,
        )
    };
    Some(
        div()
            .id("player-capture-note")
            .role(role)
            .aria_label(message.clone())
            .max_w(rems(PLAYER_OVERLAY_MAX_WIDTH_REMS))
            .mx_3()
            .px_3()
            .py_1()
            .rounded_full()
            .bg(background)
            .text_xs()
            .font_semibold()
            .text_color(foreground)
            .line_clamp(2)
            .child(message)
            .test_support()
            .into_any_element(),
    )
}

fn chrome_layer(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    presentation: &PlayerPresentation,
    cx: &mut App,
) -> Option<AnyElement> {
    let chrome = state.chrome_progress.clamp(0.0, 1.0);
    if chrome <= 0.0 {
        return None;
    }
    let mut layer = v_flex().w_full().items_center().gap_2();
    if let Some(note) = capture_note_banner(state, cx) {
        layer = layer.child(note);
    }
    let bar = control_bar(state, on_command, presentation, cx);
    let layer = if chrome >= 1.0 {
        layer.child(bar)
    } else {
        layer.child(bar.opacity(chrome))
    };
    Some(layer.into_any_element())
}

pub(crate) const MINI_VIDEO_WIDTH: f32 = 320.0;
pub(crate) const MINI_VIDEO_HEIGHT: f32 = 180.0;

#[cfg(all(test, feature = "vistora-tests"))]
mod tests;
