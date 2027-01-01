use gpui_kit::assets::IconName;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Role, Styled as _, div};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::{
    CUSTOM_VIDEO_FILTERS_INVALID_NOTE, PlayerCommand, PlayerMenuKind, PlayerMenuModel,
    PlayerMenuVideo, VIDEO_BRIGHTNESS_STEP, VIDEO_CONTRAST_STEP, VIDEO_GAMMA_STEP, VIDEO_HUE_STEP,
    VIDEO_PAN_STEP, VIDEO_SATURATION_STEP, VideoAdjustControl,
};

use super::{
    ActionRowSpec, LabeledInputSpec, MenuNoteSpec, MenuNoteTone, MenuPlacement, RowIconTone,
    StepRowSpec, ValueRowSpec, action_row, labeled_input_block, menu_header, menu_icon,
    menu_note_box, menu_panel_root, menu_step_row, menu_value_row, row_label_text, section_label,
    separator, static_row,
};

struct VideoChoiceSpec<'a> {
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    value: &'a str,
    selected: bool,
    icon: IconName,
    command: PlayerCommand,
}

fn video_choice_row(
    spec: VideoChoiceSpec<'_>,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let VideoChoiceSpec {
        id,
        label,
        aria_label,
        value_id,
        value,
        selected,
        icon,
        command,
    } = spec;
    menu_value_row(
        ValueRowSpec {
            id,
            label,
            aria_label,
            value_id,
            value,
            icon,
            icon_tone: RowIconTone::Muted,
            selected,
            toggle: true,
            enabled: model.can_embed,
            command,
            on_command,
        },
        cx,
    )
}

struct VideoStepSpec<'a> {
    row_id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    value: &'a str,
    decrement_id: &'static str,
    decrement_label: String,
    increment_id: &'static str,
    increment_label: String,
    icon: IconName,
    control: VideoAdjustControl,
    step: f32,
}

fn video_step_row(
    spec: VideoStepSpec<'_>,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let VideoStepSpec {
        row_id,
        label,
        aria_label,
        value_id,
        value,
        decrement_id,
        decrement_label,
        increment_id,
        increment_label,
        icon,
        control,
        step,
    } = spec;
    menu_step_row(
        StepRowSpec {
            row_id: row_id.into(),
            label,
            aria_label,
            value_id: value_id.into(),
            value,
            decrement_id: decrement_id.into(),
            decrement_label: &decrement_label,
            decrement_command: PlayerCommand::AdjustVideo(control, -step),
            decrement_enabled: model.can_embed,
            increment_id: increment_id.into(),
            increment_label: &increment_label,
            increment_command: PlayerCommand::AdjustVideo(control, step),
            increment_enabled: model.can_embed,
            icon,
            on_command,
        },
        cx,
    )
}

pub(super) fn video_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    filter_input: Option<&gpui_kit::Entity<gpui_kit::component::input::InputState>>,
    cx: &App,
) -> AnyElement {
    let mut children = vec![menu_header(PlayerMenuKind::Video, None, on_command, cx)];
    let Some(video) = model.video.as_ref() else {
        children.push(static_row(
            "player-video-unavailable",
            "Video adjustments are not available.",
            vec![
                menu_icon(IconName::Clapperboard, cx.theme().muted_foreground),
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(cx.theme().muted_foreground)
                    .child("Video adjustments are not available.")
                    .into_any_element(),
            ],
            cx,
        ));
        return menu_panel_root(PlayerMenuKind::Video, placement, children, cx);
    };
    children.extend(video_framing_rows(video, model, on_command, cx));
    children.extend(video_pan_rows(video, model, on_command, cx));
    children.extend(video_scaling_rows(video, model, on_command, cx));
    children.extend(video_color_section_rows(video, model, on_command, cx));
    children.extend(video_filter_rows(
        video,
        model,
        filter_input,
        on_command,
        cx,
    ));
    children.push(separator(cx));
    children.push(video_reset_row(video, model, on_command, cx));
    menu_panel_root(PlayerMenuKind::Video, placement, children, cx)
}

