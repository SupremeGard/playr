use super::preferences::{
    AspectRatio, CropPreset, DeinterlaceMode, FlipMode, Rotation, VideoAdjustments, ZoomMode,
};
#[cfg(test)]
pub(crate) use crate::services::playback::player_preferences::VideoFilterError;
pub(crate) use crate::services::playback::player_preferences::{
    sanitize_filter_text, validate_filter_chain,
};

pub(crate) const VIDEO_PAN_STEP: f32 = 0.05;
pub(crate) const VIDEO_BRIGHTNESS_STEP: f32 = 0.1;
pub(crate) const VIDEO_CONTRAST_STEP: f32 = 0.1;
pub(crate) const VIDEO_SATURATION_STEP: f32 = 0.1;
pub(crate) const VIDEO_GAMMA_STEP: f32 = 0.1;
pub(crate) const VIDEO_HUE_STEP: f32 = 10.0;

pub(crate) const VIDEO_BRIGHTNESS_MIN: f32 = -1.0;
pub(crate) const VIDEO_BRIGHTNESS_MAX: f32 = 1.0;
pub(crate) const VIDEO_CONTRAST_MIN: f32 = 0.0;
pub(crate) const VIDEO_CONTRAST_MAX: f32 = 2.0;
pub(crate) const VIDEO_SATURATION_MIN: f32 = 0.0;
pub(crate) const VIDEO_SATURATION_MAX: f32 = 2.0;
pub(crate) const VIDEO_GAMMA_MIN: f32 = 0.1;
pub(crate) const VIDEO_GAMMA_MAX: f32 = 3.0;
pub(crate) const VIDEO_HUE_MIN: f32 = -180.0;
pub(crate) const VIDEO_HUE_MAX: f32 = 180.0;
pub(crate) const VIDEO_PAN_MIN: f32 = -1.0;
pub(crate) const VIDEO_PAN_MAX: f32 = 1.0;

pub(crate) const CUSTOM_VIDEO_FILTERS_INVALID_NOTE: &str =
    "Custom filters are invalid and are not applied.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VideoAdjustControl {
    PanX,
    PanY,
    Brightness,
    Contrast,
    Saturation,
    Gamma,
    Hue,
}

#[must_use]
pub(crate) const fn next_video_aspect(current: AspectRatio) -> AspectRatio {
    match current {
        AspectRatio::Auto => AspectRatio::Standard16x9,
        AspectRatio::Standard16x9 => AspectRatio::Standard4x3,
        AspectRatio::Standard4x3 => AspectRatio::Wide21x9,
        AspectRatio::Wide21x9 => AspectRatio::Square,
        AspectRatio::Square => AspectRatio::Auto,
    }
}

#[must_use]
pub(crate) const fn next_video_crop(current: CropPreset) -> CropPreset {
    match current {
        CropPreset::Off => CropPreset::Fill,
        CropPreset::Fill => CropPreset::Standard16x9,
        CropPreset::Standard16x9 => CropPreset::Standard4x3,
        CropPreset::Standard4x3 => CropPreset::Wide21x9,
        CropPreset::Wide21x9 => CropPreset::Square,
        CropPreset::Square => CropPreset::Off,
    }
}

#[must_use]
pub(crate) const fn next_video_zoom(current: ZoomMode) -> ZoomMode {
    match current {
        ZoomMode::Fit => ZoomMode::Fill,
        ZoomMode::Fill => ZoomMode::Half,
        ZoomMode::Half => ZoomMode::Native,
        ZoomMode::Native => ZoomMode::Double,
        ZoomMode::Double => ZoomMode::Fit,
    }
}

#[must_use]
pub(crate) const fn next_video_rotation(current: Rotation) -> Rotation {
    match current {
        Rotation::None => Rotation::Clockwise90,
        Rotation::Clockwise90 => Rotation::Clockwise180,
        Rotation::Clockwise180 => Rotation::Clockwise270,
        Rotation::Clockwise270 => Rotation::None,
    }
}

