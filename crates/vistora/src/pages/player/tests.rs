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
    VIDEO_HUE_STEP, VIDEO_PAN_STEP, VIDEO_SATURATION_STEP, VideoAdjustControl, VideoAdjustments,
    ZoomMode, bookmark_source_key,
};
use gpui_kit::base::Root;
use gpui_kit::test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _};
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
    density: PlayerControlDensity,
    no_vpn: PlayerNoVpnIndicator,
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
                control_density: self.density,
                no_vpn: self.no_vpn,
                chrome_bounds: Rc::clone(&self.chrome_bounds),
                page_height: Rc::new(Cell::new(None)),
                seek_bar_bounds: Rc::new(Cell::new(None)),
                menu_trigger_bounds: PlayerMenuTriggerBounds::default(),
                viewport_size: Size::new(px(1280.), px(720.)),
                overlay: PlayerOverlayPresentation {
                    seek_hover: None,
                    seek_preview_fallback: false,
                    seek_preview_card: None,
                },
                menu: MenuPresentation::GpuiPanel,
                subtitle_search_inputs: None,
                video_filter_input: None,
                audio_effects_inputs: None,
                goto_time_input: None,
            },
            cx,
        ))
    }
}

fn run_video_clip_scenario(
    cx: &mut TestAppContext,
    size: Size<Pixels>,
    density: PlayerControlDensity,
    context: &str,
) {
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
    let handle = cx.open_window(size, |window, cx| {
        let view = cx.new(|_| PlayerClipView {
            state: PlayerUiState {
                title: "Clip Test".to_string(),
                can_embed: true,
                chrome_progress: 1.0,
                ..PlayerUiState::default()
            },
            density,
            no_vpn: PlayerNoVpnIndicator::Hidden,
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
        let control_bar = window.find("player-control-bar").bounds();
        assert!(
            clipped.bottom() <= chrome.top() + px(1.0),
            "{context}: video surface must stop above the control overlay; clip={clipped:?} chrome={chrome:?}"
        );
        assert!(
            clipped.top() <= px(1.0) && clipped.size.width >= viewport.width - px(1.0),
            "{context}: clipped video keeps the full width from the top; clip={clipped:?} viewport={viewport:?}"
        );
        assert!(
            control_bar.top() >= clipped.bottom() - px(1.0)
                && control_bar.bottom() <= viewport.height + px(0.5)
                && control_bar.left() >= px(0.0)
                && control_bar.right() <= viewport.width + px(0.5),
            "{context}: control bar stays visible below the clipped video and inside the viewport; bar={control_bar:?} clip={clipped:?} viewport={viewport:?}"
        );

        view.update(cx, |view, cx| {
            view.state.chrome_progress = 0.0;
            cx.notify();
        });
        window.render_frame(cx);
        let restored = seen.get().expect("restored video surface clip recorded");
        assert!(
            restored.size.height >= viewport.height - px(1.0),
            "{context}: hiding chrome restores the full-page video surface; clip={restored:?} viewport={viewport:?}"
        );
    })
    .expect("render player clip test");
}

#[test]
fn video_surface_clips_above_chrome_and_restores_when_chrome_hides() {
    let mut cx = TestAppContext::single();
    run_video_clip_scenario(
        &mut cx,
        Size::new(px(1280.), px(720.)),
        PlayerControlDensity::Regular,
        "desktop 1280x720",
    );
}

#[test]
fn compact_video_surface_clips_above_chrome_and_keeps_controls_visible() {
    let mut cx = TestAppContext::single();
    run_video_clip_scenario(
        &mut cx,
        Size::new(px(390.), px(844.)),
        PlayerControlDensity::Compact,
        "compact 390x844",
    );
}

fn layer_probe(target: &'static str, observed: Rc<Cell<Option<bool>>>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            let visible = gpui_kit::base::test_support::find(window, &[], &ElementId::from(target))
                .is_some_and(|snapshot| snapshot.visible());
            observed.set(Some(visible));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .w(px(1.0))
    .h(px(1.0))
}

fn layer_probe_target(state: &PlayerUiState) -> Option<&'static str> {
    if state.goto_time_open {
        return Some("player-goto-dialog");
    }
    if state.feedback.is_some() {
        return Some("player-status");
    }
    let menu = state.active_menu?;
    if matches!(menu, crate::state::player_ui_state::PlayerMenu::Tracks)
        && state.subtitle_search.open
    {
        return Some("player-subtitle-search-panel");
    }
    Some(match menu {
        crate::state::player_ui_state::PlayerMenu::Tracks => "player-tracks-panel",
        crate::state::player_ui_state::PlayerMenu::Options => "player-options-panel",
        crate::state::player_ui_state::PlayerMenu::Chapters => "player-chapter-list",
        crate::state::player_ui_state::PlayerMenu::Video => "player-video-panel",
        crate::state::player_ui_state::PlayerMenu::AudioEffects => "player-audio-effects-panel",
        crate::state::player_ui_state::PlayerMenu::Info => "player-info-panel",
        crate::state::player_ui_state::PlayerMenu::Bookmarks => "player-bookmarks-panel",
    })
}

struct MenuHarness {
    state: PlayerUiState,
    menu: MenuPresentation,
    control_density: PlayerControlDensity,
    chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    page_height: Rc<Cell<Option<Pixels>>>,
    menu_trigger_bounds: PlayerMenuTriggerBounds,
    commands: Rc<RefCell<Vec<PlayerCommand>>>,
    title_input: Entity<InputState>,
    language_input: Entity<InputState>,
    video_filter_input: Entity<InputState>,
    audio_filter_input: Entity<InputState>,
    audio_preset_name_input: Entity<InputState>,
    goto_time_input: Entity<InputState>,
    layer_probe_target: Option<&'static str>,
    layer_probe_saw_target_in_base: Rc<Cell<Option<bool>>>,
}

impl Render for MenuHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let commands = Rc::clone(&self.commands);
        let handler: PlayerHandler = Rc::new(move |command, _window, _cx| {
            commands.borrow_mut().push(command);
        });
        let mut root = div().size_full().child(render(
            &self.state,
            div().size_full().into_any_element(),
            handler,
            PlayerPresentation {
                backdrop: VideoBackdrop::Paint,
                control_density: self.control_density,
                no_vpn: PlayerNoVpnIndicator::Hidden,
                chrome_bounds: Rc::clone(&self.chrome_bounds),
                page_height: Rc::clone(&self.page_height),
                seek_bar_bounds: Rc::new(Cell::new(None)),
                menu_trigger_bounds: self.menu_trigger_bounds.clone(),
                viewport_size: window.viewport_size(),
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
            },
            cx,
        ));
        if let Some(target) = self.layer_probe_target {
            root = root.child(layer_probe(
                target,
                Rc::clone(&self.layer_probe_saw_target_in_base),
            ));
        }
        root
    }
}