fn video_framing_rows(
    video: &PlayerMenuVideo,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let mut children = vec![section_label("Framing", cx)];
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-aspect",
            label: "Aspect ratio",
            aria_label: "Aspect ratio",
            value_id: "player-video-aspect-value",
            value: &video.aspect_label,
            selected: video.aspect_selected,
            icon: IconName::MonitorPlay,
            command: PlayerCommand::CycleVideoAspect,
        },
        model,
        on_command,
        cx,
    ));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-crop",
            label: "Crop",
            aria_label: "Crop",
            value_id: "player-video-crop-value",
            value: &video.crop_label,
            selected: video.crop_selected,
            icon: IconName::Square,
            command: PlayerCommand::CycleVideoCrop,
        },
        model,
        on_command,
        cx,
    ));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-zoom",
            label: "Zoom",
            aria_label: "Zoom",
            value_id: "player-video-zoom-value",
            value: &video.zoom_label,
            selected: video.zoom_selected,
            icon: IconName::Maximize,
            command: PlayerCommand::CycleVideoZoom,
        },
        model,
        on_command,
        cx,
    ));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-rotation",
            label: "Rotate",
            aria_label: "Rotate",
            value_id: "player-video-rotation-value",
            value: &video.rotation_label,
            selected: video.rotation_selected,
            icon: IconName::RotateCw,
            command: PlayerCommand::CycleVideoRotation,
        },
        model,
        on_command,
        cx,
    ));
    children.push(video_choice_row(
        VideoChoiceSpec {
            id: "player-video-flip",
            label: "Flip / mirror",
            aria_label: "Flip or mirror",
            value_id: "player-video-flip-value",
            value: &video.flip_label,
            selected: video.flip_selected,
            icon: IconName::SlidersHorizontal,
            command: PlayerCommand::CycleVideoFlip,
        },
        model,
        on_command,
        cx,
    ));
    children
}

fn video_pan_rows(
    video: &PlayerMenuVideo,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    vec![
        section_label("Pan", cx),
        video_step_row(
            VideoStepSpec {
                row_id: "player-video-pan-x",
                label: "Pan X",
                aria_label: "Pan X",
                value_id: "player-video-pan-x-value",
                value: &video.pan_x_label,
                decrement_id: "player-video-pan-x-decrement",
                decrement_label: "Pan left".to_string(),
                increment_id: "player-video-pan-x-increment",
                increment_label: "Pan right".to_string(),
                icon: IconName::SlidersHorizontal,
                control: VideoAdjustControl::PanX,
                step: VIDEO_PAN_STEP,
            },
            model,
            on_command,
            cx,
        ),
        video_step_row(
            VideoStepSpec {
                row_id: "player-video-pan-y",
                label: "Pan Y",
                aria_label: "Pan Y",
                value_id: "player-video-pan-y-value",
                value: &video.pan_y_label,
                decrement_id: "player-video-pan-y-decrement",
                decrement_label: "Pan up".to_string(),
                increment_id: "player-video-pan-y-increment",
                increment_label: "Pan down".to_string(),
                icon: IconName::SlidersHorizontal,
                control: VideoAdjustControl::PanY,
                step: VIDEO_PAN_STEP,
            },
            model,
            on_command,
            cx,
        ),
    ]
}

fn video_scaling_rows(
    video: &PlayerMenuVideo,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    vec![
        section_label("Deinterlace & scaling", cx),
        video_choice_row(
            VideoChoiceSpec {
                id: "player-video-deinterlace",
                label: "Deinterlace",
                aria_label: "Deinterlace",
                value_id: "player-video-deinterlace-value",
                value: &video.deinterlace_label,
                selected: video.deinterlace_selected,
                icon: IconName::SlidersHorizontal,
                command: PlayerCommand::CycleVideoDeinterlace,
            },
            model,
            on_command,
            cx,
        ),
        menu_value_row(
            ValueRowSpec {
                id: "player-video-high-quality",
                label: "High-quality scaling",
                aria_label: "High-quality scaling",
                value_id: "player-video-high-quality-value",
                value: &video.high_quality_label,
                icon: IconName::Maximize,
                icon_tone: RowIconTone::Muted,
                selected: video.high_quality_scaling,
                toggle: true,
                enabled: model.can_embed,
                command: PlayerCommand::ToggleVideoHighQualityScaling,
                on_command,
            },
            cx,
        ),
    ]
}

