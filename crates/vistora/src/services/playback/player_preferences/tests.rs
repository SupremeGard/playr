use super::*;
use serde_json::json;

#[test]
fn capture_preferences_defaults_sanitize_and_roundtrip() {
    use crate::services::playback::capture::ScreenshotFormat;

    let defaults = PlayerPreferences::default();
    assert_eq!(defaults.capture, CapturePreferences::default());
    let custom = PlayerPreferences {
        capture: CapturePreferences {
            format: ScreenshotFormat::Jpeg,
            screenshots_folder: Some("  /shots\u{0007}\n ".to_string()),
            recordings_folder: Some("   ".to_string()),
            include_subtitles: false,
            show_buttons: false,
        },
        ..PlayerPreferences::default()
    };
    let value = custom.to_json_value();
    assert_eq!(value["capture"]["format"], "jpeg");
    assert_eq!(value["capture"]["screenshots_folder"], "/shots");
    assert_eq!(
        value["capture"]["recordings_folder"],
        serde_json::Value::Null
    );
    assert_eq!(value["capture"]["include_subtitles"], false);
    assert_eq!(value["capture"]["show_buttons"], false);
    assert_eq!(
        PlayerPreferences::from_json_value(Some(&value)),
        custom.sanitized()
    );

    let legacy = PlayerPreferences::from_json_value(Some(&json!({
        "capture": { "format": "webp" }
    })));
    assert_eq!(legacy.capture, CapturePreferences::default());
    let partial = PlayerPreferences::from_json_value(Some(&json!({
        "capture": { "format": "jpeg", "include_subtitles": false }
    })));
    assert_eq!(partial.capture.format, ScreenshotFormat::Jpeg);
    assert!(!partial.capture.include_subtitles);
    assert!(partial.capture.show_buttons);
}

#[test]
fn defaults_are_flat_and_neutral() {
    let defaults = PlayerPreferences::default();
    assert_eq!(defaults.video.aspect, AspectRatio::Auto);
    assert_eq!(defaults.video.zoom, ZoomMode::Fit);
    assert_eq!(defaults.video.brightness, 0.0);
    assert_eq!(defaults.video.contrast, 1.0);
    assert_eq!(defaults.video.saturation, 1.0);
    assert_eq!(defaults.video.gamma, 1.0);
    assert_eq!(defaults.video.hue, 0.0);
    assert_eq!(defaults.video.pan_x, 0.0);
    assert_eq!(defaults.video.pan_y, 0.0);
    assert!(!defaults.video.high_quality_scaling);
    assert_eq!(defaults.subtitle_style.size_percent, 100);
    assert_eq!(defaults.subtitle_style.position, SubtitlePosition::Bottom);
    assert_eq!(defaults.subtitle_style.ass_override, AssOverride::Scale);
    assert!(defaults.subtitle_style.embedded_fonts);
    assert_eq!(defaults.audio_effects.equalizer.bands_db, [0.0; 10]);
    assert!(!defaults.audio_effects.equalizer.headroom);
    assert_eq!(defaults.audio_effects.equalizer.saved_presets, Vec::new());
    assert!(defaults.audio_effects.pitch_correction);
    assert_eq!(defaults.audio_effects.stereo_mode, StereoMode::Stereo);
    assert_eq!(defaults.playback.repeat, RepeatMode::Off);
    assert!(!defaults.playback.exact_seek);
    assert_eq!(defaults.playback.seek_step_secs, 10);
    assert_eq!(
        defaults.audio.output_device,
        AudioOutputDeviceSelection::Auto
    );
    assert_eq!(defaults.audio.volume_ceiling_percent, 100);
    assert_eq!(defaults.audio.replay_gain, ReplayGainMode::Off);
    assert_eq!(defaults.audio.channel_layout, AudioChannelLayout::Auto);
    assert_eq!(defaults.audio.passthrough, AudioPassthrough::Off);
    assert_eq!(defaults, defaults.sanitized());
}