#[must_use]
pub(crate) const fn next_video_flip(current: FlipMode) -> FlipMode {
    match current {
        FlipMode::None => FlipMode::Horizontal,
        FlipMode::Horizontal => FlipMode::Vertical,
        FlipMode::Vertical => FlipMode::Both,
        FlipMode::Both => FlipMode::None,
    }
}

#[must_use]
pub(crate) const fn next_video_deinterlace(current: DeinterlaceMode) -> DeinterlaceMode {
    match current {
        DeinterlaceMode::Off => DeinterlaceMode::Auto,
        DeinterlaceMode::Auto => DeinterlaceMode::Yadif,
        DeinterlaceMode::Yadif => DeinterlaceMode::Bwdif,
        DeinterlaceMode::Bwdif => DeinterlaceMode::Off,
    }
}

#[must_use]
pub(crate) const fn video_aspect_label(aspect: AspectRatio) -> &'static str {
    match aspect {
        AspectRatio::Auto => "Auto",
        AspectRatio::Standard16x9 => "16:9",
        AspectRatio::Standard4x3 => "4:3",
        AspectRatio::Wide21x9 => "21:9",
        AspectRatio::Square => "1:1",
    }
}

#[must_use]
pub(crate) const fn video_crop_label(crop: CropPreset) -> &'static str {
    match crop {
        CropPreset::Off => "Off",
        CropPreset::Fill => "Fill",
        CropPreset::Standard16x9 => "16:9",
        CropPreset::Standard4x3 => "4:3",
        CropPreset::Wide21x9 => "21:9",
        CropPreset::Square => "1:1",
    }
}

#[must_use]
pub(crate) const fn video_zoom_label(zoom: ZoomMode) -> &'static str {
    match zoom {
        ZoomMode::Fit => "Fit",
        ZoomMode::Fill => "Fill",
        ZoomMode::Half => "1:2",
        ZoomMode::Native => "1:1",
        ZoomMode::Double => "2:1",
    }
}

#[must_use]
pub(crate) const fn video_rotation_label(rotation: Rotation) -> &'static str {
    match rotation {
        Rotation::None => "None",
        Rotation::Clockwise90 => "90°",
        Rotation::Clockwise180 => "180°",
        Rotation::Clockwise270 => "270°",
    }
}

#[must_use]
pub(crate) const fn video_flip_label(flip: FlipMode) -> &'static str {
    match flip {
        FlipMode::None => "None",
        FlipMode::Horizontal => "Horizontal",
        FlipMode::Vertical => "Vertical",
        FlipMode::Both => "Both",
    }
}

#[must_use]
pub(crate) const fn video_deinterlace_label(deinterlace: DeinterlaceMode) -> &'static str {
    match deinterlace {
        DeinterlaceMode::Off => "Off",
        DeinterlaceMode::Auto => "Auto",
        DeinterlaceMode::Yadif => "Yadif",
        DeinterlaceMode::Bwdif => "Bwdif",
    }
}

#[must_use]
pub(crate) const fn video_aspect_is_default(aspect: AspectRatio) -> bool {
    matches!(aspect, AspectRatio::Auto)
}

#[must_use]
pub(crate) const fn video_crop_is_default(crop: CropPreset) -> bool {
    matches!(crop, CropPreset::Off)
}

#[must_use]
pub(crate) const fn video_zoom_is_default(zoom: ZoomMode) -> bool {
    matches!(zoom, ZoomMode::Fit)
}

#[must_use]
pub(crate) const fn video_rotation_is_default(rotation: Rotation) -> bool {
    matches!(rotation, Rotation::None)
}

#[must_use]
pub(crate) const fn video_flip_is_default(flip: FlipMode) -> bool {
    matches!(flip, FlipMode::None)
}

