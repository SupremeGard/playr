use super::*;

#[test]
fn video_adjustments_menu_model_maps_labels_toggles_and_reset() {
    let adjustments = VideoAdjustments {
        aspect: AspectRatio::Standard16x9,
        crop: CropPreset::Wide21x9,
        zoom: ZoomMode::Double,
        rotation: Rotation::Clockwise90,
        flip: FlipMode::Both,
        deinterlace: DeinterlaceMode::Yadif,
        brightness: 0.5,
        contrast: 1.2,
        saturation: 0.8,
        gamma: 1.25,
        hue: -30.0,
        pan_x: 0.25,
        pan_y: -0.5,
        high_quality_scaling: true,
        custom_filters: "hflip, vflip".to_string(),
    };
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
        video_note: Some("Custom filters were not applied: bad.".to_string()),
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Video);
    let model = state.active_menu_model().expect("video menu model");
    assert_eq!(model.kind, PlayerMenuKind::Video);
    assert!(model.video_adjust_available);
    let video = model.video.as_ref().expect("video section");
    assert_eq!(video.aspect_label, "16:9");
    assert!(video.aspect_selected);
    assert_eq!(video.crop_label, "21:9");
    assert!(video.crop_selected);
    assert_eq!(video.zoom_label, "2:1");
    assert!(video.zoom_selected);
    assert_eq!(video.rotation_label, "90°");
    assert!(video.rotation_selected);
    assert_eq!(video.flip_label, "Both");
    assert!(video.flip_selected);
    assert_eq!(video.deinterlace_label, "Yadif");
    assert!(video.deinterlace_selected);
    assert_eq!(video.pan_x_label, "+0.25");
    assert_eq!(video.pan_y_label, "-0.50");
    assert_eq!(video.brightness_label, "+50%");
    assert_eq!(video.contrast_label, "120%");
    assert_eq!(video.saturation_label, "80%");
    assert_eq!(video.gamma_label, "1.25");
    assert_eq!(video.hue_label, "-30°");
    assert!(video.high_quality_scaling);
    assert_eq!(video.high_quality_label, "On");
    assert_eq!(video.custom_filters, "hflip, vflip");
    assert!(video.custom_filters_valid);
    assert!(video.reset_enabled);
    assert_eq!(
        video.note.as_deref(),
        Some("Custom filters were not applied: bad.")
    );

    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("video menu payload"))
            .expect("video menu json");
    assert_eq!(value["kind"], "video");
    assert_eq!(value["video_adjust_available"], true);
    assert_eq!(value["video"]["aspect_label"], "16:9");
    assert_eq!(value["video"]["brightness_label"], "+50%");
    assert_eq!(value["video"]["reset_enabled"], true);
    assert_eq!(value["video"]["custom_filters_valid"], true);

    state.session_overrides.video = Some(VideoAdjustments::default());
    state.video_note = None;
    let model = state.active_menu_model().expect("neutral video menu model");
    let video = model.video.as_ref().expect("video section");
    assert_eq!(video.aspect_label, "Auto");
    assert!(!video.aspect_selected);
    assert_eq!(video.crop_label, "Off");
    assert_eq!(video.zoom_label, "Fit");
    assert_eq!(video.rotation_label, "None");
    assert_eq!(video.flip_label, "None");
    assert_eq!(video.deinterlace_label, "Off");
    assert_eq!(video.pan_x_label, "0.00");
    assert_eq!(video.pan_y_label, "0.00");
    assert_eq!(video.brightness_label, "0%");
    assert_eq!(video.contrast_label, "100%");
    assert_eq!(video.saturation_label, "100%");
    assert_eq!(video.gamma_label, "1.00");
    assert_eq!(video.hue_label, "0°");
    assert!(!video.high_quality_scaling);
    assert_eq!(video.high_quality_label, "Off");
    assert!(video.custom_filters_valid);
    assert!(!video.reset_enabled);
    assert_eq!(video.note, None);
}

#[test]
fn video_adjustments_menu_is_hidden_when_capability_is_unavailable() {
    let mut state = PlayerUiState::new("Sintel");
    assert!(!state.video_adjust_available);
    state.toggle_menu(PlayerMenu::Video);
    assert!(!state.is_menu_open(PlayerMenu::Video));
    assert_eq!(state.active_menu, None);

    state.active_menu = Some(PlayerMenu::Video);
    assert_eq!(state.active_menu_model(), None);
    assert_eq!(state.active_menu_payload(), None);

    state.video_adjust_available = true;
    state.active_menu = None;
    state.toggle_menu(PlayerMenu::Video);
    assert!(state.is_menu_open(PlayerMenu::Video));
    let model = state.active_menu_model().expect("video model");
    assert_eq!(model.kind, PlayerMenuKind::Video);
    assert!(model.video_adjust_available);
    let video = model.video.as_ref().expect("video section");
    assert!(video.custom_filters_valid);
    assert_eq!(video.custom_filters, "");

    state.toggle_menu(PlayerMenu::Options);
    assert!(state.is_menu_open(PlayerMenu::Options));
    assert!(!state.is_menu_open(PlayerMenu::Video));
    let model = state.active_menu_model().expect("options model");
    assert_eq!(model.video, None);
}

#[test]
fn video_adjustments_payload_marks_invalid_custom_filters() {
    let mut state = PlayerUiState {
        video_adjust_available: true,
        session_overrides: PlayerSessionOverrides {
            video: Some(VideoAdjustments {
                custom_filters: "hflip;quit".to_string(),
                ..VideoAdjustments::default()
            }),
            ..PlayerSessionOverrides::default()
        },
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Video);
    let model = state.active_menu_model().expect("video model");
    let video = model.video.as_ref().expect("video section");
    assert!(!video.custom_filters_valid);
    assert!(
        video.reset_enabled,
        "invalid custom text still counts as a change"
    );
    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("video payload"))
            .expect("video json");
    assert_eq!(value["video"]["custom_filters_valid"], false);
}