#[test]
fn audio_preferences_sanitize_and_roundtrip_with_legacy_defaults() {
    let raw = PlayerPreferences {
        audio: AudioPreferences {
            output_device: AudioOutputDeviceSelection::Named("  auto\n ".to_string()),
            volume_ceiling_percent: 999,
            replay_gain: ReplayGainMode::Album,
            channel_layout: AudioChannelLayout::Surround71,
            passthrough: AudioPassthrough::Ac3Dts,
        },
        ..PlayerPreferences::default()
    }
    .sanitized();
    assert_eq!(
        raw.audio.output_device,
        AudioOutputDeviceSelection::Auto,
        "sanitized auto names normalize to Auto"
    );
    assert_eq!(raw.audio.volume_ceiling_percent, 200);
    assert_eq!(raw.audio.replay_gain, ReplayGainMode::Album);
    assert_eq!(raw.audio.channel_layout, AudioChannelLayout::Surround71);
    assert_eq!(raw.audio.passthrough, AudioPassthrough::Ac3Dts);

    let custom = PlayerPreferences {
        audio: AudioPreferences {
            output_device: AudioOutputDeviceSelection::Named("pulse.alsa".to_string()),
            volume_ceiling_percent: 150,
            replay_gain: ReplayGainMode::Track,
            channel_layout: AudioChannelLayout::Stereo,
            passthrough: AudioPassthrough::Ac3,
        },
        ..PlayerPreferences::default()
    };
    let value = custom.to_json_value();
    assert_eq!(value["audio"]["output_device"], "pulse.alsa");
    assert_eq!(value["audio"]["volume_ceiling_percent"], 150);
    assert_eq!(value["audio"]["replay_gain"], "track");
    assert_eq!(value["audio"]["channel_layout"], "stereo");
    assert_eq!(value["audio"]["passthrough"], "ac3");
    assert_eq!(PlayerPreferences::from_json_value(Some(&value)), custom);
    assert_eq!(
        PlayerPreferences::default().to_json_value()["audio"]["output_device"],
        "auto"
    );
    for legacy_auto in ["", "auto", " AUTO "] {
        let parsed = PlayerPreferences::from_json_value(Some(&serde_json::json!({
            "audio": { "output_device": legacy_auto }
        })));
        assert_eq!(parsed.audio.output_device, AudioOutputDeviceSelection::Auto);
    }
    let trimmed_named = PlayerPreferences::from_json_value(Some(&serde_json::json!({
        "audio": { "output_device": "  pulse.alsa  " }
    })));
    assert_eq!(
        trimmed_named.audio.output_device,
        AudioOutputDeviceSelection::Named("pulse.alsa".to_string())
    );

    let legacy = PlayerPreferences::from_json_value(Some(&serde_json::json!({
        "video": { "brightness": 0.1 }
    })));
    assert_eq!(legacy.audio, AudioPreferences::default());
    assert_eq!(legacy.video.brightness, 0.1);

    let malformed = PlayerPreferences::from_json_value(Some(&serde_json::json!({
        "audio": "not-an-object"
    })));
    assert_eq!(malformed.audio, AudioPreferences::default());

    let partial = PlayerPreferences::from_json_value(Some(&serde_json::json!({
        "audio": { "volume_ceiling_percent": 140 }
    })));
    assert_eq!(partial.audio.volume_ceiling_percent, 150);
    assert_eq!(partial.audio.replay_gain, ReplayGainMode::Off);
}

