use super::*;

#[test]
fn audio_delay_steps_snaps_clamps_and_formats() {
    assert_eq!(next_audio_delay(0.0, AUDIO_DELAY_STEP_SECS), 0.05);
    assert_eq!(next_audio_delay(0.05, AUDIO_DELAY_STEP_SECS), 0.1);
    assert_eq!(next_audio_delay(0.1, -AUDIO_DELAY_STEP_SECS), 0.05);
    assert_eq!(next_audio_delay(0.024, 0.0), 0.0);
    assert_eq!(next_audio_delay(0.026, 0.0), 0.05);
    assert_eq!(next_audio_delay(10.0, AUDIO_DELAY_STEP_SECS), 10.0);
    assert_eq!(next_audio_delay(-10.0, -AUDIO_DELAY_STEP_SECS), -10.0);
    assert_eq!(next_audio_delay(9.99, 5.0), 10.0);
    assert_eq!(next_audio_delay(-9.99, -5.0), -10.0);
    assert_eq!(next_audio_delay(f64::NAN, 0.05), 0.05);
    assert_eq!(next_audio_delay(1.0, f64::INFINITY), 1.0);
    assert_eq!(sanitize_audio_delay(f64::INFINITY), 0.0);
    assert_eq!(format_audio_delay(0.0), "0.00s");
    assert_eq!(format_audio_delay(0.05), "+0.05s");
    assert_eq!(format_audio_delay(-1.25), "-1.25s");
    assert_eq!(format_audio_delay(99.0), "+10.00s");
}

#[test]
fn audio_delay_defaults_zero_on_new_state() {
    let state = PlayerUiState::new("Sintel");
    assert_eq!(state.audio_delay_secs, 0.0);
    assert_eq!(state.audio_note, None);
    assert!(!state.audio_device_picker_open);
    assert_eq!(state.audio_observed, AudioObserved::default());
    assert_eq!(state.audio_capabilities, AudioCapabilities::default());
}

#[test]
fn richer_audio_track_labels_include_language_title_codec_and_external_marker() {
    let embedded = PlayerTrack {
        language: Some("eng".to_string()),
        title: Some("Commentary".to_string()),
        codec: Some("ac3".to_string()),
        ..PlayerTrack::default()
    };
    assert_eq!(
        audio_track_descriptor(&embedded, 0),
        ("eng · Commentary".to_string(), "ac3 · Embedded".to_string())
    );

    let external = PlayerTrack {
        language: Some("fr".to_string()),
        title: Some("Director".to_string()),
        codec: Some("aac".to_string()),
        external_path: Some("/tmp/director.aac".to_string()),
        ..PlayerTrack::default()
    };
    assert_eq!(
        audio_track_descriptor(&external, 1),
        ("fr · Director".to_string(), "aac · External".to_string())
    );

    let duplicate_language = PlayerTrack {
        language: Some("eng".to_string()),
        title: Some("ENG".to_string()),
        ..PlayerTrack::default()
    };
    assert_eq!(
        audio_track_descriptor(&duplicate_language, 2),
        ("eng".to_string(), "Embedded".to_string())
    );

    let bare = PlayerTrack {
        external_path: Some("/tmp/track.dts".to_string()),
        ..PlayerTrack::default()
    };
    assert_eq!(
        audio_track_descriptor(&bare, 3),
        ("Audio 4".to_string(), "External".to_string())
    );
    assert_eq!(
        audio_track_aria_label("eng · Commentary", "ac3 · Embedded"),
        "eng · Commentary · ac3 · Embedded"
    );
    assert_eq!(audio_track_aria_label("Audio 1", ""), "Audio 1");
}

#[test]
fn audio_track_descriptor_trims_blank_fields_and_falls_back_by_index() {
    let blank = PlayerTrack {
        language: Some("   ".to_string()),
        title: Some(String::new()),
        codec: Some(" \t ".to_string()),
        ..PlayerTrack::default()
    };
    assert_eq!(
        audio_track_descriptor(&blank, 0),
        ("Audio 1".to_string(), "Embedded".to_string())
    );

    let title_only = PlayerTrack {
        language: Some("  ".to_string()),
        title: Some("  Commentary  ".to_string()),
        ..PlayerTrack::default()
    };
    assert_eq!(
        audio_track_descriptor(&title_only, 4),
        ("Commentary".to_string(), "Embedded".to_string())
    );

    let trimmed_duplicate = PlayerTrack {
        language: Some("  eng  ".to_string()),
        title: Some(" ENG ".to_string()),
        codec: Some("  eac3  ".to_string()),
        external_path: Some("/tmp/track.eac3".to_string()),
        ..PlayerTrack::default()
    };
    assert_eq!(
        audio_track_descriptor(&trimmed_duplicate, 1),
        ("eng".to_string(), "eac3 · External".to_string())
    );

    let language_only = PlayerTrack {
        language: Some("jpn".to_string()),
        ..PlayerTrack::default()
    };
    assert_eq!(
        audio_track_descriptor(&language_only, 2),
        ("jpn".to_string(), "Embedded".to_string())
    );
}

