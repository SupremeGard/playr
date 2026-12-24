use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, Bounds, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Styled as _, TestSupportExt as _, Window, canvas, div, px,
};

use crate::player_shell::PlayerOsdView;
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
pub(crate) enum PlayerControlDensity {
    Regular,
    Compact,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlayerOverlayPresentation {
    pub(crate) osd: Option<PlayerOsdView>,
    pub(crate) seek_hover: Option<f32>,
    pub(crate) seek_preview_fallback: bool,
    pub(crate) speed_holding: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct PlayerPresentation {
    pub(crate) backdrop: VideoBackdrop,
    pub(crate) control_density: PlayerControlDensity,
    pub(crate) chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) overlay: PlayerOverlayPresentation,
}

pub(crate) fn render(
    state: &PlayerUiState,
    video_slot: AnyElement,
    on_command: PlayerHandler,
    presentation: PlayerPresentation,
    cx: &mut App,
) -> impl IntoElement {
    let chrome_bounds = Rc::clone(&presentation.chrome_bounds);
    let overlay_present = state.up_next.is_some() || state.chrome_progress > 0.0;
    if !overlay_present {
        chrome_bounds.set(None);
    }
    let video = video_area(state, video_slot, &on_command, &presentation, cx);
    let mut page = v_flex().relative().flex_1().h_full().min_h_0().w_full();
    if presentation.backdrop == VideoBackdrop::Paint {
        page = page.bg(cx.theme().background);
    }
    page = page.child(video);
    if !overlay_present {
        return page;
    }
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
    page.child(overlay)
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
    video.id("player-video").test_support().into_any_element()
}

fn chrome_layer(
    state: &PlayerUiState,
    on_command: &PlayerHandler,
    presentation: &PlayerPresentation,
    cx: &mut App,
) -> Option<AnyElement> {
    let chrome = state.chrome_progress.clamp(0.0, 1.0);
    if chrome >= 1.0 {
        Some(control_bar(state, on_command, presentation, cx).into_any_element())
    } else if chrome > 0.0 {
        Some(
            control_bar(state, on_command, presentation, cx)
                .opacity(chrome)
                .into_any_element(),
        )
    } else {
        None
    }
}

pub(crate) const MINI_VIDEO_WIDTH: f32 = 320.0;
pub(crate) const MINI_VIDEO_HEIGHT: f32 = 180.0;

#[cfg(all(test, feature = "vistora-tests"))]
mod tests {
    use super::*;
    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, Element, ElementId, Entity, GlobalElementId, InspectorElementId,
        IntoElement, LayoutId, Render, Size, Style, TestAppContext, div,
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
                    overlay: PlayerOverlayPresentation {
                        osd: None,
                        seek_hover: None,
                        seek_preview_fallback: false,
                        speed_holding: false,
                    },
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
}