#[must_use]
pub(crate) const fn video_deinterlace_is_default(deinterlace: DeinterlaceMode) -> bool {
    matches!(deinterlace, DeinterlaceMode::Off)
}

#[must_use]
pub(crate) fn step_video_value(current: f32, delta: f32, min: f32, max: f32, fallback: f32) -> f32 {
    let base = if current.is_finite() {
        current
    } else {
        fallback
    };
    let step = if delta.is_finite() { delta } else { 0.0 };
    let next = ((base + step).clamp(min, max) * 10_000.0).round() / 10_000.0;
    if next == 0.0 { 0.0 } else { next }
}

#[must_use]
pub(crate) fn step_video_pan(current: f32, delta: f32) -> f32 {
    step_video_value(current, delta, VIDEO_PAN_MIN, VIDEO_PAN_MAX, 0.0)
}

#[must_use]
pub(crate) fn step_video_brightness(current: f32, delta: f32) -> f32 {
    step_video_value(
        current,
        delta,
        VIDEO_BRIGHTNESS_MIN,
        VIDEO_BRIGHTNESS_MAX,
        0.0,
    )
}

#[must_use]
pub(crate) fn step_video_contrast(current: f32, delta: f32) -> f32 {
    step_video_value(current, delta, VIDEO_CONTRAST_MIN, VIDEO_CONTRAST_MAX, 1.0)
}

#[must_use]
pub(crate) fn step_video_saturation(current: f32, delta: f32) -> f32 {
    step_video_value(
        current,
        delta,
        VIDEO_SATURATION_MIN,
        VIDEO_SATURATION_MAX,
        1.0,
    )
}

#[must_use]
pub(crate) fn step_video_gamma(current: f32, delta: f32) -> f32 {
    step_video_value(current, delta, VIDEO_GAMMA_MIN, VIDEO_GAMMA_MAX, 1.0)
}

#[must_use]
pub(crate) fn step_video_hue(current: f32, delta: f32) -> f32 {
    step_video_value(current, delta, VIDEO_HUE_MIN, VIDEO_HUE_MAX, 0.0)
}

pub(crate) fn adjust_video_control(
    adjustments: &mut VideoAdjustments,
    control: VideoAdjustControl,
    delta: f32,
) {
    match control {
        VideoAdjustControl::PanX => {
            adjustments.pan_x = step_video_pan(adjustments.pan_x, delta);
        }
        VideoAdjustControl::PanY => {
            adjustments.pan_y = step_video_pan(adjustments.pan_y, delta);
        }
        VideoAdjustControl::Brightness => {
            adjustments.brightness = step_video_brightness(adjustments.brightness, delta);
        }
        VideoAdjustControl::Contrast => {
            adjustments.contrast = step_video_contrast(adjustments.contrast, delta);
        }
        VideoAdjustControl::Saturation => {
            adjustments.saturation = step_video_saturation(adjustments.saturation, delta);
        }
        VideoAdjustControl::Gamma => {
            adjustments.gamma = step_video_gamma(adjustments.gamma, delta);
        }
        VideoAdjustControl::Hue => {
            adjustments.hue = step_video_hue(adjustments.hue, delta);
        }
    }
}

#[must_use]
pub(crate) fn format_video_pan(value: f32) -> String {
    let value = if value.is_finite() {
        (value.clamp(VIDEO_PAN_MIN, VIDEO_PAN_MAX) * 100.0).round() / 100.0
    } else {
        0.0
    };
    if value == 0.0 {
        "0.00".to_string()
    } else {
        format!("{value:+.2}")
    }
}

#[must_use]
pub(crate) fn format_video_brightness(value: f32) -> String {
    let value = if value.is_finite() {
        value.clamp(VIDEO_BRIGHTNESS_MIN, VIDEO_BRIGHTNESS_MAX)
    } else {
        0.0
    };
    let percent = (value * 100.0).round();
    if percent == 0.0 {
        "0%".to_string()
    } else {
        format!("{percent:+.0}%")
    }
}