struct MenuHarnessWindow {
    handle: WindowHandle<Root>,
    view: Entity<MenuHarness>,
    chrome_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    commands: Rc<RefCell<Vec<PlayerCommand>>>,
    goto_time_input: Entity<InputState>,
    layer_probe_saw_target_in_base: Rc<Cell<Option<bool>>>,
}

fn open_menu_window(
    cx: &mut TestAppContext,
    state: PlayerUiState,
    menu: MenuPresentation,
    size: Size<Pixels>,
) -> MenuHarnessWindow {
    open_menu_window_with_density(cx, state, menu, size, PlayerControlDensity::Regular)
}

fn open_menu_window_with_density(
    cx: &mut TestAppContext,
    state: PlayerUiState,
    menu: MenuPresentation,
    size: Size<Pixels>,
    control_density: PlayerControlDensity,
) -> MenuHarnessWindow {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
        cx.set_reduce_motion(true);
    });
    let chrome_bounds = Rc::new(Cell::new(None));
    let page_height = Rc::new(Cell::new(None));
    let commands = Rc::new(RefCell::new(Vec::new()));
    let layer_probe_target = layer_probe_target(&state);
    let layer_probe_saw_target_in_base = Rc::new(Cell::new(None));
    let layer_probe_for_view = Rc::clone(&layer_probe_saw_target_in_base);
    let mut view_slot = None;
    let chrome_for_view = Rc::clone(&chrome_bounds);
    let page_height_for_view = Rc::clone(&page_height);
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
            control_density,
            chrome_bounds: chrome_for_view,
            page_height: page_height_for_view,
            menu_trigger_bounds: PlayerMenuTriggerBounds::default(),
            commands: commands_for_view,
            title_input,
            language_input,
            video_filter_input,
            audio_filter_input,
            audio_preset_name_input,
            goto_time_input,
            layer_probe_target,
            layer_probe_saw_target_in_base: layer_probe_for_view,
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
        layer_probe_saw_target_in_base,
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

