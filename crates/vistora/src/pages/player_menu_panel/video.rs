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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoFramingKind {
    Aspect,
    Crop,
    Zoom,
    Rotation,
    Flip,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VideoFramingRow {
    kind: VideoFramingKind,
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    value_id: &'static str,
    icon: IconName,
}

const VIDEO_FRAMING_ROWS: [VideoFramingRow; 5] = [
    VideoFramingRow {
        kind: VideoFramingKind::Aspect,
        id: "player-video-aspect",
        label: "Aspect ratio",
        aria_label: "Aspect ratio",
        value_id: "player-video-aspect-value",
        icon: IconName::MonitorPlay,
    },
    VideoFramingRow {
        kind: VideoFramingKind::Crop,
        id: "player-video-crop",
        label: "Crop",
        aria_label: "Crop",
        value_id: "player-video-crop-value",
        icon: IconName::Square,
    },
    VideoFramingRow {
        kind: VideoFramingKind::Zoom,
        id: "player-video-zoom",
        label: "Zoom",
        aria_label: "Zoom",
        value_id: "player-video-zoom-value",
        icon: IconName::Maximize,
    },
    VideoFramingRow {
        kind: VideoFramingKind::Rotation,
        id: "player-video-rotation",
        label: "Rotate",
        aria_label: "Rotate",
        value_id: "player-video-rotation-value",
        icon: IconName::RotateCw,
    },
    VideoFramingRow {
        kind: VideoFramingKind::Flip,
        id: "player-video-flip",
        label: "Flip / mirror",
        aria_label: "Flip or mirror",
        value_id: "player-video-flip-value",
        icon: IconName::SlidersHorizontal,
    },
];

impl VideoFramingRow {
    fn value<'a>(&self, video: &'a PlayerMenuVideo) -> &'a str {
        match self.kind {
            VideoFramingKind::Aspect => &video.aspect_label,
            VideoFramingKind::Crop => &video.crop_label,
            VideoFramingKind::Zoom => &video.zoom_label,
            VideoFramingKind::Rotation => &video.rotation_label,
            VideoFramingKind::Flip => &video.flip_label,
        }
    }

    const fn selected(&self, video: &PlayerMenuVideo) -> bool {
        match self.kind {
            VideoFramingKind::Aspect => video.aspect_selected,
            VideoFramingKind::Crop => video.crop_selected,
            VideoFramingKind::Zoom => video.zoom_selected,
            VideoFramingKind::Rotation => video.rotation_selected,
            VideoFramingKind::Flip => video.flip_selected,
        }
    }

    const fn command(&self) -> PlayerCommand {
        match self.kind {
            VideoFramingKind::Aspect => PlayerCommand::CycleVideoAspect,
            VideoFramingKind::Crop => PlayerCommand::CycleVideoCrop,
            VideoFramingKind::Zoom => PlayerCommand::CycleVideoZoom,
            VideoFramingKind::Rotation => PlayerCommand::CycleVideoRotation,
            VideoFramingKind::Flip => PlayerCommand::CycleVideoFlip,
        }
    }

    fn choice_spec<'a>(&self, video: &'a PlayerMenuVideo) -> VideoChoiceSpec<'a> {
        VideoChoiceSpec {
            id: self.id,
            label: self.label,
            aria_label: self.aria_label,
            value_id: self.value_id,
            value: self.value(video),
            selected: self.selected(video),
            icon: self.icon,
            command: self.command(),
        }
    }
}

fn video_framing_rows(
    video: &PlayerMenuVideo,
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    cx: &App,
) -> Vec<AnyElement> {
    let mut children = vec![section_label("Framing", cx)];
    for row in &VIDEO_FRAMING_ROWS {
        children.push(video_choice_row(
            row.choice_spec(video),
            model,
            on_command,
            cx,
        ));
    }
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
    use std::cell::RefCell;
    #[cfg(feature = "vistora-tests")]
    use std::rc::Rc;

    #[cfg(feature = "vistora-tests")]
    use gpui_kit::base::Root;
    #[cfg(feature = "vistora-tests")]
    use gpui_kit::test::TestWindowExt as _;
    #[cfg(feature = "vistora-tests")]
    use gpui_kit::{AppContext as _, Context, IntoElement, Render, Size, px};

    use crate::services::playback::player_preferences::VideoAdjustments;
    #[cfg(feature = "vistora-tests")]
    use crate::state::player_ui_state::PlayerMenuModel;
    use crate::state::player_ui_state::{
        AspectRatio, CropPreset, FlipMode, PlayerMenuVideo, Rotation, ZoomMode,
    };

    use super::*;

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
    fn framing_rows_pin_labels_values_and_commands() {
        let video = framing_video();
        let specs: Vec<_> = VIDEO_FRAMING_ROWS
            .iter()
            .map(|row| row.choice_spec(&video))
            .collect();
        let expected = [
            (
                "player-video-aspect",
                "Aspect ratio",
                "Aspect ratio",
                "player-video-aspect-value",
                "16:9",
                IconName::MonitorPlay,
                PlayerCommand::CycleVideoAspect,
            ),
            (
                "player-video-crop",
                "Crop",
                "Crop",
                "player-video-crop-value",
                "4:3",
                IconName::Square,
                PlayerCommand::CycleVideoCrop,
            ),
            (
                "player-video-zoom",
                "Zoom",
                "Zoom",
                "player-video-zoom-value",
                "2:1",
                IconName::Maximize,
                PlayerCommand::CycleVideoZoom,
            ),
            (
                "player-video-rotation",
                "Rotate",
                "Rotate",
                "player-video-rotation-value",
                "90°",
                IconName::RotateCw,
                PlayerCommand::CycleVideoRotation,
            ),
            (
                "player-video-flip",
                "Flip / mirror",
                "Flip or mirror",
                "player-video-flip-value",
                "Horizontal",
                IconName::SlidersHorizontal,
                PlayerCommand::CycleVideoFlip,
            ),
        ];
        assert_eq!(specs.len(), expected.len());
        for (spec, (id, label, aria_label, value_id, value, icon, command)) in
            specs.iter().zip(expected)
        {
            assert_eq!(spec.id, id, "{id} row id");
            assert_eq!(spec.label, label, "{id} visible label");
            assert_eq!(spec.aria_label, aria_label, "{id} aria label");
            assert_eq!(spec.value_id, value_id, "{id} value id");
            assert_eq!(spec.value, value, "{id} current value");
            assert!(spec.selected, "{id} selected");
            assert_eq!(spec.icon, icon, "{id} icon");
            assert_eq!(spec.command, command, "{id} command");
        }
    }

    #[test]
    fn framing_rows_clear_selection_at_defaults() {
        let video = PlayerMenuVideo::from_adjustments(&VideoAdjustments::default(), None);
        let values: Vec<_> = VIDEO_FRAMING_ROWS
            .iter()
            .map(|row| row.value(&video))
            .collect();
        assert_eq!(values, ["Auto", "Off", "Fit", "None", "None"]);
        assert!(
            VIDEO_FRAMING_ROWS.iter().all(|row| !row.selected(&video)),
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
}
