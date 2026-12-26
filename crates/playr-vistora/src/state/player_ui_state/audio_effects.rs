use std::fmt::Write as _;

use crate::services::playback::player_preferences::{
    AudioEffects, BUILTIN_EQUALIZER_PRESETS, EQ_BAND_MAX_DB, EQ_BAND_MIN_DB, Equalizer,
    EqualizerPreset, PITCH_SEMITONES_MAX, PITCH_SEMITONES_MIN, StereoMode, normalize_filter_chain,
    sanitize_effect_amount, sanitize_equalizer_db, sanitize_filter_text, sanitize_pitch_semitones,
    validate_audio_filter_chain,
};

pub(crate) const EQ_DB_STEP: f32 = 1.0;
pub(crate) const PREAMP_DB_STEP: f32 = 1.0;
pub(crate) const STEREO_AMOUNT_STEP: f32 = 0.1;
pub(crate) const PITCH_STEP_SEMITONES: f32 = 1.0;
pub(crate) const CUSTOM_AUDIO_FILTERS_INVALID_NOTE: &str =
    "Custom audio filters are invalid and are not applied.";
pub(crate) const AUDIO_PRESET_DELETED_NOTE: &str = "Preset deleted.";
pub(crate) const AUDIO_PRESET_MISSING_NOTE: &str = "That preset is no longer available.";