fn click_panel_item(window: &mut Window, cx: &mut App, panel_id: &'static str, id: &'static str) {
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
            panel_after.size.height <= px(420.0) && panel_after.bottom() <= chrome.top() - px(7.0),
            "scrolled narrow panel still fits; panel={panel_after:?} chrome={chrome:?}"
        );
    })
    .expect("narrow subtitle tracks panel fit test");
}

#[test]
fn gpui_menu_panel_geometry_stays_bounded_at_desktop_and_narrow_sizes() {
    let mut cx = TestAppContext::single();
    for (width, height) in [(1440.0, 900.0), (390.0, 800.0)] {
        let harness = open_menu_window(
            &mut cx,
            tracks_menu_state(),
            MenuPresentation::GpuiPanel,
            Size::new(px(width), px(height)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            let viewport = window.viewport_size();
            let chrome = harness
                .chrome_bounds
                .get()
                .expect("chrome bounds recorded for open menu");
            let panel = window.find("player-tracks-panel").bounds();
            assert!(
                panel.size.width <= px(300.0) + px(0.5),
                "menu width stays at 300px at {width}x{height}; panel={panel:?}"
            );
            assert!(
                panel.left() >= px(16.0) - px(0.5)
                    && panel.right() <= viewport.width - px(16.0) + px(0.5),
                "menu respects the 16px viewport edges at {width}x{height}; panel={panel:?} viewport={viewport:?}"
            );
            assert!(
                panel.size.height <= px(420.0) + px(0.5),
                "menu height stays at 420px at {width}x{height}; panel={panel:?}"
            );
            assert!(
                panel.bottom() <= chrome.top() - px(7.0),
                "menu stays above the measured chrome at {width}x{height}; panel={panel:?} chrome={chrome:?}"
            );
        })
        .expect("menu panel geometry bounds test");
    }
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
        assert_menu_id_visible(window, "player-options-panel");
        assert_eq!(
            harness.layer_probe_saw_target_in_base.get(),
            Some(false),
            "options panel must paint in the deferred overlay layer above native video"
        );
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
                PlayerCommand::FrameStep(crate::state::player_ui_state::FrameStepDirection::Back),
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
        let input_handle = gpui_kit::Focusable::focus_handle(harness.goto_time_input.read(cx), cx);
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
        assert_eq!(
            empty_harness.layer_probe_saw_target_in_base.get(),
            Some(false),
            "go-to-time dialog must paint in the deferred overlay layer above native video"
        );
        let viewport = window.viewport_size();
        let dialog = window.find("player-goto-dialog").bounds();
        assert!(
            dialog.left() >= px(0.0) && dialog.right() <= viewport.width,
            "narrow goto dialog fits; dialog={dialog:?} viewport={viewport:?}"
        );
        assert!(
            dialog.size.width <= px(320.0) + px(0.5),
            "goto dialog keeps its 20rem max width; dialog={dialog:?}"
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
        assert_eq!(
            harness.layer_probe_saw_target_in_base.get(),
            Some(false),
            "player feedback banner must paint in the deferred overlay layer above native video"
        );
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
        assert_eq!(
            harness.layer_probe_saw_target_in_base.get(),
            Some(false),
            "GPUI menu panel must paint in the deferred overlay layer above native video"
        );
        let trigger = window.find("player-toggle-tracks").bounds();
        assert!(
            (panel.center().x - trigger.center().x).abs() <= px(1.0),
            "panel anchors to its trigger; panel={panel:?} trigger={trigger:?}"
        );
        assert!(
            panel.left() >= px(15.0) && panel.right() <= viewport.width - px(15.0),
            "panel stays inside the viewport edges; panel={panel:?} viewport={viewport:?}"
        );
        assert!(
            panel.bottom() <= chrome.top() - px(7.0) && panel.bottom() >= chrome.top() - px(9.0),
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
fn gpui_tracks_panel_anchors_to_its_trigger_on_desktop() {
    let mut cx = TestAppContext::single();
    let harness = open_menu_window(
        &mut cx,
        tracks_menu_state(),
        MenuPresentation::GpuiPanel,
        Size::new(px(1280.), px(720.)),
    );
    cx.update_window(harness.handle.into(), |_, window, cx| {
        render_menu_frames(window, cx);
        let trigger = window.find("player-toggle-tracks").bounds();
        let panel = window.find("player-tracks-panel").bounds();
        assert!(
            (panel.center().x - trigger.center().x).abs() <= px(1.0),
            "tracks panel centers on its trigger; panel={panel:?} trigger={trigger:?}"
        );
        let viewport = window.viewport_size();
        let edge = px(16.0);
        assert!(
            panel.left() >= edge - px(0.5) && panel.right() <= viewport.width - edge + px(0.5),
            "tracks panel stays inside viewport edges; panel={panel:?} viewport={viewport:?}"
        );
        let control_bar = window.find("player-control-bar").bounds();
        assert!(
            panel.bottom() <= control_bar.top() + px(0.5),
            "tracks panel sits above the control bar; panel={panel:?} control_bar={control_bar:?}"
        );
    })
    .expect("tracks panel desktop anchor test");
}

#[test]
fn gpui_tracks_panel_anchors_to_its_trigger_on_compact() {
    let mut cx = TestAppContext::single();
    let harness = open_menu_window_with_density(
        &mut cx,
        tracks_menu_state(),
        MenuPresentation::GpuiPanel,
        Size::new(px(390.), px(844.)),
        PlayerControlDensity::Compact,
    );
    cx.update_window(harness.handle.into(), |_, window, cx| {
        render_menu_frames(window, cx);
        let viewport = window.viewport_size();
        let trigger = window.find("player-toggle-tracks").bounds();
        let panel = window.find("player-tracks-panel").bounds();
        let edge = px(16.0);
        let max_left = (viewport.width - panel.size.width - edge).max(edge);
        let expected_left = (trigger.center().x - panel.size.width * 0.5)
            .max(edge)
            .min(max_left);
        assert!(
            (panel.left() - expected_left).abs() <= px(1.0),
            "compact tracks panel anchors to its trigger and clamps; panel={panel:?} trigger={trigger:?} expected_left={expected_left:?}"
        );
        assert!(
            panel.left() >= edge - px(0.5)
                && panel.right() <= viewport.width - edge + px(0.5),
            "compact tracks panel stays inside viewport edges; panel={panel:?} viewport={viewport:?}"
        );
        let control_bar = window.find("player-control-bar").bounds();
        assert!(
            panel.bottom() <= control_bar.top() + px(0.5),
            "compact tracks panel sits above the control bar; panel={panel:?} control_bar={control_bar:?}"
        );
    })
    .expect("tracks panel compact anchor test");
}

#[test]
fn gpui_menu_panels_paint_in_overlay_layer_and_fit_small_window() {
    let mut cx = TestAppContext::single();
    for (mut state, panel_id, backdrop_id) in [
        (
            tracks_menu_state(),
            "player-tracks-panel",
            "player-menu-backdrop",
        ),
        (
            {
                let mut state = PlayerUiState::new("Small Options");
                state.toggle_menu(PlayerMenu::Options);
                state
            },
            "player-options-panel",
            "player-menu-backdrop",
        ),
    ] {
        if state.active_menu.is_none() {
            state.toggle_menu(PlayerMenu::Tracks);
        }
        let harness = open_menu_window(
            &mut cx,
            state,
            MenuPresentation::GpuiPanel,
            Size::new(px(800.), px(500.)),
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            render_menu_frames(window, cx);
            assert_menu_id_visible(window, panel_id);
            assert_eq!(
                harness.layer_probe_saw_target_in_base.get(),
                Some(false),
                "{panel_id} must paint in the deferred overlay layer above native video"
            );
            let viewport = window.viewport_size();
            let chrome = harness
                .chrome_bounds
                .get()
                .expect("chrome bounds recorded in small window");
            let panel = window.find(panel_id).bounds();
            let control_bar = window.find("player-control-bar").bounds();
            let backdrop = window.find(backdrop_id).bounds();
            assert!(
                panel.left() >= px(0.0)
                    && panel.top() >= px(0.0)
                    && panel.right() <= viewport.width
                    && panel.bottom() <= viewport.height,
                "{panel_id} stays inside the 800x500 viewport; panel={panel:?} viewport={viewport:?}"
            );
            assert!(
                panel.bottom() <= chrome.top() - px(7.0),
                "{panel_id} sits above the measured chrome; panel={panel:?} chrome={chrome:?}"
            );
            assert!(
                panel.bottom() <= control_bar.top() - px(7.0),
                "{panel_id} stays above the control bar; panel={panel:?} bar={control_bar:?}"
            );
            assert!(
                backdrop.bottom() <= control_bar.top() + px(1.0),
                "backdrop stops above the control bar in the small window"
            );
        })
        .expect("small window menu layer test");
    }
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
    state.subtitle_search_note = Some("Loaded “GPUI.Menu.en.srt” from OpenSubtitles".to_string());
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
                PlayerCommand::AdjustVideo(VideoAdjustControl::Brightness, VIDEO_BRIGHTNESS_STEP,),
                PlayerCommand::AdjustVideo(VideoAdjustControl::Contrast, -VIDEO_CONTRAST_STEP,),
                PlayerCommand::AdjustVideo(VideoAdjustControl::Saturation, VIDEO_SATURATION_STEP,),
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
            panel_after.size.height <= px(420.0) && panel_after.bottom() <= chrome.top() - px(7.0),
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
    state.audio_note = Some(crate::state::player_ui_state::AUDIO_DEVICE_GONE_MESSAGE.to_string());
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
            panel_after.size.height <= px(420.0) && panel_after.bottom() <= chrome.top() - px(7.0),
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
    webview_state.audio_capabilities = crate::state::player_ui_state::AudioCapabilities::default();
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
                PlayerCommand::AudioEffects(AudioEffectsCommand::SelectPreset("Flat".to_string())),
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
                PlayerCommand::AudioEffects(AudioEffectsCommand::SelectPreset("Warm".to_string())),
                PlayerCommand::AudioEffects(AudioEffectsCommand::DeletePreset("Warm".to_string())),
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
    page_height: Rc<Cell<Option<Pixels>>>,
    seek_bar_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    viewport_size: Size<Pixels>,
    focus: FocusHandle,
    layer_probe_saw_target_in_base: Rc<Cell<Option<bool>>>,
}

impl Render for PreviewHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let handler: PlayerHandler = Rc::new(|_, _, _| {});
        let overlay = self.overlay.clone();
        let mut root = div().track_focus(&self.focus).size_full().child(render(
            &self.state,
            div().size_full().into_any_element(),
            handler,
            PlayerPresentation {
                backdrop: VideoBackdrop::Paint,
                control_density: PlayerControlDensity::Regular,
                no_vpn: PlayerNoVpnIndicator::Hidden,
                chrome_bounds: Rc::clone(&self.chrome_bounds),
                page_height: Rc::clone(&self.page_height),
                seek_bar_bounds: Rc::clone(&self.seek_bar_bounds),
                menu_trigger_bounds: PlayerMenuTriggerBounds::default(),
                viewport_size: self.viewport_size,
                overlay,
                menu: MenuPresentation::WebViewHtml,
                subtitle_search_inputs: None,
                video_filter_input: None,
                audio_effects_inputs: None,
                goto_time_input: None,
            },
            cx,
        ));
        let target = if self.overlay.seek_preview_card.is_some() {
            Some("player-seek-preview-card")
        } else if self.overlay.seek_preview_fallback {
            Some("player-seek-preview")
        } else {
            None
        };
        if let Some(target) = target {
            root = root.child(layer_probe(
                target,
                Rc::clone(&self.layer_probe_saw_target_in_base),
            ));
        }
        root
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
            page_height: Rc::new(Cell::new(None)),
            seek_bar_bounds: Rc::new(Cell::new(None)),
            viewport_size: window_size,
            focus: cx.focus_handle(),
            layer_probe_saw_target_in_base: Rc::new(Cell::new(None)),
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
        assert_eq!(
            view.read(cx).layer_probe_saw_target_in_base.get(),
            Some(false),
            "seek preview card must paint in the deferred overlay layer above native video"
        );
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
            panel_after.size.height <= px(420.0) && panel_after.bottom() <= chrome.top() - px(7.0),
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
        assert_menu_id_visible(window, "player-save-screenshot");
        assert_menu_id_visible(window, "player-copy-frame");
        assert_menu_id_visible(window, "player-menu-toggle-recording");
        let viewport = window.viewport_size();
        let panel = window.find("player-options-panel").bounds();
        assert!(
            panel.top() >= px(8.0) && panel.bottom() <= viewport.height,
            "options panel stays inside the player page instead of clipping at the top; panel={panel:?} viewport={viewport:?}"
        );
        assert_menu_label(window, "player-save-screenshot", "Save screenshot");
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

fn bookmarks_menu_state(bookmarks: Vec<crate::state::player_ui_state::Bookmark>) -> PlayerUiState {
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

#[test]
fn player_no_vpn_indicator_uses_one_status_badge_only_without_header() {
    assert_eq!(
        player_no_vpn_indicator(false, true),
        PlayerNoVpnIndicator::Hidden
    );
    assert_eq!(
        player_no_vpn_indicator(false, false),
        PlayerNoVpnIndicator::Hidden
    );
    assert_eq!(
        player_no_vpn_indicator(true, true),
        PlayerNoVpnIndicator::Header
    );
    assert_eq!(
        player_no_vpn_indicator(true, false),
        PlayerNoVpnIndicator::Overlay
    );
}

#[test]
fn fullscreen_no_vpn_overlay_stays_visible_when_player_chrome_hides() {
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
    let handle = cx.open_window(Size::new(px(390.), px(844.)), |window, cx| {
        let view = cx.new(|_| PlayerClipView {
            state: PlayerUiState {
                title: "No VPN Fullscreen".to_string(),
                can_embed: true,
                chrome_progress: 0.0,
                ..PlayerUiState::default()
            },
            density: PlayerControlDensity::Compact,
            no_vpn: PlayerNoVpnIndicator::Overlay,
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
        let visible_badges = window
            .find_all("player-no-vpn")
            .into_iter()
            .filter(ElementSnapshot::visible)
            .count();
        assert_eq!(
            visible_badges, 1,
            "fullscreen player shows exactly one No VPN badge while controls are hidden"
        );
        let badge = window.find("player-no-vpn");
        assert_eq!(badge.role(), Some(Role::Status));
        assert_eq!(badge.label(), Some("No VPN"));
        assert!(
            !badge.label().is_some_and(|label| label.contains("IP")),
            "IP-exposure warning stays in the confirmation dialog"
        );
        let bounds = badge.bounds();
        let viewport = window.viewport_size();
        assert!(
            bounds.left() >= px(0.0)
                && bounds.right() <= viewport.width
                && bounds.top() >= px(0.0)
                && bounds.bottom() <= viewport.height,
            "fullscreen No VPN badge stays inside viewport; badge={bounds:?} viewport={viewport:?}"
        );
        view.update(cx, |view, cx| {
            view.state.chrome_progress = 1.0;
            cx.notify();
        });
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(
            window
                .find_all("player-no-vpn")
                .into_iter()
                .filter(ElementSnapshot::visible)
                .count(),
            1,
            "showing chrome keeps one No VPN badge"
        );
        let control_bar = window.find("player-control-bar").bounds();
        let badge_bounds = window.find("player-no-vpn").bounds();
        assert!(
            badge_bounds.bottom() <= control_bar.top(),
            "No VPN overlay stays outside the control bar; badge={badge_bounds:?} control_bar={control_bar:?}"
        );
    })
    .expect("fullscreen no vpn overlay test");
}

#[test]
fn player_control_bar_omits_no_vpn_badge_when_header_is_visible() {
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
                title: "No VPN Clip".to_string(),
                can_embed: true,
                chrome_progress: 1.0,
                ..PlayerUiState::default()
            },
            density: PlayerControlDensity::Regular,
            no_vpn: PlayerNoVpnIndicator::Header,
            chrome_bounds: chrome_for_view,
            seen: seen_for_view,
        });
        *holder.borrow_mut() = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.find_all("player-no-vpn").is_empty(),
            "normal player chrome must not duplicate the header No VPN badge"
        );
    })
    .expect("no vpn badge duplication test");
}

