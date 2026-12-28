use super::*;

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_apply_volume_muted_sanitizes_and_sets_muted(cx: &mut gpui_kit::TestAppContext) {
    let mut state = settings_form_state_fixture(cx);

    state.apply_volume_muted(2.0, true);
    assert_eq!(
        state.settings.player_volume, 1.0,
        "volume above 1.0 clamps to 1.0"
    );
    assert!(state.settings.player_muted, "muted is stored verbatim");

    state.apply_volume_muted(f32::NAN, false);
    assert_eq!(
        state.settings.player_volume, 1.0,
        "non-finite volume falls back to the 1.0 default"
    );
    assert!(!state.settings.player_muted, "unmuted is stored verbatim");

    state.apply_volume_muted(-1.0, false);
    assert_eq!(
        state.settings.player_volume, 0.0,
        "negative volume clamps to 0.0"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_apply_playback_speed_sanitizes(cx: &mut gpui_kit::TestAppContext) {
    let mut state = settings_form_state_fixture(cx);

    state.apply_playback_speed(99.0);
    assert_eq!(
        state.settings.playback_speed, 16.0,
        "speed above the native range clamps to 16.0"
    );
    state.apply_playback_speed(0.0);
    assert_eq!(
        state.settings.playback_speed, 0.25,
        "speed below the bridge range clamps to 0.25"
    );
    state.apply_playback_speed(f32::NAN);
    assert_eq!(
        state.settings.playback_speed, 1.0,
        "non-finite speed falls back to the 1.0 default"
    );
    state.apply_playback_speed(1.5);
    assert_eq!(
        state.settings.playback_speed, 1.5,
        "an in-range speed is stored verbatim"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_apply_subtitle_and_audio_prefs_store_sanitized(cx: &mut gpui_kit::TestAppContext) {
    let mut state = settings_form_state_fixture(cx);

    state.apply_subtitle_size_pref(999);
    assert_eq!(
        state.settings.subtitle_size, 300,
        "subtitle size clamps to the 300 ceiling"
    );
    assert_eq!(
        state
            .settings
            .player_preferences
            .subtitle_style
            .size_percent,
        300,
        "typed subtitle style mirrors the legacy subtitle size field"
    );
    state.apply_subtitle_size_pref(10);
    assert_eq!(
        state.settings.subtitle_size, 50,
        "subtitle size clamps to the 50 floor"
    );
    assert_eq!(
        state
            .settings
            .player_preferences
            .subtitle_style
            .size_percent,
        50,
        "typed subtitle style follows the clamped legacy size"
    );

    state.apply_subtitle_delay_pref(0.26);
    assert_eq!(
        state.settings.subtitle_delay_secs, 0.3,
        "subtitle delay snaps to the 0.1s grid"
    );
    state.apply_subtitle_delay_pref(-99.0);
    assert_eq!(
        state.settings.subtitle_delay_secs, -10.0,
        "subtitle delay clamps to -10.0"
    );

    state.apply_audio_track_pref(2);
    assert_eq!(
        state.settings.audio_track,
        Some(2),
        "the chosen audio track index is stored"
    );

    state.apply_audio_effects_pref(crate::state::player_ui_state::AudioEffects {
        compressor: true,
        stereo_widen: 9.0,
        pitch_semitones: -99.0,
        custom_filters: "  volume=-3dB ".to_string(),
        equalizer: crate::state::player_ui_state::Equalizer {
            enabled: true,
            headroom: true,
            preamp_db: 99.0,
            bands_db: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            ..crate::state::player_ui_state::Equalizer::default()
        },
        ..crate::state::player_ui_state::AudioEffects::default()
    });
    let effects = &state.settings.player_preferences.audio_effects;
    assert!(effects.compressor);
    assert!(effects.equalizer.enabled);
    assert!(effects.equalizer.headroom);
    assert_eq!(effects.equalizer.preamp_db, 12.0);
    assert_eq!(effects.stereo_widen, 1.0);
    assert_eq!(effects.pitch_semitones, -12.0);
    assert_eq!(effects.custom_filters, "volume=-3dB");
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_apply_capture_preferences_store_values(cx: &mut gpui_kit::TestAppContext) {
    let mut state = settings_form_state_fixture(cx);
    state.apply_capture_format_pref(crate::state::player_ui_state::ScreenshotFormat::Jpeg);
    state.apply_capture_include_subtitles_pref(false);
    state.apply_capture_show_buttons_pref(false);
    let capture = &state.settings.player_preferences.capture;
    assert_eq!(
        capture.format,
        crate::state::player_ui_state::ScreenshotFormat::Jpeg
    );
    assert!(!capture.include_subtitles);
    assert!(!capture.show_buttons);
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_apply_catalog_filters_normalizes(cx: &mut gpui_kit::TestAppContext) {
    let mut state = settings_form_state_fixture(cx);
    let filters = super::CatalogFilters {
        genres: vec![
            " Drama ".to_string(),
            " ".to_string(),
            "drama".to_string(),
            "Comedy".to_string(),
        ],
        min_rating: Some(99.0),
        min_seeds: -5,
        query: " dark ".to_string(),
        ..super::CatalogFilters::default()
    };

    state.apply_catalog_filters(&filters);

    assert_eq!(
        state.settings.catalog_filters.genres,
        ["Drama".to_string(), "Comedy".to_string()],
        "genres are trimmed, blank-dropped, and case-insensitively deduped"
    );
    assert_eq!(
        state.settings.catalog_filters.min_rating,
        Some(10.0),
        "min_rating clamps to 10.0"
    );
    assert_eq!(
        state.settings.catalog_filters.min_seeds, 0,
        "a negative min_seeds floor raises to 0"
    );
    assert_eq!(
        state.settings.catalog_filters.query, " dark ",
        "the query is preserved verbatim by normalization"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_apply_filter_preset_upserts_and_reports_change(cx: &mut gpui_kit::TestAppContext) {
    let mut state = settings_form_state_fixture(cx);
    let drama = super::CatalogFilters {
        genres: vec![" Drama ".to_string()],
        ..super::CatalogFilters::default()
    };

    assert!(
        state.apply_filter_preset("  Movie Night ", drama),
        "a new preset reports a change"
    );
    assert_eq!(
        state.settings.filter_presets.len(),
        1,
        "the new preset is stored"
    );
    assert_eq!(
        state.settings.filter_presets[0].name, "Movie Night",
        "the preset name is trimmed"
    );
    assert_eq!(
        state.settings.filter_presets[0].filters.genres,
        ["Drama".to_string()],
        "the preset filters are normalized on save"
    );

    let comedy = super::CatalogFilters {
        genres: vec!["Comedy".to_string()],
        ..super::CatalogFilters::default()
    };
    assert!(
        state.apply_filter_preset("movie night", comedy.clone()),
        "re-saving under a differently cased same name reports a change"
    );
    assert_eq!(
        state.settings.filter_presets.len(),
        1,
        "a case-insensitive duplicate replaces, latest casing wins"
    );
    assert_eq!(
        state.settings.filter_presets[0].name, "movie night",
        "the latest casing is kept"
    );

    assert!(
        !state.apply_filter_preset("movie night", comedy),
        "re-saving the identical preset reports no change"
    );
    assert!(
        !state.apply_filter_preset("   ", super::CatalogFilters::default()),
        "a blank name changes nothing"
    );
    assert_eq!(
        state.settings.filter_presets.len(),
        1,
        "blank and unchanged saves leave the list alone"
    );
}

#[test]
fn player_change_store_helpers_sanitize_into_settings() {
    use crate::services::settings_service::UserSettings;
    use crate::state::player_ui_state::AudioOutputDeviceSelection;
    let mut settings = UserSettings::default();
    store_audio_track_pref(&mut settings, 4);
    assert_eq!(settings.audio_track, Some(4));
    store_subtitle_size_pref(&mut settings, 0);
    assert_eq!(settings.subtitle_size, 50);
    store_subtitle_size_pref(&mut settings, 999);
    assert_eq!(settings.subtitle_size, 300);
    store_subtitle_delay_pref(&mut settings, 0.26);
    assert_eq!(settings.subtitle_delay_secs, 0.3);
    store_subtitle_delay_pref(&mut settings, f64::INFINITY);
    assert_eq!(settings.subtitle_delay_secs, 0.0);
    store_subtitle_delay_pref(&mut settings, -99.0);
    assert_eq!(settings.subtitle_delay_secs, -10.0);

    let mut style = settings.player_preferences.subtitle_style.clone();
    style.position = crate::state::player_ui_state::SubtitlePosition::Top;
    style.outline_px = 99.0;
    style.codepage = Some("  UTF-8\n ".to_string());
    store_subtitle_style_pref(&mut settings, style);
    assert_eq!(
        settings.player_preferences.subtitle_style.position,
        crate::state::player_ui_state::SubtitlePosition::Top
    );
    assert_eq!(settings.player_preferences.subtitle_style.outline_px, 8.0);
    assert_eq!(
        settings
            .player_preferences
            .subtitle_style
            .codepage
            .as_deref(),
        Some("UTF-8")
    );
    assert_eq!(
        settings.subtitle_size, settings.player_preferences.subtitle_style.size_percent,
        "stored style mirrors the legacy flat subtitle size"
    );

    store_volume_ceiling_pref(&mut settings, 999);
    assert_eq!(
        settings.player_preferences.audio.volume_ceiling_percent,
        200
    );
    store_replay_gain_pref(
        &mut settings,
        crate::state::player_ui_state::ReplayGainMode::Album,
    );
    assert_eq!(
        settings.player_preferences.audio.replay_gain,
        crate::state::player_ui_state::ReplayGainMode::Album
    );
    store_audio_channel_layout_pref(
        &mut settings,
        crate::state::player_ui_state::AudioChannelLayout::Stereo,
    );
    assert_eq!(
        settings.player_preferences.audio.channel_layout,
        crate::state::player_ui_state::AudioChannelLayout::Stereo
    );
    store_audio_passthrough_pref(
        &mut settings,
        crate::state::player_ui_state::AudioPassthrough::Ac3,
    );
    assert_eq!(
        settings.player_preferences.audio.passthrough,
        crate::state::player_ui_state::AudioPassthrough::Ac3
    );
    store_audio_output_device_pref(
        &mut settings,
        &AudioOutputDeviceSelection::Named("  auto ".to_string()),
    );
    assert_eq!(
        settings.player_preferences.audio.output_device,
        AudioOutputDeviceSelection::Auto
    );
    store_audio_output_device_pref(
        &mut settings,
        &AudioOutputDeviceSelection::Named("  pulse.alsa ".to_string()),
    );
    assert_eq!(
        settings.player_preferences.audio.output_device,
        AudioOutputDeviceSelection::Named("pulse.alsa".to_string())
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_apply_playback_defaults_sanitize_and_store(cx: &mut gpui_kit::TestAppContext) {
    use crate::state::player_ui_state::RepeatMode;

    let mut state = settings_form_state_fixture(cx);
    state.apply_repeat_default_pref(RepeatMode::File);
    assert_eq!(
        state.settings.player_preferences.playback.repeat,
        RepeatMode::File
    );
    state.apply_exact_seek_pref(true);
    assert!(state.settings.player_preferences.playback.exact_seek);
    state.apply_seek_step_pref(15);
    assert_eq!(
        state.settings.player_preferences.playback.seek_step_secs,
        15
    );
    state.apply_seek_step_pref(12);
    assert_eq!(
        state.settings.player_preferences.playback.seek_step_secs, 10,
        "unsupported seek steps sanitize to the 10s default"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_shortcut_hints_reuse_cache_until_shortcuts_change(cx: &mut gpui_kit::TestAppContext) {
    use crate::services::playback::player_keymap::{KeyChord, ShortcutAction};

    let mut state = settings_form_state_fixture(cx);
    let first = state.shortcut_hints();
    let repeated = state.shortcut_hints();
    assert!(
        std::rc::Rc::ptr_eq(&first, &repeated),
        "unchanged settings reuse the cached hints"
    );
    assert_eq!(
        first.tooltip("Play", ShortcutAction::TogglePlay),
        "Play (Space)"
    );

    state.begin_shortcut_capture(ShortcutAction::TogglePlay);
    state.apply_shortcut_chord(KeyChord::parse("t").expect("valid chord"));
    let updated = state.shortcut_hints();
    assert!(!std::rc::Rc::ptr_eq(&first, &updated));
    assert_eq!(
        updated.tooltip("Play", ShortcutAction::TogglePlay),
        "Play (T)"
    );
}
