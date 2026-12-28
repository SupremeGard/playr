use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Bounds, Entity, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, Role, Size,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, canvas, div, px,
    rems,
};

use crate::player_backend::MenuPresentation;
use crate::state::player_shortcuts::ShortcutHints;
use crate::state::player_ui_state::{
    PlayerCommand, PlayerUiState, WHEEL_LINE_PX, duration_known, feedback_animation, format_clock,
};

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
    pub(crate) chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) seek_bar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) viewport_size: Size<Pixels>,
    pub(crate) overlay: PlayerOverlayPresentation,
    pub(crate) menu: MenuPresentation,
    pub(crate) subtitle_search_inputs: Option<SubtitleSearchInputs>,
    pub(crate) video_filter_input: Option<Entity<InputState>>,
    pub(crate) audio_effects_inputs: Option<AudioEffectsInputs>,
    pub(crate) goto_time_input: Option<Entity<InputState>>,
    pub(crate) shortcut_hints: ShortcutHints,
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
    let video = video_area(state, video_slot, &on_command, &presentation, cx);
    let mut page = v_flex().relative().flex_1().h_full().min_h_0().w_full();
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
    if state.goto_time_open
        && let Some(dialog) = goto_time_dialog(state, &on_command, &presentation, cx)
    {
        page = page.child(dialog);
    }
    page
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
        .rounded(rems(0.875))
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
        div()
            .absolute()
            .inset_0()
            .child(backdrop)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_4()
                    .child(panel),
            )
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
        div()
            .absolute()
            .top(rems(0.75))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(pill)
            .into_any_element(),
    )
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
            .max_w(rems(60.0))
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
mod tests {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::services::playback::player_preferences::StereoMode;
    use crate::state::player_ui_state::audio_effects::preset_slug;
    use crate::state::player_ui_state::{
        ActiveSleepTimer, AspectRatio, AssOverride, AudioCapabilities, AudioEffectControl,
        AudioEffects, AudioEffectsCommand, BookmarkStore, CUSTOM_AUDIO_FILTERS_INVALID_NOTE,
        CUSTOM_VIDEO_FILTERS_INVALID_NOTE, CaptureCapabilities, CaptureNote, ChapterUi, CropPreset,
        DeinterlaceMode, EQ_BAND_MAX_DB, FIND_SUBTITLES_LABEL, FlipMode, INFO_EMPTY_MESSAGE,
        INFO_PANEL_TITLE, MediaInfo, PITCH_STEP_SEMITONES, PlaybackExtras, PlayerMenu,
        PlayerPreferences, PlayerSessionOverrides, PlayerTrack, RepeatMode, RgbaColor,
        Rotation as VideoRotation, STEREO_AMOUNT_STEP, SUBTITLE_OFFSET_STEP_SECS,
        SUBTITLE_SEARCH_EMPTY_MESSAGE, SleepTimerAction, SleepTimerChoice, SleepTimerUi,
        SubtitlePosition, SubtitleSearchPhase, SubtitleStyle, TrackId, TrackKind,
        TransportCapabilities, VIDEO_BRIGHTNESS_STEP, VIDEO_CONTRAST_STEP, VIDEO_GAMMA_STEP,
        VIDEO_HUE_STEP, VIDEO_PAN_STEP, VIDEO_SATURATION_STEP, VideoAdjustControl,
        VideoAdjustments, ZoomMode, bookmark_source_key,
    };
    use gpui_kit::base::Root;
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Element, ElementId, Entity, FocusHandle, GlobalElementId,
        InspectorElementId, IntoElement, LayoutId, Render, Role, ScrollDelta, Size, Style,
        TestAppContext, WindowHandle, div, point,
    };

    struct ClipProbe {
        seen: Rc<Cell<Option<Bounds<Pixels>>>>,
    }

    impl Element for ClipProbe {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn id(&self) -> Option<ElementId> {
            None
        }

        fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _id: Option<&GlobalElementId>,
            _inspector_id: Option<&InspectorElementId>,
            window: &mut Window,
            cx: &mut App,
        ) -> (LayoutId, Self::RequestLayoutState) {
            let layout = window.request_layout(
                Style {
                    size: Size::full(),
                    ..Style::default()
                },
                [],
                cx,
            );
            (layout, ())
        }

        fn prepaint(
            &mut self,
            _id: Option<&GlobalElementId>,
            _inspector_id: Option<&InspectorElementId>,
            _bounds: Bounds<Pixels>,
            _request_layout: &mut Self::RequestLayoutState,
            window: &mut Window,
            _cx: &mut App,
        ) -> Self::PrepaintState {
            self.seen.set(Some(window.surface_clip()));
        }

        fn paint(
            &mut self,
            _id: Option<&GlobalElementId>,
            _inspector_id: Option<&InspectorElementId>,
            _bounds: Bounds<Pixels>,
            _request_layout: &mut Self::RequestLayoutState,
            _prepaint: &mut Self::PrepaintState,
            _window: &mut Window,
            _cx: &mut App,
        ) {
        }
    }

    struct PlayerClipView {
        state: PlayerUiState,
        chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        seen: Rc<Cell<Option<Bounds<Pixels>>>>,
    }

    impl Render for PlayerClipView {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let handler: PlayerHandler = Rc::new(|_, _, _| {});
            let probe = ClipProbe {
                seen: Rc::clone(&self.seen),
            };
            div().size_full().child(render(
                &self.state,
                probe.into_any_element(),
                handler,
                PlayerPresentation {
                    backdrop: VideoBackdrop::Paint,
                    control_density: PlayerControlDensity::Regular,
                    chrome_bounds: Rc::clone(&self.chrome_bounds),
                    seek_bar_bounds: Rc::new(Cell::new(None)),
                    viewport_size: Size::new(px(1280.), px(720.)),
                    overlay: PlayerOverlayPresentation {
                        seek_hover: None,
                        seek_preview_fallback: false,
                        seek_preview_card: None,
                    },
                    menu: MenuPresentation::WebViewHtml,
                    subtitle_search_inputs: None,
                    video_filter_input: None,
                    audio_effects_inputs: None,
                    goto_time_input: None,
                    shortcut_hints: ShortcutHints::default(),
                },
                cx,
            ))
        }
    }

    #[test]
    fn video_surface_clips_above_chrome_and_restores_when_chrome_hides() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let chrome_bounds = Rc::new(Cell::new(None));
        let seen = Rc::new(Cell::new(None));
        let view_holder: Rc<std::cell::RefCell<Option<Entity<PlayerClipView>>>> =
            Rc::new(std::cell::RefCell::new(None));
        let holder = Rc::clone(&view_holder);
        let chrome_for_view = Rc::clone(&chrome_bounds);
        let seen_for_view = Rc::clone(&seen);
        let handle = cx.open_window(Size::new(px(1280.), px(720.)), |window, cx| {
            let view = cx.new(|_| PlayerClipView {
                state: PlayerUiState {
                    title: "Clip Test".to_string(),
                    can_embed: true,
                    chrome_progress: 1.0,
                    ..PlayerUiState::default()
                },
                chrome_bounds: chrome_for_view,
                seen: seen_for_view,
            });
            *holder.borrow_mut() = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        let view = view_holder.borrow().clone().expect("view entity");
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let viewport = window.viewport_size();
            let chrome = chrome_bounds.get().expect("chrome overlay bounds recorded");
            let clipped = seen.get().expect("video surface clip recorded");
            assert!(
                clipped.bottom() <= chrome.top() + px(1.0),
                "video surface must stop above the control overlay; clip={clipped:?} chrome={chrome:?}"
            );
            assert!(
                clipped.top() <= px(1.0) && clipped.size.width >= viewport.width - px(1.0),
                "clipped video keeps the full width from the top; clip={clipped:?} viewport={viewport:?}"
            );

            view.update(cx, |view, cx| {
                view.state.chrome_progress = 0.0;
                cx.notify();
            });
            window.render_frame(cx);
            let restored = seen.get().expect("restored video surface clip recorded");
            assert!(
                restored.size.height >= viewport.height - px(1.0),
                "hiding chrome restores the full-page video surface; clip={restored:?} viewport={viewport:?}"
            );
        })
        .expect("render player clip test");
    }

    struct MenuHarness {
        state: PlayerUiState,
        menu: MenuPresentation,
        chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        commands: Rc<RefCell<Vec<PlayerCommand>>>,
        title_input: Entity<InputState>,
        language_input: Entity<InputState>,
        video_filter_input: Entity<InputState>,
        audio_filter_input: Entity<InputState>,
        audio_preset_name_input: Entity<InputState>,
        goto_time_input: Entity<InputState>,
    }

    impl Render for MenuHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let commands = Rc::clone(&self.commands);
            let handler: PlayerHandler = Rc::new(move |command, _window, _cx| {
                commands.borrow_mut().push(command);
            });
            div().size_full().child(render(
                &self.state,
                div().size_full().into_any_element(),
                handler,
                PlayerPresentation {
                    backdrop: VideoBackdrop::Paint,
                    control_density: PlayerControlDensity::Regular,
                    chrome_bounds: Rc::clone(&self.chrome_bounds),
                    seek_bar_bounds: Rc::new(Cell::new(None)),
                    viewport_size: Size::new(px(1280.), px(720.)),
                    overlay: PlayerOverlayPresentation {
                        seek_hover: None,
                        seek_preview_fallback: false,
                        seek_preview_card: None,
                    },
                    menu: self.menu,
                    subtitle_search_inputs: Some(SubtitleSearchInputs {
                        title: self.title_input.clone(),
                        language: self.language_input.clone(),
                    }),
                    video_filter_input: Some(self.video_filter_input.clone()),
                    audio_effects_inputs: Some(AudioEffectsInputs {
                        filter: self.audio_filter_input.clone(),
                        preset_name: self.audio_preset_name_input.clone(),
                    }),
                    goto_time_input: Some(self.goto_time_input.clone()),
                    shortcut_hints: ShortcutHints::default(),
                },
                cx,
            ))
        }
    }

    struct MenuHarnessWindow {
        handle: WindowHandle<Root>,
        view: Entity<MenuHarness>,
        chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        commands: Rc<RefCell<Vec<PlayerCommand>>>,
        goto_time_input: Entity<InputState>,
    }

    fn open_menu_window(
        cx: &mut TestAppContext,
        state: PlayerUiState,
        menu: MenuPresentation,
        size: Size<Pixels>,
    ) -> MenuHarnessWindow {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
            cx.set_reduce_motion(true);
        });
        let chrome_bounds = Rc::new(Cell::new(None));
        let commands = Rc::new(RefCell::new(Vec::new()));
        let mut view_slot = None;
        let chrome_for_view = Rc::clone(&chrome_bounds);
        let commands_for_view = Rc::clone(&commands);
        let initial_query = state.subtitle_search.query.clone();
        let initial_language = state.subtitle_search.language.clone();
        let initial_video_filters = state.effective_video_adjustments().custom_filters;
        let initial_audio_filters = state.effective_audio_effects().custom_filters;
        let initial_audio_preset_name = state.audio_preset_name_draft.clone();
        let mut goto_time_entity = None;
        let handle = cx.open_window(size, |window, cx| {
            let title_input = cx.new(|cx| InputState::new(window, cx).default_value(initial_query));
            let language_input =
                cx.new(|cx| InputState::new(window, cx).default_value(initial_language));
            let video_filter_input =
                cx.new(|cx| InputState::new(window, cx).default_value(initial_video_filters));
            let audio_filter_input =
                cx.new(|cx| InputState::new(window, cx).default_value(initial_audio_filters));
            let audio_preset_name_input =
                cx.new(|cx| InputState::new(window, cx).default_value(initial_audio_preset_name));
            let goto_time_input = cx.new(|cx| InputState::new(window, cx));
            goto_time_entity = Some(goto_time_input.clone());
            let view = cx.new(|_| MenuHarness {
                state,
                menu,
                chrome_bounds: chrome_for_view,
                commands: commands_for_view,
                title_input,
                language_input,
                video_filter_input,
                audio_filter_input,
                audio_preset_name_input,
                goto_time_input,
            });
            view_slot = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        let view = view_slot.expect("menu harness view was constructed");
        let goto_time_input = goto_time_entity.expect("menu harness goto input was constructed");
        MenuHarnessWindow {
            handle,
            view,
            chrome_bounds,
            commands,
            goto_time_input,
        }
    }

    fn render_menu_frames(window: &mut Window, cx: &mut App) {
        window.render_frame(cx);
        window.render_frame(cx);
    }

    fn scroll_panel_to(window: &mut Window, cx: &mut App, panel_id: &'static str, id: &str) {
        window.render_frame(cx);
        for _ in 0..24 {
            let target = window
                .try_find(id.to_string())
                .unwrap_or_else(|| panic!("missing element {id}"));
            if target.visible() {
                return;
            }
            let panel = window
                .try_find(panel_id)
                .unwrap_or_else(|| panic!("{id} is not visible and {panel_id} is missing"))
                .bounds();
            let target_bounds = target.bounds();
            let delta_y = if target_bounds.top() < panel.top() {
                px(160.0)
            } else {
                px(-160.0)
            };
            window.scroll(panel_id, ScrollDelta::Pixels(point(px(0.0), delta_y)), cx);
            window.render_frame(cx);
        }
        panic!("{id} did not become visible after scrolling {panel_id}");
    }

    fn scroll_panel_into_view(window: &mut Window, cx: &mut App, panel_id: &'static str, id: &str) {
        window.render_frame(cx);
        let margin = px(2.0);
        for _ in 0..32 {
            let target = window
                .try_find(id.to_string())
                .unwrap_or_else(|| panic!("missing element {id}"));
            let bounds = target.bounds();
            let panel = window
                .try_find(panel_id)
                .unwrap_or_else(|| panic!("{panel_id} is missing while scrolling to {id}"))
                .bounds();
            if bounds.top() >= panel.top() + margin && bounds.bottom() <= panel.bottom() - margin {
                return;
            }
            let delta_y = if bounds.top() < panel.top() + margin {
                px(120.0)
            } else {
                px(-120.0)
            };
            window.scroll(panel_id, ScrollDelta::Pixels(point(px(0.0), delta_y)), cx);
            window.render_frame(cx);
        }
        panic!("{id} did not fit inside {panel_id} after scrolling");
    }

    fn click_panel_item(
        window: &mut Window,
        cx: &mut App,
        panel_id: &'static str,
        id: &'static str,
    ) {
        scroll_panel_into_view(window, cx, panel_id, id);
        window.click(id, cx);
        window.render_frame(cx);
    }

    fn scroll_menu_to(window: &mut Window, cx: &mut App, id: &'static str) {
        scroll_panel_to(window, cx, "player-tracks-panel", id);
    }

    fn scroll_video_to(window: &mut Window, cx: &mut App, id: &'static str) {
        scroll_panel_to(window, cx, "player-video-panel", id);
    }

    fn scroll_info_to(window: &mut Window, cx: &mut App, id: &str) {
        scroll_panel_to(window, cx, "player-info-panel", id);
    }

    fn scroll_audio_effects_to(window: &mut Window, cx: &mut App, id: &str) {
        window.render_frame(cx);
        let panel = window.find("player-audio-effects-panel").bounds();
        let margin = px(2.0);
        for _ in 0..32 {
            let target = window
                .try_find(id.to_string())
                .unwrap_or_else(|| panic!("missing audio effects element {id}"));
            let bounds = target.bounds();
            if bounds.top() >= panel.top() + margin && bounds.bottom() <= panel.bottom() - margin {
                return;
            }
            let delta_y = if bounds.top() < panel.top() + margin {
                px(120.0)
            } else {
                px(-120.0)
            };
            window.scroll(
                "player-audio-effects-panel",
                ScrollDelta::Pixels(point(px(0.0), delta_y)),
                cx,
            );
            window.render_frame(cx);
        }
        panic!("{id} did not fit inside player-audio-effects-panel after scrolling");
    }

    fn click_audio_effects_item(window: &mut Window, cx: &mut App, id: &str) {
        scroll_audio_effects_to(window, cx, id);
        window.click(id.to_string(), cx);
        window.render_frame(cx);
    }

    fn click_video_item(window: &mut Window, cx: &mut App, id: &'static str) {
        scroll_video_to(window, cx, id);
        window.click(id, cx);
        window.render_frame(cx);
    }

    fn video_adjustments_fixture() -> VideoAdjustments {
        VideoAdjustments {
            aspect: AspectRatio::Standard16x9,
            crop: CropPreset::Standard4x3,
            zoom: ZoomMode::Double,
            rotation: VideoRotation::Clockwise90,
            flip: FlipMode::Horizontal,
            deinterlace: DeinterlaceMode::Auto,
            brightness: 0.5,
            contrast: 1.2,
            saturation: 0.8,
            gamma: 1.5,
            hue: 30.0,
            pan_x: 0.1,
            pan_y: -0.05,
            high_quality_scaling: true,
            custom_filters: "eq=contrast=1.1".to_string(),
        }
    }

    fn video_menu_state() -> PlayerUiState {
        let adjustments = video_adjustments_fixture();
        let mut state = PlayerUiState {
            video_adjust_available: true,
            preferences: PlayerPreferences {
                video: adjustments.clone(),
                ..PlayerPreferences::default()
            },
            session_overrides: PlayerSessionOverrides {
                video: Some(adjustments),
                ..PlayerSessionOverrides::default()
            },
            video_filter_draft: "eq=contrast=1.1".to_string(),
            ..PlayerUiState::new("GPUI Video")
        };
        state.toggle_menu(PlayerMenu::Video);
        state
    }

    fn input_value_by_id(window: &Window, id: &str) -> Option<String> {
        let frame_id = ElementId::from(id.to_owned());
        let inner_id = ElementId::from("input-state");
        window.elements().into_iter().find_map(|element| {
            let path = element.path();
            if path.last() == Some(&inner_id) && path.iter().rev().nth(2) == Some(&frame_id) {
                element.value().map(str::to_owned)
            } else {
                None
            }
        })
    }

    fn subtitle_search_result(
        file_id: u64,
        exact_match: bool,
    ) -> crate::services::playback::subtitle_search_service::SubtitleSearchResult {
        crate::services::playback::subtitle_search_service::SubtitleSearchResult {
            file_id,
            file_name: format!("GPUI.Menu.2026.{file_id}.en.srt"),
            language: "en".to_string(),
            format: "SRT".to_string(),
            download_count: 50 + file_id,
            hearing_impaired: false,
            from_trusted: false,
            exact_match,
        }
    }

    fn search_panel_state(phase: SubtitleSearchPhase) -> PlayerUiState {
        let mut state = PlayerUiState {
            subtitle_search_available: true,
            ..PlayerUiState::new("GPUI Menu")
        };
        state.toggle_menu(PlayerMenu::Tracks);
        state.open_subtitle_search(Some("en"), true);
        state.subtitle_search.phase = phase;
        state
    }

    fn click_menu_item(window: &mut Window, cx: &mut App, id: &'static str) {
        if window
            .try_find(id)
            .is_some_and(|snapshot| !snapshot.visible())
        {
            let panel = [
                "player-tracks-panel",
                "player-options-panel",
                "player-video-panel",
                "player-audio-effects-panel",
                "player-bookmarks-panel",
            ]
            .into_iter()
            .find(|panel| window.try_find(*panel).is_some());
            if let Some(panel) = panel {
                scroll_panel_to(window, cx, panel, id);
            }
        }
        window.click(id, cx);
        window.render_frame(cx);
    }

    fn assert_menu_id_visible(window: &Window, id: &'static str) {
        let snapshot = window
            .try_find(id)
            .unwrap_or_else(|| panic!("missing element {id}"));
        assert!(
            snapshot.visible(),
            "{id} should be visible; bounds={:?}",
            snapshot.bounds()
        );
    }

    fn assert_menu_id_absent(window: &Window, id: &'static str) {
        assert!(window.try_find(id).is_none(), "{id} should not be rendered");
    }

    fn assert_menu_label(window: &Window, id: &'static str, expected: &str) {
        assert_eq!(
            window.find(id).label(),
            Some(expected),
            "accessible label for {id}"
        );
    }

    fn recorded_menu_commands(harness: &MenuHarnessWindow) -> Vec<PlayerCommand> {
        harness
            .commands
            .borrow()
            .iter()
            .filter(|command| {
                !matches!(
                    command,
                    PlayerCommand::HoldSpeedCancel | PlayerCommand::SeekDrag(_)
                )
            })
            .cloned()
            .collect()
    }

    fn tracks_menu_state() -> PlayerUiState {
        let mut state = PlayerUiState {
            audio_track_count: 3,
            audio_active: Some(1),
            subtitle_available: true,
            subtitles_enabled: true,
            subtitle_offset_secs: 0.5,
            subtitle_size_percent: 125,
            subtitle_note: Some("Couldn’t load subtitle: bad cues".to_string()),
            chapters: vec![
                ChapterUi {
                    start_secs: 0.0,
                    title: "Opening".to_string(),
                },
                ChapterUi {
                    start_secs: 300.0,
                    title: "Part Two".to_string(),
                },
            ],
            ..PlayerUiState::new("GPUI Menu")
        };
        state.toggle_menu(PlayerMenu::Tracks);
        state
    }

    #[test]
    fn gpui_tracks_panel_renders_rows_and_emits_commands() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            tracks_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-menu-backdrop",
                "player-tracks-panel",
                "player-tracks-close",
                "player-cycle-audio-track",
                "player-toggle-subtitles",
                "player-subtitle-delay",
                "player-sub-offset-earlier",
                "player-sub-offset-later",
                "player-sub-size",
            ] {
                assert_menu_id_visible(window, id);
            }
            assert_menu_id_absent(window, "player-options-panel");
            assert_menu_id_absent(window, "player-chapter-list");
            assert_menu_label(window, "player-tracks-panel", "Audio & subtitles");
            assert_menu_label(window, "player-tracks-close", "Close audio & subtitles");
            assert_menu_label(window, "player-cycle-audio-track", "Audio track");
            assert_menu_label(window, "player-audio-track-value", "2/3");
            assert_menu_label(window, "player-toggle-subtitles", "Subtitles on");
            assert_menu_label(window, "player-subtitles-state", "On");
            assert_menu_label(window, "player-sub-offset-value", "+0.5s");
            assert_menu_label(
                window,
                "player-sub-offset-earlier",
                "Subtitles earlier (0.1s)",
            );
            assert_menu_label(window, "player-sub-offset-later", "Subtitles later (0.1s)");
            assert_menu_label(window, "player-sub-size", "Subtitle size");
            assert_menu_label(window, "player-sub-size-value", "125%");
            click_menu_item(window, cx, "player-subtitle-delay");
            assert!(
                recorded_menu_commands(&harness).is_empty(),
                "clicking a static row inside the panel must not close via the backdrop"
            );
            scroll_menu_to(window, cx, "player-subtitle-note");
            assert_menu_label(
                window,
                "player-subtitle-note",
                "Couldn’t load subtitle: bad cues",
            );
            scroll_menu_to(window, cx, "player-load-subtitle");
            assert_menu_id_visible(window, "player-load-subtitle");
            assert_menu_label(window, "player-load-subtitle", "Load subtitle file");

            for id in [
                "player-cycle-audio-track",
                "player-toggle-subtitles",
                "player-sub-offset-earlier",
                "player-sub-offset-later",
                "player-sub-size",
                "player-load-subtitle",
                "player-tracks-close",
            ] {
                click_menu_item(window, cx, id);
            }
            window.click_at("player-menu-backdrop", point(px(8.0), px(8.0)), cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::CycleAudioTrack,
                    PlayerCommand::ToggleSubtitles,
                    PlayerCommand::AdjustSubtitleOffset(-SUBTITLE_OFFSET_STEP_SECS),
                    PlayerCommand::AdjustSubtitleOffset(SUBTITLE_OFFSET_STEP_SECS),
                    PlayerCommand::CycleSubtitleSize,
                    PlayerCommand::PickSubtitleFile,
                    PlayerCommand::CloseMenu,
                    PlayerCommand::CloseMenu,
                ]
            );
        })
        .expect("render tracks panel test");
    }

    fn tracks_menu_state_with_subtitle_tracks() -> PlayerUiState {
        let mut state = tracks_menu_state();
        state.tracks = vec![
            PlayerTrack {
                id: TrackId(4),
                kind: TrackKind::Subtitle,
                title: Some("English".to_string()),
                language: Some("eng".to_string()),
                codec: Some("ass".to_string()),
                selected: true,
                ..PlayerTrack::default()
            },
            PlayerTrack {
                id: TrackId(7),
                kind: TrackKind::Subtitle,
                title: Some("Commentary".to_string()),
                language: Some("fr".to_string()),
                codec: Some("subrip".to_string()),
                external_path: Some("/tmp/movie.fr.srt".to_string()),
                ..PlayerTrack::default()
            },
        ];
        state.selected_subtitle_track = Some(TrackId(4));
        state
    }

    fn assert_track_rows_and_click_selection(window: &Window) {
        for id in [
            "player-subtitle-off",
            "player-subtitle-track-4",
            "player-subtitle-track-7",
        ] {
            assert_menu_id_visible(window, id);
        }
        assert_menu_label(window, "player-subtitle-off", "Subtitles off");
        assert_menu_label(
            window,
            "player-subtitle-track-4",
            "eng · English · ass · Embedded",
        );
        assert_menu_label(
            window,
            "player-subtitle-track-7",
            "fr · Commentary · subrip · External",
        );
        assert_eq!(window.find("player-subtitle-off").checked(), Some(false));
        assert_eq!(window.find("player-subtitle-track-4").checked(), Some(true));
        assert_eq!(
            window.find("player-subtitle-track-7").checked(),
            Some(false)
        );
    }

    #[test]
    fn gpui_tracks_panel_renders_and_selects_subtitle_tracks() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            tracks_menu_state_with_subtitle_tracks(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_track_rows_and_click_selection(window);

            click_menu_item(window, cx, "player-subtitle-track-7");
            click_menu_item(window, cx, "player-subtitle-off");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SelectSubtitleTrack(Some(TrackId(7))),
                    PlayerCommand::SelectSubtitleTrack(None),
                ]
            );
        })
        .expect("render subtitle track panel test");

        let mut disabled = tracks_menu_state_with_subtitle_tracks();
        disabled.subtitles_enabled = false;
        let disabled_harness = open_menu_window(
            &mut cx,
            disabled,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(disabled_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_eq!(window.find("player-subtitle-off").checked(), Some(true));
            assert_eq!(
                window.find("player-subtitle-track-4").checked(),
                Some(false)
            );
        })
        .expect("render disabled subtitle track selection test");
    }

    #[test]
    fn gpui_tracks_panel_style_rows_emit_cycle_and_reset_commands() {
        let mut cx = TestAppContext::single();
        let mut state = tracks_menu_state();
        let style = SubtitleStyle {
            text_color: RgbaColor {
                r: 255,
                g: 230,
                b: 120,
                a: 255,
            },
            background_color: RgbaColor {
                r: 0,
                g: 0,
                b: 0,
                a: 224,
            },
            position: SubtitlePosition::Top,
            outline_px: 2.0,
            shadow_px: 1.0,
            ass_override: AssOverride::Force,
            ..SubtitleStyle::default()
        };
        state.preferences.subtitle_style = style.clone();
        state.session_overrides.subtitle_style = Some(style);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            scroll_menu_to(window, cx, "player-sub-style-reset");
            assert_menu_label(window, "player-sub-text-color-value", "Yellow");
            assert_menu_label(window, "player-sub-background-value", "Solid");
            assert_menu_label(window, "player-sub-position-value", "Top");
            assert_menu_label(window, "player-sub-outline-value", "2 px");
            assert_menu_label(window, "player-sub-shadow-value", "1 px");
            assert_menu_label(window, "player-sub-ass-override-value", "Force");
            assert_ne!(
                window.find("player-sub-style-reset").disabled(),
                Some(true),
                "reset is enabled while a session style override exists"
            );
            for id in [
                "player-sub-text-color",
                "player-sub-background",
                "player-sub-position",
                "player-sub-outline",
                "player-sub-shadow",
                "player-sub-ass-override",
                "player-sub-style-reset",
            ] {
                click_menu_item(window, cx, id);
            }
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::CycleSubtitleTextColor,
                    PlayerCommand::CycleSubtitleBackground,
                    PlayerCommand::CycleSubtitlePosition,
                    PlayerCommand::CycleSubtitleOutline,
                    PlayerCommand::CycleSubtitleShadow,
                    PlayerCommand::CycleSubtitleAssOverride,
                    PlayerCommand::ResetSubtitleStyle,
                ]
            );
        })
        .expect("render subtitle style rows test");
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one UI flow covers selected, off, click, and keyboard states for secondary rows"
    )]
    fn gpui_secondary_subtitle_rows_render_and_emit_selection() {
        let mut cx = TestAppContext::single();
        let mut state = tracks_menu_state_with_subtitle_tracks();
        state.secondary_subtitle_track = Some(TrackId(7));
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            scroll_menu_to(window, cx, "player-secondary-subtitle-track-7");
            for id in [
                "player-secondary-subtitle-off",
                "player-secondary-subtitle-track-4",
                "player-secondary-subtitle-track-7",
            ] {
                assert_menu_id_visible(window, id);
            }
            assert_menu_label(
                window,
                "player-secondary-subtitle-off",
                "Second subtitle off",
            );
            assert_menu_label(
                window,
                "player-secondary-subtitle-track-4",
                "Second subtitle eng · English · ass · Embedded",
            );
            assert_menu_label(
                window,
                "player-secondary-subtitle-track-7",
                "Second subtitle fr · Commentary · subrip · External",
            );
            assert_eq!(
                window.find("player-secondary-subtitle-off").checked(),
                Some(false)
            );
            assert_eq!(
                window.find("player-secondary-subtitle-track-4").checked(),
                Some(false)
            );
            assert_eq!(
                window.find("player-secondary-subtitle-track-7").checked(),
                Some(true)
            );
            assert_eq!(
                window.find("player-subtitle-track-4").checked(),
                Some(true),
                "primary subtitle selection stays independent"
            );
            assert_eq!(
                window.find("player-subtitle-track-7").checked(),
                Some(false)
            );

            click_menu_item(window, cx, "player-secondary-subtitle-off");
            click_menu_item(window, cx, "player-secondary-subtitle-track-4");

            let mut reached = false;
            for _ in 0..96 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-secondary-subtitle-track-7").focused() == Some(true) {
                    reached = true;
                    break;
                }
            }
            assert!(
                reached,
                "Tab navigation reaches the secondary subtitle track rows"
            );
            window.press("enter", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SelectSecondarySubtitleTrack(None),
                    PlayerCommand::SelectSecondarySubtitleTrack(Some(TrackId(4))),
                    PlayerCommand::SelectSecondarySubtitleTrack(Some(TrackId(7))),
                ]
            );
        })
        .expect("render secondary subtitle rows test");

        let mut off_state = tracks_menu_state_with_subtitle_tracks();
        off_state.secondary_subtitle_track = None;
        let off_harness = open_menu_window(
            &mut cx,
            off_state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(off_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            scroll_menu_to(window, cx, "player-secondary-subtitle-off");
            assert_eq!(
                window.find("player-secondary-subtitle-off").checked(),
                Some(true)
            );
            assert_eq!(
                window.find("player-secondary-subtitle-track-4").checked(),
                Some(false)
            );
        })
        .expect("render secondary subtitle off state test");
    }

    #[test]
    fn gpui_style_and_secondary_rows_share_menu_keyboard_activation() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            tracks_menu_state_with_subtitle_tracks(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let mut reached_style = false;
            for _ in 0..96 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-sub-position").focused() == Some(true) {
                    reached_style = true;
                    break;
                }
            }
            assert!(
                reached_style,
                "Tab navigation reaches the subtitle style rows"
            );
            window.press("space", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::CycleSubtitlePosition],
                "Space activates the focused subtitle style row"
            );
        })
        .expect("keyboard style row activation test");
    }

    #[test]
    fn gpui_subtitle_track_rows_support_keyboard_focus_and_activation() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            tracks_menu_state_with_subtitle_tracks(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let mut reached = false;
            for _ in 0..64 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-subtitle-track-7").focused() == Some(true) {
                    reached = true;
                    break;
                }
            }
            assert!(reached, "Tab navigation reaches the subtitle track rows");
            window.press("enter", cx);
            window.render_frame(cx);
            window.press("space", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SelectSubtitleTrack(Some(TrackId(7))),
                    PlayerCommand::SelectSubtitleTrack(Some(TrackId(7))),
                ],
                "Enter and Space activate the focused subtitle track row"
            );
        })
        .expect("render subtitle track keyboard activation test");
    }

    #[test]
    fn gpui_tracks_panel_with_subtitle_tracks_fits_narrow_window() {
        let mut cx = TestAppContext::single();
        let mut state = tracks_menu_state_with_subtitle_tracks();
        for index in 0..10 {
            state.tracks.push(PlayerTrack {
                id: TrackId(20 + index),
                kind: TrackKind::Subtitle,
                title: Some(format!("Track {}", index + 1)),
                language: Some(format!("l{}", index % 3)),
                codec: Some("subrip".to_string()),
                selected: false,
                ..PlayerTrack::default()
            });
        }
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let viewport = window.viewport_size();
            let chrome = harness
                .chrome_bounds
                .get()
                .expect("chrome bounds recorded for narrow tracks panel");
            let panel = window.find("player-tracks-panel").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width - px(8.0),
                "tracks panel fits the 390px viewport; panel={panel:?} viewport={viewport:?}"
            );
            assert!(
                panel.size.height <= px(420.0),
                "many subtitle tracks clamp to the menu max height; panel={panel:?}"
            );
            assert!(
                panel.bottom() <= chrome.top() - px(7.0),
                "narrow tracks panel clears the measured chrome; panel={panel:?} chrome={chrome:?}"
            );
            assert_menu_id_visible(window, "player-subtitle-off");
            assert_menu_id_visible(window, "player-subtitle-track-4");
            assert_menu_id_visible(window, "player-tracks-close");
            scroll_menu_to(window, cx, "player-secondary-subtitle-track-29");
            assert_menu_id_visible(window, "player-secondary-subtitle-track-29");
            scroll_menu_to(window, cx, "player-sub-style-reset");
            assert_menu_id_visible(window, "player-sub-style-reset");
            let panel_after = window.find("player-tracks-panel").bounds();
            assert!(
                panel_after.size.height <= px(420.0)
                    && panel_after.bottom() <= chrome.top() - px(7.0),
                "scrolled narrow panel still fits; panel={panel_after:?} chrome={chrome:?}"
            );
        })
        .expect("narrow subtitle tracks panel fit test");
    }

    #[test]
    fn gpui_menu_rows_accept_keyboard_focus_and_enter_activation() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            tracks_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let mut reached = false;
            for _ in 0..32 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-toggle-subtitles").focused() == Some(true) {
                    reached = true;
                    break;
                }
            }
            assert!(reached, "Tab navigation reaches the subtitles menu row");
            window.press("enter", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::ToggleSubtitles],
                "Enter activates the focused menu row"
            );
        })
        .expect("render keyboard menu activation test");
    }

    #[test]
    fn gpui_tracks_panel_shows_empty_and_disabled_states() {
        let mut cx = TestAppContext::single();
        let mut state = PlayerUiState {
            audio_track_count: -1,
            subtitle_available: false,
            ..PlayerUiState::new("GPUI Empty")
        };
        state.toggle_menu(PlayerMenu::Tracks);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-audio-default");
            assert_menu_label(window, "player-audio-default", "Default audio track");
            assert_menu_id_visible(window, "player-subtitles-unavailable");
            assert_menu_label(
                window,
                "player-subtitles-unavailable",
                "No subtitles for this video.",
            );
            for id in [
                "player-cycle-audio-track",
                "player-toggle-subtitles",
                "player-subtitle-delay",
                "player-sub-size",
                "player-sub-text-color",
                "player-sub-background",
                "player-sub-position",
                "player-sub-outline",
                "player-sub-shadow",
                "player-sub-ass-override",
                "player-sub-style-reset",
                "player-secondary-subtitle-off",
                "player-subtitle-note",
            ] {
                assert_menu_id_absent(window, id);
            }
        })
        .expect("render empty tracks panel test");

        let mut disabled_state = tracks_menu_state();
        disabled_state.subtitles_enabled = false;
        disabled_state.active_menu = Some(PlayerMenu::Tracks);
        let disabled_harness = open_menu_window(
            &mut cx,
            disabled_state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(disabled_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(window, "player-toggle-subtitles", "Subtitles off");
            assert_menu_label(window, "player-subtitles-state", "Off");
            for id in [
                "player-sub-offset-earlier",
                "player-sub-offset-later",
                "player-sub-size",
                "player-sub-text-color",
                "player-sub-background",
                "player-sub-position",
                "player-sub-outline",
                "player-sub-shadow",
                "player-sub-ass-override",
                "player-sub-style-reset",
            ] {
                scroll_menu_to(window, cx, id);
                assert_eq!(
                    window.find(id).disabled(),
                    Some(true),
                    "{id} is disabled while subtitles are off"
                );
                click_menu_item(window, cx, id);
            }
            assert!(
                recorded_menu_commands(&disabled_harness).is_empty(),
                "disabled subtitle controls ignore clicks"
            );
        })
        .expect("render disabled tracks panel test");
    }

    #[test]
    fn gpui_options_panel_renders_loop_rows_and_emits_commands() {
        let mut cx = TestAppContext::single();
        let mut state = PlayerUiState {
            loop_a: Some(12.0),
            loop_b: Some(30.0),
            ..PlayerUiState::new("GPUI Options")
        };
        state.toggle_menu(PlayerMenu::Options);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-menu-backdrop",
                "player-options-panel",
                "player-options-close",
                "player-loop-set-a",
                "player-loop-set-b",
                "player-loop-clear",
                "player-loop-status",
                "player-loop-a-value",
                "player-loop-b-value",
            ] {
                assert_menu_id_visible(window, id);
            }
            assert_menu_id_absent(window, "player-tracks-panel");
            assert_menu_id_absent(window, "player-chapter-list");
            assert_menu_label(window, "player-options-panel", "Playback options");
            assert_menu_label(window, "player-options-close", "Close playback options");
            assert_menu_label(window, "player-loop-set-a", "Set loop A");
            assert_menu_label(window, "player-loop-set-b", "Set loop B");
            assert_menu_label(window, "player-loop-a-value", "0:12");
            assert_menu_label(window, "player-loop-b-value", "0:30");
            assert_eq!(window.find("player-loop-set-a").checked(), Some(true));
            assert_eq!(window.find("player-loop-set-b").checked(), Some(true));
            assert_menu_label(window, "player-loop-clear", "Clear loop");
            assert_eq!(window.find("player-loop-status").role(), Some(Role::Status));
            assert_menu_label(window, "player-loop-status", "Loop A–B 0:12–0:30");

            click_menu_item(window, cx, "player-loop-status");
            assert!(
                recorded_menu_commands(&harness).is_empty(),
                "clicking the status box inside the panel must not close the menu"
            );
            for id in [
                "player-loop-set-a",
                "player-loop-set-b",
                "player-loop-clear",
                "player-options-close",
            ] {
                click_menu_item(window, cx, id);
            }
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SetLoopA,
                    PlayerCommand::SetLoopB,
                    PlayerCommand::ClearLoop,
                    PlayerCommand::CloseMenu,
                ]
            );
        })
        .expect("render options panel test");

        let mut empty_state = PlayerUiState::new("GPUI Empty Options");
        empty_state.toggle_menu(PlayerMenu::Options);
        let empty_harness = open_menu_window(
            &mut cx,
            empty_state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(empty_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-loop-a-value");
            assert_menu_id_absent(window, "player-loop-b-value");
            assert_menu_label(
                window,
                "player-loop-status",
                "Set A, then B, to repeat a section.",
            );
            assert_eq!(window.find("player-loop-clear").disabled(), Some(true));
            click_menu_item(window, cx, "player-loop-clear");
            assert!(
                recorded_menu_commands(&empty_harness).is_empty(),
                "disabled clear loop ignores clicks"
            );
        })
        .expect("render empty options panel test");
    }

    #[test]
    fn gpui_options_panel_renders_transport_rows_selected_checks_and_emits_commands() {
        let mut cx = TestAppContext::single();
        let mut state = PlayerUiState {
            speed: 1.25,
            position_secs: 12.0,
            chapters: vec![
                ChapterUi {
                    start_secs: 0.0,
                    title: "Opening".to_string(),
                },
                ChapterUi {
                    start_secs: 300.0,
                    title: "Part Two".to_string(),
                },
            ],
            transport_capabilities: TransportCapabilities::native(),
            preferences: PlayerPreferences {
                playback: PlaybackExtras {
                    repeat: RepeatMode::File,
                    exact_seek: true,
                    seek_step_secs: 15,
                },
                ..PlayerPreferences::default()
            },
            ..PlayerUiState::new("GPUI Transport")
        };
        state.toggle_menu(PlayerMenu::Options);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-options-panel",
                "player-loop-set-a",
                "player-repeat-file",
                "player-repeat-file-value",
                "player-frame-back",
                "player-frame-forward",
                "player-chapter-prev",
                "player-chapter-next",
                "player-open-goto-time",
            ] {
                scroll_panel_to(window, cx, "player-options-panel", id);
                assert_menu_id_visible(window, id);
            }
            scroll_panel_to(window, cx, "player-options-panel", "player-repeat-file");
            assert_menu_label(window, "player-repeat-file", "Repeat file On");
            assert_eq!(window.find("player-repeat-file").checked(), Some(true));
            assert_menu_label(window, "player-repeat-file-value", "On");
            assert_menu_label(window, "player-open-goto-time", "Go to time");
            assert_menu_label(window, "player-frame-back", "Previous frame");
            assert_menu_label(window, "player-frame-forward", "Next frame");
            assert_menu_label(window, "player-chapter-prev", "Previous chapter");
            assert_menu_label(window, "player-chapter-next", "Next chapter");

            click_menu_item(window, cx, "player-speed-1-25x");
            assert_eq!(window.find("player-speed-1-25x").checked(), Some(true));
            assert_menu_label(window, "player-speed-1-25x", "Playback speed 1.25x");
            click_menu_item(window, cx, "player-speed-0-25x");
            assert_eq!(window.find("player-speed-0-25x").checked(), Some(false));
            window.scroll(
                "player-options-panel",
                ScrollDelta::Pixels(point(px(0.0), px(-1200.0))),
                cx,
            );
            window.render_frame(cx);
            assert_menu_id_visible(window, "player-speed-16x");
            window.click("player-speed-16x", cx);
            window.render_frame(cx);
            assert_eq!(window.find("player-speed-16x").checked(), Some(false));
            click_menu_item(window, cx, "player-repeat-file");
            click_menu_item(window, cx, "player-frame-back");
            click_menu_item(window, cx, "player-frame-forward");
            click_menu_item(window, cx, "player-chapter-prev");
            click_menu_item(window, cx, "player-chapter-next");
            click_menu_item(window, cx, "player-open-goto-time");
            click_menu_item(window, cx, "player-options-close");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SetSpeed(1.25),
                    PlayerCommand::SetSpeed(0.25),
                    PlayerCommand::SetSpeed(16.0),
                    PlayerCommand::ToggleRepeatFile,
                    PlayerCommand::FrameStep(
                        crate::state::player_ui_state::FrameStepDirection::Back
                    ),
                    PlayerCommand::FrameStep(
                        crate::state::player_ui_state::FrameStepDirection::Forward
                    ),
                    PlayerCommand::PrevChapter,
                    PlayerCommand::NextChapter,
                    PlayerCommand::OpenGoToTime,
                    PlayerCommand::CloseMenu,
                ]
            );
        })
        .expect("render native transport options test");
    }

    #[test]
    fn gpui_options_panel_hides_webview_unsupported_transport_rows_and_fits_narrow() {
        let mut cx = TestAppContext::single();
        let mut state = PlayerUiState {
            speed: 2.0,
            transport_capabilities: TransportCapabilities::webview(),
            ..PlayerUiState::new("GPUI WebView Transport")
        };
        state.toggle_menu(PlayerMenu::Options);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-options-panel");
            assert_menu_id_absent(window, "player-speed-8x");
            assert_menu_id_absent(window, "player-speed-16x");
            scroll_panel_to(window, cx, "player-options-panel", "player-speed-4x");
            assert_menu_id_visible(window, "player-speed-4x");
            assert_menu_id_absent(window, "player-repeat-file");
            assert_menu_id_absent(window, "player-frame-back");
            assert_menu_id_absent(window, "player-frame-forward");
            assert_menu_id_absent(window, "player-chapter-prev");
            assert_menu_id_absent(window, "player-chapter-next");
            scroll_panel_to(window, cx, "player-options-panel", "player-open-goto-time");
            assert_menu_id_visible(window, "player-open-goto-time");
            let viewport = window.viewport_size();
            let panel = window.find("player-options-panel").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width - px(8.0),
                "options panel fits narrow viewport; panel={panel:?} viewport={viewport:?}"
            );
            click_menu_item(window, cx, "player-speed-4x");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::SetSpeed(4.0)]
            );
        })
        .expect("render webview transport options test");
    }

    #[test]
    fn gpui_goto_time_dialog_renders_input_error_and_emits_dialog_commands() {
        let mut cx = TestAppContext::single();
        let mut state = PlayerUiState {
            goto_time_open: true,
            goto_time_error: Some("Use mm:ss or hh:mm:ss, like 1:23 or 1:02:03.".to_string()),
            duration_secs: 300.0,
            ..PlayerUiState::new("GPUI Goto")
        };
        let harness = open_menu_window(
            &mut cx,
            state.clone(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-goto-dialog",
                "player-goto-input",
                "player-goto-error",
                "player-goto-submit",
                "player-goto-cancel",
                "player-goto-backdrop",
            ] {
                assert_menu_id_visible(window, id);
            }
            assert_menu_label(window, "player-goto-dialog", "Go to time");
            assert_eq!(window.find("player-goto-dialog").role(), Some(Role::Dialog));
            assert_menu_label(
                window,
                "player-goto-error",
                "Use mm:ss or hh:mm:ss, like 1:23 or 1:02:03.",
            );
            assert_eq!(window.find("player-goto-error").role(), Some(Role::Note));
            let input_handle =
                gpui_kit::Focusable::focus_handle(harness.goto_time_input.read(cx), cx);
            input_handle.focus(window, cx);
            render_menu_frames(window, cx);
            assert_eq!(
                window.find("player-goto-input").focused(),
                Some(true),
                "go-to-time dialog input accepts focus"
            );
            click_menu_item(window, cx, "player-goto-submit");
            click_menu_item(window, cx, "player-goto-cancel");
            window.click_at("player-goto-backdrop", point(px(2.0), px(2.0)), cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SubmitGoToTime,
                    PlayerCommand::CloseGoToTime,
                    PlayerCommand::CloseGoToTime,
                ]
            );
        })
        .expect("render goto dialog error test");

        state.goto_time_error = None;
        state.goto_time_draft.clear();
        let empty_harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(empty_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-goto-dialog");
            assert_menu_id_visible(window, "player-goto-input");
            assert_menu_id_absent(window, "player-goto-error");
            let viewport = window.viewport_size();
            let dialog = window.find("player-goto-dialog").bounds();
            assert!(
                dialog.left() >= px(0.0) && dialog.right() <= viewport.width,
                "narrow goto dialog fits; dialog={dialog:?} viewport={viewport:?}"
            );
        })
        .expect("render goto dialog empty narrow test");
    }

    #[test]
    fn gpui_player_status_live_region_renders_and_clears() {
        let mut cx = TestAppContext::single();
        let mut state = PlayerUiState::new("GPUI Status");
        state.set_feedback("Playback speed 2x");
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-status");
            assert_eq!(window.find("player-status").role(), Some(Role::Status));
            assert_menu_label(window, "player-status", "Playback speed 2x");
        })
        .expect("render player status test");

        let cleared = open_menu_window(
            &mut cx,
            PlayerUiState::new("GPUI Status Cleared"),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(cleared.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-status");
        })
        .expect("render cleared player status test");
    }

    #[test]
    fn gpui_player_scroll_wheel_emits_pixel_deltas() {
        let mut cx = TestAppContext::single();
        let state = PlayerUiState {
            duration_secs: 300.0,
            position_secs: 60.0,
            ..PlayerUiState::new("GPUI Wheel")
        };
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            window.scroll("player-video", ScrollDelta::Lines(point(2.0, -1.0)), cx);
            window.render_frame(cx);
            let commands = recorded_menu_commands(&harness);
            assert_eq!(
                commands,
                vec![PlayerCommand::Wheel {
                    delta_x: 48.0,
                    delta_y: -24.0,
                }]
            );
            window.scroll(
                "player-video",
                ScrollDelta::Pixels(point(px(-10.0), px(12.0))),
                cx,
            );
            window.render_frame(cx);
            let commands = recorded_menu_commands(&harness);
            assert_eq!(commands.len(), 2);
            assert_eq!(
                commands[1],
                PlayerCommand::Wheel {
                    delta_x: -10.0,
                    delta_y: 12.0,
                }
            );
        })
        .expect("render player wheel test");
    }

    #[test]
    fn gpui_chapters_panel_renders_current_chapter_and_emits_seeks() {
        let mut cx = TestAppContext::single();
        let mut state = PlayerUiState {
            position_secs: 300.0,
            chapters: vec![
                ChapterUi {
                    start_secs: 0.0,
                    title: "Opening".to_string(),
                },
                ChapterUi {
                    start_secs: 300.0,
                    title: "Part Two".to_string(),
                },
            ],
            ..PlayerUiState::new("GPUI Chapters")
        };
        state.toggle_menu(PlayerMenu::Chapters);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-menu-backdrop",
                "player-chapter-list",
                "player-chapters-close",
                "player-chapters-count",
                "player-chapter-0",
                "player-chapter-1",
            ] {
                assert_menu_id_visible(window, id);
            }
            assert_menu_label(window, "player-chapter-list", "Chapters");
            assert_menu_label(window, "player-chapters-close", "Close chapters");
            assert_menu_label(window, "player-chapters-count", "2 chapters");
            assert_menu_label(window, "player-chapter-0", "0:00 Opening");
            assert_menu_label(window, "player-chapter-1", "5:00 Part Two");
            assert_eq!(window.find("player-chapter-0").checked(), Some(false));
            assert_eq!(window.find("player-chapter-1").checked(), Some(true));
            for id in [
                "player-chapter-0",
                "player-chapter-1",
                "player-chapters-close",
            ] {
                click_menu_item(window, cx, id);
            }
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SeekTo(0.0),
                    PlayerCommand::SeekTo(300.0),
                    PlayerCommand::CloseMenu,
                ]
            );
        })
        .expect("render chapters panel test");

        let empty_state = PlayerUiState {
            active_menu: Some(PlayerMenu::Chapters),
            ..PlayerUiState::new("GPUI Empty Chapters")
        };
        let empty_harness = open_menu_window(
            &mut cx,
            empty_state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(empty_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(window, "player-chapters-count", "0 chapters");
            assert_menu_id_visible(window, "player-chapters-empty");
            assert_menu_label(window, "player-chapters-empty", "No chapters available.");
            assert_menu_id_absent(window, "player-chapter-0");
        })
        .expect("render empty chapters panel test");
    }

    #[test]
    fn gpui_menu_panel_is_absent_for_webview_html_presentation() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            tracks_menu_state(),
            MenuPresentation::WebViewHtml,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-menu-backdrop",
                "player-tracks-panel",
                "player-options-panel",
                "player-chapter-list",
                "player-video-panel",
            ] {
                assert_menu_id_absent(window, id);
            }
            assert_menu_id_visible(window, "player-toggle-tracks");
            assert_menu_id_visible(window, "player-toggle-options");
            assert_menu_id_visible(window, "player-toggle-chapters");
            assert_menu_id_absent(window, "player-toggle-video");
        })
        .expect("render WebView menu absence test");
    }

    #[test]
    fn gpui_menu_panel_anchors_above_chrome_and_keeps_control_bar_clickable() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            tracks_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let viewport = window.viewport_size();
            let chrome = harness
                .chrome_bounds
                .get()
                .expect("chrome bounds recorded for open menu");
            let panel = window.find("player-tracks-panel").bounds();
            let backdrop = window.find("player-menu-backdrop").bounds();
            let control_bar = window.find("player-control-bar").bounds();
            assert!(
                panel.right() <= viewport.width - px(15.0)
                    && panel.right() >= viewport.width - px(17.0),
                "panel keeps the 16px right inset; panel={panel:?} viewport={viewport:?}"
            );
            assert!(
                panel.left() >= px(0.0),
                "panel stays inside the viewport; panel={panel:?}"
            );
            assert!(
                panel.bottom() <= chrome.top() - px(7.0)
                    && panel.bottom() >= chrome.top() - px(9.0),
                "panel sits 8px above the measured chrome; panel={panel:?} chrome={chrome:?}"
            );
            assert!(
                panel.bottom() <= control_bar.top() - px(7.0),
                "panel stays above the control bar; panel={panel:?} bar={control_bar:?}"
            );
            assert!(
                backdrop.top() <= px(1.0)
                    && backdrop.left() <= px(1.0)
                    && backdrop.right() >= viewport.width - px(1.0),
                "backdrop covers the video area; backdrop={backdrop:?} viewport={viewport:?}"
            );
            assert!(
                backdrop.bottom() <= chrome.top() + px(1.0)
                    && backdrop.bottom() >= chrome.top() - px(1.0),
                "backdrop ends at the control bar; backdrop={backdrop:?} chrome={chrome:?}"
            );
            assert!(
                backdrop.bottom() <= control_bar.top() + px(1.0),
                "backdrop never covers the control bar; backdrop={backdrop:?} bar={control_bar:?}"
            );
            for id in [
                "player-toggle-tracks",
                "player-toggle-options",
                "player-toggle-chapters",
            ] {
                click_menu_item(window, cx, id);
            }
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::ToggleTracks,
                    PlayerCommand::ToggleOptions,
                    PlayerCommand::ToggleChapterList,
                ],
                "control bar triggers stay clickable above the backdrop"
            );
        })
        .expect("panel anchoring test");
    }

    #[test]
    fn gpui_menu_panel_fits_narrow_window_and_clamps_chapter_scroll() {
        let mut cx = TestAppContext::single();
        let chapters = (0..30)
            .map(|index| ChapterUi {
                start_secs: f64::from(index) * 60.0,
                title: format!("Chapter {}", index + 1),
            })
            .collect();
        let state = PlayerUiState {
            active_menu: Some(PlayerMenu::Chapters),
            chapters,
            ..PlayerUiState::new("GPUI Narrow Chapters")
        };
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let viewport = window.viewport_size();
            let chrome = harness
                .chrome_bounds
                .get()
                .expect("chrome bounds recorded for narrow menu");
            let panel = window.find("player-chapter-list").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width - px(8.0),
                "panel fits the 390px viewport; panel={panel:?} viewport={viewport:?}"
            );
            assert!(
                panel.size.height <= px(430.0),
                "long chapter list clamps to the menu max height; panel={panel:?}"
            );
            assert!(
                panel.bottom() <= chrome.top() - px(7.0),
                "narrow panel clears the measured chrome; panel={panel:?} chrome={chrome:?}"
            );
            assert_menu_id_visible(window, "player-chapter-0");
            assert_menu_id_visible(window, "player-chapters-close");
        })
        .expect("narrow panel fit test");
    }

    #[test]
    fn gpui_tracks_panel_find_subtitles_row_is_capability_gated() {
        let mut cx = TestAppContext::single();
        let unavailable = open_menu_window(
            &mut cx,
            tracks_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(unavailable.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-find-subtitles");
        })
        .expect("render unavailable find subtitles row");

        let mut state = tracks_menu_state();
        state.subtitle_search_available = true;
        state.subtitle_search_note =
            Some("Loaded “GPUI.Menu.en.srt” from OpenSubtitles".to_string());
        let available = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(available.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            scroll_menu_to(window, cx, "player-find-subtitles");
            assert_menu_label(window, "player-find-subtitles", FIND_SUBTITLES_LABEL);
            scroll_menu_to(window, cx, "player-subtitle-search-note");
            assert_menu_label(
                window,
                "player-subtitle-search-note",
                "Loaded “GPUI.Menu.en.srt” from OpenSubtitles",
            );
            click_menu_item(window, cx, "player-find-subtitles");
            assert_eq!(
                recorded_menu_commands(&available),
                vec![PlayerCommand::OpenSubtitleSearch]
            );
        })
        .expect("render available find subtitles row");
    }

    #[test]
    fn gpui_subtitle_search_key_missing_routes_to_settings() {
        let mut cx = TestAppContext::single();
        let mut state = PlayerUiState {
            subtitle_search_available: true,
            ..PlayerUiState::new("GPUI Menu")
        };
        state.toggle_menu(PlayerMenu::Tracks);
        state.open_subtitle_search(Some("en"), false);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-subtitle-search-panel");
            assert_menu_id_absent(window, "player-tracks-panel");
            assert_menu_id_absent(window, "player-subtitle-search-title");
            assert_menu_label(
                window,
                "player-subtitle-search-panel",
                "Find subtitles online",
            );
            assert_menu_label(
                window,
                "player-subtitle-search-close",
                "Close find subtitles",
            );
            assert_menu_label(
                window,
                "player-subtitle-search-back",
                "Back to audio & subtitles",
            );
            assert_menu_label(
                window,
                "player-subtitle-search-key-missing",
                crate::state::player_ui_state::SUBTITLE_SEARCH_KEY_MISSING_MESSAGE,
            );
            assert_menu_label(window, "player-subtitle-search-settings", "Open Settings");
            click_menu_item(window, cx, "player-subtitle-search-settings");
            click_menu_item(window, cx, "player-subtitle-search-back");
            click_menu_item(window, cx, "player-subtitle-search-close");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::OpenSubtitleSettings,
                    PlayerCommand::CloseSubtitleSearch,
                    PlayerCommand::CloseMenu,
                ]
            );
        })
        .expect("render key missing search panel");
    }

    #[test]
    fn gpui_subtitle_search_form_prefills_focuses_and_submits_with_keyboard() {
        let mut cx = TestAppContext::single();
        let state = search_panel_state(SubtitleSearchPhase::Idle);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-subtitle-search-panel");
            assert_eq!(
                input_value_by_id(window, "player-subtitle-search-title").as_deref(),
                Some("GPUI Menu"),
                "title input is prefilled with the media title"
            );
            assert_eq!(
                input_value_by_id(window, "player-subtitle-search-language").as_deref(),
                Some("en"),
                "language input is prefilled from the preference"
            );
            assert_menu_label(
                window,
                "player-subtitle-search-hint",
                crate::state::player_ui_state::SUBTITLE_SEARCH_IDLE_HINT,
            );
            window.click("player-subtitle-search-title", cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("player-subtitle-search-title").focused(),
                Some(true),
                "clicking the title input focuses it"
            );
            let mut reached_submit = false;
            for _ in 0..24 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-subtitle-search-submit").focused() == Some(true) {
                    reached_submit = true;
                    break;
                }
            }
            assert!(
                reached_submit,
                "Tab navigation reaches the search submit row"
            );
            window.press("enter", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::RunSubtitleSearch]
            );
        })
        .expect("render idle search form");
    }

    #[test]
    fn gpui_subtitle_search_busy_empty_and_failed_states_emit_actions() {
        let mut cx = TestAppContext::single();
        let searching = search_panel_state(SubtitleSearchPhase::Searching);
        let harness = open_menu_window(
            &mut cx,
            searching,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(
                window,
                "player-subtitle-search-status",
                "Searching OpenSubtitles…",
            );
            assert_menu_id_visible(window, "player-subtitle-search-title");
            assert_menu_id_visible(window, "player-subtitle-search-language");
            assert_menu_id_visible(window, "player-subtitle-search-cancel");
            assert_menu_id_absent(window, "player-subtitle-search-submit");
            click_menu_item(window, cx, "player-subtitle-search-cancel");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::CancelSubtitleSearch]
            );
        })
        .expect("render searching search state");

        let downloading = search_panel_state(SubtitleSearchPhase::Downloading {
            file_name: "GPUI.Menu.en.srt".to_string(),
        });
        let harness = open_menu_window(
            &mut cx,
            downloading,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(
                window,
                "player-subtitle-search-status",
                "Downloading “GPUI.Menu.en.srt”…",
            );
            click_menu_item(window, cx, "player-subtitle-search-cancel");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::CancelSubtitleSearch]
            );
        })
        .expect("render downloading search state");

        let empty = search_panel_state(SubtitleSearchPhase::Empty);
        let harness = open_menu_window(
            &mut cx,
            empty,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(
                window,
                "player-subtitle-search-status",
                SUBTITLE_SEARCH_EMPTY_MESSAGE,
            );
            click_menu_item(window, cx, "player-subtitle-search-retry");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::RunSubtitleSearch]
            );
        })
        .expect("render empty search state");

        let failed = search_panel_state(SubtitleSearchPhase::Failed {
            message: "OpenSubtitles request timed out. Check your connection and try again."
                .to_string(),
        });
        let harness = open_menu_window(
            &mut cx,
            failed,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(
                window,
                "player-subtitle-search-status",
                "OpenSubtitles request timed out. Check your connection and try again.",
            );
            assert_menu_id_visible(window, "player-subtitle-search-retry");
            assert_menu_id_visible(window, "player-subtitle-search-back");
            click_menu_item(window, cx, "player-subtitle-search-retry");
            click_menu_item(window, cx, "player-subtitle-search-back");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::RunSubtitleSearch,
                    PlayerCommand::CloseSubtitleSearch,
                ]
            );
        })
        .expect("render failed search state");
    }

    #[test]
    fn gpui_subtitle_search_results_show_exact_badge_scroll_and_activate() {
        let mut cx = TestAppContext::single();
        let results = (0..12)
            .map(|index| subtitle_search_result(101 + index, index == 0))
            .collect();
        let state = search_panel_state(SubtitleSearchPhase::Results(results));
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-subtitle-search-result-101");
            assert_menu_label(window, "player-subtitle-search-exact-101", "Exact match");
            assert_menu_id_absent(window, "player-subtitle-search-exact-102");
            assert_eq!(
                window.find("player-subtitle-search-exact-101").selected(),
                None,
                "exact badge is a label, not a toggle"
            );
            let first_label = window
                .find("player-subtitle-search-result-101")
                .label()
                .unwrap_or_default()
                .to_string();
            assert!(
                first_label.contains("Exact match")
                    && first_label.contains("GPUI.Menu.2026.101.en.srt"),
                "{first_label}"
            );
            let panel = window.find("player-subtitle-search-panel").bounds();
            assert!(panel.size.height <= px(420.0), "panel={panel:?}");

            let mut reached = false;
            for _ in 0..32 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-subtitle-search-result-101").focused() == Some(true) {
                    reached = true;
                    break;
                }
            }
            assert!(reached, "Tab navigation reaches the first result row");
            window.press("enter", cx);
            window.render_frame(cx);

            scroll_panel_to(
                window,
                cx,
                "player-subtitle-search-panel",
                "player-subtitle-search-result-112",
            );
            assert_menu_id_visible(window, "player-subtitle-search-result-112");
            click_menu_item(window, cx, "player-subtitle-search-result-112");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SubtitleSearchResult(0),
                    PlayerCommand::SubtitleSearchResult(11),
                ]
            );
        })
        .expect("render search results panel");
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one video panel flow covers every control label, toggle state, input, and command"
    )]
    fn gpui_video_panel_renders_controls_and_emits_commands() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            video_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-menu-backdrop",
                "player-video-panel",
                "player-video-close",
                "player-video-aspect",
                "player-video-crop",
                "player-video-zoom",
                "player-video-rotation",
                "player-video-flip",
            ] {
                assert_menu_id_visible(window, id);
            }
            assert_menu_id_absent(window, "player-tracks-panel");
            assert_menu_id_absent(window, "player-options-panel");
            assert_menu_id_absent(window, "player-chapter-list");
            assert_menu_label(window, "player-video-panel", "Video adjustments");
            assert_menu_label(window, "player-video-close", "Close video adjustments");
            assert_menu_label(window, "player-video-aspect", "Aspect ratio");
            assert_menu_label(window, "player-video-aspect-value", "16:9");
            assert_menu_label(window, "player-video-crop", "Crop");
            assert_menu_label(window, "player-video-crop-value", "4:3");
            assert_menu_label(window, "player-video-zoom", "Zoom");
            assert_menu_label(window, "player-video-zoom-value", "2:1");
            assert_menu_label(window, "player-video-rotation", "Rotate");
            assert_menu_label(window, "player-video-rotation-value", "90°");
            assert_menu_label(window, "player-video-flip", "Flip or mirror");
            assert_menu_label(window, "player-video-flip-value", "Horizontal");
            for id in [
                "player-video-aspect",
                "player-video-crop",
                "player-video-zoom",
                "player-video-rotation",
                "player-video-flip",
            ] {
                assert_eq!(window.find(id).checked(), Some(true), "{id} toggled on");
            }

            scroll_video_to(window, cx, "player-video-pan-y");
            assert_menu_id_visible(window, "player-video-pan-x");
            assert_menu_label(window, "player-video-pan-x-value", "+0.10");
            assert_menu_label(window, "player-video-pan-y-value", "-0.05");
            scroll_video_to(window, cx, "player-video-deinterlace");
            assert_menu_label(window, "player-video-deinterlace-value", "Auto");
            assert_eq!(
                window.find("player-video-deinterlace").checked(),
                Some(true)
            );
            scroll_video_to(window, cx, "player-video-high-quality");
            assert_menu_label(window, "player-video-high-quality-value", "On");
            assert_eq!(
                window.find("player-video-high-quality").checked(),
                Some(true)
            );
            scroll_video_to(window, cx, "player-video-filters-apply");
            assert_eq!(
                input_value_by_id(window, "player-video-filters-input").as_deref(),
                Some("eq=contrast=1.1")
            );
            assert_menu_label(
                window,
                "player-video-filters-current",
                "Applied: eq=contrast=1.1",
            );
            assert_menu_id_absent(window, "player-video-filters-invalid");
            scroll_video_to(window, cx, "player-video-reset");
            assert_eq!(window.find("player-video-reset").checked(), None);
            assert_ne!(
                window.find("player-video-reset").disabled(),
                Some(true),
                "reset is enabled while adjustments differ from neutral"
            );
            assert_menu_label(window, "player-video-reset", "Reset all video adjustments");

            scroll_video_to(window, cx, "player-video-brightness");
            assert_menu_label(window, "player-video-brightness-value", "+50%");
            scroll_video_to(window, cx, "player-video-contrast");
            assert_menu_label(window, "player-video-contrast-value", "120%");
            scroll_video_to(window, cx, "player-video-saturation");
            assert_menu_label(window, "player-video-saturation-value", "80%");
            scroll_video_to(window, cx, "player-video-gamma");
            assert_menu_label(window, "player-video-gamma-value", "1.50");
            scroll_video_to(window, cx, "player-video-hue");
            assert_menu_label(window, "player-video-hue-value", "+30°");

            for id in [
                "player-video-aspect",
                "player-video-crop",
                "player-video-zoom",
                "player-video-rotation",
                "player-video-flip",
                "player-video-pan-x-decrement",
                "player-video-pan-y-increment",
                "player-video-deinterlace",
                "player-video-high-quality",
                "player-video-brightness-increment",
                "player-video-contrast-decrement",
                "player-video-saturation-increment",
                "player-video-gamma-decrement",
                "player-video-hue-increment",
                "player-video-filters-apply",
                "player-video-reset",
                "player-video-close",
            ] {
                click_video_item(window, cx, id);
            }
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::CycleVideoAspect,
                    PlayerCommand::CycleVideoCrop,
                    PlayerCommand::CycleVideoZoom,
                    PlayerCommand::CycleVideoRotation,
                    PlayerCommand::CycleVideoFlip,
                    PlayerCommand::AdjustVideo(VideoAdjustControl::PanX, -VIDEO_PAN_STEP),
                    PlayerCommand::AdjustVideo(VideoAdjustControl::PanY, VIDEO_PAN_STEP),
                    PlayerCommand::CycleVideoDeinterlace,
                    PlayerCommand::ToggleVideoHighQualityScaling,
                    PlayerCommand::AdjustVideo(
                        VideoAdjustControl::Brightness,
                        VIDEO_BRIGHTNESS_STEP,
                    ),
                    PlayerCommand::AdjustVideo(VideoAdjustControl::Contrast, -VIDEO_CONTRAST_STEP,),
                    PlayerCommand::AdjustVideo(
                        VideoAdjustControl::Saturation,
                        VIDEO_SATURATION_STEP,
                    ),
                    PlayerCommand::AdjustVideo(VideoAdjustControl::Gamma, -VIDEO_GAMMA_STEP),
                    PlayerCommand::AdjustVideo(VideoAdjustControl::Hue, VIDEO_HUE_STEP),
                    PlayerCommand::ApplyVideoCustomFilters,
                    PlayerCommand::ResetVideoAdjustments,
                    PlayerCommand::CloseMenu,
                ]
            );
        })
        .expect("render video panel test");
    }

    #[test]
    fn gpui_video_panel_rows_accept_keyboard_focus_and_activation() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            video_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let mut reached = false;
            for _ in 0..96 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-video-aspect").focused() == Some(true) {
                    reached = true;
                    break;
                }
            }
            assert!(reached, "Tab navigation reaches the video aspect row");
            window.press("enter", cx);
            window.render_frame(cx);
            window.press("space", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::CycleVideoAspect,
                    PlayerCommand::CycleVideoAspect,
                ],
                "Enter and Space activate the focused video panel row"
            );
        })
        .expect("video panel keyboard activation test");
    }

    #[test]
    fn gpui_video_panel_fits_narrow_window_and_scrolls() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            video_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let viewport = window.viewport_size();
            let chrome = harness
                .chrome_bounds
                .get()
                .expect("chrome bounds recorded for narrow video panel");
            let panel = window.find("player-video-panel").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width - px(8.0),
                "video panel fits the 390px viewport; panel={panel:?} viewport={viewport:?}"
            );
            assert!(
                panel.size.height <= px(420.0),
                "video panel clamps to the menu max height; panel={panel:?}"
            );
            assert!(
                panel.bottom() <= chrome.top() - px(7.0),
                "narrow video panel clears the measured chrome; panel={panel:?} chrome={chrome:?}"
            );
            assert_menu_id_visible(window, "player-video-aspect");
            scroll_video_to(window, cx, "player-video-filters-input");
            assert_menu_id_visible(window, "player-video-filters-input");
            scroll_video_to(window, cx, "player-video-reset");
            assert_menu_id_visible(window, "player-video-reset");
            let panel_after = window.find("player-video-panel").bounds();
            assert!(
                panel_after.size.height <= px(420.0)
                    && panel_after.bottom() <= chrome.top() - px(7.0),
                "scrolled narrow video panel still fits; panel={panel_after:?} chrome={chrome:?}"
            );
        })
        .expect("narrow video panel fit test");
    }

    #[test]
    fn gpui_video_panel_shows_invalid_custom_filter_and_apply_notes() {
        let mut cx = TestAppContext::single();
        let mut state = video_menu_state();
        let invalid = VideoAdjustments {
            custom_filters: "hflip;quit".to_string(),
            ..VideoAdjustments::default()
        };
        state.preferences.video = invalid.clone();
        state.session_overrides.video = Some(invalid);
        state.video_note = Some("Custom filters were not applied: bad.".to_string());
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            scroll_video_to(window, cx, "player-video-note");
            assert_menu_label(
                window,
                "player-video-filters-invalid",
                CUSTOM_VIDEO_FILTERS_INVALID_NOTE,
            );
            assert_menu_label(
                window,
                "player-video-note",
                "Custom filters were not applied: bad.",
            );
            scroll_video_to(window, cx, "player-video-reset");
            assert_ne!(
                window.find("player-video-reset").disabled(),
                Some(true),
                "reset is available for invalid custom filters"
            );
        })
        .expect("video panel notes test");
    }

    #[test]
    fn gpui_video_controls_are_hidden_when_capability_is_unsupported() {
        let mut cx = TestAppContext::single();
        let mut state = video_menu_state();
        state.video_adjust_available = false;
        state.active_menu = Some(PlayerMenu::Video);
        let native_like = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(native_like.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-video-panel");
            assert_menu_id_absent(window, "player-toggle-video");
            assert_menu_id_visible(window, "player-toggle-tracks");
        })
        .expect("unsupported video capability hidden with GPUI presentation");

        let mut webview_state = video_menu_state();
        webview_state.video_adjust_available = false;
        webview_state.active_menu = None;
        let webview_like = open_menu_window(
            &mut cx,
            webview_state,
            MenuPresentation::WebViewHtml,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(webview_like.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-video-panel");
            assert_menu_id_absent(window, "player-toggle-video");
        })
        .expect("WebView hides video adjustments panel");
    }

    fn audio_devices_fixture() -> Vec<crate::state::player_ui_state::AudioOutputDevice> {
        vec![
            crate::state::player_ui_state::AudioOutputDevice {
                name: "auto".to_string(),
                description: "Autoselect".to_string(),
                driver: None,
            },
            crate::state::player_ui_state::AudioOutputDevice {
                name: "pulse".to_string(),
                description: "Speakers".to_string(),
                driver: Some("pulse".to_string()),
            },
            crate::state::player_ui_state::AudioOutputDevice {
                name: "hdmi".to_string(),
                description: "HDMI".to_string(),
                driver: Some("alsa".to_string()),
            },
        ]
    }

    fn audio_menu_state() -> PlayerUiState {
        let mut state = PlayerUiState {
            audio_capabilities: crate::state::player_ui_state::AudioCapabilities::all(),
            audio_track_count: 2,
            audio_active: Some(1),
            audio_delay_secs: 0.05,
            audio_observed: crate::state::player_ui_state::AudioObserved {
                devices: Some(audio_devices_fixture()),
                ..crate::state::player_ui_state::AudioObserved::default()
            },
            audio_device_picker_open: false,
            preferences: PlayerPreferences {
                audio: crate::state::player_ui_state::AudioPreferences {
                    output_device: crate::state::player_ui_state::AudioOutputDeviceSelection::Named(
                        "pulse".to_string(),
                    ),
                    volume_ceiling_percent: 150,
                    replay_gain: crate::state::player_ui_state::ReplayGainMode::Track,
                    channel_layout: crate::state::player_ui_state::AudioChannelLayout::Surround51,
                    passthrough: crate::state::player_ui_state::AudioPassthrough::Ac3Dts,
                },
                ..PlayerPreferences::default()
            },
            tracks: vec![
                PlayerTrack {
                    id: TrackId(20),
                    kind: TrackKind::Audio,
                    language: Some("eng".to_string()),
                    title: Some("Main".to_string()),
                    codec: Some("aac".to_string()),
                    ..PlayerTrack::default()
                },
                PlayerTrack {
                    id: TrackId(21),
                    kind: TrackKind::Audio,
                    language: Some("eng".to_string()),
                    title: Some("Commentary".to_string()),
                    codec: Some("ac3".to_string()),
                    external_path: Some("/tmp/commentary.ac3".to_string()),
                    selected: true,
                    ..PlayerTrack::default()
                },
            ],
            ..PlayerUiState::new("GPUI Audio")
        };
        state.toggle_menu(PlayerMenu::Tracks);
        state
    }

    #[test]
    fn gpui_tracks_panel_renders_rich_audio_rows_and_emits_audio_commands() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            audio_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(window, "player-tracks-panel", "Audio & subtitles");
            assert_menu_id_visible(window, "player-cycle-audio-track");
            assert_menu_label(
                window,
                "player-audio-track-20",
                "eng · Main · aac · Embedded",
            );
            assert_menu_label(
                window,
                "player-audio-track-21",
                "eng · Commentary · ac3 · External",
            );
            assert_eq!(window.find("player-audio-track-20").checked(), Some(false));
            assert_eq!(window.find("player-audio-track-21").checked(), Some(true));
            assert_menu_id_visible(window, "player-audio-delay");
            assert_menu_label(window, "player-audio-delay-value", "+0.05s");
            assert_menu_label(
                window,
                "player-audio-delay-earlier",
                "Audio earlier (50 ms)",
            );
            assert_menu_label(window, "player-audio-delay-later", "Audio later (50 ms)");
            assert_menu_label(window, "player-audio-device", "Output device");
            assert_menu_label(window, "player-audio-device-value", "Speakers");
            assert_menu_label(window, "player-audio-volume-ceiling", "Volume ceiling");
            assert_menu_label(window, "player-audio-volume-ceiling-value", "150%");
            assert_menu_label(window, "player-audio-replay-gain", "ReplayGain");
            assert_menu_label(window, "player-audio-replay-gain-value", "Track");
            assert_menu_label(window, "player-audio-channels", "Audio channels");
            assert_menu_label(window, "player-audio-channels-value", "5.1");
            assert_menu_label(window, "player-audio-passthrough", "Audio passthrough");
            assert_menu_label(window, "player-audio-passthrough-value", "AC3 + DTS");
            assert_menu_label(window, "player-load-audio", "Load audio file");

            click_menu_item(window, cx, "player-audio-track-20");
            click_menu_item(window, cx, "player-audio-delay-earlier");
            click_menu_item(window, cx, "player-audio-delay-later");
            click_menu_item(window, cx, "player-audio-device");
            click_menu_item(window, cx, "player-audio-volume-ceiling");
            click_menu_item(window, cx, "player-audio-replay-gain");
            click_menu_item(window, cx, "player-audio-channels");
            click_menu_item(window, cx, "player-audio-passthrough");
            click_menu_item(window, cx, "player-load-audio");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SelectAudioTrack(0),
                    PlayerCommand::AdjustAudioDelay(
                        -crate::state::player_ui_state::AUDIO_DELAY_STEP_SECS
                    ),
                    PlayerCommand::AdjustAudioDelay(
                        crate::state::player_ui_state::AUDIO_DELAY_STEP_SECS
                    ),
                    PlayerCommand::ToggleAudioDevicePicker,
                    PlayerCommand::CycleVolumeCeiling,
                    PlayerCommand::CycleReplayGain,
                    PlayerCommand::CycleAudioChannels,
                    PlayerCommand::CycleAudioPassthrough,
                    PlayerCommand::PickAudioFile,
                ]
            );
        })
        .expect("render rich audio rows panel test");
    }

    #[test]
    fn gpui_audio_device_picker_lists_selects_empty_and_unavailable_states() {
        let mut cx = TestAppContext::single();
        let mut populated = audio_menu_state();
        populated.audio_device_picker_open = true;
        let harness = open_menu_window(
            &mut cx,
            populated,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_eq!(
                window.find("player-audio-device").checked(),
                Some(true),
                "open device picker row stays pressed"
            );
            assert_menu_id_absent(window, "player-audio-device-message");
            assert_menu_label(window, "player-audio-device-auto", "Output device Auto");
            assert_eq!(
                window.find("player-audio-device-auto").checked(),
                Some(false)
            );
            assert_menu_label(
                window,
                "player-audio-device-pulse",
                "Output device Speakers",
            );
            assert_eq!(
                window.find("player-audio-device-pulse").checked(),
                Some(true)
            );
            assert_menu_label(window, "player-audio-device-hdmi", "Output device HDMI");
            click_menu_item(window, cx, "player-audio-device-hdmi");
            click_menu_item(window, cx, "player-audio-device-auto");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SelectAudioDevice(
                        crate::state::player_ui_state::AudioOutputDeviceSelection::Named(
                            "hdmi".to_string()
                        )
                    ),
                    PlayerCommand::SelectAudioDevice(
                        crate::state::player_ui_state::AudioOutputDeviceSelection::Auto
                    ),
                ]
            );
        })
        .expect("render populated audio device picker");

        let mut empty = audio_menu_state();
        empty.audio_device_picker_open = true;
        empty.audio_observed.devices = Some(Vec::new());
        let empty_harness = open_menu_window(
            &mut cx,
            empty,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(empty_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-audio-device-message");
            assert_menu_label(
                window,
                "player-audio-device-message",
                crate::state::player_ui_state::AUDIO_DEVICE_EMPTY_MESSAGE,
            );
            assert_menu_id_absent(window, "player-audio-device-auto");
            assert_menu_id_absent(window, "player-audio-device-pulse");
        })
        .expect("render empty audio device picker");

        let mut unavailable = audio_menu_state();
        unavailable.audio_device_picker_open = true;
        unavailable.audio_observed.devices = None;
        let unavailable_harness = open_menu_window(
            &mut cx,
            unavailable,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(unavailable_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-audio-device-message");
            assert_menu_label(
                window,
                "player-audio-device-message",
                crate::state::player_ui_state::AUDIO_DEVICE_UNAVAILABLE_MESSAGE,
            );
            assert_menu_id_absent(window, "player-audio-device-auto");
        })
        .expect("render unavailable audio device picker");
    }

    #[test]
    fn gpui_audio_rows_accept_keyboard_focus_and_activation() {
        let mut cx = TestAppContext::single();
        let mut state = audio_menu_state();
        state.audio_device_picker_open = true;
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let mut reached = false;
            for _ in 0..96 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-audio-device-hdmi").focused() == Some(true) {
                    reached = true;
                    break;
                }
            }
            assert!(reached, "Tab navigation reaches an audio device option");
            window.press("enter", cx);
            window.render_frame(cx);
            window.press("space", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SelectAudioDevice(
                        crate::state::player_ui_state::AudioOutputDeviceSelection::Named(
                            "hdmi".to_string()
                        )
                    ),
                    PlayerCommand::SelectAudioDevice(
                        crate::state::player_ui_state::AudioOutputDeviceSelection::Named(
                            "hdmi".to_string()
                        )
                    ),
                ],
                "Enter and Space activate the focused audio row"
            );
        })
        .expect("audio row keyboard activation test");
    }

    #[test]
    fn gpui_audio_panel_disables_delay_at_bounds_notes_errors_and_fits_narrow() {
        let mut cx = TestAppContext::single();
        let mut state = audio_menu_state();
        state.audio_delay_secs = -crate::state::player_ui_state::AUDIO_DELAY_MAX_SECS;
        state.audio_note =
            Some(crate::state::player_ui_state::AUDIO_DEVICE_GONE_MESSAGE.to_string());
        state.audio_device_picker_open = true;
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let viewport = window.viewport_size();
            let chrome = harness
                .chrome_bounds
                .get()
                .expect("chrome bounds recorded for narrow audio panel");
            let panel = window.find("player-tracks-panel").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width - px(8.0),
                "audio panel fits the 390px viewport; panel={panel:?} viewport={viewport:?}"
            );
            assert!(panel.size.height <= px(420.0));
            assert!(panel.bottom() <= chrome.top() - px(7.0));
            scroll_menu_to(window, cx, "player-audio-delay");
            assert_eq!(
                window.find("player-audio-delay-earlier").disabled(),
                Some(true),
                "earlier is disabled at the -10s limit"
            );
            assert_ne!(
                window.find("player-audio-delay-later").disabled(),
                Some(true)
            );
            assert_menu_label(window, "player-audio-delay-value", "-10.00s");
            scroll_menu_to(window, cx, "player-audio-note");
            assert_menu_label(
                window,
                "player-audio-note",
                crate::state::player_ui_state::AUDIO_DEVICE_GONE_MESSAGE,
            );
            scroll_menu_to(window, cx, "player-load-audio");
            assert_menu_id_visible(window, "player-load-audio");
            let panel_after = window.find("player-tracks-panel").bounds();
            assert!(
                panel_after.size.height <= px(420.0)
                    && panel_after.bottom() <= chrome.top() - px(7.0),
                "scrolled narrow audio panel still fits; panel={panel_after:?} chrome={chrome:?}"
            );
        })
        .expect("narrow audio panel test");
    }

    #[test]
    fn gpui_audio_native_rows_are_hidden_without_audio_capabilities() {
        let mut cx = TestAppContext::single();
        let mut state = audio_menu_state();
        state.audio_capabilities = crate::state::player_ui_state::AudioCapabilities::default();
        state.audio_device_picker_open = true;
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-audio-track-20",
                "player-audio-track-21",
                "player-audio-delay",
                "player-audio-device",
                "player-audio-volume-ceiling",
                "player-audio-replay-gain",
                "player-audio-channels",
                "player-audio-passthrough",
                "player-load-audio",
            ] {
                assert_menu_id_absent(window, id);
            }
            assert_menu_id_visible(window, "player-cycle-audio-track");
            assert_menu_id_visible(window, "player-subtitles-unavailable");
        })
        .expect("WebView-like capability hiding test");

        let mut webview_state = audio_menu_state();
        webview_state.audio_capabilities =
            crate::state::player_ui_state::AudioCapabilities::default();
        let webview_harness = open_menu_window(
            &mut cx,
            webview_state,
            MenuPresentation::WebViewHtml,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(webview_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-tracks-panel");
            assert_menu_id_visible(window, "player-toggle-tracks");
        })
        .expect("WebView audio controls hidden test");
    }

    fn audio_effects_fixture() -> AudioEffects {
        let mut effects = AudioEffects {
            compressor: true,
            normalizer: true,
            stereo_widen: 0.5,
            crossfeed: 0.4,
            spatializer: true,
            stereo_mode: StereoMode::Karaoke,
            pitch_semitones: -4.0,
            pitch_correction: false,
            custom_filters: "volume=-2dB,equalizer=f=100:g=2".to_string(),
            ..AudioEffects::default()
        };
        effects.equalizer.enabled = true;
        effects.equalizer.headroom = true;
        effects.equalizer.preamp_db = -3.0;
        effects.equalizer.bands_db = [4.0, 0.0, -2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 6.0];
        effects.equalizer.saved_presets.push(
            crate::services::playback::player_preferences::EqualizerPreset {
                name: "Warm".to_string(),
                preamp_db: -2.0,
                bands_db: [1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            },
        );
        effects
    }

    fn audio_effects_menu_state() -> PlayerUiState {
        let effects = audio_effects_fixture();
        let mut state = PlayerUiState {
            audio_capabilities: AudioCapabilities::all(),
            audio_filter_draft: effects.custom_filters.clone(),
            preferences: PlayerPreferences {
                audio_effects: effects,
                ..PlayerPreferences::default()
            },
            ..PlayerUiState::new("GPUI Audio Effects")
        };
        state.toggle_menu(PlayerMenu::AudioEffects);
        state
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one audio effects panel flow covers labels, presets, bands, effects, inputs, and reset commands"
    )]
    fn gpui_audio_effects_panel_renders_controls_and_emits_commands() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            audio_effects_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-menu-backdrop",
                "player-audio-effects-panel",
                "player-audio-effects-close",
                "player-audio-eq-enabled",
                "player-audio-eq-preset",
            ] {
                assert_menu_id_visible(window, id);
            }
            assert_menu_id_absent(window, "player-tracks-panel");
            assert_menu_id_absent(window, "player-video-panel");
            assert_menu_label(window, "player-audio-effects-panel", "Audio effects");
            assert_menu_label(window, "player-audio-effects-close", "Close audio effects");
            assert_menu_label(window, "player-audio-eq-enabled", "Equalizer");
            assert_menu_label(window, "player-audio-eq-enabled-value", "On");
            assert_menu_label(window, "player-audio-eq-preset-value", "Custom");
            scroll_audio_effects_to(window, cx, "player-audio-eq-headroom");
            assert_eq!(
                window.find("player-audio-eq-headroom").checked(),
                Some(true)
            );
            scroll_audio_effects_to(window, cx, "player-audio-eq-band-0-value");
            assert_menu_label(window, "player-audio-eq-band-0-value", "+4 dB");
            assert_menu_label(window, "player-audio-eq-band-0", "Equalizer band 31 Hz");
            assert_menu_label(window, "player-audio-eq-band-2-value", "-2 dB");
            assert_menu_label(window, "player-audio-eq-preamp-value", "-3 dB");
            assert_menu_label(window, "player-audio-compressor-value", "On");
            assert_menu_label(window, "player-audio-normalizer-value", "On");
            assert_menu_label(window, "player-audio-stereo-widen-value", "50%");
            assert_menu_label(window, "player-audio-crossfeed-value", "40%");
            assert_menu_label(window, "player-audio-spatializer-value", "On");
            assert_menu_label(window, "player-audio-stereo-mode-value", "Karaoke");
            assert_menu_label(window, "player-audio-pitch-value", "-4 st");
            assert_menu_label(window, "player-audio-pitch-correction-value", "Off");

            click_audio_effects_item(window, cx, "player-audio-eq-enabled");
            let flat_id = format!("player-audio-eq-preset-{}", preset_slug("Flat"));
            click_audio_effects_item(window, cx, &flat_id);
            click_audio_effects_item(window, cx, "player-audio-eq-band-0-increment");
            click_audio_effects_item(window, cx, "player-audio-eq-band-0-decrement");
            click_audio_effects_item(window, cx, "player-audio-eq-preamp-decrement");
            click_audio_effects_item(window, cx, "player-audio-eq-headroom");
            click_audio_effects_item(window, cx, "player-audio-compressor");
            click_audio_effects_item(window, cx, "player-audio-normalizer");
            click_audio_effects_item(window, cx, "player-audio-stereo-widen-increment");
            click_audio_effects_item(window, cx, "player-audio-crossfeed-increment");
            click_audio_effects_item(window, cx, "player-audio-spatializer");
            click_audio_effects_item(window, cx, "player-audio-stereo-mode");
            click_audio_effects_item(window, cx, "player-audio-pitch-increment");
            click_audio_effects_item(window, cx, "player-audio-pitch-correction");
            click_audio_effects_item(window, cx, "player-audio-filters-apply");
            click_audio_effects_item(window, cx, "player-audio-eq-preset-save");
            let warm_id = format!("player-audio-eq-preset-{}", preset_slug("Warm"));
            let warm_delete_id = format!("player-audio-eq-preset-delete-{}", preset_slug("Warm"));
            click_audio_effects_item(window, cx, &warm_id);
            click_audio_effects_item(window, cx, &warm_delete_id);
            click_audio_effects_item(window, cx, "player-audio-effects-reset");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleEqualizer),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::SelectPreset(
                        "Flat".to_string()
                    )),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(
                        AudioEffectControl::Band(0),
                        1.0
                    )),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(
                        AudioEffectControl::Band(0),
                        -1.0
                    )),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(
                        AudioEffectControl::Preamp,
                        -1.0
                    )),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleHeadroom),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleCompressor),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleNormalizer),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(
                        AudioEffectControl::StereoWiden,
                        STEREO_AMOUNT_STEP
                    )),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(
                        AudioEffectControl::Crossfeed,
                        STEREO_AMOUNT_STEP
                    )),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleSpatializer),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::CycleStereoMode),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(
                        AudioEffectControl::Pitch,
                        PITCH_STEP_SEMITONES
                    )),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::TogglePitchCorrection),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::ApplyCustomFilters),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::SavePreset),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::SelectPreset(
                        "Warm".to_string()
                    )),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::DeletePreset(
                        "Warm".to_string()
                    )),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::Reset),
                ]
            );
        })
        .expect("audio effects panel commands test");
    }

    #[test]
    fn gpui_audio_effects_rows_accept_keyboard_focus_and_activation() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            audio_effects_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let mut reached_toggle = false;
            for _ in 0..96 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-audio-eq-enabled").focused() == Some(true) {
                    reached_toggle = true;
                    break;
                }
            }
            assert!(
                reached_toggle,
                "Tab navigation reaches the equalizer toggle"
            );
            window.press("enter", cx);
            window.render_frame(cx);
            window.press("space", cx);
            window.render_frame(cx);

            let mut reached_band_step = false;
            for _ in 0..160 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-audio-eq-band-0-increment").focused() == Some(true) {
                    reached_band_step = true;
                    break;
                }
            }
            assert!(
                reached_band_step,
                "Tab navigation reaches an equalizer band stepper"
            );
            window.press("enter", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleEqualizer),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleEqualizer),
                    PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(
                        AudioEffectControl::Band(0),
                        1.0
                    )),
                ],
                "Enter and Space activate focused audio effects rows"
            );
        })
        .expect("audio effects focus and keyboard test");
    }

    #[test]
    fn gpui_audio_effects_panel_notes_bounds_and_narrow_scroll() {
        let mut cx = TestAppContext::single();
        let mut state = audio_effects_menu_state();
        state.preferences.audio_effects.equalizer.bands_db[9] = EQ_BAND_MAX_DB;
        state.preferences.audio_effects.pitch_semitones = -12.0;
        state.preferences.audio_effects.stereo_widen = 0.0;
        state.preferences.audio_effects.crossfeed = 1.0;
        state.preferences.audio_effects.custom_filters = "volume=\"0.5\"".to_string();
        state.audio_filter_draft = "volume=\"0.5\"".to_string();
        state.audio_effects_note = Some("Custom audio filters were not applied: bad.".to_string());
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let viewport = window.viewport_size();
            let chrome = harness
                .chrome_bounds
                .get()
                .expect("chrome bounds recorded for narrow audio effects panel");
            let panel = window.find("player-audio-effects-panel").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width - px(8.0),
                "audio effects panel fits the 390px viewport; panel={panel:?} viewport={viewport:?}"
            );
            assert!(panel.size.height <= px(420.0));
            assert!(panel.bottom() <= chrome.top() - px(7.0));
            scroll_audio_effects_to(window, cx, "player-audio-eq-band-9-decrement");
            assert_eq!(
                window.find("player-audio-eq-band-9-increment").disabled(),
                Some(true),
                "band increment disables at +12 dB"
            );
            assert_menu_label(window, "player-audio-eq-band-9-value", "+12 dB");
            scroll_audio_effects_to(window, cx, "player-audio-pitch-decrement");
            assert_eq!(
                window.find("player-audio-pitch-decrement").disabled(),
                Some(true),
                "pitch down disables at -12 semitones"
            );
            assert_eq!(
                window.find("player-audio-stereo-widen-decrement").disabled(),
                Some(true),
                "stereo widen decrement disables at 0%"
            );
            assert_eq!(
                window.find("player-audio-crossfeed-increment").disabled(),
                Some(true),
                "crossfeed increment disables at 100%"
            );
            scroll_audio_effects_to(window, cx, "player-audio-filters-invalid");
            assert_menu_label(
                window,
                "player-audio-filters-invalid",
                CUSTOM_AUDIO_FILTERS_INVALID_NOTE,
            );
            scroll_audio_effects_to(window, cx, "player-audio-effects-note");
            assert_menu_label(
                window,
                "player-audio-effects-note",
                "Custom audio filters were not applied: bad.",
            );
            scroll_audio_effects_to(window, cx, "player-audio-effects-reset");
            assert_ne!(
                window.find("player-audio-effects-reset").disabled(),
                Some(true)
            );
            let panel_after = window.find("player-audio-effects-panel").bounds();
            assert!(
                panel_after.size.height <= px(420.0)
                    && panel_after.bottom() <= chrome.top() - px(7.0),
                "scrolled narrow audio effects panel still fits; panel={panel_after:?} chrome={chrome:?}"
            );
        })
        .expect("narrow audio effects panel test");
    }

    #[test]
    fn gpui_audio_effects_controls_are_hidden_without_capability_or_webview() {
        let mut cx = TestAppContext::single();
        let mut state = audio_effects_menu_state();
        state.audio_capabilities = AudioCapabilities::default();
        state.active_menu = Some(PlayerMenu::AudioEffects);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-audio-effects-panel");
            assert_menu_id_absent(window, "player-toggle-audio-effects");
            assert_menu_id_visible(window, "player-toggle-tracks");
        })
        .expect("unsupported audio effects capability hides GPUI controls");

        let mut webview_state = audio_effects_menu_state();
        webview_state.audio_capabilities = AudioCapabilities::default();
        webview_state.active_menu = None;
        let webview_harness = open_menu_window(
            &mut cx,
            webview_state,
            MenuPresentation::WebViewHtml,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(webview_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-audio-effects-panel");
            assert_menu_id_absent(window, "player-toggle-audio-effects");
            assert_menu_id_visible(window, "player-toggle-tracks");
        })
        .expect("WebView hides audio effects controls");
    }

    struct PreviewHarness {
        state: PlayerUiState,
        overlay: PlayerOverlayPresentation,
        chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        seek_bar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        viewport_size: Size<Pixels>,
        focus: FocusHandle,
    }

    impl Render for PreviewHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let handler: PlayerHandler = Rc::new(|_, _, _| {});
            div().track_focus(&self.focus).size_full().child(render(
                &self.state,
                div().size_full().into_any_element(),
                handler,
                PlayerPresentation {
                    backdrop: VideoBackdrop::Paint,
                    control_density: PlayerControlDensity::Regular,
                    chrome_bounds: Rc::clone(&self.chrome_bounds),
                    seek_bar_bounds: Rc::clone(&self.seek_bar_bounds),
                    viewport_size: self.viewport_size,
                    overlay: self.overlay.clone(),
                    menu: MenuPresentation::WebViewHtml,
                    subtitle_search_inputs: None,
                    video_filter_input: None,
                    audio_effects_inputs: None,
                    goto_time_input: None,
                    shortcut_hints: ShortcutHints::default(),
                },
                cx,
            ))
        }
    }

    fn preview_state() -> PlayerUiState {
        PlayerUiState {
            title: "Preview".to_string(),
            can_embed: true,
            chrome_progress: 1.0,
            duration_secs: 600.0,
            chapters: vec![
                ChapterUi {
                    start_secs: 120.0,
                    title: "Act Two".to_string(),
                },
                ChapterUi {
                    start_secs: 420.0,
                    title: "Act Three".to_string(),
                },
            ],
            ..PlayerUiState::default()
        }
    }

    fn preview_test_image(color: [u8; 4]) -> Arc<gpui_kit::RenderImage> {
        let (width, height) = (192_u32, 108_u32);
        let pixel_count = usize::try_from(width * height).expect("pixel count");
        let mut bytes = Vec::with_capacity(pixel_count * 4);
        for _ in 0..pixel_count {
            bytes.extend_from_slice(&color);
        }
        let image = image::RgbaImage::from_raw(width, height, bytes).expect("valid test image");
        Arc::new(gpui_kit::RenderImage::new(vec![image::Frame::new(image)]))
    }

    fn preview_card(label: &str, color: [u8; 4]) -> PlayerSeekPreviewCard {
        PlayerSeekPreviewCard {
            label: label.to_string(),
            image: preview_test_image(color),
        }
    }

    fn open_preview_harness(
        cx: &mut TestAppContext,
        viewport: (f32, f32),
        overlay: PlayerOverlayPresentation,
    ) -> (WindowHandle<Root>, Entity<PreviewHarness>) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
            cx.set_reduce_motion(true);
        });
        let window_size = Size::new(px(viewport.0), px(viewport.1));
        let mut slot = None;
        let handle = cx.open_window(window_size, |window, cx| {
            let view = cx.new(|cx| PreviewHarness {
                state: preview_state(),
                overlay,
                chrome_bounds: Rc::new(Cell::new(None)),
                seek_bar_bounds: Rc::new(Cell::new(None)),
                viewport_size: window_size,
                focus: cx.focus_handle(),
            });
            slot = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        let view = slot.expect("preview harness view");
        (handle, view)
    }

    fn render_preview_frames(window: &mut Window, cx: &mut App) {
        window.render_frame(cx);
        window.render_frame(cx);
    }

    fn assert_inside_viewport(bounds: Bounds<Pixels>, viewport: Size<Pixels>, context: &str) {
        assert!(
            bounds.left() >= px(0.)
                && bounds.top() >= px(0.)
                && bounds.right() <= viewport.width
                && bounds.bottom() <= viewport.height,
            "{context}: bounds {bounds:?} must fit inside viewport {viewport:?}"
        );
    }

    #[test]
    fn preview_card_stays_inside_window_and_updates_in_place() {
        let mut cx = TestAppContext::single();
        let overlay = PlayerOverlayPresentation {
            seek_hover: Some(0.0),
            seek_preview_fallback: true,
            seek_preview_card: Some(preview_card("2:30 · Act Two", [80, 120, 200, 255])),
        };
        let (handle, view) = open_preview_harness(&mut cx, (1280., 800.), overlay);
        cx.update_window(handle.into(), |_, window, cx| {
            render_preview_frames(window, cx);
            let viewport = window.viewport_size();
            let left_bounds = window.find("player-seek-preview-card").bounds();
            let baseline_height = window.find("player-control-bar").bounds().size.height;
            assert_inside_viewport(left_bounds, viewport, "left edge card");
            assert_eq!(
                window.find("player-seek-preview-card").label(),
                Some("2:30 · Act Two"),
                "card carries timestamp and chapter"
            );
            assert!(
                window.try_find("player-seek-preview").is_none(),
                "frame card replaces the pending text fallback"
            );

            view.update(cx, |harness, cx| {
                harness.overlay.seek_hover = Some(1.0);
                cx.notify();
            });
            window.render_frame(cx);
            let right_bounds = window.find("player-seek-preview-card").bounds();
            assert_inside_viewport(right_bounds, viewport, "right edge card");
            assert!(
                right_bounds.left() > left_bounds.left(),
                "card follows the hover position across the seek bar"
            );

            view.update(cx, |harness, cx| {
                harness.overlay.seek_hover = Some(0.5);
                harness.overlay.seek_preview_card =
                    Some(preview_card("7:30 · Act Three", [200, 80, 80, 255]));
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(
                window
                    .find_all(ElementId::from("player-seek-preview-card"))
                    .len(),
                1,
                "the card element is replaced in place"
            );
            assert_eq!(
                window.find("player-seek-preview-card").label(),
                Some("7:30 · Act Three")
            );
            let updated = window.find("player-seek-preview-card").bounds();
            assert_inside_viewport(updated, viewport, "updated center card");
            assert_eq!(
                window.find("player-control-bar").bounds().size.height,
                baseline_height,
                "showing and updating the overlay does not grow the control bar"
            );
            let seek_bounds = view
                .read(cx)
                .seek_bar_bounds
                .get()
                .expect("seek bar geometry is captured for clamping");
            assert!(
                seek_bounds.size.width > px(0.) && seek_bounds.size.height > px(0.),
                "seek bar track bounds are usable: {seek_bounds:?}"
            );
        })
        .expect("preview card geometry flow");

        let overlay = PlayerOverlayPresentation {
            seek_hover: Some(0.5),
            seek_preview_fallback: true,
            seek_preview_card: Some(preview_card("2:30 · Act Two", [80, 120, 200, 255])),
        };
        let (handle, _view) = open_preview_harness(&mut cx, (390., 160.), overlay);
        cx.update_window(handle.into(), |_, window, cx| {
            render_preview_frames(window, cx);
            let viewport = window.viewport_size();
            let bounds = window.find("player-seek-preview-card").bounds();
            assert_inside_viewport(bounds, viewport, "short viewport card");
        })
        .expect("short viewport preview card flow");
    }

    #[test]
    fn preview_text_fallback_pending_and_webview_and_focus_stability() {
        let mut cx = TestAppContext::single();
        let overlay = PlayerOverlayPresentation {
            seek_hover: Some(0.25),
            seek_preview_fallback: true,
            seek_preview_card: None,
        };
        let (handle, view) = open_preview_harness(&mut cx, (1280., 800.), overlay);
        cx.update_window(handle.into(), |_, window, cx| {
            render_preview_frames(window, cx);
            let viewport = window.viewport_size();
            assert!(window.try_find("player-seek-preview-card").is_none());
            let bubble = window.find("player-seek-preview");
            assert_inside_viewport(bubble.bounds(), viewport, "pending text bubble");
            let label = bubble.label().map(str::to_owned);
            assert!(
                label.as_deref().is_some_and(|label| label.contains("2:30")),
                "pending fallback keeps the timestamp label: {label:?}"
            );

            let focus = view.read(cx).focus.clone();
            focus.focus(window, cx);
            assert_eq!(window.focused(cx), Some(focus.clone()));
            view.update(cx, |harness, cx| {
                harness.overlay.seek_preview_card =
                    Some(preview_card("2:30 · Act Two", [80, 120, 200, 255]));
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(
                window.focused(cx),
                Some(focus),
                "frame card arrival must not move keyboard focus"
            );
            assert!(window.try_find("player-seek-preview").is_none());
            assert!(window.try_find("player-seek-preview-card").is_some());

            view.update(cx, |harness, cx| {
                harness.state.duration_secs = 0.0;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(
                window.try_find("player-seek-preview-card").is_none()
                    && window.try_find("player-seek-preview").is_none(),
                "stale hover cannot paint when seek controls are disabled"
            );
        })
        .expect("pending fallback and focus flow");

        let overlay = PlayerOverlayPresentation {
            seek_hover: Some(0.25),
            seek_preview_fallback: false,
            seek_preview_card: None,
        };
        let (handle, _view) = open_preview_harness(&mut cx, (1280., 800.), overlay);
        cx.update_window(handle.into(), |_, window, cx| {
            render_preview_frames(window, cx);
            assert!(
                window.try_find("player-seek-preview").is_none()
                    && window.try_find("player-seek-preview-card").is_none(),
                "WebView capability fallback paints no GPUI preview overlay"
            );
        })
        .expect("WebView fallback flow");
    }

    fn info_media_fixture() -> MediaInfo {
        MediaInfo {
            container: Some("matroska,webm".to_string()),
            file_size_bytes: Some(4_294_967_296),
            video_codec: Some("hevc".to_string()),
            video_width: Some(3840),
            video_height: Some(2160),
            video_fps: Some(23.976),
            video_bitrate_bps: Some(40_000_000),
            video_pixel_format: Some("yuv420p10le".to_string()),
            video_color_matrix: Some("bt2020nc".to_string()),
            video_color_transfer: Some("smpte2084".to_string()),
            video_color_primaries: Some("bt2020".to_string()),
            video_color_range: Some("limited".to_string()),
            video_decoder: Some("hevc".to_string()),
            video_hwdec: Some("vaapi".to_string()),
            audio_codec: Some("eac3".to_string()),
            audio_channels: Some(6),
            audio_channel_layout: Some("5.1".to_string()),
            audio_sample_rate: Some(48_000),
            audio_bitrate_bps: Some(640_000),
            dropped_frames: Some(2),
            decoder_dropped_frames: Some(1),
            buffered_secs: Some(8.0),
            cache_paused: Some(true),
            av_sync_secs: Some(-0.012),
            ..MediaInfo::default()
        }
    }

    fn info_menu_state() -> PlayerUiState {
        let mut state = PlayerUiState {
            media_info_available: true,
            media_info: info_media_fixture(),
            ..PlayerUiState::new("GPUI Info")
        };
        state.toggle_menu(PlayerMenu::Info);
        state
    }

    #[test]
    fn gpui_info_panel_renders_grouped_rows_and_emits_close_command() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            info_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-menu-backdrop",
                "player-info-panel",
                "player-info-close",
                "player-info-row-container",
            ] {
                assert_menu_id_visible(window, id);
            }
            assert_menu_id_absent(window, "player-tracks-panel");
            assert_menu_id_absent(window, "player-video-panel");
            assert_menu_label(window, "player-info-panel", INFO_PANEL_TITLE);
            assert_menu_label(window, "player-info-close", "Close media information");
            assert_eq!(
                window.find("player-info-row-container").role(),
                Some(Role::Label),
                "info rows expose a label role"
            );
            assert_menu_label(
                window,
                "player-info-row-container",
                "Container: matroska,webm",
            );
            assert_menu_label(window, "player-info-row-file_size", "File size: 4 GB");
            assert_menu_label(window, "player-info-row-video_codec", "Video codec: hevc");
            assert_menu_label(
                window,
                "player-info-row-resolution",
                "Resolution: 3840 × 2160",
            );
            assert_menu_label(
                window,
                "player-info-row-frame_rate",
                "Frame rate: 23.976 fps",
            );

            window.click("player-info-close", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::CloseMenu]
            );

            scroll_info_to(window, cx, "player-info-row-channel_layout");
            assert_menu_label(
                window,
                "player-info-row-channel_layout",
                "Channel layout: 5.1",
            );
            scroll_info_to(window, cx, "player-info-row-av_sync");
            assert_menu_label(
                window,
                "player-info-row-dropped_frames",
                "Dropped frames: 2 output · 1 decoder",
            );
            assert_menu_label(
                window,
                "player-info-row-buffered",
                "Buffered: 8 s · waiting for cache",
            );
            assert_menu_label(window, "player-info-row-av_sync", "A/V sync: -12 ms");

            window.click("player-menu-backdrop", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::CloseMenu, PlayerCommand::CloseMenu]
            );
        })
        .expect("info panel rows flow");
    }

    #[test]
    fn gpui_info_panel_focuses_close_and_scroll_container_in_narrow_viewport() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            info_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let viewport = window.viewport_size();
            let chrome = harness
                .chrome_bounds
                .get()
                .expect("chrome bounds recorded for narrow info panel");
            let panel = window.find("player-info-panel").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width - px(8.0),
                "info panel fits the 390px viewport; panel={panel:?} viewport={viewport:?}"
            );
            assert!(panel.size.height <= px(420.0));
            assert!(panel.bottom() <= chrome.top() - px(7.0));

            let mut reached_close = false;
            for _ in 0..96 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-info-close").focused() == Some(true) {
                    reached_close = true;
                    break;
                }
            }
            assert!(
                reached_close,
                "Tab traversal reaches the info panel close button without stopping on read-only rows"
            );
            let close_focus = window.focused(cx);
            assert!(close_focus.is_some(), "close button owns keyboard focus");

            window.click("player-info-panel", cx);
            window.render_frame(cx);
            let scroll_focus = window.focused(cx);
            assert!(
                scroll_focus.is_some() && scroll_focus != close_focus,
                "clicking the info panel focuses its scroll container"
            );

            scroll_info_to(window, cx, "player-info-row-av_sync");
            assert_menu_id_visible(window, "player-info-row-av_sync");
            assert_menu_label(window, "player-info-row-av_sync", "A/V sync: -12 ms");
            let panel_after = window.find("player-info-panel").bounds();
            assert!(
                panel_after.size.height <= px(420.0)
                    && panel_after.bottom() <= chrome.top() - px(7.0),
                "scrolled narrow info panel still fits; panel={panel_after:?} chrome={chrome:?}"
            );
        })
        .expect("narrow info panel focus and scroll flow");
    }

    #[test]
    fn gpui_info_panel_updates_values_when_snapshot_state_changes() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            info_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        let view = harness.view.clone();
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(
                window,
                "player-info-row-container",
                "Container: matroska,webm",
            );
            view.update(cx, |harness, cx| {
                harness.state.media_info = MediaInfo {
                    container: Some("mp4".to_string()),
                    file_size_bytes: Some(1_048_576),
                    video_codec: Some("h264".to_string()),
                    video_width: Some(1920),
                    video_height: Some(1080),
                    video_fps: Some(30.0),
                    dropped_frames: Some(0),
                    buffered_secs: Some(4.0),
                    cache_paused: Some(false),
                    av_sync_secs: Some(0.004),
                    ..MediaInfo::default()
                };
                cx.notify();
            });
            window.render_frame(cx);
            assert_menu_label(window, "player-info-row-container", "Container: mp4");
            assert_menu_label(window, "player-info-row-file_size", "File size: 1 MB");
            assert_menu_label(window, "player-info-row-frame_rate", "Frame rate: 30 fps");
            assert_menu_id_absent(window, "player-info-row-hardware_decode");
            assert_menu_id_absent(window, "player-info-row-audio_codec");
            scroll_info_to(window, cx, "player-info-row-av_sync");
            assert_menu_label(
                window,
                "player-info-row-dropped_frames",
                "Dropped frames: 0 output",
            );
            assert_menu_label(window, "player-info-row-buffered", "Buffered: 4 s");
            assert_menu_label(window, "player-info-row-av_sync", "A/V sync: +4 ms");
        })
        .expect("info panel live update flow");
    }

    #[test]
    fn gpui_info_panel_empty_state_and_capability_fallback() {
        let mut cx = TestAppContext::single();
        let mut empty = PlayerUiState {
            media_info_available: true,
            ..PlayerUiState::new("GPUI Info")
        };
        empty.toggle_menu(PlayerMenu::Info);
        let harness = open_menu_window(
            &mut cx,
            empty,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-info-panel");
            assert_menu_id_visible(window, "player-info-empty");
            assert_eq!(window.find("player-info-empty").role(), Some(Role::Note));
            assert_menu_label(window, "player-info-empty", INFO_EMPTY_MESSAGE);
            assert_menu_id_absent(window, "player-info-row-container");
        })
        .expect("empty info panel flow");

        let unavailable = PlayerUiState {
            active_menu: Some(PlayerMenu::Info),
            ..PlayerUiState::new("GPUI Info")
        };
        let harness = open_menu_window(
            &mut cx,
            unavailable,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-info-panel");
            assert_menu_id_absent(window, "player-toggle-info");
            assert_menu_id_visible(window, "player-toggle-tracks");
        })
        .expect("unavailable info capability hides panel and button");

        let webview_state = PlayerUiState::new("GPUI Info");
        let webview = open_menu_window(
            &mut cx,
            webview_state,
            MenuPresentation::WebViewHtml,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(webview.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-info-panel");
            assert_menu_id_absent(window, "player-toggle-info");
            assert_menu_id_visible(window, "player-toggle-tracks");
        })
        .expect("WebView fallback hides info button");
    }

    #[test]
    fn gpui_info_toggle_button_reflects_open_state() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            info_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-toggle-info");
            assert_eq!(window.find("player-toggle-info").checked(), Some(true));
            assert_menu_label(window, "player-toggle-info", "Media information");
            window.click("player-toggle-info", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::ToggleInfo]
            );
        })
        .expect("info toggle button flow");
    }

    fn capture_enabled_state(title: &str) -> PlayerUiState {
        PlayerUiState {
            capture_capabilities: CaptureCapabilities::all(),
            ..PlayerUiState::new(title)
        }
    }

    fn active_recording_state(title: &str, seconds: u64) -> PlayerUiState {
        let mut state = capture_enabled_state(title);
        state
            .recording
            .begin_start(std::path::PathBuf::from("/tmp/Vistora Recording.mkv"));
        let started_at = Instant::now()
            .checked_sub(Duration::from_secs(seconds))
            .expect("test clock is later than the recording start");
        assert!(state.recording.start_succeeded(started_at));
        state
            .recording
            .tick(started_at + Duration::from_secs(seconds));
        state
    }

    #[test]
    fn gpui_capture_transport_buttons_indicator_note_and_narrow_layout() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            capture_enabled_state("GPUI Capture"),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-screenshot");
            assert_menu_label(window, "player-screenshot", "Save screenshot");
            assert_menu_id_visible(window, "player-toggle-recording");
            assert_menu_label(window, "player-toggle-recording", "Start recording");
            assert_eq!(
                window.find("player-toggle-recording").checked(),
                Some(false)
            );
            assert_menu_id_absent(window, "player-recording-indicator");
            window.click("player-screenshot", cx);
            window.click("player-toggle-recording", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::TakeScreenshot,
                    PlayerCommand::ToggleRecording,
                ]
            );
        })
        .expect("capture transport controls flow");

        let mut narrow = active_recording_state("Narrow Capture", 5);
        narrow.capture_note = Some(CaptureNote::Error(
            "Couldn’t save screenshot: disk full".to_string(),
        ));
        let harness = open_menu_window(
            &mut cx,
            narrow,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-screenshot");
            assert_menu_id_visible(window, "player-toggle-recording");
            assert_menu_label(window, "player-toggle-recording", "Stop recording");
            assert_eq!(window.find("player-toggle-recording").checked(), Some(true));
            assert_menu_id_visible(window, "player-recording-indicator");
            assert_eq!(
                window.find("player-recording-indicator").role(),
                Some(Role::Status)
            );
            assert_menu_label(window, "player-recording-indicator", "REC 0:05");
            assert_menu_id_visible(window, "player-capture-note");
            assert_eq!(window.find("player-capture-note").role(), Some(Role::Note));
            assert_menu_label(
                window,
                "player-capture-note",
                "Couldn’t save screenshot: disk full",
            );
            let viewport = window.viewport_size();
            for id in [
                "player-screenshot",
                "player-toggle-recording",
                "player-recording-indicator",
                "player-capture-note",
            ] {
                let bounds = window.find(id).bounds();
                assert!(
                    bounds.left() >= px(0.0) && bounds.right() <= viewport.width + px(1.0),
                    "{id} fits the narrow viewport; bounds={bounds:?} viewport={viewport:?}"
                );
            }
            window.click("player-toggle-recording", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::ToggleRecording]
            );
        })
        .expect("narrow capture controls flow");
    }

    #[test]
    fn gpui_recording_indicator_slot_keeps_record_button_hit_geometry_stable() {
        let mut cx = TestAppContext::single();
        let idle = open_menu_window(
            &mut cx,
            capture_enabled_state("Stable Capture"),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        let idle_bounds = cx
            .update_window(idle.handle.into(), |_, window, cx| {
                render_menu_frames(window, cx);
                assert_menu_id_visible(window, "player-toggle-recording");
                assert_menu_id_visible(window, "player-recording-indicator-slot");
                assert_menu_id_absent(window, "player-recording-indicator");
                window.find("player-toggle-recording").bounds()
            })
            .expect("idle capture transport render");

        let recording = open_menu_window(
            &mut cx,
            active_recording_state("Stable Capture", 5),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(recording.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-toggle-recording");
            assert_menu_label(window, "player-toggle-recording", "Stop recording");
            assert_menu_id_visible(window, "player-recording-indicator-slot");
            assert_menu_id_visible(window, "player-recording-indicator");
            assert_eq!(
                window.find("player-recording-indicator").role(),
                Some(Role::Status)
            );
            assert_menu_label(window, "player-recording-indicator", "REC 0:05");
            let active_bounds = window.find("player-toggle-recording").bounds();
            assert_eq!(
                active_bounds, idle_bounds,
                "record/stop button hit geometry stays fixed when the REC indicator appears"
            );
        })
        .expect("recording capture transport render");
    }

    #[test]
    fn gpui_capture_controls_hidden_for_webview_setting_and_options_gating() {
        let mut cx = TestAppContext::single();
        let webview = open_menu_window(
            &mut cx,
            PlayerUiState::new("WebView Capture"),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(webview.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-screenshot");
            assert_menu_id_absent(window, "player-toggle-recording");
            assert_menu_id_absent(window, "player-recording-indicator");
        })
        .expect("webview capture controls hidden");

        let mut webview_options = PlayerUiState::new("WebView Options");
        webview_options.toggle_menu(PlayerMenu::Options);
        let webview = open_menu_window(
            &mut cx,
            webview_options,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(webview.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-options-panel");
            assert_menu_id_absent(window, "player-save-screenshot");
            assert_menu_id_absent(window, "player-copy-frame");
            assert_menu_id_absent(window, "player-menu-toggle-recording");
        })
        .expect("webview options capture section hidden");

        let mut hidden = capture_enabled_state("Hidden Capture");
        hidden.preferences.capture.show_buttons = false;
        let harness = open_menu_window(
            &mut cx,
            hidden,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-screenshot");
            assert_menu_id_absent(window, "player-toggle-recording");
        })
        .expect("capture button visibility setting hides transport controls");

        let mut hidden_options = capture_enabled_state("Hidden Options");
        hidden_options.preferences.capture.show_buttons = false;
        hidden_options.toggle_menu(PlayerMenu::Options);
        let harness = open_menu_window(
            &mut cx,
            hidden_options,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-options-panel");
            assert_menu_id_absent(window, "player-save-screenshot");
            assert_menu_id_absent(window, "player-copy-frame");
            assert_menu_id_absent(window, "player-menu-toggle-recording");
            assert_menu_id_absent(window, "player-capture-menu-note");
        })
        .expect("capture button visibility setting hides menu rows");
    }

    #[test]
    fn gpui_capture_note_and_active_stop_stay_visible_when_buttons_hidden() {
        let mut cx = TestAppContext::single();
        let mut hidden_note = capture_enabled_state("Hidden Note");
        hidden_note.preferences.capture.show_buttons = false;
        hidden_note.capture_note = Some(CaptureNote::Info("Recording cancelled".to_string()));
        hidden_note.toggle_menu(PlayerMenu::Options);
        let harness = open_menu_window(
            &mut cx,
            hidden_note,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            scroll_panel_to(
                window,
                cx,
                "player-options-panel",
                "player-capture-menu-note",
            );
            assert_menu_id_visible(window, "player-capture-menu-note");
            assert_menu_label(window, "player-capture-menu-note", "Recording cancelled");
            assert_menu_id_absent(window, "player-save-screenshot");
            assert_menu_id_absent(window, "player-copy-frame");
            assert_menu_id_absent(window, "player-menu-toggle-recording");
        })
        .expect("capture note remains visible when capture controls are hidden");

        let mut hidden_active = capture_enabled_state("Hidden Active");
        hidden_active.preferences.capture.show_buttons = false;
        hidden_active
            .recording
            .begin_start(std::path::PathBuf::from("/tmp/Vistora Recording.mkv"));
        assert!(hidden_active.recording.start_succeeded(Instant::now()));
        let harness = open_menu_window(
            &mut cx,
            hidden_active,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_absent(window, "player-screenshot");
            assert_menu_id_visible(window, "player-toggle-recording");
            assert_menu_label(window, "player-toggle-recording", "Stop recording");
        })
        .expect("active recording keeps its stop control despite show buttons off");

        let mut hidden_active_options = capture_enabled_state("Hidden Active Options");
        hidden_active_options.preferences.capture.show_buttons = false;
        hidden_active_options
            .recording
            .begin_start(std::path::PathBuf::from("/tmp/Vistora Recording.mkv"));
        assert!(
            hidden_active_options
                .recording
                .start_succeeded(Instant::now())
        );
        hidden_active_options.toggle_menu(PlayerMenu::Options);
        let harness = open_menu_window(
            &mut cx,
            hidden_active_options,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            scroll_panel_to(
                window,
                cx,
                "player-options-panel",
                "player-menu-toggle-recording",
            );
            assert_menu_id_visible(window, "player-menu-toggle-recording");
            assert_menu_label(window, "player-menu-toggle-recording", "Stop recording");
            assert_menu_id_absent(window, "player-save-screenshot");
            assert_menu_id_absent(window, "player-copy-frame");
        })
        .expect("options menu keeps stop recording visible while active");
    }

    #[test]
    fn gpui_capture_controls_accept_keyboard_focus_and_activation() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            capture_enabled_state("GPUI Capture Keys"),
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let mut reached_screenshot = false;
            for _ in 0..48 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-screenshot").focused() == Some(true) {
                    reached_screenshot = true;
                    break;
                }
            }
            assert!(
                reached_screenshot,
                "Tab focus reaches the screenshot button"
            );
            window.press("enter", cx);
            window.render_frame(cx);
            let mut reached_recording = false;
            for _ in 0..16 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-toggle-recording").focused() == Some(true) {
                    reached_recording = true;
                    break;
                }
            }
            assert!(reached_recording, "Tab focus reaches the recording toggle");
            window.press("space", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::TakeScreenshot,
                    PlayerCommand::ToggleRecording,
                ]
            );
        })
        .expect("capture keyboard transport activation flow");

        let mut options = capture_enabled_state("GPUI Capture Menu Keys");
        options.toggle_menu(PlayerMenu::Options);
        let harness = open_menu_window(
            &mut cx,
            options,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let mut reached_capture_row = false;
            for _ in 0..64 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-save-screenshot").focused() == Some(true) {
                    reached_capture_row = true;
                    break;
                }
            }
            assert!(
                reached_capture_row,
                "Tab focus reaches the options capture row"
            );
            window.press("enter", cx);
            window.render_frame(cx);
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::TakeScreenshot]
            );
        })
        .expect("capture keyboard options activation flow");
    }

    #[test]
    fn gpui_options_panel_renders_capture_rows_and_notes() {
        let mut cx = TestAppContext::single();
        let mut state = active_recording_state("GPUI Options Capture", 12);
        state.capture_note = Some(CaptureNote::Error(
            "Couldn’t copy frame: clipboard busy".to_string(),
        ));
        state.toggle_menu(PlayerMenu::Options);
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-options-panel");
            scroll_panel_to(window, cx, "player-options-panel", "player-save-screenshot");
            assert_menu_label(window, "player-save-screenshot", "Save screenshot");
            scroll_panel_to(window, cx, "player-options-panel", "player-copy-frame");
            assert_menu_label(window, "player-copy-frame", "Copy frame to clipboard");
            scroll_panel_to(
                window,
                cx,
                "player-options-panel",
                "player-menu-toggle-recording",
            );
            assert_menu_label(window, "player-menu-toggle-recording", "Stop recording");
            assert_eq!(
                window.find("player-menu-toggle-recording").checked(),
                Some(true)
            );
            assert_menu_label(window, "player-recording-status", "REC 0:12");
            scroll_panel_to(
                window,
                cx,
                "player-options-panel",
                "player-capture-menu-note",
            );
            assert_eq!(
                window.find("player-capture-menu-note").role(),
                Some(Role::Note)
            );
            assert_menu_label(
                window,
                "player-capture-menu-note",
                "Couldn’t copy frame: clipboard busy",
            );
            for id in [
                "player-save-screenshot",
                "player-copy-frame",
                "player-menu-toggle-recording",
            ] {
                scroll_panel_to(window, cx, "player-options-panel", id);
                window.click(id, cx);
                window.render_frame(cx);
            }
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::TakeScreenshot,
                    PlayerCommand::CopyFrame,
                    PlayerCommand::ToggleRecording,
                ]
            );
            let viewport = window.viewport_size();
            let panel = window.find("player-options-panel").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width,
                "options panel fits the narrow viewport; panel={panel:?} viewport={viewport:?}"
            );
        })
        .expect("options capture rows flow");
    }

    fn sleep_timer_options_state() -> PlayerUiState {
        let now = Instant::now();
        let active =
            ActiveSleepTimer::start(SleepTimerChoice::Minutes(30), SleepTimerAction::Quit, now)
                .expect("sleep timer starts");
        let mut state = PlayerUiState {
            sleep_timer_available: true,
            sleep_timer_action: SleepTimerAction::Quit,
            sleep_timer: Some(SleepTimerUi::from_active(&active, now)),
            ..PlayerUiState::new("GPUI Sleep Timer")
        };
        state.toggle_menu(PlayerMenu::Options);
        state
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one UI test covers timer rows, labels, selection, status, clear, narrow fit, and hidden capabilities"
    )]
    fn gpui_options_panel_renders_sleep_timer_rows_status_and_clear() {
        let mut cx = TestAppContext::single();
        let harness = open_menu_window(
            &mut cx,
            sleep_timer_options_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-sleep-timer-action",
                "player-sleep-timer-30",
                "player-sleep-timer-clear",
                "player-sleep-timer-status",
                "player-sleep-timer-end-of-episode-sequence",
            ] {
                scroll_panel_into_view(window, cx, "player-options-panel", id);
                assert_menu_id_visible(window, id);
            }
            scroll_panel_into_view(
                window,
                cx,
                "player-options-panel",
                "player-sleep-timer-action",
            );
            assert_menu_label(
                window,
                "player-sleep-timer-action",
                "Sleep timer action Quit",
            );
            assert_menu_label(window, "player-sleep-timer-action-value", "Quit");
            scroll_panel_into_view(window, cx, "player-options-panel", "player-sleep-timer-30");
            assert_menu_label(window, "player-sleep-timer-30", "Sleep timer 30 minutes");
            assert_eq!(window.find("player-sleep-timer-30").checked(), Some(true));
            assert_eq!(window.find("player-sleep-timer-15").checked(), Some(false));
            assert_ne!(window.find("player-sleep-timer-30").disabled(), Some(true));
            scroll_panel_into_view(
                window,
                cx,
                "player-options-panel",
                "player-sleep-timer-end-of-video",
            );
            assert_menu_label(
                window,
                "player-sleep-timer-end-of-video",
                "Sleep timer End of video",
            );
            scroll_panel_into_view(
                window,
                cx,
                "player-options-panel",
                "player-sleep-timer-status",
            );
            assert_eq!(
                window.find("player-sleep-timer-status").role(),
                Some(Role::Status)
            );
            assert_menu_label(
                window,
                "player-sleep-timer-status",
                "Sleep timer · 30:00 remaining · Quit",
            );
            assert_menu_label(window, "player-sleep-timer-clear", "Clear sleep timer");
            assert_ne!(
                window.find("player-sleep-timer-clear").disabled(),
                Some(true),
                "clear is enabled while a timer is armed"
            );

            for id in [
                "player-sleep-timer-15",
                "player-sleep-timer-end-of-video",
                "player-sleep-timer-action",
                "player-sleep-timer-clear",
                "player-options-close",
            ] {
                click_panel_item(window, cx, "player-options-panel", id);
            }
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::SetSleepTimer(SleepTimerChoice::Minutes(15)),
                    PlayerCommand::SetSleepTimer(SleepTimerChoice::EndOfVideo),
                    PlayerCommand::CycleSleepTimerAction,
                    PlayerCommand::ClearSleepTimer,
                    PlayerCommand::CloseMenu,
                ]
            );
            let viewport = window.viewport_size();
            let panel = window.find("player-options-panel").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width,
                "timer rows fit the narrow panel; panel={panel:?} viewport={viewport:?}"
            );
        })
        .expect("render sleep timer options test");

        let mut idle = PlayerUiState {
            sleep_timer_available: true,
            ..PlayerUiState::new("GPUI Idle Timer")
        };
        idle.toggle_menu(PlayerMenu::Options);
        let idle_harness = open_menu_window(
            &mut cx,
            idle,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(idle_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            scroll_panel_into_view(
                window,
                cx,
                "player-options-panel",
                "player-sleep-timer-status",
            );
            assert_menu_label(window, "player-sleep-timer-status", "No sleep timer set.");
            assert_eq!(
                window.find("player-sleep-timer-clear").disabled(),
                Some(true)
            );
            assert_eq!(window.find("player-sleep-timer-15").checked(), Some(false));
            click_panel_item(
                window,
                cx,
                "player-options-panel",
                "player-sleep-timer-clear",
            );
            assert!(
                recorded_menu_commands(&idle_harness).is_empty(),
                "disabled clear ignores clicks when no timer is armed"
            );
        })
        .expect("render idle sleep timer options test");

        let mut hidden = PlayerUiState {
            sleep_timer_available: false,
            ..PlayerUiState::new("GPUI WebView Timer")
        };
        hidden.toggle_menu(PlayerMenu::Options);
        let hidden_harness = open_menu_window(
            &mut cx,
            hidden,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(hidden_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-options-panel");
            for id in [
                "player-sleep-timer-action",
                "player-sleep-timer-15",
                "player-sleep-timer-status",
                "player-sleep-timer-clear",
            ] {
                assert_menu_id_absent(window, id);
            }
        })
        .expect("render hidden sleep timer options test");
    }

    fn bookmarks_menu_state(
        bookmarks: Vec<crate::state::player_ui_state::Bookmark>,
    ) -> PlayerUiState {
        let mut state = PlayerUiState {
            position_secs: 123.0,
            bookmarks_available: true,
            bookmark_source_available: true,
            bookmarks,
            bookmark_note: Some("Bookmark saved · 2:03 · Chapter Two".to_string()),
            ..PlayerUiState::new("GPUI Bookmarks")
        };
        state.toggle_menu(PlayerMenu::Bookmarks);
        state
    }

    fn bookmark_fixture_store(
        count: usize,
    ) -> (
        crate::state::player_ui_state::BookmarkSourceKey,
        BookmarkStore,
    ) {
        let key = bookmark_source_key(Some("/library/Film.mkv")).expect("bookmark source key");
        let mut store = BookmarkStore::default();
        for index in 0..count {
            let position = f64::from(u32::try_from(index).expect("index fits")) * 40.0;
            let chapter = (index == 1).then_some("Chapter Two");
            let _ = store.add(&key, position, chapter, 1);
        }
        (key, store)
    }

    #[test]
    fn gpui_bookmarks_panel_renders_empty_no_source_and_add_actions() {
        let mut cx = TestAppContext::single();
        let mut empty = bookmarks_menu_state(Vec::new());
        empty.bookmark_note = None;
        let harness = open_menu_window(
            &mut cx,
            empty,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            for id in [
                "player-menu-backdrop",
                "player-bookmarks-panel",
                "player-bookmarks-close",
                "player-bookmarks-count",
                "player-bookmark-add",
                "player-bookmarks-empty",
                "player-bookmarks-hint",
            ] {
                assert_menu_id_visible(window, id);
            }
            assert_menu_label(window, "player-bookmarks-panel", "Bookmarks");
            assert_menu_label(window, "player-bookmarks-close", "Close bookmarks");
            assert_menu_label(window, "player-bookmarks-count", "0 bookmarks");
            assert_menu_label(window, "player-bookmark-add", "Add bookmark at 2:03");
            assert_menu_label(
                window,
                "player-bookmarks-empty",
                "No bookmarks for this video.",
            );
            assert_eq!(
                window.find("player-bookmarks-empty").role(),
                Some(Role::Note)
            );
            assert!(
                window
                    .find("player-bookmarks-hint")
                    .label()
                    .unwrap_or_default()
                    .contains("Shift+B"),
                "empty hint advertises the shortcut"
            );
            assert_ne!(
                window.find("player-bookmark-add").disabled(),
                Some(true),
                "add is enabled when a source is available"
            );
            click_menu_item(window, cx, "player-bookmark-add");
            click_menu_item(window, cx, "player-bookmarks-close");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::AddBookmark, PlayerCommand::CloseMenu]
            );
        })
        .expect("render empty bookmarks panel test");

        let mut no_source = bookmarks_menu_state(Vec::new());
        no_source.bookmark_source_available = false;
        no_source.bookmark_note = None;
        let no_source_harness = open_menu_window(
            &mut cx,
            no_source,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(no_source_harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(window, "player-bookmarks-empty", "No source to bookmark.");
            assert_eq!(window.find("player-bookmark-add").disabled(), Some(true));
            click_menu_item(window, cx, "player-bookmark-add");
            assert!(
                recorded_menu_commands(&no_source_harness).is_empty(),
                "add is disabled without a playing source"
            );
        })
        .expect("render no-source bookmarks panel test");

        let mut webview = PlayerUiState::new("GPUI WebView Bookmarks");
        webview.toggle_menu(PlayerMenu::Bookmarks);
        assert_eq!(
            webview.active_menu_model(),
            None,
            "bookmarks panel is omitted without capability"
        );
    }

    #[test]
    fn gpui_bookmarks_panel_lists_jumps_removes_and_activates_by_keyboard() {
        let mut cx = TestAppContext::single();
        let (key, store) = bookmark_fixture_store(8);
        let state = bookmarks_menu_state(store.for_source(&key).to_vec());
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(1280.), px(720.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_label(window, "player-bookmarks-count", "8 bookmarks");
            assert_menu_id_visible(window, "player-bookmarks-note");
            assert_menu_label(
                window,
                "player-bookmarks-note",
                "Bookmark saved · 2:03 · Chapter Two",
            );
            assert_menu_label(
                window,
                "player-bookmark-0",
                "Jump to bookmark at 0:00 · Bookmark 1",
            );
            assert_menu_label(
                window,
                "player-bookmark-1",
                "Jump to bookmark at 0:40 · Chapter Two",
            );
            assert_menu_label(
                window,
                "player-bookmark-remove-1",
                "Remove bookmark at 0:40 · Chapter Two",
            );

            let mut reached_jump = false;
            for _ in 0..64 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-bookmark-1").focused() == Some(true) {
                    reached_jump = true;
                    break;
                }
            }
            assert!(reached_jump, "Tab reaches the bookmark jump row");
            window.press("enter", cx);
            window.render_frame(cx);

            let mut reached_remove = false;
            for _ in 0..64 {
                window.press("tab", cx);
                window.render_frame(cx);
                if window.find("player-bookmark-remove-1").focused() == Some(true) {
                    reached_remove = true;
                    break;
                }
            }
            assert!(reached_remove, "Tab reaches the bookmark remove button");
            window.press("enter", cx);
            window.render_frame(cx);

            click_menu_item(window, cx, "player-bookmark-1");
            click_menu_item(window, cx, "player-bookmark-remove-1");
            click_menu_item(window, cx, "player-bookmark-add");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![
                    PlayerCommand::JumpBookmark(1),
                    PlayerCommand::RemoveBookmark(1),
                    PlayerCommand::JumpBookmark(1),
                    PlayerCommand::RemoveBookmark(1),
                    PlayerCommand::AddBookmark,
                ]
            );
        })
        .expect("render populated bookmarks panel test");
    }

    #[test]
    fn gpui_bookmarks_panel_scrolls_within_narrow_viewport() {
        let mut cx = TestAppContext::single();
        let (key, store) = bookmark_fixture_store(12);
        let state = bookmarks_menu_state(store.for_source(&key).to_vec());
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(390.), px(844.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, "player-bookmarks-panel");
            scroll_panel_into_view(window, cx, "player-bookmarks-panel", "player-bookmark-11");
            assert_menu_id_visible(window, "player-bookmark-11");
            assert_menu_id_visible(window, "player-bookmark-remove-11");
            assert_menu_label(
                window,
                "player-bookmark-11",
                "Jump to bookmark at 7:20 · Bookmark 11",
            );
            scroll_panel_into_view(
                window,
                cx,
                "player-bookmarks-panel",
                "player-bookmarks-hint",
            );
            let viewport = window.viewport_size();
            let panel = window.find("player-bookmarks-panel").bounds();
            assert!(
                panel.left() >= px(0.0) && panel.right() <= viewport.width - px(8.0),
                "bookmarks panel fits narrow viewport; panel={panel:?} viewport={viewport:?}"
            );
            click_panel_item(window, cx, "player-bookmarks-panel", "player-bookmark-11");
            assert_eq!(
                recorded_menu_commands(&harness),
                vec![PlayerCommand::JumpBookmark(11)]
            );
        })
        .expect("narrow bookmarks panel scroll test");
    }
}