#[test]
fn gpui_menu_toggles_use_chrome_metadata_and_emit_commands() {
    let mut cx = TestAppContext::single();
    let mut state = PlayerUiState::new("Menu Chrome");
    state.chapters = vec![
        ChapterUi {
            start_secs: 0.0,
            title: "Opening".to_string(),
        },
        ChapterUi {
            start_secs: 60.0,
            title: "Second".to_string(),
        },
    ];
    state.video_adjust_available = true;
    state.media_info_available = true;
    state.bookmarks_available = true;
    state.audio_capabilities.effects = true;
    let harness = open_menu_window(
        &mut cx,
        state,
        MenuPresentation::GpuiPanel,
        Size::new(px(1280.), px(720.)),
    );
    cx.update_window(harness.handle.into(), |_, window, cx| {
        render_menu_frames(window, cx);
        let cases = [
            (
                "player-toggle-tracks",
                "Audio & subtitles",
                PlayerCommand::ToggleTracks,
            ),
            (
                "player-toggle-audio-effects",
                "Audio effects",
                PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleMenu),
            ),
            (
                "player-toggle-video",
                "Video adjustments",
                PlayerCommand::ToggleVideoAdjustments,
            ),
            (
                "player-toggle-bookmarks",
                "Bookmarks",
                PlayerCommand::ToggleBookmarks,
            ),
            (
                "player-toggle-options",
                "Playback options",
                PlayerCommand::ToggleOptions,
            ),
            (
                "player-toggle-info",
                "Media information",
                PlayerCommand::ToggleInfo,
            ),
            (
                "player-toggle-chapters",
                "Chapters (2)",
                PlayerCommand::ToggleChapterList,
            ),
        ];
        for (id, label, _) in &cases {
            assert_menu_id_visible(window, id);
            assert_menu_label(window, id, label);
            let snapshot = window.find(*id);
            assert_ne!(snapshot.disabled(), Some(true), "{id} is enabled");
            assert_eq!(snapshot.checked(), Some(false), "{id} starts unchecked");
            assert_eq!(snapshot.expanded(), Some(false), "{id} starts collapsed");
        }
        for (id, _, _) in &cases {
            click_menu_item(window, cx, id);
        }
        let expected: Vec<PlayerCommand> = cases
            .iter()
            .map(|(_, _, command)| command.clone())
            .collect();
        assert_eq!(recorded_menu_commands(&harness), expected);
    })
    .expect("menu chrome toggle metadata test");
}