#[test]
fn volume_ceiling_sanitizes_cycles_and_formats() {
    for (input, expected) in [
        (0, 100),
        (100, 100),
        (125, 100),
        (126, 150),
        (150, 150),
        (175, 150),
        (176, 200),
        (200, 200),
        (999, 200),
    ] {
        assert_eq!(
            sanitize_volume_ceiling(input),
            expected,
            "volume ceiling {input}"
        );
    }
    assert_eq!(next_volume_ceiling(100), 150);
    assert_eq!(next_volume_ceiling(150), 200);
    assert_eq!(next_volume_ceiling(200), 100);
    assert_eq!(format_volume_ceiling(150), "150%");
}

#[test]
fn replay_gain_channel_and_passthrough_labels_and_properties_map() {
    assert_eq!(replay_gain_mpv_value(ReplayGainMode::Off), "no");
    assert_eq!(replay_gain_mpv_value(ReplayGainMode::Track), "track");
    assert_eq!(replay_gain_mpv_value(ReplayGainMode::Album), "album");
    assert_eq!(replay_gain_label(ReplayGainMode::Album), "Album");
    assert_eq!(
        next_replay_gain_mode(ReplayGainMode::Off),
        ReplayGainMode::Track
    );
    assert_eq!(
        next_replay_gain_mode(ReplayGainMode::Track),
        ReplayGainMode::Album
    );
    assert_eq!(
        next_replay_gain_mode(ReplayGainMode::Album),
        ReplayGainMode::Off
    );

    assert_eq!(
        audio_channel_layout_mpv_value(AudioChannelLayout::Auto),
        "auto"
    );
    assert_eq!(
        audio_channel_layout_mpv_value(AudioChannelLayout::Mono),
        "mono"
    );
    assert_eq!(
        audio_channel_layout_mpv_value(AudioChannelLayout::Stereo),
        "stereo"
    );
    assert_eq!(
        audio_channel_layout_mpv_value(AudioChannelLayout::Surround51),
        "5.1"
    );
    assert_eq!(
        audio_channel_layout_mpv_value(AudioChannelLayout::Surround71),
        "7.1"
    );
    assert_eq!(
        next_audio_channel_layout(AudioChannelLayout::Surround71),
        AudioChannelLayout::Auto
    );
    assert_eq!(
        audio_channel_layout_label(AudioChannelLayout::Surround51),
        "5.1"
    );

    assert_eq!(audio_passthrough_mpv_value(AudioPassthrough::Off), "");
    assert_eq!(audio_passthrough_mpv_value(AudioPassthrough::Ac3), "ac3");
    assert_eq!(
        audio_passthrough_mpv_value(AudioPassthrough::Ac3Dts),
        "ac3,dts"
    );
    assert_eq!(
        audio_passthrough_mpv_value(AudioPassthrough::All),
        "ac3,eac3,dts,dts-hd,truehd"
    );
    assert_eq!(
        audio_passthrough_label(AudioPassthrough::Ac3Dts),
        "AC3 + DTS"
    );
    assert_eq!(
        next_audio_passthrough(AudioPassthrough::All),
        AudioPassthrough::Off
    );
}