fn video_color_section_rows(
    video: &PlayerMenuVideo,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let mut children = vec![section_label("Color", cx)];
    for spec in video_color_rows(video) {
        children.push(video_step_row(spec, model, on_command, cx));
    }
    children
}

fn video_filter_rows(
    video: &PlayerMenuVideo,
    model: &PlayerMenuModel,
    filter_input: Option<&gpui_kit::Entity<gpui_kit::component::input::InputState>>,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let mut children = vec![section_label("Custom filters", cx)];
    if let Some(input) = filter_input {
        children.push(labeled_input_block(
            LabeledInputSpec {
                id: "player-video-filters-input",
                label: "FFmpeg filters",
                aria_label: "Custom video filters",
                input,
            },
            cx,
        ));
    }
    let apply_children = vec![
        menu_icon(IconName::Check, cx.theme().muted_foreground),
        row_label_text("Apply custom filters", false, cx),
    ];
    children.push(action_row(
        ActionRowSpec {
            id: "player-video-filters-apply".into(),
            aria_label: "Apply custom video filters".to_string(),
            command: PlayerCommand::ApplyVideoCustomFilters,
            selected: false,
            toggle: false,
            enabled: model.can_embed,
            on_command,
        },
        apply_children,
        cx,
    ));
    if !video.custom_filters.is_empty() {
        children.push(menu_note_box(
            MenuNoteSpec::new(
                "player-video-filters-current",
                Role::Note,
                MenuNoteTone::Subtle,
                &format!("Applied: {}", video.custom_filters),
            ),
            cx,
        ));
    }
    if !video.custom_filters_valid {
        children.push(menu_note_box(
            MenuNoteSpec::new(
                "player-video-filters-invalid",
                Role::Note,
                MenuNoteTone::Subtle,
                CUSTOM_VIDEO_FILTERS_INVALID_NOTE,
            ),
            cx,
        ));
    }
    if let Some(note) = video.note.as_deref() {
        children.push(menu_note_box(
            MenuNoteSpec::new("player-video-note", Role::Note, MenuNoteTone::Subtle, note),
            cx,
        ));
    }
    children
}