#[test]
fn sanitize_clamps_ranges_and_text() {
    let raw = PlayerPreferences {
        video: VideoAdjustments {
            brightness: 9.0,
            contrast: f32::NAN,
            saturation: -2.0,
            gamma: f32::INFINITY,
            hue: -999.0,
            pan_x: 4.0,
            pan_y: f32::NAN,
            high_quality_scaling: true,
            custom_filters: "  scale=2\r\n\tcrop=1:1  ".to_string(),
            ..VideoAdjustments::default()
        },
        subtitle_style: SubtitleStyle {
            font_family: "  Fira\u{0000}Sans\n ".to_string(),
            size_percent: 900,
            outline_px: 99.0,
            shadow_px: -4.0,
            codepage: Some("  UTF-8\n ".to_string()),
            ..SubtitleStyle::default()
        },
        audio: AudioPreferences::default(),
        audio_effects: AudioEffects {
            equalizer: Equalizer {
                enabled: true,
                preamp_db: -99.0,
                bands_db: [99.0, -99.0, f32::NAN, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                ..Equalizer::default()
            },
            stereo_widen: 3.0,
            crossfeed: f32::NAN,
            pitch_semitones: 20.0,
            custom_filters: "  volume=2 ".to_string(),
            ..AudioEffects::default()
        },
        playback: PlaybackExtras {
            seek_step_secs: 12,
            ..PlaybackExtras::default()
        },
        capture: CapturePreferences::default(),
    }
    .sanitized();
    assert_eq!(raw.video.brightness, 1.0);
    assert_eq!(raw.video.contrast, 1.0);
    assert_eq!(raw.video.saturation, 0.0);
    assert_eq!(raw.video.gamma, 1.0);
    assert_eq!(raw.video.hue, -180.0);
    assert_eq!(raw.video.pan_x, 1.0);
    assert_eq!(raw.video.pan_y, 0.0);
    assert!(raw.video.high_quality_scaling);
    assert_eq!(raw.video.custom_filters, "scale=2 crop=1:1");
    assert_eq!(raw.subtitle_style.font_family, "FiraSans");
    assert_eq!(raw.subtitle_style.size_percent, 300);
    assert_eq!(raw.subtitle_style.outline_px, 8.0);
    assert_eq!(raw.subtitle_style.shadow_px, 0.0);
    assert_eq!(raw.subtitle_style.codepage.as_deref(), Some("UTF-8"));
    assert_eq!(raw.audio_effects.equalizer.preamp_db, -12.0);
    assert_eq!(raw.audio_effects.equalizer.bands_db[0], 12.0);
    assert_eq!(raw.audio_effects.equalizer.bands_db[1], -12.0);
    assert_eq!(raw.audio_effects.equalizer.bands_db[2], 0.0);
    assert_eq!(raw.audio_effects.equalizer.bands_db[3], 3.0);
    assert_eq!(raw.audio_effects.stereo_widen, 1.0);
    assert_eq!(raw.audio_effects.crossfeed, 0.0);
    assert_eq!(raw.audio_effects.pitch_semitones, 12.0);
    assert_eq!(raw.audio_effects.custom_filters, "volume=2");
    assert_eq!(raw.playback.seek_step_secs, 10);
}

#[test]
fn video_filter_validation_accepts_safe_chains_and_rejects_unsafe_or_malformed() {
    for valid in [
        "",
        "hflip",
        "vflip",
        "transpose=clock,hflip,yadif",
        "scale=2,crop=1:1",
        "eq=brightness=0.1:contrast=1.2:saturation=1.1",
        "hflip, vflip",
        "rotate=PI/2:ow=rotw(PI/2):oh=roth(PI/2)",
    ] {
        assert_eq!(
            validate_filter_chain(valid),
            Ok(()),
            "valid chain {valid:?}"
        );
    }

    for (invalid, expected) in [
        ("hflip\r\nvflip", FilterChainError::ControlCharacter),
        ("hflip;quit", FilterChainError::ForbiddenCharacter(';')),
        ("hflip|quit", FilterChainError::ForbiddenCharacter('|')),
        ("hflip && quit", FilterChainError::ForbiddenCharacter('&')),
        ("hflip,$(cmd)", FilterChainError::ForbiddenCharacter('$')),
        ("hflip,`cmd`", FilterChainError::ForbiddenCharacter('`')),
        ("movie=/tmp/a.mp4", FilterChainError::ForbiddenFilter),
        ("amovie=/tmp/a.wav", FilterChainError::ForbiddenFilter),
        ("subtitles=/tmp/a.srt", FilterChainError::ForbiddenFilter),
        ("drawtext=text=hi", FilterChainError::ForbiddenFilter),
        ("lavfi=[hflip]", FilterChainError::ForbiddenCharacter('[')),
        ("sendcmd=c=/tmp/a", FilterChainError::ForbiddenFilter),
        ("scale=2,http://evil", FilterChainError::UrlNotAllowed),
        ("scale=2,file:///tmp/x", FilterChainError::UrlNotAllowed),
        ("scale=(2", FilterChainError::UnbalancedParentheses),
        ("scale=2)", FilterChainError::UnbalancedParentheses),
        ("hflip,,vflip", FilterChainError::EmptyFilter),
        (",hflip", FilterChainError::EmptyFilter),
        ("hflip,", FilterChainError::EmptyFilter),
        ("scale=2 crop=1:1", FilterChainError::InvalidFilterName),
        ("9bad=1", FilterChainError::InvalidFilterName),
        ("bad name=1", FilterChainError::InvalidFilterName),
        ("scale=", FilterChainError::EmptyFilterArgument),
        ("scale=2\"x\"", FilterChainError::ForbiddenCharacter('"')),
        ("scale=2;crop=1", FilterChainError::ForbiddenCharacter(';')),
    ] {
        assert_eq!(
            validate_filter_chain(invalid),
            Err(expected),
            "invalid chain {invalid:?}"
        );
    }
    let too_long = "h".repeat(MAX_FILTER_CHARS + 1);
    assert_eq!(
        validate_filter_chain(&too_long),
        Err(FilterChainError::TooLong)
    );
    assert_ne!(FilterChainError::InvalidFilterName.to_string(), "");
    assert_eq!(
        FilterChainError::ForbiddenFilter.to_string(),
        "this filter is not allowed in custom filters"
    );
    assert_eq!(
        FilterChainError::UrlNotAllowed.to_string(),
        "URLs are not allowed in custom filters"
    );
}

#[test]
fn video_adjust_reset_returns_to_neutral_defaults() {
    let mut video = VideoAdjustments {
        aspect: AspectRatio::Wide21x9,
        crop: CropPreset::Fill,
        zoom: ZoomMode::Double,
        rotation: Rotation::Clockwise180,
        flip: FlipMode::Both,
        deinterlace: DeinterlaceMode::Yadif,
        brightness: 0.5,
        contrast: 1.4,
        saturation: 1.3,
        gamma: 1.6,
        hue: 45.0,
        pan_x: 0.4,
        pan_y: -0.3,
        high_quality_scaling: true,
        custom_filters: "hflip".to_string(),
    };
    assert!(!video.is_neutral());
    video.reset();
    assert_eq!(video, VideoAdjustments::default());
    assert!(video.is_neutral());
}

#[test]
fn json_roundtrip_video_pan_quality_and_legacy_defaults() {
    let custom = PlayerPreferences {
        video: VideoAdjustments {
            aspect: AspectRatio::Wide21x9,
            pan_x: 0.5,
            pan_y: -0.25,
            high_quality_scaling: true,
            custom_filters: "hflip,eq=contrast=1.1".to_string(),
            ..VideoAdjustments::default()
        },
        ..PlayerPreferences::default()
    };
    let value = custom.to_json_value();
    assert_eq!(value["video"]["pan_x"], 0.5);
    assert_eq!(value["video"]["pan_y"], -0.25);
    assert_eq!(value["video"]["high_quality_scaling"], true);
    assert_eq!(value["video"]["custom_filters"], "hflip,eq=contrast=1.1");
    assert_eq!(PlayerPreferences::from_json_value(Some(&value)), custom);

    let legacy = PlayerPreferences::from_json_value(Some(&json!({
        "video": { "aspect": "wide21x9", "brightness": 0.1 }
    })));
    assert_eq!(legacy.video.aspect, AspectRatio::Wide21x9);
    assert_eq!(legacy.video.pan_x, 0.0);
    assert_eq!(legacy.video.pan_y, 0.0);
    assert!(!legacy.video.high_quality_scaling);
    assert_eq!(legacy.video.custom_filters, "");
}

#[test]
fn json_roundtrip_and_partial_sections_use_defaults() {
    let custom = PlayerPreferences {
        video: VideoAdjustments {
            aspect: AspectRatio::Standard16x9,
            rotation: Rotation::Clockwise90,
            flip: FlipMode::Horizontal,
            brightness: 0.25,
            ..VideoAdjustments::default()
        },
        subtitle_style: SubtitleStyle {
            size_percent: 125,
            position: SubtitlePosition::Top,
            ass_override: AssOverride::No,
            codepage: Some("windows-1252".to_string()),
            ..SubtitleStyle::default()
        },
        audio: AudioPreferences::default(),
        audio_effects: AudioEffects {
            equalizer: Equalizer {
                enabled: true,
                preamp_db: -3.0,
                bands_db: [1.0, 2.0, 3.0, 4.0, 5.0, -1.0, -2.0, -3.0, -4.0, -5.0],
                ..Equalizer::default()
            },
            stereo_mode: StereoMode::Karaoke,
            pitch_semitones: -4.0,
            ..AudioEffects::default()
        },
        playback: PlaybackExtras {
            repeat: RepeatMode::File,
            exact_seek: true,
            seek_step_secs: 30,
        },
        capture: CapturePreferences {
            format: crate::services::playback::capture::ScreenshotFormat::Jpeg,
            screenshots_folder: Some("/shots".to_string()),
            recordings_folder: Some("/recordings".to_string()),
            include_subtitles: false,
            show_buttons: false,
        },
    };
    let value = custom.to_json_value();
    assert_eq!(value["video"]["aspect"], "standard16x9");
    assert_eq!(value["playback"]["seek_step_secs"], 30);
    assert_eq!(value["capture"]["format"], "jpeg");
    assert_eq!(
        PlayerPreferences::from_json_value(Some(&value)),
        custom.sanitized()
    );

    let partial = PlayerPreferences::from_json_value(Some(&json!({
        "video": { "brightness": 2.0 },
        "playback": { "exact_seek": true, "seek_step_secs": 15 },
    })));
    assert_eq!(partial.video.brightness, 1.0);
    assert_eq!(partial.video.contrast, 1.0);
    assert!(partial.playback.exact_seek);
    assert_eq!(partial.playback.seek_step_secs, 15);

    let malformed = PlayerPreferences::from_json_value(Some(&json!({
        "video": "not-an-object",
        "audio_effects": { "equalizer": { "enabled": true, "bands_db": "bad" } },
    })));
    assert_eq!(malformed.video, VideoAdjustments::default());
    assert_eq!(malformed.audio_effects, AudioEffects::default());

    assert_eq!(
        PlayerPreferences::from_json_value(None),
        PlayerPreferences::default()
    );
    let legacy = PlayerPreferences::from_legacy_flat(150);
    assert_eq!(legacy.subtitle_style.size_percent, 150);
    assert_eq!(
        PlayerPreferences::from_legacy_flat(999)
            .subtitle_style
            .size_percent,
        300
    );
}

#[test]
fn built_in_equalizer_presets_are_unique_bounded_and_lookup_case_insensitively() {
    assert_eq!(BUILTIN_EQUALIZER_PRESETS.len(), 7);
    let mut names = Vec::new();
    for preset in BUILTIN_EQUALIZER_PRESETS {
        let lower = preset.name.to_lowercase();
        assert!(
            !names.contains(&lower),
            "duplicate preset name {}",
            preset.name
        );
        names.push(lower);
        for band in preset.bands_db {
            assert!(
                (EQ_BAND_MIN_DB..=EQ_BAND_MAX_DB).contains(&band),
                "{} band {band} out of range",
                preset.name
            );
        }
    }
    let flat = builtin_equalizer_preset_by_name("  flat ").expect("flat preset");
    assert_eq!(flat.name, "Flat");
    assert_eq!(flat.bands_db, [0.0; EQ_BAND_COUNT]);
    let rock = builtin_equalizer_preset_by_name("ROCK").expect("rock preset");
    assert_eq!(rock.bands_db[0], 4.0);
    assert!(builtin_equalizer_preset_by_name("Missing").is_none());
}

#[test]
fn saved_equalizer_presets_sanitize_dedupe_update_delete_and_roundtrip() {
    let mut equalizer = Equalizer {
        enabled: true,
        headroom: true,
        preamp_db: -3.51,
        bands_db: [1.26, 2.0, 3.0, 4.0, 5.0, -1.0, -2.0, -3.0, -4.0, 99.0],
        saved_presets: Vec::new(),
    };
    let saved = equalizer.save_preset("  Warm  ").expect("save preset");
    assert_eq!(saved, "Warm");
    assert_eq!(equalizer.saved_presets[0].name, "Warm");
    assert_eq!(equalizer.saved_presets[0].preamp_db, -3.5);
    assert_eq!(equalizer.saved_presets[0].bands_db[0], 1.3);
    assert_eq!(equalizer.saved_presets[0].bands_db[9], 12.0);

    equalizer.bands_db[0] = 6.0;
    assert_eq!(
        equalizer.save_preset("warm").expect("update preset"),
        "warm"
    );
    assert_eq!(
        equalizer.saved_presets.len(),
        1,
        "case-insensitive duplicate names update in place"
    );
    assert_eq!(equalizer.saved_presets[0].name, "warm");
    assert_eq!(equalizer.saved_presets[0].bands_db[0], 6.0);

    assert_eq!(
        equalizer.save_preset("   "),
        Err(EqualizerPresetError::EmptyName)
    );
    assert_eq!(
        equalizer.save_preset("Rock"),
        Err(EqualizerPresetError::BuiltInName)
    );
    assert_eq!(
        equalizer.save_preset(&"a".repeat(EQ_PRESET_NAME_MAX_CHARS + 1)),
        Err(EqualizerPresetError::NameTooLong)
    );
    assert_eq!(
        equalizer.lookup_preset("WARM"),
        Some(equalizer.saved_presets[0].clone())
    );
    assert!(equalizer.delete_preset("WARM"));
    assert_eq!(equalizer.saved_presets, Vec::new());
    assert!(!equalizer.delete_preset("WARM"));

    for index in 0..MAX_SAVED_EQ_PRESETS {
        equalizer
            .save_preset(&format!("Preset {index}"))
            .expect("save within limit");
    }
    assert_eq!(
        equalizer.save_preset("One more"),
        Err(EqualizerPresetError::LimitReached)
    );

    let dirty = Equalizer {
        enabled: true,
        headroom: true,
        preamp_db: 99.0,
        bands_db: [-99.0; EQ_BAND_COUNT],
        saved_presets: vec![
            EqualizerPreset {
                name: "  ".to_string(),
                preamp_db: 0.0,
                bands_db: [0.0; EQ_BAND_COUNT],
            },
            EqualizerPreset {
                name: "Late".to_string(),
                preamp_db: 50.0,
                bands_db: [50.0; EQ_BAND_COUNT],
            },
            EqualizerPreset {
                name: " late ".to_string(),
                preamp_db: -3.0,
                bands_db: [1.0; EQ_BAND_COUNT],
            },
        ],
    }
    .sanitized();
    assert_eq!(dirty.saved_presets.len(), 1);
    assert_eq!(dirty.saved_presets[0].name, "late");
    assert_eq!(dirty.saved_presets[0].preamp_db, -3.0);
    assert_eq!(dirty.saved_presets[0].bands_db, [1.0; EQ_BAND_COUNT]);
    assert_eq!(dirty.preamp_db, 12.0);
    assert_eq!(dirty.bands_db, [-12.0; EQ_BAND_COUNT]);

    let preferences = PlayerPreferences {
        audio_effects: AudioEffects {
            equalizer: dirty,
            ..AudioEffects::default()
        },
        ..PlayerPreferences::default()
    };
    let value = preferences.to_json_value();
    assert_eq!(value["audio_effects"]["equalizer"]["headroom"], true);
    assert_eq!(
        value["audio_effects"]["equalizer"]["saved_presets"][0]["name"],
        "late"
    );
    assert_eq!(
        PlayerPreferences::from_json_value(Some(&value)),
        preferences
    );
}

#[test]
fn applying_presets_reset_and_neutral_checks_preserve_saved_presets() {
    let mut effects = AudioEffects::default();
    effects.equalizer.saved_presets.push(EqualizerPreset {
        name: "My Mix".to_string(),
        preamp_db: 2.0,
        bands_db: [1.0, 2.0, 3.0, 4.0, 5.0, 4.0, 3.0, 2.0, 1.0, 0.0],
    });
    let preset = effects
        .equalizer
        .lookup_preset("my mix")
        .expect("saved lookup");
    effects.equalizer.headroom = true;
    effects.equalizer.apply_preset(&preset);
    assert!(effects.equalizer.enabled);
    assert_eq!(effects.equalizer.preamp_db, 2.0);
    assert_eq!(effects.equalizer.bands_db[5], 4.0);
    assert_eq!(effects.equalizer.saved_presets.len(), 1);
    assert!(!effects.is_neutral());

    effects.compressor = true;
    effects.custom_filters = "volume=0.9".to_string();
    effects.reset();
    assert_eq!(effects.equalizer.saved_presets.len(), 1);
    assert_eq!(effects.equalizer.saved_presets[0].name, "My Mix");
    assert!(effects.is_neutral());
    assert!(!effects.equalizer.enabled);
    assert!(effects.pitch_correction);
    assert_eq!(effects.custom_filters, "");
}

#[test]
fn audio_filter_validation_rejects_quotes_injection_and_sources() {
    for valid in [
        "",
        "volume=-3dB",
        "equalizer=f=100:t=q:w=1:g=3",
        "equalizer=f=100:t=q:w=1:g=3,acompressor=threshold=0.125:ratio=4",
        "rubberband=pitch-scale=1.5",
        "crossfeed=strength=0.5:range=0.5:slope=0.5",
    ] {
        assert_eq!(validate_audio_filter_chain(valid), Ok(()), "{valid:?}");
    }
    for invalid in [
        "volume=\"-3dB\"",
        "volume='-3dB'",
        "equalizer=f=100:g=3;quit",
        "equalizer=f=100:g=3|quit",
        "sine=frequency=440",
        "aevalsrc=sin(440*t)",
        "anoisesrc",
        "anullsrc",
        "afir=/tmp/x.wav",
        "amovie=/tmp/x.wav",
        "azmq",
        "http://evil.example/audio",
        "equalizer=(f=100",
        "equalizer=,",
    ] {
        assert!(
            validate_audio_filter_chain(invalid).is_err(),
            "invalid audio filters {invalid:?} must be rejected"
        );
    }
}

#[test]
fn playback_extras_sanitize_and_round_trip() {
    assert_eq!(sanitize_seek_step_secs(12), 10);

    let extras = PlaybackExtras {
        repeat: RepeatMode::File,
        exact_seek: true,
        seek_step_secs: 30,
    };
    assert_eq!(extras.sanitized(), extras);
    let json = serde_json::to_value(&extras).expect("serialize playback extras");
    assert_eq!(json["repeat"], "file");
    assert_eq!(json["exact_seek"], true);
    assert_eq!(json["seek_step_secs"], 30);
    assert_eq!(
        serde_json::from_value::<PlaybackExtras>(json).expect("deserialize"),
        extras
    );
}
