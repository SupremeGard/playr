use crate::services::playback::player_preferences::{
    EqualizerPreset, StereoMode, builtin_equalizer_preset_by_name,
};

use super::*;

fn rich_audio_effects() -> AudioEffects {
    let mut effects = AudioEffects {
        compressor: true,
        normalizer: true,
        stereo_widen: 0.5,
        crossfeed: 0.4,
        spatializer: true,
        stereo_mode: StereoMode::Reverse,
        pitch_semitones: -4.0,
        pitch_correction: false,
        custom_filters: "volume=-2dB,equalizer=f=100:g=2".to_string(),
        ..AudioEffects::default()
    };
    effects.equalizer.enabled = true;
    effects.equalizer.headroom = true;
    effects.equalizer.preamp_db = -3.0;
    effects.equalizer.bands_db = [6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    effects.equalizer.saved_presets.push(EqualizerPreset {
        name: "Warm".to_string(),
        preamp_db: -3.0,
        bands_db: [6.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    });
    effects
}

#[test]
fn audio_effects_menu_model_maps_controls_presets_and_reset_state() {
    let effects = rich_audio_effects();
    let mut state = PlayerUiState {
        audio_capabilities: AudioCapabilities::all(),
        preferences: PlayerPreferences {
            audio_effects: effects,
            ..PlayerPreferences::default()
        },
        audio_effects_note: Some("That preset is no longer available.".to_string()),
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::AudioEffects);
    let model = state.active_menu_model().expect("audio effects model");
    assert_eq!(model.kind, PlayerMenuKind::AudioEffects);
    assert!(model.audio_effects_available);
    let effects = model.audio_effects.as_ref().expect("audio effects section");
    assert!(effects.equalizer_enabled);
    assert_eq!(effects.equalizer_label, "On");
    assert!(effects.headroom);
    assert_eq!(effects.headroom_label, "On");
    assert_eq!(effects.preamp_label, "-3 dB");
    assert_eq!(effects.bands.len(), 10);
    assert_eq!(effects.bands[0].label, "31 Hz");
    assert_eq!(effects.bands[0].value_label, "+6 dB");
    assert!(!effects.bands[0].decrement_disabled);
    assert!(!effects.bands[0].increment_disabled);
    assert_eq!(effects.bands[1].value_label, "0 dB");
    assert_eq!(effects.preset_label, "Warm");
    assert!(
        effects
            .presets
            .iter()
            .any(|preset| preset.name == "Warm" && !preset.built_in && preset.selected)
    );
    assert_eq!(
        effects
            .presets
            .iter()
            .filter(|preset| preset.built_in)
            .count(),
        7
    );
    assert!(effects.compressor);
    assert_eq!(effects.compressor_label, "On");
    assert!(effects.normalizer);
    assert_eq!(effects.normalizer_label, "On");
    assert_eq!(effects.stereo_widen_label, "50%");
    assert_eq!(effects.crossfeed_label, "40%");
    assert!(effects.spatializer);
    assert_eq!(effects.spatializer_label, "On");
    assert_eq!(effects.stereo_mode_label, "Reverse");
    assert_eq!(effects.pitch_label, "-4 st");
    assert!(!effects.pitch_correction);
    assert_eq!(effects.pitch_correction_label, "Off");
    assert_eq!(effects.custom_filters, "volume=-2dB,equalizer=f=100:g=2");
    assert!(effects.custom_filters_valid);
    assert!(effects.reset_enabled);
    assert_eq!(
        effects.note.as_deref(),
        Some("That preset is no longer available.")
    );

    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("audio effects payload"))
            .expect("audio effects json");
    assert_eq!(value["kind"], "audio_effects");
    assert_eq!(value["audio_effects_available"], true);
    assert_eq!(value["audio_effects"]["equalizer_enabled"], true);
    assert_eq!(value["audio_effects"]["preamp_label"], "-3 dB");
    assert_eq!(value["audio_effects"]["preset_label"], "Warm");
    assert_eq!(value["audio_effects"]["presets"][0]["name"], "Flat");
    assert_eq!(
        value["audio_effects"]["bands"].as_array().map(Vec::len),
        Some(10)
    );
    assert_eq!(value["audio_effects"]["pitch_label"], "-4 st");
    assert_eq!(value["audio_effects"]["reset_enabled"], true);

    state.preferences.audio_effects = AudioEffects::default();
    state.session_overrides.audio_effects = None;
    state.audio_effects_note = None;
    let model = state
        .active_menu_model()
        .expect("neutral audio effects model");
    let effects = model.audio_effects.as_ref().expect("neutral section");
    assert_eq!(effects.preset_label, "Flat");
    assert_eq!(effects.bands[0].value_label, "0 dB");
    assert_eq!(effects.stereo_mode_label, "Stereo");
    assert_eq!(effects.pitch_label, "0 st");
    assert!(effects.pitch_correction);
    assert_eq!(effects.pitch_correction_label, "On");
    assert!(!effects.reset_enabled);
    assert!(effects.custom_filters_valid);
    assert_eq!(effects.note, None, "note is cleared with the state");
}

#[test]
fn audio_effects_menu_is_hidden_without_capability() {
    let mut state = PlayerUiState::new("Sintel");
    assert!(!state.audio_effects_available());
    state.toggle_menu(PlayerMenu::AudioEffects);
    assert!(!state.is_menu_open(PlayerMenu::AudioEffects));
    assert_eq!(state.active_menu, None);

    state.active_menu = Some(PlayerMenu::AudioEffects);
    assert_eq!(state.active_menu_model(), None);
    assert_eq!(state.active_menu_payload(), None);

    state.audio_capabilities = AudioCapabilities::all();
    assert!(state.audio_effects_available());
    state.active_menu = None;
    state.toggle_menu(PlayerMenu::AudioEffects);
    assert!(state.is_menu_open(PlayerMenu::AudioEffects));
    let model = state.active_menu_model().expect("audio effects model");
    assert_eq!(model.kind, PlayerMenuKind::AudioEffects);
    assert!(model.audio_effects.is_some());

    state.toggle_menu(PlayerMenu::Tracks);
    assert!(state.is_menu_open(PlayerMenu::Tracks));
    assert!(!state.is_menu_open(PlayerMenu::AudioEffects));
    assert_eq!(
        state
            .active_menu_model()
            .expect("tracks model")
            .audio_effects,
        None
    );
}

#[test]
fn audio_effects_menu_marks_invalid_custom_filters_and_hidden_fields() {
    let mut effects = rich_audio_effects();
    effects.custom_filters = "volume=\"0.5\"".to_string();
    effects.equalizer.bands_db[9] = 12.0;
    effects.pitch_semitones = 12.0;
    let mut state = PlayerUiState {
        audio_capabilities: AudioCapabilities::all(),
        preferences: PlayerPreferences {
            audio_effects: effects,
            ..PlayerPreferences::default()
        },
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::AudioEffects);
    let model = state.active_menu_model().expect("audio effects model");
    let effects = model.audio_effects.as_ref().expect("section");
    assert!(!effects.custom_filters_valid);
    assert!(
        effects.reset_enabled,
        "invalid custom text still counts as a change"
    );
    assert!(effects.bands[9].increment_disabled);
    assert!(effects.pitch_increment_disabled);
}

#[test]
fn audio_effects_override_helpers_sanitize_and_reset_preserve_presets() {
    let saved = EqualizerPreset {
        name: "Studio".to_string(),
        preamp_db: -2.0,
        bands_db: [1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    };
    let mut state = PlayerUiState {
        preferences: PlayerPreferences {
            audio_effects: AudioEffects {
                equalizer: Equalizer {
                    saved_presets: vec![saved.clone()],
                    ..Equalizer::default()
                },
                ..AudioEffects::default()
            },
            ..PlayerPreferences::default()
        },
        ..PlayerUiState::new("Sintel")
    };
    let mut changed_input = state.effective_audio_effects();
    assert_eq!(changed_input.equalizer.saved_presets, vec![saved.clone()]);
    changed_input.compressor = true;
    changed_input.stereo_widen = 9.0;
    changed_input.pitch_semitones = 99.0;
    changed_input.custom_filters = "  volume=-2dB ".to_string();
    changed_input.equalizer.enabled = true;
    changed_input.equalizer.preamp_db = 99.0;
    changed_input.equalizer.bands_db = [99.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let changed = state.set_session_audio_effects(changed_input);
    assert!(changed.compressor);
    assert_eq!(changed.stereo_widen, 1.0);
    assert_eq!(changed.pitch_semitones, 12.0);
    assert_eq!(changed.equalizer.preamp_db, 12.0);
    assert_eq!(changed.equalizer.bands_db[0], 12.0);
    assert_eq!(changed.custom_filters, "volume=-2dB");
    assert_eq!(changed.equalizer.saved_presets, vec![saved.clone()]);
    assert_eq!(state.effective_audio_effects(), changed);

    let reset = state.reset_session_audio_effects();
    assert!(reset.is_neutral());
    assert_eq!(reset.equalizer.saved_presets, vec![saved]);
    assert_eq!(state.effective_audio_effects(), reset);

    let mut equalizer = Equalizer::default();
    let rock = builtin_equalizer_preset_by_name("Rock").expect("rock");
    equalizer.apply_preset(&rock);
    assert!(equalizer.enabled);
    assert_eq!(equalizer.bands_db, rock.bands_db);
}
