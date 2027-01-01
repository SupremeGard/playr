use super::render::DecodeMode;
use super::rotation::{Rotation as NativeRotation, RotationMechanism, RotationPlan};
use crate::services::playback::player_preferences::{
    AspectRatio, CropPreset, DeinterlaceMode, FlipMode, Rotation, VideoAdjustments, ZoomMode,
    validate_filter_chain,
};

pub(crate) const HIGH_QUALITY_SCALE_SCALER: &str = "ewa_lanczossharp";
pub(crate) const HIGH_QUALITY_DSCALE_SCALER: &str = "mitchell";
pub(crate) const HIGH_QUALITY_CSCALE_SCALER: &str = "ewa_lanczossharp";

const MPV_EQUALIZER_MIN: f64 = -100.0;
const MPV_EQUALIZER_MAX: f64 = 100.0;
const MPV_EQUALIZER_NEUTRAL: f64 = 0.0;
const VIDEO_GAMMA_MIN: f32 = 0.1;
const VIDEO_GAMMA_NEUTRAL: f32 = 1.0;
const VIDEO_GAMMA_MAX: f32 = 3.0;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VideoPlanAttempt {
    pub(crate) primary: VideoAdjustPlan,
    pub(crate) fallback: Option<VideoAdjustPlan>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum VideoPlanOutcome {
    Applied {
        plan: VideoAdjustPlan,
        decode_mode: DecodeMode,
        used_fallback: bool,
    },
    RolledBack {
        decode_mode: DecodeMode,
        restored: bool,
    },
}

pub(crate) struct VideoPlanCallbacks<D, F> {
    set_decode: D,
    set_filters: F,
}

impl<D, F> VideoPlanCallbacks<D, F> {
    #[must_use]
    pub(crate) const fn new(set_decode: D, set_filters: F) -> Self {
        Self {
            set_decode,
            set_filters,
        }
    }
}

pub(crate) fn reconcile_video_plan<D, F>(
    base_decode: DecodeMode,
    active_decode: DecodeMode,
    previous_plan: Option<&VideoAdjustPlan>,
    attempt: &VideoPlanAttempt,
    callbacks: &mut VideoPlanCallbacks<D, F>,
) -> VideoPlanOutcome
where
    D: FnMut(DecodeMode) -> bool,
    F: FnMut(&str) -> bool,
{
    let mut active = active_decode;
    if try_video_plan(base_decode, &mut active, &attempt.primary, callbacks) {
        return VideoPlanOutcome::Applied {
            plan: attempt.primary.clone(),
            decode_mode: active,
            used_fallback: false,
        };
    }
    if let Some(fallback) = &attempt.fallback
        && try_video_plan(base_decode, &mut active, fallback, callbacks)
    {
        return VideoPlanOutcome::Applied {
            plan: fallback.clone(),
            decode_mode: active,
            used_fallback: true,
        };
    }
    let mut restored = true;
    if active != active_decode {
        if (callbacks.set_decode)(active_decode) {
            active = active_decode;
        } else {
            restored = false;
        }
    }
    let previous_filters = previous_plan
        .and_then(|plan| plan.filter_chain.as_deref())
        .unwrap_or("");
    if !(callbacks.set_filters)(previous_filters) {
        restored = false;
    }
    VideoPlanOutcome::RolledBack {
        decode_mode: active,
        restored,
    }
}

#[cfg(test)]
pub(crate) fn reconcile_video_plan_attempt<D, F>(
    base_decode: DecodeMode,
    active_decode: DecodeMode,
    previous_plan: Option<&VideoAdjustPlan>,
    attempt: &VideoPlanAttempt,
    set_decode: D,
    set_filters: F,
) -> VideoPlanOutcome
where
    D: FnMut(DecodeMode) -> bool,
    F: FnMut(&str) -> bool,
{
    let mut callbacks = VideoPlanCallbacks::new(set_decode, set_filters);
    reconcile_video_plan(
        base_decode,
        active_decode,
        previous_plan,
        attempt,
        &mut callbacks,
    )
}

fn try_video_plan<D, F>(
    base_decode: DecodeMode,
    active_decode: &mut DecodeMode,
    plan: &VideoAdjustPlan,
    callbacks: &mut VideoPlanCallbacks<D, F>,
) -> bool
where
    D: FnMut(DecodeMode) -> bool,
    F: FnMut(&str) -> bool,
{
    let target_mode = decode_mode_for_video_plan(base_decode, plan);
    if target_mode != *active_decode {
        if !(callbacks.set_decode)(target_mode) {
            return false;
        }
        *active_decode = target_mode;
    }
    (callbacks.set_filters)(plan.filter_chain.as_deref().unwrap_or(""))
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct VideoAdjustPlan {
    pub(crate) properties: Vec<(&'static str, String)>,
    pub(crate) filter_chain: Option<String>,
    pub(crate) requires_copy_back: bool,
    pub(crate) high_quality_scaling: bool,
    pub(crate) custom_filters_rejected: bool,
}

impl VideoAdjustPlan {
    #[cfg(test)]
    #[must_use]
    pub(crate) fn property(&self, name: &str) -> Option<&str> {
        self.properties
            .iter()
            .find(|(property, _)| *property == name)
            .map(|(_, value)| value.as_str())
    }
}

#[must_use]
pub(crate) const fn decode_mode_for_video_plan(
    base: DecodeMode,
    plan: &VideoAdjustPlan,
) -> DecodeMode {
    if plan.requires_copy_back && matches!(base, DecodeMode::HardwareSafe) {
        DecodeMode::HardwareCopy
    } else {
        base
    }
}

#[must_use]
pub(crate) fn plan_video_attempt(
    adjustments: &VideoAdjustments,
    mechanism: RotationMechanism,
    metadata_rotation_degrees: Option<i64>,
    video_size: Option<(u32, u32)>,
) -> VideoPlanAttempt {
    let adjustments = adjustments.sanitized();
    let primary = plan_sanitized(
        &adjustments,
        mechanism,
        metadata_rotation_degrees,
        video_size,
    );
    let fallback = (!adjustments.custom_filters.is_empty() && !primary.custom_filters_rejected)
        .then(|| {
            let mut without_custom = adjustments.clone();
            without_custom.custom_filters.clear();
            let mut plan = plan_sanitized(
                &without_custom,
                mechanism,
                metadata_rotation_degrees,
                video_size,
            );
            plan.custom_filters_rejected = true;
            plan
        });
    VideoPlanAttempt { primary, fallback }
}

#[cfg(test)]
#[must_use]
pub(crate) fn plan_video_adjustments(
    adjustments: &VideoAdjustments,
    mechanism: RotationMechanism,
    metadata_rotation_degrees: Option<i64>,
    video_size: Option<(u32, u32)>,
) -> VideoAdjustPlan {
    plan_sanitized(
        &adjustments.sanitized(),
        mechanism,
        metadata_rotation_degrees,
        video_size,
    )
}

fn plan_sanitized(
    adjustments: &VideoAdjustments,
    mechanism: RotationMechanism,
    metadata_rotation_degrees: Option<i64>,
    video_size: Option<(u32, u32)>,
) -> VideoAdjustPlan {
    let rotation = RotationPlan::new(
        metadata_rotation_degrees,
        native_user_rotation(adjustments.rotation),
    );
    let (zoom, unscaled, panscan) = zoom_properties(adjustments.zoom, adjustments.crop);
    let crop = video_crop_property(adjustments, mechanism, video_size);
    let deinterlace = deinterlace_property(adjustments.deinterlace);
    let mut properties: Vec<(&'static str, String)> = Vec::new();
    if mechanism == RotationMechanism::VideoRotateProperty {
        properties.push((
            "video-rotate",
            rotation.user_video_rotate_property_value().to_string(),
        ));
    }
    properties.extend([
        (
            "video-aspect-override",
            aspect_override_value(adjustments.aspect).to_string(),
        ),
        ("video-crop", crop),
        ("video-zoom", zoom.to_string()),
        ("video-unscaled", unscaled.to_string()),
        ("panscan", panscan.to_string()),
        (
            "video-pan-x",
            format_mpv_number(f64::from(adjustments.pan_x)),
        ),
        (
            "video-pan-y",
            format_mpv_number(f64::from(adjustments.pan_y)),
        ),
        ("video-align-x", "0".to_string()),
        ("video-align-y", "0".to_string()),
        (
            "brightness",
            format_mpv_number(brightness_to_mpv(adjustments.brightness)),
        ),
        (
            "contrast",
            format_mpv_number(contrast_to_mpv(adjustments.contrast)),
        ),
        (
            "saturation",
            format_mpv_number(saturation_to_mpv(adjustments.saturation)),
        ),
        ("gamma", format_mpv_number(gamma_to_mpv(adjustments.gamma))),
        ("hue", format_mpv_number(hue_to_mpv(adjustments.hue))),
        ("deinterlace", deinterlace.to_string()),
    ]);

    let BuiltFilterChain {
        chain: filter_chain,
        custom_filters_rejected,
    } = build_filter_chain(adjustments, mechanism, rotation);
    let deinterlace_active = !matches!(adjustments.deinterlace, DeinterlaceMode::Off);
    let requires_copy_back = filter_chain.is_some() || deinterlace_active;

    if adjustments.high_quality_scaling {
        properties.extend([
            ("scale", HIGH_QUALITY_SCALE_SCALER.to_string()),
            ("dscale", HIGH_QUALITY_DSCALE_SCALER.to_string()),
            ("cscale", HIGH_QUALITY_CSCALE_SCALER.to_string()),
        ]);
    }

    VideoAdjustPlan {
        properties,
        filter_chain,
        requires_copy_back,
        high_quality_scaling: adjustments.high_quality_scaling,
        custom_filters_rejected,
    }
}

struct BuiltFilterChain {
    chain: Option<String>,
    custom_filters_rejected: bool,
}

fn build_filter_chain(
    adjustments: &VideoAdjustments,
    mechanism: RotationMechanism,
    rotation: RotationPlan,
) -> BuiltFilterChain {
    let mut filter_parts: Vec<String> = Vec::new();
    if mechanism == RotationMechanism::TransposeFilter
        && let Some(rotation_filter) = rotation.filter_string()
    {
        filter_parts.push(rotation_filter.to_string());
    }
    match adjustments.flip {
        FlipMode::None => {}
        FlipMode::Horizontal => filter_parts.push("hflip".to_string()),
        FlipMode::Vertical => filter_parts.push("vflip".to_string()),
        FlipMode::Both => {
            filter_parts.push("hflip".to_string());
            filter_parts.push("vflip".to_string());
        }
    }
    match adjustments.deinterlace {
        DeinterlaceMode::Off | DeinterlaceMode::Auto => {}
        DeinterlaceMode::Yadif => filter_parts.push("yadif".to_string()),
        DeinterlaceMode::Bwdif => filter_parts.push("bwdif".to_string()),
    }
    let mut custom_filters_rejected = false;
    if !adjustments.custom_filters.is_empty() {
        match validate_filter_chain(&adjustments.custom_filters) {
            Ok(()) => filter_parts.push(adjustments.custom_filters.clone()),
            Err(error) => {
                custom_filters_rejected = true;
                tracing::warn!(
                    %error,
                    "native custom video filters rejected before applying"
                );
            }
        }
    }
    BuiltFilterChain {
        chain: (!filter_parts.is_empty()).then(|| filter_parts.join(",")),
        custom_filters_rejected,
    }
}

fn video_crop_property(
    adjustments: &VideoAdjustments,
    mechanism: RotationMechanism,
    video_size: Option<(u32, u32)>,
) -> String {
    let ratio = match adjustments.crop {
        CropPreset::Standard16x9 => (16, 9),
        CropPreset::Standard4x3 => (4, 3),
        CropPreset::Wide21x9 => (21, 9),
        CropPreset::Square => (1, 1),
        CropPreset::Off | CropPreset::Fill => return String::new(),
    };
    match (mechanism, video_size) {
        (RotationMechanism::VideoRotateProperty, _) => {
            crop_ratio_value(adjustments.crop).to_string()
        }
        (RotationMechanism::TransposeFilter, Some((width, height))) => {
            centered_crop_rect(width, height, ratio).unwrap_or_default()
        }
        (RotationMechanism::TransposeFilter, None) => String::new(),
    }
}

const fn native_user_rotation(rotation: Rotation) -> NativeRotation {
    match rotation {
        Rotation::None => NativeRotation::None,
        Rotation::Clockwise90 => NativeRotation::Clockwise90,
        Rotation::Clockwise180 => NativeRotation::HalfTurn,
        Rotation::Clockwise270 => NativeRotation::Clockwise270,
    }
}

const fn aspect_override_value(aspect: AspectRatio) -> &'static str {
    match aspect {
        AspectRatio::Auto => "no",
        AspectRatio::Standard16x9 => "16:9",
        AspectRatio::Standard4x3 => "4:3",
        AspectRatio::Wide21x9 => "21:9",
        AspectRatio::Square => "1:1",
    }
}

const fn crop_ratio_value(crop: CropPreset) -> &'static str {
    match crop {
        CropPreset::Standard16x9 => "16:9",
        CropPreset::Standard4x3 => "4:3",
        CropPreset::Wide21x9 => "21:9",
        CropPreset::Square => "1:1",
        CropPreset::Off | CropPreset::Fill => "",
    }
}

const fn zoom_properties(
    zoom: ZoomMode,
    crop: CropPreset,
) -> (&'static str, &'static str, &'static str) {
    let fill_crop = matches!(crop, CropPreset::Fill);
    match zoom {
        ZoomMode::Fit => ("0", "no", if fill_crop { "1" } else { "0" }),
        ZoomMode::Fill => ("0", "no", "1"),
        ZoomMode::Half => ("-1", "yes", "0"),
        ZoomMode::Native => ("0", "yes", "0"),
        ZoomMode::Double => ("1", "yes", "0"),
    }
}

const fn deinterlace_property(deinterlace: DeinterlaceMode) -> &'static str {
    match deinterlace {
        DeinterlaceMode::Auto => "auto",
        DeinterlaceMode::Off | DeinterlaceMode::Yadif | DeinterlaceMode::Bwdif => "no",
    }
}

fn map_to_mpv_equalizer(value: f64, min: f64, max: f64, neutral: f64) -> f64 {
    let (input_span, mpv_span) = if value >= neutral {
        (max - neutral, MPV_EQUALIZER_MAX - MPV_EQUALIZER_NEUTRAL)
    } else {
        (neutral - min, MPV_EQUALIZER_NEUTRAL - MPV_EQUALIZER_MIN)
    };
    MPV_EQUALIZER_NEUTRAL + (value - neutral) / input_span * mpv_span
}

fn brightness_to_mpv(value: f32) -> f64 {
    map_to_mpv_equalizer(f64::from(value.clamp(-1.0, 1.0)), -1.0, 1.0, 0.0)
}

fn contrast_to_mpv(value: f32) -> f64 {
    map_to_mpv_equalizer(f64::from(value.clamp(0.0, 2.0)), 0.0, 2.0, 1.0)
}

fn saturation_to_mpv(value: f32) -> f64 {
    map_to_mpv_equalizer(f64::from(value.clamp(0.0, 2.0)), 0.0, 2.0, 1.0)
}

fn gamma_to_mpv(value: f32) -> f64 {
    map_to_mpv_equalizer(
        f64::from(value.clamp(VIDEO_GAMMA_MIN, VIDEO_GAMMA_MAX)),
        f64::from(VIDEO_GAMMA_MIN),
        f64::from(VIDEO_GAMMA_MAX),
        f64::from(VIDEO_GAMMA_NEUTRAL),
    )
}

fn hue_to_mpv(value: f32) -> f64 {
    map_to_mpv_equalizer(f64::from(value.clamp(-180.0, 180.0)), -180.0, 180.0, 0.0)
}

fn format_mpv_number(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let rounded = (value * 10_000.0).round() / 10_000.0;
    if rounded == 0.0 {
        "0".to_string()
    } else {
        let mut text = format!("{rounded:.4}");
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        text
    }
}

fn centered_crop_rect(width: u32, height: u32, ratio: (u32, u32)) -> Option<String> {
    if width < 2 || height < 2 {
        return None;
    }
    let ratio_w = u64::from(ratio.0);
    let ratio_h = u64::from(ratio.1);
    let (crop_width, crop_height) = if u64::from(width) * ratio_h > u64::from(height) * ratio_w {
        let crop_width = u32::try_from(u64::from(height) * ratio_w / ratio_h).unwrap_or(width);
        (crop_width.clamp(1, width), height)
    } else {
        let crop_height = u32::try_from(u64::from(width) * ratio_h / ratio_w).unwrap_or(height);
        (width, crop_height.clamp(1, height))
    };
    let offset_x = (width - crop_width) / 2;
    let offset_y = (height - crop_height) / 2;
    Some(format!("{crop_width}x{crop_height}+{offset_x}+{offset_y}"))
}