#[test]
fn gpui_menu_toggles_follow_embed_and_availability_gates() {
    let mut cx = TestAppContext::single();
    let mut state = PlayerUiState::new("Menu Toggles Disabled");
    state.can_embed = false;
    state.audio_capabilities.effects = true;
    state.video_adjust_available = true;
    state.media_info_available = true;
    state.bookmarks_available = true;
    state.chapters = vec![ChapterUi {
        start_secs: 0.0,
        title: "Opening".to_string(),
    }];
    let harness = open_menu_window(
        &mut cx,
        state,
        MenuPresentation::GpuiPanel,
        Size::new(px(1280.), px(720.)),
    );
    cx.update_window(harness.handle.into(), |_, window, cx| {
        render_menu_frames(window, cx);
        for id in ["player-toggle-tracks", "player-toggle-options"] {
            assert_ne!(
                window.find(id).disabled(),
                Some(true),
                "{id} stays enabled without embed"
            );
        }
        for id in [
            "player-toggle-audio-effects",
            "player-toggle-video",
            "player-toggle-info",
            "player-toggle-chapters",
        ] {
            assert_eq!(
                window.find(id).disabled(),
                Some(true),
                "{id} is disabled without embed"
            );
        }
        assert_menu_id_absent(window, "player-toggle-bookmarks");
    })
    .expect("disabled menu toggle metadata test");
}