#[must_use]
pub(crate) fn format_video_contrast(value: f32) -> String {
    format_video_percent(value, VIDEO_CONTRAST_MIN, VIDEO_CONTRAST_MAX, 1.0)
}

#[must_use]
pub(crate) fn format_video_saturation(value: f32) -> String {
    format_video_percent(value, VIDEO_SATURATION_MIN, VIDEO_SATURATION_MAX, 1.0)
}

fn format_video_percent(value: f32, min: f32, max: f32, fallback: f32) -> String {
    let value = if value.is_finite() { value } else { fallback };
    format!("{:.0}%", value.clamp(min, max) * 100.0)
}

#[must_use]
pub(crate) fn format_video_gamma(value: f32) -> String {
    let value = if value.is_finite() {
        value.clamp(VIDEO_GAMMA_MIN, VIDEO_GAMMA_MAX)
    } else {
        1.0
    };
    format!("{value:.2}")
}

#[must_use]
pub(crate) fn format_video_hue(value: f32) -> String {
    let value = if value.is_finite() {
        value.clamp(VIDEO_HUE_MIN, VIDEO_HUE_MAX)
    } else {
        0.0
    };
    let degrees = value.round();
    if degrees == 0.0 {
        "0°".to_string()
    } else {
        format!("{degrees:+.0}°")
    }
}

#[must_use]
pub(crate) fn sanitize_custom_video_filters(value: &str) -> String {
    sanitize_filter_text(value)
}