#[test]
fn output_device_names_normalize_and_label_auto_and_device_descriptions() {
    assert_eq!(
        AudioOutputDeviceSelection::from_raw("  "),
        AudioOutputDeviceSelection::Auto
    );
    assert_eq!(
        AudioOutputDeviceSelection::from_raw("auto"),
        AudioOutputDeviceSelection::Auto
    );
    assert_eq!(
        AudioOutputDeviceSelection::from_raw("  AUTO "),
        AudioOutputDeviceSelection::Auto
    );
    assert_eq!(
        AudioOutputDeviceSelection::from_raw(" pulse.alsa "),
        AudioOutputDeviceSelection::Named("pulse.alsa".to_string())
    );
    assert_eq!(
        AudioOutputDeviceSelection::Named(" auto ".to_string()).sanitized(),
        AudioOutputDeviceSelection::Auto
    );
    assert_eq!(
        audio_device_mpv_value(&AudioOutputDeviceSelection::Auto),
        "auto"
    );
    assert_eq!(
        audio_device_mpv_value(&AudioOutputDeviceSelection::Named("pulse.alsa".to_string())),
        "pulse.alsa"
    );

    let devices = vec![
        AudioOutputDevice {
            name: "auto".to_string(),
            description: "Autoselect".to_string(),
            driver: None,
        },
        AudioOutputDevice {
            name: "pulse".to_string(),
            description: "Speakers".to_string(),
            driver: Some("pulse".to_string()),
        },
    ];
    let auto = AudioOutputDeviceSelection::Auto;
    let pulse = AudioOutputDeviceSelection::Named("pulse".to_string());
    let missing = AudioOutputDeviceSelection::Named("missing".to_string());
    let hdmi = AudioOutputDeviceSelection::Named("hdmi".to_string());
    assert_eq!(audio_output_device_label_for(&auto, Some(&devices)), "Auto");
    assert_eq!(
        audio_output_device_label_for(&pulse, Some(&devices)),
        "Speakers"
    );
    assert_eq!(
        audio_output_device_label_for(&missing, Some(&devices)),
        "missing"
    );
    assert!(audio_device_selection_available(&auto, None));
    assert!(audio_device_selection_available(&pulse, Some(&devices)));
    assert!(!audio_device_selection_available(&hdmi, Some(&devices)));
    assert!(!audio_device_selection_available(&pulse, None));
    assert_eq!(audio_output_device_label(&devices[0]), "Auto");
    assert_eq!(
        audio_output_device_label(&AudioOutputDevice {
            name: "alsa".to_string(),
            description: " ".to_string(),
            driver: None,
        }),
        "alsa"
    );
}

#[test]
fn menu_model_reports_audio_device_picker_empty_populated_and_unavailable_states() {
    let device = |name: &str, description: &str| AudioOutputDevice {
        name: name.to_string(),
        description: description.to_string(),
        driver: None,
    };
    let mut state = PlayerUiState {
        audio_capabilities: AudioCapabilities::all(),
        audio_device_picker_open: true,
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);

    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(
        model.audio_device_list_state,
        AudioDeviceListState::Unavailable
    );
    assert_eq!(
        model.audio_device_message.as_deref(),
        Some(AUDIO_DEVICE_UNAVAILABLE_MESSAGE)
    );
    assert_eq!(model.audio_device_options, Vec::new());

    state.audio_observed.devices = Some(Vec::new());
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.audio_device_list_state, AudioDeviceListState::Empty);
    assert_eq!(
        model.audio_device_message.as_deref(),
        Some(AUDIO_DEVICE_EMPTY_MESSAGE)
    );
    assert_eq!(model.audio_device_options, Vec::new());

    state.audio_observed.devices = Some(vec![
        device("auto", "Autoselect"),
        device("pulse", "Speakers"),
        device("hdmi", "HDMI"),
    ]);
    state.preferences.audio.output_device = AudioOutputDeviceSelection::Named("hdmi".to_string());
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.audio_device_list_state, AudioDeviceListState::Ready);
    assert_eq!(model.audio_device_message, None);
    assert_eq!(model.audio_device_label, "HDMI");
    assert_eq!(
        model.audio_device_options,
        vec![
            PlayerMenuAudioDevice {
                selection: AudioOutputDeviceSelection::Auto,
                label: "Auto".to_string(),
                selected: false,
            },
            PlayerMenuAudioDevice {
                selection: AudioOutputDeviceSelection::Named("pulse".to_string()),
                label: "Speakers".to_string(),
                selected: false,
            },
            PlayerMenuAudioDevice {
                selection: AudioOutputDeviceSelection::Named("hdmi".to_string()),
                label: "HDMI".to_string(),
                selected: true,
            },
        ]
    );

    state.audio_observed.device = Some(AudioOutputDeviceSelection::Named("pulse".to_string()));
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(
        model.audio_device_label, "Speakers",
        "observed active device drives the picker label"
    );
    assert!(model.audio_device_options[1].selected);

    state.audio_observed.device = None;
    state.preferences.audio.output_device = AudioOutputDeviceSelection::Auto;
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.audio_device_label, "Auto");
    assert!(model.audio_device_options[0].selected);
}

