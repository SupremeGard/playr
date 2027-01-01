use super::*;

fn full_media_info() -> MediaInfo {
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
        media_info: full_media_info(),
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Info);
    state
}

#[test]
fn info_menu_requires_capability_and_emits_grouped_rows() {
    let mut state = PlayerUiState::new("Sintel");
    assert!(!state.media_info_available);
    state.toggle_menu(PlayerMenu::Info);
    assert_eq!(state.active_menu, None);
    state.toggle_menu(PlayerMenu::Options);
    state.toggle_menu(PlayerMenu::Info);
    assert_eq!(
        state.active_menu,
        Some(PlayerMenu::Options),
        "unavailable info panel leaves the current menu alone"
    );
    state.active_menu = Some(PlayerMenu::Info);
    assert_eq!(state.active_menu_model(), None);
    assert_eq!(state.active_menu_payload(), None);

    let mut state = info_menu_state();
    assert!(state.is_menu_open(PlayerMenu::Info));
    let model = state.active_menu_model().expect("info menu model");
    assert_eq!(model.kind, PlayerMenuKind::Info);
    assert!(model.media_info_available);
    let info = model.info.as_ref().expect("info rows in model");
    assert_eq!(
        info.groups
            .iter()
            .map(|group| group.title)
            .collect::<Vec<_>>(),
        vec!["Media", "Video", "Audio", "Stream health"]
    );
    assert_eq!(
        info.groups[0].rows[0].aria_label,
        "Container: matroska,webm"
    );
    let json = state.active_menu_payload().expect("info menu payload");
    let value: serde_json::Value = serde_json::from_str(&json).expect("info menu json");
    assert_eq!(value["kind"], "info");
    assert_eq!(value["media_info_available"], true);
    assert_eq!(value["info"]["groups"][0]["title"], "Media");
    assert_eq!(value["info"]["groups"][0]["rows"][0]["id"], "container");
    assert_eq!(
        value["info"]["groups"][0]["rows"][0]["value"],
        "matroska,webm"
    );
    assert_eq!(
        value["info"]["groups"][3]["rows"][0]["value"],
        "2 output · 1 decoder"
    );
    assert!(
        value.get("position").is_none() && value.get("position_secs").is_none(),
        "position is not sent in the info payload"
    );

    state.toggle_menu(PlayerMenu::Options);
    assert!(state.is_menu_open(PlayerMenu::Options));
    assert!(!state.is_menu_open(PlayerMenu::Info));
    let options = state.active_menu_model().expect("options model");
    assert_eq!(options.info, None);
    state.toggle_menu(PlayerMenu::Info);
    assert!(state.is_menu_open(PlayerMenu::Info));
    state.toggle_menu(PlayerMenu::Info);
    assert!(!state.is_menu_open(PlayerMenu::Info));
}

#[test]
fn info_menu_updates_rows_when_live_media_info_changes() {
    let mut state = info_menu_state();
    let rows = |state: &PlayerUiState| -> Vec<(String, String)> {
        state
            .active_menu_model()
            .expect("info model")
            .info
            .expect("info rows")
            .groups
            .into_iter()
            .flat_map(|group| group.rows)
            .map(|row| (row.id.to_string(), row.value))
            .collect()
    };
    let before = rows(&state);
    assert!(before.contains(&("container".to_string(), "matroska,webm".to_string())));
    assert!(before.contains(&("file_size".to_string(), "4 GB".to_string())));
    assert!(before.contains(&(
        "buffered".to_string(),
        "8 s · waiting for cache".to_string()
    )));

    state.media_info = MediaInfo {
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
    let after = rows(&state);
    assert!(after.contains(&("container".to_string(), "mp4".to_string())));
    assert!(after.contains(&("file_size".to_string(), "1 MB".to_string())));
    assert!(after.contains(&("frame_rate".to_string(), "30 fps".to_string())));
    assert!(after.contains(&("dropped_frames".to_string(), "0 output".to_string())));
    assert!(after.contains(&("buffered".to_string(), "4 s".to_string())));
    assert!(after.contains(&("av_sync".to_string(), "+4 ms".to_string())));
    assert!(
        !after.iter().any(|(id, _)| id == "hardware_decode"
            || id == "audio_codec"
            || id == "channel_layout"),
        "fields missing from the new source are omitted: {after:?}"
    );
    let payload = state.active_menu_payload().expect("updated info payload");
    let value: serde_json::Value = serde_json::from_str(&payload).expect("updated info json");
    assert_eq!(value["info"]["groups"][0]["rows"][0]["value"], "mp4");
    assert!(
        !payload.contains("matroska"),
        "old media values do not leak into the new menu model"
    );
}

#[test]
fn info_menu_empty_state_model_and_missing_capability_fallback() {
    let mut state = PlayerUiState {
        media_info_available: true,
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Info);
    let model = state.active_menu_model().expect("empty info model");
    assert_eq!(model.kind, PlayerMenuKind::Info);
    let info = model.info.as_ref().expect("empty info groups");
    assert!(info.is_empty());
    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("empty info payload"))
            .expect("empty info json");
    assert_eq!(value["kind"], "info");
    assert_eq!(value["info"]["groups"].as_array().map(Vec::len), Some(0));

    let mut fallback = PlayerUiState::new("Sintel");
    fallback.toggle_menu(PlayerMenu::Info);
    assert_eq!(
        fallback.active_menu, None,
        "WebView capability fallback keeps info hidden and does not open it"
    );
    assert!(!fallback.is_menu_open(PlayerMenu::Info));
    assert_eq!(fallback.active_menu_model(), None);
    assert_eq!(fallback.active_menu_payload(), None);
}