fn video_reset_row(
    video: &PlayerMenuVideo,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> AnyElement {
    let reset_children = vec![
        menu_icon(IconName::RotateCcw, cx.theme().muted_foreground),
        row_label_text("Reset all", false, cx),
    ];
    action_row(
        ActionRowSpec {
            id: "player-video-reset".into(),
            aria_label: "Reset all video adjustments".to_string(),
            command: PlayerCommand::ResetVideoAdjustments,
            selected: false,
            toggle: false,
            enabled: model.can_embed && video.reset_enabled,
            on_command,
        },
        reset_children,
        cx,
    )
}

fn video_color_rows(video: &PlayerMenuVideo) -> [VideoStepSpec<'_>; 5] {
    [
        VideoStepSpec {
            row_id: "player-video-brightness",
            label: "Brightness",
            aria_label: "Brightness",
            value_id: "player-video-brightness-value",
            value: &video.brightness_label,
            decrement_id: "player-video-brightness-decrement",
            decrement_label: "Decrease brightness".to_string(),
            increment_id: "player-video-brightness-increment",
            increment_label: "Increase brightness".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Brightness,
            step: VIDEO_BRIGHTNESS_STEP,
        },
        VideoStepSpec {
            row_id: "player-video-contrast",
            label: "Contrast",
            aria_label: "Contrast",
            value_id: "player-video-contrast-value",
            value: &video.contrast_label,
            decrement_id: "player-video-contrast-decrement",
            decrement_label: "Decrease contrast".to_string(),
            increment_id: "player-video-contrast-increment",
            increment_label: "Increase contrast".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Contrast,
            step: VIDEO_CONTRAST_STEP,
        },
        VideoStepSpec {
            row_id: "player-video-saturation",
            label: "Saturation",
            aria_label: "Saturation",
            value_id: "player-video-saturation-value",
            value: &video.saturation_label,
            decrement_id: "player-video-saturation-decrement",
            decrement_label: "Decrease saturation".to_string(),
            increment_id: "player-video-saturation-increment",
            increment_label: "Increase saturation".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Saturation,
            step: VIDEO_SATURATION_STEP,
        },
        VideoStepSpec {
            row_id: "player-video-gamma",
            label: "Gamma",
            aria_label: "Gamma",
            value_id: "player-video-gamma-value",
            value: &video.gamma_label,
            decrement_id: "player-video-gamma-decrement",
            decrement_label: "Decrease gamma".to_string(),
            increment_id: "player-video-gamma-increment",
            increment_label: "Increase gamma".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Gamma,
            step: VIDEO_GAMMA_STEP,
        },
        VideoStepSpec {
            row_id: "player-video-hue",
            label: "Hue",
            aria_label: "Hue",
            value_id: "player-video-hue-value",
            value: &video.hue_label,
            decrement_id: "player-video-hue-decrement",
            decrement_label: "Decrease hue".to_string(),
            increment_id: "player-video-hue-increment",
            increment_label: "Increase hue".to_string(),
            icon: IconName::Type,
            control: VideoAdjustControl::Hue,
            step: VIDEO_HUE_STEP,
        },
    ]
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "vistora-tests")]
    use std::borrow::Cow;
    #[cfg(feature = "vistora-tests")]
    use std::cell::RefCell;
    #[cfg(feature = "vistora-tests")]
    use std::rc::Rc;
    #[cfg(feature = "vistora-tests")]
    use std::sync::{Arc, Mutex};

    #[cfg(feature = "vistora-tests")]
    use gpui_kit::assets::IconName;
    #[cfg(feature = "vistora-tests")]
    use gpui_kit::base::Root;
    #[cfg(feature = "vistora-tests")]
    use gpui_kit::component::set_icon_resolver;
    #[cfg(feature = "vistora-tests")]
    use gpui_kit::test::TestWindowExt as _;
    #[cfg(feature = "vistora-tests")]
    use gpui_kit::{AppContext as _, Context, IntoElement, Render, Size, px};

    use crate::services::playback::player_preferences::VideoAdjustments;
    use crate::state::player_ui_state::PlayerMenuVideo;
    #[cfg(feature = "vistora-tests")]
    use crate::state::player_ui_state::{
        AspectRatio, CropPreset, FlipMode, PlayerMenuModel, Rotation, ZoomMode,
    };

    #[cfg(feature = "vistora-tests")]
    use super::*;

    #[cfg(feature = "vistora-tests")]
    fn framing_video() -> PlayerMenuVideo {
        PlayerMenuVideo::from_adjustments(
            &VideoAdjustments {
                aspect: AspectRatio::Standard16x9,
                crop: CropPreset::Standard4x3,
                zoom: ZoomMode::Double,
                rotation: Rotation::Clockwise90,
                flip: FlipMode::Horizontal,
                ..VideoAdjustments::default()
            },
            None,
        )
    }

    #[test]
    fn framing_defaults_are_auto_off_fit_none_none() {
        let video = PlayerMenuVideo::from_adjustments(&VideoAdjustments::default(), None);
        assert_eq!(
            [
                video.aspect_label.as_str(),
                video.crop_label.as_str(),
                video.zoom_label.as_str(),
                video.rotation_label.as_str(),
                video.flip_label.as_str(),
            ],
            ["Auto", "Off", "Fit", "None", "None"]
        );
        assert!(
            !video.aspect_selected
                && !video.crop_selected
                && !video.zoom_selected
                && !video.rotation_selected
                && !video.flip_selected,
            "default framing values are unselected"
        );
    }

    #[cfg(feature = "vistora-tests")]
    struct FramingRowsHarness {
        video: PlayerMenuVideo,
        can_embed: bool,
        commands: Rc<RefCell<Vec<PlayerCommand>>>,
    }

    #[cfg(feature = "vistora-tests")]
    impl Render for FramingRowsHarness {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            cx: &mut Context<Self>,
        ) -> impl IntoElement {
            let commands = Rc::clone(&self.commands);
            let handler: PlayerHandler = Rc::new(move |command, _, _| {
                commands.borrow_mut().push(command);
            });
            let model = PlayerMenuModel {
                can_embed: self.can_embed,
                ..PlayerMenuModel::default()
            };
            gpui_kit::base::v_flex().children(video_framing_rows(&self.video, &model, &handler, cx))
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn gpui_video_framing_rows_preserve_ids_labels_values_and_commands(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|app| {
            gpui_kit::init(app);
            crate::theme::apply(app);
        });
        let commands = Rc::new(RefCell::new(Vec::new()));
        let view_commands = Rc::clone(&commands);
        let video = framing_video();
        let handle = cx.open_window(Size::new(px(600.), px(800.)), |window, cx| {
            let view = cx.new(|_| FramingRowsHarness {
                video,
                can_embed: true,
                commands: view_commands,
            });
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            let expected = [
                (
                    "player-video-aspect",
                    "Aspect ratio",
                    "player-video-aspect-value",
                    "16:9",
                ),
                (
                    "player-video-crop",
                    "Crop",
                    "player-video-crop-value",
                    "4:3",
                ),
                (
                    "player-video-zoom",
                    "Zoom",
                    "player-video-zoom-value",
                    "2:1",
                ),
                (
                    "player-video-rotation",
                    "Rotate",
                    "player-video-rotation-value",
                    "90°",
                ),
                (
                    "player-video-flip",
                    "Flip or mirror",
                    "player-video-flip-value",
                    "Horizontal",
                ),
            ];
            for (id, label, value_id, value) in expected {
                assert_eq!(window.find(id).label(), Some(label), "{id} aria label");
                assert_eq!(
                    window.find(value_id).label(),
                    Some(value),
                    "{value_id} value"
                );
                assert_eq!(window.find(id).checked(), Some(true), "{id} selected");
                assert_ne!(window.find(id).disabled(), Some(true), "{id} enabled");
            }
            for (id, ..) in expected {
                window.click(id, cx);
                window.render_frame(cx);
            }
        })
        .expect("render framing rows test");
        assert_eq!(
            *commands.borrow(),
            vec![
                PlayerCommand::CycleVideoAspect,
                PlayerCommand::CycleVideoCrop,
                PlayerCommand::CycleVideoZoom,
                PlayerCommand::CycleVideoRotation,
                PlayerCommand::CycleVideoFlip,
            ]
        );
    }

    #[cfg(feature = "vistora-tests")]
    struct RecordingTextSystem {
        recorded: Arc<Mutex<Vec<String>>>,
        inner: gpui_kit::NoopTextSystem,
    }

    #[cfg(feature = "vistora-tests")]
    impl gpui_kit::PlatformTextSystem for RecordingTextSystem {
        fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui_kit::Result<()> {
            self.inner.add_fonts(fonts)
        }

        fn all_font_names(&self) -> Vec<String> {
            self.inner.all_font_names()
        }

        fn font_id(&self, descriptor: &gpui_kit::Font) -> gpui_kit::Result<gpui_kit::FontId> {
            self.inner.font_id(descriptor)
        }

        fn font_metrics(&self, font_id: gpui_kit::FontId) -> gpui_kit::FontMetrics {
            self.inner.font_metrics(font_id)
        }

        fn typographic_bounds(
            &self,
            font_id: gpui_kit::FontId,
            glyph_id: gpui_kit::GlyphId,
        ) -> gpui_kit::Result<gpui_kit::Bounds<f32>> {
            self.inner.typographic_bounds(font_id, glyph_id)
        }

        fn advance(
            &self,
            font_id: gpui_kit::FontId,
            glyph_id: gpui_kit::GlyphId,
        ) -> gpui_kit::Result<gpui_kit::Size<f32>> {
            self.inner.advance(font_id, glyph_id)
        }

        fn glyph_for_char(&self, font_id: gpui_kit::FontId, ch: char) -> Option<gpui_kit::GlyphId> {
            self.inner.glyph_for_char(font_id, ch)
        }

        fn glyph_raster_bounds(
            &self,
            params: &gpui_kit::RenderGlyphParams,
        ) -> gpui_kit::Result<gpui_kit::Bounds<gpui_kit::DevicePixels>> {
            self.inner.glyph_raster_bounds(params)
        }

        fn rasterize_glyph(
            &self,
            params: &gpui_kit::RenderGlyphParams,
            raster_bounds: gpui_kit::Bounds<gpui_kit::DevicePixels>,
        ) -> gpui_kit::Result<(gpui_kit::Size<gpui_kit::DevicePixels>, Vec<u8>)> {
            self.inner.rasterize_glyph(params, raster_bounds)
        }

        fn layout_line(
            &self,
            text: &str,
            font_size: gpui_kit::Pixels,
            runs: &[gpui_kit::FontRun],
        ) -> gpui_kit::LineLayout {
            self.recorded
                .lock()
                .expect("recorded text lock poisoned")
                .push(text.to_string());
            self.inner.layout_line(text, font_size, runs)
        }

        fn recommended_rendering_mode(
            &self,
            font_id: gpui_kit::FontId,
            font_size: gpui_kit::Pixels,
        ) -> gpui_kit::TextRenderingMode {
            self.inner.recommended_rendering_mode(font_id, font_size)
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[test]
    fn gpui_video_framing_rows_paint_icons_labels_and_aria_labels() {
        let painted_icons = Rc::new(RefCell::new(Vec::<String>::new()));
        let recorded_text = Arc::new(Mutex::new(Vec::new()));
        let resolver_icons = Rc::clone(&painted_icons);
        let mut cx = gpui_kit::TestAppContext::build_with_text_system(
            gpui_kit::TestDispatcher::new(0),
            Some("gpui_video_framing_rows_paint_icons_labels_and_aria_labels"),
            Arc::new(RecordingTextSystem {
                recorded: Arc::clone(&recorded_text),
                inner: gpui_kit::NoopTextSystem::new(),
            }),
        );
        cx.update(|app| {
            gpui_kit::init(app);
            crate::theme::apply(app);
            set_icon_resolver(app, move |path, _| {
                resolver_icons.borrow_mut().push(path.to_string());
                None
            });
        });
        let commands = Rc::new(RefCell::new(Vec::new()));
        let view_commands = Rc::clone(&commands);
        let video = framing_video();
        let handle = cx.open_window(Size::new(px(600.), px(800.)), |window, cx| {
            let view = cx.new(|_| FramingRowsHarness {
                video,
                can_embed: true,
                commands: view_commands,
            });
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.set_view_retention(false);
            window.render_frame(cx);
            window.render_frame(cx);
            let painted = painted_icons.borrow();
            for icon in [
                IconName::MonitorPlay,
                IconName::Square,
                IconName::Maximize,
                IconName::RotateCw,
                IconName::SlidersHorizontal,
            ] {
                let path = icon.path().to_string();
                assert!(
                    painted.iter().any(|painted_path| painted_path == &path),
                    "framing row icon {path} was not painted; painted icons: {painted:?}"
                );
            }
            let painted_text = recorded_text
                .lock()
                .expect("recorded text lock poisoned")
                .clone();
            for label in [
                "Aspect ratio",
                "Crop",
                "Zoom",
                "Rotate",
                "Flip / mirror",
            ] {
                assert!(
                    painted_text.iter().any(|text| text == label),
                    "visible framing label {label:?} was not laid out; painted texts: {painted_text:?}"
                );
            }
            for (id, aria_label) in [
                ("player-video-aspect", "Aspect ratio"),
                ("player-video-crop", "Crop"),
                ("player-video-zoom", "Zoom"),
                ("player-video-rotation", "Rotate"),
                ("player-video-flip", "Flip or mirror"),
            ] {
                assert_eq!(window.find(id).label(), Some(aria_label), "{id} aria label");
            }
        })
        .expect("render framing rows test");
        cx.run_until_parked();
        cx.quit();
        cx.run_until_parked();
    }
}