const CUSTOM_AUDIO_FILTERS_MAX_CHARS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AudioEffectControl {
    Band(usize),
    Preamp,
    StereoWiden,
    Crossfeed,
    Pitch,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum AudioEffectsCommand {
    ToggleMenu,
    ToggleEqualizer,
    ToggleHeadroom,
    SelectPreset(String),
    SavePreset,
    DeletePreset(String),
    ToggleCompressor,
    ToggleNormalizer,
    ToggleSpatializer,
    CycleStereoMode,
    TogglePitchCorrection,
    Adjust(AudioEffectControl, f32),
    ApplyCustomFilters,
    Reset,
}

#[must_use]
pub(crate) fn sanitize_custom_audio_filters(value: &str) -> String {
    let cleaned = sanitize_filter_text(value);
    normalize_filter_chain(&cleaned)
        .chars()
        .take(CUSTOM_AUDIO_FILTERS_MAX_CHARS)
        .collect()
}

#[must_use]
pub(crate) fn custom_audio_filters_valid(value: &str) -> bool {
    validate_audio_filter_chain(&normalize_filter_chain(value)).is_ok()
}

#[must_use]
pub(crate) fn audio_eq_band_display_label(index: usize) -> String {
    match index {
        0 => "31 Hz".to_string(),
        1 => "62 Hz".to_string(),
        2 => "125 Hz".to_string(),
        3 => "250 Hz".to_string(),
        4 => "500 Hz".to_string(),
        5 => "1 kHz".to_string(),
        6 => "2 kHz".to_string(),
        7 => "4 kHz".to_string(),
        8 => "8 kHz".to_string(),
        9 => "16 kHz".to_string(),
        _ => String::new(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EqualizerPresetChoice {
    pub(crate) name: String,
    pub(crate) slug: String,
    pub(crate) built_in: bool,
    pub(crate) selected: bool,
}

#[must_use]
pub(crate) fn equalizer_preset_choices(equalizer: &Equalizer) -> Vec<EqualizerPresetChoice> {
    let equalizer = equalizer.sanitized();
    let mut choices = Vec::new();
    for preset in BUILTIN_EQUALIZER_PRESETS {
        let selected = equalizer_matches_preset(
            &equalizer,
            &EqualizerPreset {
                name: preset.name.to_string(),
                preamp_db: 0.0,
                bands_db: preset.bands_db,
            },
        );
        choices.push(EqualizerPresetChoice {
            name: preset.name.to_string(),
            slug: preset_slug(preset.name),
            built_in: true,
            selected,
        });
    }
    for preset in &equalizer.saved_presets {
        choices.push(EqualizerPresetChoice {
            name: preset.name.clone(),
            slug: preset_slug(&preset.name),
            built_in: false,
            selected: equalizer_matches_preset(&equalizer, preset)
                && active_equalizer_preset_name(&equalizer).as_deref()
                    == Some(preset.name.as_str()),
        });
    }
    choices
}

#[must_use]
pub(crate) const fn next_stereo_mode(mode: StereoMode) -> StereoMode {
    match mode {
        StereoMode::Stereo => StereoMode::Mono,
        StereoMode::Mono => StereoMode::Left,
        StereoMode::Left => StereoMode::Right,
        StereoMode::Right => StereoMode::Reverse,
        StereoMode::Reverse => StereoMode::Karaoke,
        StereoMode::Karaoke => StereoMode::Stereo,
    }
}

#[must_use]
pub(crate) const fn stereo_mode_label(mode: StereoMode) -> &'static str {
    match mode {
        StereoMode::Stereo => "Stereo",
        StereoMode::Mono => "Mono",
        StereoMode::Left => "Left only",
        StereoMode::Right => "Right only",
        StereoMode::Reverse => "Reverse",
        StereoMode::Karaoke => "Karaoke",
    }
}

#[must_use]
pub(crate) fn format_eq_db(value: f32) -> String {
    let value = sanitize_equalizer_db(value);
    if value == 0.0 {
        "0 dB".to_string()
    } else if value.fract().abs() < f32::EPSILON {
        format!("{value:+.0} dB")
    } else {
        format!("{value:+.1} dB")
    }
}

#[must_use]
pub(crate) fn format_effect_percent(value: f32) -> String {
    let value = sanitize_effect_amount(value);
    format!("{:.0}%", value * 100.0)
}

#[must_use]
pub(crate) fn format_pitch_semitones(value: f32) -> String {
    let value = sanitize_pitch_semitones(value);
    if value == 0.0 {
        "0 st".to_string()
    } else if value.fract().abs() < f32::EPSILON {
        format!("{value:+.0} st")
    } else {
        format!("{value:+.1} st")
    }
}

#[must_use]
pub(crate) const fn audio_effect_on_off_label(enabled: bool) -> &'static str {
    if enabled { "On" } else { "Off" }
}

#[must_use]
pub(crate) fn step_audio_effect_value(
    current: f32,
    delta: f32,
    min: f32,
    max: f32,
    decimals: i32,
    fallback: f32,
) -> f32 {
    let base = if current.is_finite() {
        current
    } else {
        fallback
    };
    let delta = if delta.is_finite() { delta } else { 0.0 };
    let factor = 10_f32.powi(decimals.max(0));
    let rounded = ((base + delta).clamp(min, max) * factor).round() / factor;
    if rounded == 0.0 { 0.0 } else { rounded }
}

pub(crate) fn adjust_audio_effect(
    effects: &mut AudioEffects,
    control: AudioEffectControl,
    delta: f32,
) {
    match control {
        AudioEffectControl::Band(index) => {
            let Some(band) = effects.equalizer.bands_db.get_mut(index) else {
                return;
            };
            *band = step_audio_effect_value(*band, delta, EQ_BAND_MIN_DB, EQ_BAND_MAX_DB, 1, 0.0);
            effects.equalizer.enabled = true;
        }
        AudioEffectControl::Preamp => {
            effects.equalizer.preamp_db = step_audio_effect_value(
                effects.equalizer.preamp_db,
                delta,
                EQ_BAND_MIN_DB,
                EQ_BAND_MAX_DB,
                1,
                0.0,
            );
            effects.equalizer.enabled = true;
        }
        AudioEffectControl::StereoWiden => {
            effects.stereo_widen =
                step_audio_effect_value(effects.stereo_widen, delta, 0.0, 1.0, 2, 0.0);
        }
        AudioEffectControl::Crossfeed => {
            effects.crossfeed = step_audio_effect_value(effects.crossfeed, delta, 0.0, 1.0, 2, 0.0);
        }
        AudioEffectControl::Pitch => {
            effects.pitch_semitones = step_audio_effect_value(
                effects.pitch_semitones,
                delta,
                PITCH_SEMITONES_MIN,
                PITCH_SEMITONES_MAX,
                1,
                0.0,
            );
        }
    }
}

const fn same_eq_value(left: f32, right: f32) -> bool {
    left.to_bits() == right.to_bits()
}

#[must_use]
pub(crate) fn equalizer_matches_preset(equalizer: &Equalizer, preset: &EqualizerPreset) -> bool {
    let equalizer = equalizer.sanitized();
    let preset = preset.sanitized();
    same_eq_value(equalizer.preamp_db, preset.preamp_db)
        && equalizer
            .bands_db
            .iter()
            .zip(preset.bands_db)
            .all(|(left, right)| same_eq_value(*left, right))
}

#[must_use]
pub(crate) fn active_equalizer_preset_name(equalizer: &Equalizer) -> Option<String> {
    for preset in BUILTIN_EQUALIZER_PRESETS {
        let built_in = EqualizerPreset {
            name: preset.name.to_string(),
            preamp_db: 0.0,
            bands_db: preset.bands_db,
        };
        if equalizer_matches_preset(equalizer, &built_in) {
            return Some(built_in.name);
        }
    }
    equalizer
        .saved_presets
        .iter()
        .map(EqualizerPreset::sanitized)
        .find(|preset| equalizer_matches_preset(equalizer, preset))
        .map(|preset| preset.name)
}

#[must_use]
pub(crate) fn preset_slug(name: &str) -> String {
    let normalized = name.trim().to_lowercase();
    let mut slug = String::new();
    for ch in normalized.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
        } else if matches!(ch, ' ' | '-' | '_') {
            if !slug.is_empty() && !slug.ends_with('-') {
                slug.push('-');
            }
        } else {
            let _ = write!(slug, "-x{:x}", u32::from(ch));
        }
    }
    let slug = slug.trim_matches('-');
    let mut hash: u32 = 2_166_136_261;
    for byte in normalized.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    if slug.is_empty() {
        format!("preset-{hash:08x}")
    } else {
        format!("{slug}-{hash:08x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::playback::player_preferences::{
        EQ_BAND_COUNT, builtin_equalizer_preset_by_name, sanitize_pitch_semitones,
    };

    #[test]
    fn bounds_steps_formatters_and_cycles() {
        assert_eq!(sanitize_pitch_semitones(99.0), 12.0);
        assert_eq!(sanitize_pitch_semitones(-99.0), -12.0);
        assert_eq!(sanitize_pitch_semitones(f32::NAN), 0.0);
        assert_eq!(sanitize_pitch_semitones(2.34), 2.3);
        assert_eq!(format_eq_db(0.0), "0 dB");
        assert_eq!(format_eq_db(3.0), "+3 dB");
        assert_eq!(format_eq_db(-2.5), "-2.5 dB");
        assert_eq!(format_eq_db(99.0), "+12 dB");
        assert_eq!(format_eq_db(f32::NAN), "0 dB");
        assert_eq!(format_effect_percent(0.0), "0%");
        assert_eq!(format_effect_percent(0.55), "55%");
        assert_eq!(format_effect_percent(9.0), "100%");
        assert_eq!(format_pitch_semitones(0.0), "0 st");
        assert_eq!(format_pitch_semitones(3.0), "+3 st");
        assert_eq!(format_pitch_semitones(-2.5), "-2.5 st");
        assert_eq!(format_pitch_semitones(99.0), "+12 st");

        let mut mode = StereoMode::Stereo;
        for _ in 0..6 {
            mode = next_stereo_mode(mode);
        }
        assert_eq!(mode, StereoMode::Stereo);
        assert_eq!(stereo_mode_label(StereoMode::Karaoke), "Karaoke");
        assert_eq!(audio_eq_band_display_label(5), "1 kHz");
        assert_eq!(audio_eq_band_display_label(EQ_BAND_COUNT), "");
        assert_eq!(preset_slug("Bass Boost"), preset_slug("bass boost"));
        assert_ne!(preset_slug("A B"), preset_slug("A-B?"));
        assert_eq!(
            sanitize_custom_audio_filters("  volume=-3dB \n, equalizer=f=100:g=2  "),
            "volume=-3dB,equalizer=f=100:g=2"
        );
        assert!(custom_audio_filters_valid(
            " volume=-3dB , equalizer=f=100:g=2 "
        ));
        assert!(!custom_audio_filters_valid("volume=\"-3dB\""));
        assert!(!custom_audio_filters_valid("sine=frequency=440"));
    }

    #[test]
    fn adjust_audio_effect_clamps_and_enables_equalizer() {
        let mut effects = AudioEffects::default();
        adjust_audio_effect(&mut effects, AudioEffectControl::Band(0), 99.0);
        assert_eq!(effects.equalizer.bands_db[0], 12.0);
        assert!(effects.equalizer.enabled);
        adjust_audio_effect(&mut effects, AudioEffectControl::Band(0), -99.0);
        assert_eq!(effects.equalizer.bands_db[0], -12.0);
        adjust_audio_effect(&mut effects, AudioEffectControl::Band(99), 1.0);
        assert_eq!(effects.equalizer.preamp_db, 0.0);
        adjust_audio_effect(&mut effects, AudioEffectControl::Preamp, 2.0);
        assert_eq!(effects.equalizer.preamp_db, 2.0);
        adjust_audio_effect(&mut effects, AudioEffectControl::StereoWiden, 0.25);
        assert_eq!(effects.stereo_widen, 0.25);
        adjust_audio_effect(&mut effects, AudioEffectControl::StereoWiden, 9.0);
        assert_eq!(effects.stereo_widen, 1.0);
        adjust_audio_effect(&mut effects, AudioEffectControl::Crossfeed, 0.05);
        assert_eq!(effects.crossfeed, 0.05);
        adjust_audio_effect(&mut effects, AudioEffectControl::Pitch, -13.0);
        assert_eq!(effects.pitch_semitones, -12.0);
    }

    #[test]
    fn active_preset_lookup_matches_builtin_and_saved_bands() {
        let mut effects = AudioEffects {
            equalizer: Equalizer {
                enabled: true,
                ..Equalizer::default()
            },
            ..AudioEffects::default()
        };
        assert_eq!(
            active_equalizer_preset_name(&effects.equalizer).as_deref(),
            Some("Flat")
        );
        let rock = builtin_equalizer_preset_by_name("Rock").expect("rock");
        effects.equalizer.apply_preset(&rock);
        assert_eq!(
            active_equalizer_preset_name(&effects.equalizer).as_deref(),
            Some("Rock")
        );
        effects.equalizer.bands_db[0] = 9.0;
        assert_eq!(active_equalizer_preset_name(&effects.equalizer), None);
        effects.equalizer.saved_presets.push(EqualizerPreset {
            name: "Bright".to_string(),
            preamp_db: effects.equalizer.preamp_db,
            bands_db: effects.equalizer.bands_db,
        });
        assert_eq!(
            active_equalizer_preset_name(&effects.equalizer).as_deref(),
            Some("Bright")
        );
    }
}