#[must_use]
pub(crate) fn custom_video_filters_valid(value: &str) -> bool {
    validate_filter_chain(value).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycles_cover_every_video_adjust_choice() {
        let mut aspect = AspectRatio::Auto;
        for _ in 0..5 {
            aspect = next_video_aspect(aspect);
        }
        assert_eq!(aspect, AspectRatio::Auto);
        let mut crop = CropPreset::Off;
        for _ in 0..6 {
            crop = next_video_crop(crop);
        }
        assert_eq!(crop, CropPreset::Off);
        let mut zoom = ZoomMode::Fit;
        for _ in 0..5 {
            zoom = next_video_zoom(zoom);
        }
        assert_eq!(zoom, ZoomMode::Fit);
        let mut rotation = Rotation::None;
        for _ in 0..4 {
            rotation = next_video_rotation(rotation);
        }
        assert_eq!(rotation, Rotation::None);
        let mut flip = FlipMode::None;
        for _ in 0..4 {
            flip = next_video_flip(flip);
        }
        assert_eq!(flip, FlipMode::None);
        let mut deinterlace = DeinterlaceMode::Off;
        for _ in 0..4 {
            deinterlace = next_video_deinterlace(deinterlace);
        }
        assert_eq!(deinterlace, DeinterlaceMode::Off);
    }

    #[test]
    fn labels_and_formatters_cover_defaults_and_extremes() {
        assert_eq!(video_aspect_label(AspectRatio::Auto), "Auto");
        assert_eq!(video_aspect_label(AspectRatio::Square), "1:1");
        assert_eq!(video_crop_label(CropPreset::Wide21x9), "21:9");
        assert_eq!(video_zoom_label(ZoomMode::Half), "1:2");
        assert_eq!(video_zoom_label(ZoomMode::Native), "1:1");
        assert_eq!(video_zoom_label(ZoomMode::Double), "2:1");
        assert_eq!(video_rotation_label(Rotation::Clockwise270), "270°");
        assert_eq!(video_flip_label(FlipMode::Both), "Both");
        assert_eq!(video_deinterlace_label(DeinterlaceMode::Bwdif), "Bwdif");

        assert_eq!(format_video_pan(0.0), "0.00");
        assert_eq!(format_video_pan(0.05), "+0.05");
        assert_eq!(format_video_pan(-1.5), "-1.00");
        assert_eq!(format_video_pan(f32::NAN), "0.00");
        assert_eq!(format_video_brightness(0.0), "0%");
        assert_eq!(format_video_brightness(0.5), "+50%");
        assert_eq!(format_video_brightness(-0.25), "-25%");
        assert_eq!(format_video_brightness(f32::NAN), "0%");
        assert_eq!(format_video_contrast(1.0), "100%");
        assert_eq!(format_video_contrast(2.0), "200%");
        assert_eq!(format_video_contrast(f32::NAN), "100%");
        assert_eq!(format_video_saturation(0.0), "0%");
        assert_eq!(format_video_gamma(1.0), "1.00");
        assert_eq!(format_video_gamma(3.5), "3.00");
        assert_eq!(format_video_gamma(f32::NAN), "1.00");
        assert_eq!(format_video_hue(0.0), "0°");
        assert_eq!(format_video_hue(15.0), "+15°");
        assert_eq!(format_video_hue(-999.0), "-180°");
        assert_eq!(format_video_hue(f32::NAN), "0°");
    }

    #[test]
    fn stepping_clamps_to_ranges_and_snaps_float_drift() {
        assert_eq!(step_video_value(f32::NAN, 0.1, 0.0, 2.0, 1.0), 1.1);
        assert_eq!(step_video_pan(0.95, 0.05), 1.0);
        assert_eq!(step_video_pan(-0.95, -0.05), -1.0);
        assert_eq!(step_video_pan(f32::INFINITY, 0.05), 0.05);
        assert_eq!(step_video_brightness(0.9, 0.1), 1.0);
        assert_eq!(step_video_contrast(0.0, -0.1), 0.0);
        assert_eq!(step_video_saturation(1.9, 0.1), 2.0);
        assert_eq!(step_video_gamma(0.1, -0.1), 0.1);
        assert_eq!(step_video_hue(175.0, 10.0), 180.0);
        assert_eq!(step_video_hue(-175.0, -10.0), -180.0);
        assert_eq!(step_video_contrast(1.0, 0.1), 1.1);
        assert_eq!(step_video_contrast(1.1, 0.1), 1.2);

        let mut adjustments = VideoAdjustments::default();
        adjust_video_control(&mut adjustments, VideoAdjustControl::PanX, 0.05);
        adjust_video_control(&mut adjustments, VideoAdjustControl::PanY, -0.05);
        adjust_video_control(&mut adjustments, VideoAdjustControl::Brightness, 0.1);
        adjust_video_control(&mut adjustments, VideoAdjustControl::Contrast, 0.1);
        adjust_video_control(&mut adjustments, VideoAdjustControl::Saturation, -0.1);
        adjust_video_control(&mut adjustments, VideoAdjustControl::Gamma, 0.1);
        adjust_video_control(&mut adjustments, VideoAdjustControl::Hue, 10.0);
        assert_eq!(adjustments.pan_x, 0.05);
        assert_eq!(adjustments.pan_y, -0.05);
        assert_eq!(adjustments.brightness, 0.1);
        assert_eq!(adjustments.contrast, 1.1);
        assert_eq!(adjustments.saturation, 0.9);
        assert_eq!(adjustments.gamma, 1.1);
        assert_eq!(adjustments.hue, 10.0);
    }

    #[test]
    fn filter_helpers_sanitize_and_validate() {
        assert_eq!(
            sanitize_custom_video_filters("  hflip\r\n\tvflip  "),
            "hflip vflip"
        );
        assert!(custom_video_filters_valid("hflip,vflip"));
        assert!(!custom_video_filters_valid("hflip;quit"));
        assert_eq!(
            validate_filter_chain("movie=/tmp/a"),
            Err(VideoFilterError::ForbiddenFilter)
        );
        assert!(
            VideoFilterError::ForbiddenFilter
                .message()
                .contains("not allowed")
        );
    }
}
