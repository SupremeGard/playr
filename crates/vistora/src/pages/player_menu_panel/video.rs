use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::Input;
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Role, Styled as _, div, rems};

use crate::pages::player::PlayerHandler;
use crate::state::player_ui_state::{
    CUSTOM_VIDEO_FILTERS_INVALID_NOTE, PlayerCommand, PlayerMenuModel, PlayerMenuVideo,
    VIDEO_BRIGHTNESS_STEP, VIDEO_CONTRAST_STEP, VIDEO_GAMMA_STEP, VIDEO_HUE_STEP, VIDEO_PAN_STEP,
    VIDEO_SATURATION_STEP, VideoAdjustControl,
};

use super::style;
use super::{
    ActionRowSpec, HeaderSpec, IconButtonSpec, MenuNoteSpec, MenuNoteTone, MenuPlacement,
    action_row, icon_button, menu_icon, menu_note_box, panel_header, panel_root, row_label_text,
    section_label, separator, static_row, value_text,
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
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, selected, cx),
        value_text(value_id, value.to_string(), selected, cx),
    ];
    action_row(
        ActionRowSpec {
            id: id.into(),
            aria_label: aria_label.to_string(),
            command,
            selected,
            toggle: true,
            enabled: model.can_embed,
            on_command,
        },
        children,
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
    let children = vec![
        menu_icon(icon, cx.theme().muted_foreground),
        row_label_text(label, false, cx),
        value_text(value_id, value.to_string(), false, cx),
        icon_button(
            IconButtonSpec {
                id: decrement_id.into(),
                icon: IconName::Minus,
                aria_label: decrement_label,
                command: PlayerCommand::AdjustVideo(control, -step),
                enabled: model.can_embed,
                on_command,
            },
            cx,
        ),
        icon_button(
            IconButtonSpec {
                id: increment_id.into(),
                icon: IconName::Plus,
                aria_label: increment_label,
                command: PlayerCommand::AdjustVideo(control, step),
                enabled: model.can_embed,
                on_command,
            },
            cx,
        ),
    ];
    static_row(row_id, aria_label.to_string(), children, cx)
}

pub(super) fn video_panel(
    model: &PlayerMenuModel,
    on_command: &PlayerHandler,
    placement: MenuPlacement,
    filter_input: Option<&gpui_kit::Entity<gpui_kit::component::input::InputState>>,
    cx: &App,
) -> AnyElement {
    let mut children = vec![panel_header(
        HeaderSpec {
            title: "Video adjustments",
            icon: IconName::Clapperboard,
            meta: None,
            close_id: "player-video-close",
            close_label: "Close video adjustments",
            on_command,
        },
        cx,
    )];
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
        return panel_root(
            "player-video-panel",
            "Video adjustments",
            placement,
            children,
            cx,
        );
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
    panel_root(
        "player-video-panel",
        "Video adjustments",
        placement,
        children,
        cx,
    )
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
    let high_quality_children = vec![
        menu_icon(IconName::Maximize, cx.theme().muted_foreground),
        row_label_text("High-quality scaling", video.high_quality_scaling, cx),
        value_text(
            "player-video-high-quality-value",
            video.high_quality_label.clone(),
            video.high_quality_scaling,
            cx,
        ),
    ];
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
        action_row(
            ActionRowSpec {
                id: "player-video-high-quality".into(),
                aria_label: "High-quality scaling".to_string(),
                command: PlayerCommand::ToggleVideoHighQualityScaling,
                selected: video.high_quality_scaling,
                toggle: true,
                enabled: model.can_embed,
                on_command,
            },
            high_quality_children,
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
        children.push(
            v_flex()
                .flex_shrink_0()
                .w_full()
                .min_w_0()
                .gap(rems(style::MENU_FOOTNOTE_GAP_REMS))
                .px(rems(style::MENU_SECTION_SIDE_REMS))
                .pt(rems(style::MENU_SECTION_TOP_REMS))
                .child(
                    div()
                        .text_size(rems(style::MENU_SMALL_TEXT_REMS))
                        .font_semibold()
                        .text_color(cx.theme().muted_foreground)
                        .child("FFmpeg filters"),
                )
                .child(
                    Input::new(input)
                        .id("player-video-filters-input")
                        .aria_label("Custom video filters"),
                )
                .into_any_element(),
        );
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