#[test]
fn menu_model_enriches_audio_rows_and_hides_unavailable_audio_controls() {
    let mut state = PlayerUiState {
        audio_track_count: 2,
        audio_active: Some(1),
        audio_delay_secs: 0.25,
        audio_capabilities: AudioCapabilities::all(),
        tracks: vec![
            PlayerTrack {
                id: TrackId(10),
                kind: TrackKind::Audio,
                language: Some("eng".to_string()),
                title: Some("Main".to_string()),
                codec: Some("aac".to_string()),
                ..PlayerTrack::default()
            },
            PlayerTrack {
                id: TrackId(11),
                kind: TrackKind::Audio,
                language: Some("eng".to_string()),
                title: Some("Commentary".to_string()),
                codec: Some("ac3".to_string()),
                external_path: Some("/tmp/commentary.ac3".to_string()),
                selected: true,
                ..PlayerTrack::default()
            },
        ],
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(
        model.audio_tracks,
        vec![
            PlayerMenuAudioTrack {
                index: 0,
                id: TrackId(10),
                label: "eng · Main".to_string(),
                detail: "aac · Embedded".to_string(),
                selected: false,
            },
            PlayerMenuAudioTrack {
                index: 1,
                id: TrackId(11),
                label: "eng · Commentary".to_string(),
                detail: "ac3 · External".to_string(),
                selected: true,
            },
        ]
    );
    assert_eq!(model.audio_delay_label, "+0.25s");
    assert!(model.audio_delay_available);
    assert!(!model.audio_delay_earlier_disabled);
    assert!(!model.audio_delay_later_disabled);
    assert!(model.audio_device_available);
    assert!(model.volume_ceiling_available);
    assert_eq!(model.volume_ceiling_label, "100%");
    assert!(model.replay_gain_available);
    assert_eq!(model.replay_gain_label, "Off");
    assert!(model.channel_layout_available);
    assert_eq!(model.channel_layout_label, "Auto");
    assert!(model.passthrough_available);
    assert_eq!(model.passthrough_label, "Off");
    assert!(model.external_audio_available);

    state.audio_delay_secs = AUDIO_DELAY_MAX_SECS;
    let model = state.active_menu_model().expect("tracks model");
    assert!(!model.audio_delay_earlier_disabled);
    assert!(model.audio_delay_later_disabled);
    state.audio_delay_secs = -AUDIO_DELAY_MAX_SECS;
    let model = state.active_menu_model().expect("tracks model");
    assert!(model.audio_delay_earlier_disabled);
    assert!(!model.audio_delay_later_disabled);

    state.audio_capabilities = AudioCapabilities::default();
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.audio_tracks, Vec::new());
    assert!(!model.audio_delay_available);
    assert!(model.audio_delay_earlier_disabled);
    assert!(model.audio_delay_later_disabled);
    assert!(!model.audio_device_available);
    assert!(!model.audio_device_picker_open);
    assert!(!model.volume_ceiling_available);
    assert!(!model.replay_gain_available);
    assert!(!model.channel_layout_available);
    assert!(!model.passthrough_available);
    assert!(!model.external_audio_available);
    assert_eq!(model.audio_label.as_deref(), Some("2/2 · Commentary · ac3"));
}

#[test]
fn audio_panel_payload_serializes_rich_audio_fields() {
    let mut state = PlayerUiState {
        audio_capabilities: AudioCapabilities::all(),
        preferences: PlayerPreferences {
            audio: AudioPreferences {
                output_device: AudioOutputDeviceSelection::Named("pulse".to_string()),
                volume_ceiling_percent: 150,
                replay_gain: ReplayGainMode::Album,
                channel_layout: AudioChannelLayout::Surround51,
                passthrough: AudioPassthrough::Ac3Dts,
            },
            ..PlayerPreferences::default()
        },
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);
    let payload: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("payload")).expect("json");
    assert_eq!(payload["audio_delay_secs"], 0.0);
    assert_eq!(payload["audio_delay_label"], "0.00s");
    assert_eq!(payload["audio_device_available"], true);
    assert_eq!(payload["audio_device_label"], "pulse");
    assert_eq!(payload["volume_ceiling_label"], "150%");
    assert_eq!(payload["replay_gain_label"], "Album");
    assert_eq!(payload["channel_layout_label"], "5.1");
    assert_eq!(payload["passthrough_label"], "AC3 + DTS");
    assert_eq!(payload["external_audio_available"], true);
    assert_eq!(payload["audio_tracks"], serde_json::json!([]));
}
