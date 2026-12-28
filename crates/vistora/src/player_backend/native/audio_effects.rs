use crate::services::playback::player_preferences::{
    AudioEffects, EQ_BAND_COUNT, Equalizer, StereoMode, normalize_filter_chain,
    sanitize_pitch_semitones, validate_audio_filter_chain,
};

pub(crate) const AF_PROPERTY: &str = "af";
pub(crate) const PITCH_CORRECTION_PROPERTY: &str = "audio-pitch-correction";

const EQ_BAND_FREQUENCIES_HZ: [f32; EQ_BAND_COUNT] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
const EQ_FILTER_Q: f32 = 1.414;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AudioEffectsPlan {
    pub(crate) af: Option<String>,
    pub(crate) pitch_correction: bool,
    pub(crate) custom_filters_rejected: bool,
}

impl AudioEffectsPlan {
    #[cfg(test)]
    #[must_use]
    pub(crate) fn property(&self, name: &str) -> Option<&str> {
        match name {
            AF_PROPERTY => Some(self.af.as_deref().unwrap_or("")),
            PITCH_CORRECTION_PROPERTY => Some(pitch_correction_mpv_value(self.pitch_correction)),
            _ => None,
        }
    }

    #[must_use]
    pub(crate) fn properties(&self) -> [(&'static str, String); 2] {
        [
            (AF_PROPERTY, self.af.clone().unwrap_or_default()),
            (
                PITCH_CORRECTION_PROPERTY,
                pitch_correction_mpv_value(self.pitch_correction).to_string(),
            ),
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AudioEffectsPlanAttempt {
    pub(crate) primary: AudioEffectsPlan,
    pub(crate) fallbacks: Vec<AudioEffectsPlan>,
}

struct AudioFilterChain {
    chain: Option<String>,
    custom_filters_rejected: bool,
}

#[must_use]
fn pitch_factor(semitones: f32) -> f64 {
    let semitones = sanitize_pitch_semitones(semitones);
    2.0_f64.powf(f64::from(semitones) / 12.0)
}

#[must_use]
pub(crate) const fn pitch_correction_mpv_value(correction: bool) -> &'static str {
    if correction { "yes" } else { "no" }
}

#[must_use]
fn effective_equalizer_preamp_db(equalizer: &Equalizer) -> f32 {
    let equalizer = equalizer.sanitized();
    let max_boost = equalizer.bands_db.iter().copied().fold(0.0_f32, f32::max);
    if equalizer.headroom {
        (equalizer.preamp_db - (equalizer.preamp_db + max_boost).max(0.0)).clamp(-24.0, 12.0)
    } else {
        equalizer.preamp_db
    }
}

#[must_use]
fn audio_effects_filter_chain(effects: &AudioEffects) -> AudioFilterChain {
    let effects = effects.sanitized();
    let mut filters: Vec<String> = Vec::new();

    if effects.equalizer.enabled {
        let preamp_db = effective_equalizer_preamp_db(&effects.equalizer);
        if preamp_db.abs() > 0.05 {
            filters.push(format!(
                "volume={}dB",
                format_audio_filter_number(f64::from(preamp_db))
            ));
        }
        for (index, gain_db) in effects.equalizer.bands_db.into_iter().enumerate() {
            if gain_db.abs() <= 0.05 {
                continue;
            }
            let frequency = format_audio_filter_number(f64::from(EQ_BAND_FREQUENCIES_HZ[index]));
            filters.push(format!(
                "equalizer=f={frequency}:t=q:w={}:g={}",
                format_audio_filter_number(f64::from(EQ_FILTER_Q)),
                format_audio_filter_number(f64::from(gain_db))
            ));
        }
    }
    if effects.compressor {
        filters.push("acompressor=threshold=0.125:ratio=4:attack=20:release=250".to_string());
    }
    if effects.normalizer {
        filters.push("dynaudnorm".to_string());
    }
    if effects.stereo_widen > 0.0 {
        let coefficient = 1.0 + effects.stereo_widen * 2.0;
        filters.push(format!(
            "extrastereo=m={}",
            format_audio_filter_number(f64::from(coefficient))
        ));
    }
    if effects.crossfeed > 0.0 {
        filters.push(format!(
            "crossfeed=strength={}:range=0.5:slope=0.5",
            format_audio_filter_number(f64::from(effects.crossfeed))
        ));
    }
    if effects.spatializer {
        filters.push("stereowiden".to_string());
    }
    if let Some(filter) = stereo_mode_filter(effects.stereo_mode) {
        filters.push(filter.to_string());
    }
    if effects.pitch_semitones.abs() > 0.05 {
        filters.push(format!(
            "rubberband=pitch-scale={}",
            format_audio_filter_number(pitch_factor(effects.pitch_semitones))
        ));
    }

    let mut custom_filters_rejected = false;
    if !effects.custom_filters.is_empty() {
        let normalized = normalize_filter_chain(&effects.custom_filters);
        match validate_audio_filter_chain(&normalized) {
            Ok(()) => filters.push(normalized),
            Err(_) => custom_filters_rejected = true,
        }
    }

    AudioFilterChain {
        chain: (!filters.is_empty()).then(|| filters.join(",")),
        custom_filters_rejected,
    }
}

#[must_use]
const fn stereo_mode_filter(mode: StereoMode) -> Option<&'static str> {
    match mode {
        StereoMode::Stereo => None,
        StereoMode::Mono => Some("stereotools=mode=lr>l+r"),
        StereoMode::Left => Some("stereotools=mode=lr>ll"),
        StereoMode::Right => Some("stereotools=mode=lr>rr"),
        StereoMode::Reverse => Some("stereotools=mode=lr>rl"),
        StereoMode::Karaoke => Some("stereotools=mode=lr>l-r"),
    }
}

fn format_audio_filter_number(value: f64) -> String {
    if !value.is_finite() {
        return "0".to_string();
    }
    let rounded = (value * 1_000_000.0).round() / 1_000_000.0;
    if rounded == 0.0 {
        return "0".to_string();
    }
    let mut text = format!("{rounded:.6}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

#[must_use]
pub(crate) fn plan_audio_effects(effects: &AudioEffects) -> AudioEffectsPlan {
    let effects = effects.sanitized();
    let chain = audio_effects_filter_chain(&effects);
    AudioEffectsPlan {
        af: chain.chain,
        pitch_correction: effects.pitch_correction,
        custom_filters_rejected: chain.custom_filters_rejected,
    }
}

#[must_use]
pub(crate) fn plan_audio_effects_attempt(effects: &AudioEffects) -> AudioEffectsPlanAttempt {
    let effects = effects.sanitized();
    let primary = plan_audio_effects(&effects);
    let mut fallbacks: Vec<AudioEffectsPlan> = Vec::new();

    let has_custom_filters = !effects.custom_filters.is_empty() && !primary.custom_filters_rejected;
    let has_pitch_shift = effects.pitch_semitones.abs() > 0.05;
    if has_custom_filters {
        let mut without_custom = effects.clone();
        without_custom.custom_filters.clear();
        let mut plan = plan_audio_effects(&without_custom);
        plan.custom_filters_rejected = true;
        fallbacks.push(plan);
    }
    if has_pitch_shift {
        let mut without_pitch = effects.clone();
        without_pitch.pitch_semitones = 0.0;
        fallbacks.push(plan_audio_effects(&without_pitch));
        if has_custom_filters {
            without_pitch.custom_filters.clear();
            let mut plan = plan_audio_effects(&without_pitch);
            plan.custom_filters_rejected = true;
            fallbacks.push(plan);
        }
    }

    AudioEffectsPlanAttempt { primary, fallbacks }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::playback::player_preferences::{
        Equalizer, EqualizerPreset, StereoMode, sanitize_pitch_semitones,
    };
    use crate::state::player_ui_state::{AudioEffectControl, adjust_audio_effect};

    #[test]
    fn neutral_effects_plan_clears_filters_and_keeps_pitch_correction_on() {
        let plan = plan_audio_effects(&AudioEffects::default());
        assert_eq!(plan.af, None);
        assert_eq!(plan.property(AF_PROPERTY), Some(""));
        assert!(plan.pitch_correction);
        assert_eq!(plan.property(PITCH_CORRECTION_PROPERTY), Some("yes"));
        assert!(!plan.custom_filters_rejected);
        assert_eq!(
            plan_audio_effects_attempt(&AudioEffects::default()).fallbacks,
            Vec::new()
        );
    }

    #[test]
    fn flat_and_neutral_effects_generate_no_filter_chain() {
        let flat = audio_effects_filter_chain(&AudioEffects::default());
        assert_eq!(flat.chain, None);
        assert!(!flat.custom_filters_rejected);

        let mut disabled_eq = AudioEffects {
            equalizer: Equalizer {
                enabled: false,
                preamp_db: 6.0,
                bands_db: [6.0; EQ_BAND_COUNT],
                ..Equalizer::default()
            },
            ..AudioEffects::default()
        };
        disabled_eq.equalizer.headroom = true;
        assert_eq!(audio_effects_filter_chain(&disabled_eq).chain, None);

        let flat_enabled = AudioEffects {
            equalizer: Equalizer {
                enabled: true,
                headroom: true,
                ..Equalizer::default()
            },
            ..AudioEffects::default()
        };
        assert_eq!(audio_effects_filter_chain(&flat_enabled).chain, None);
    }

    #[test]
    fn equalizer_filter_chain_maps_preamp_bands_and_headroom() {
        let mut effects = AudioEffects::default();
        effects.equalizer.enabled = true;
        effects.equalizer.preamp_db = -3.0;
        effects.equalizer.bands_db = [3.0, 0.0, -2.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 6.0];
        let chain = audio_effects_filter_chain(&effects).chain.expect("chain");
        assert_eq!(
            chain,
            "volume=-3dB,equalizer=f=31:t=q:w=1.414:g=3,equalizer=f=125:t=q:w=1.414:g=-2.5,equalizer=f=16000:t=q:w=1.414:g=6"
        );

        effects.equalizer.headroom = true;
        let chain = audio_effects_filter_chain(&effects)
            .chain
            .expect("headroom chain");
        assert_eq!(
            chain,
            "volume=-6dB,equalizer=f=31:t=q:w=1.414:g=3,equalizer=f=125:t=q:w=1.414:g=-2.5,equalizer=f=16000:t=q:w=1.414:g=6",
            "headroom attenuates by the largest net boost"
        );

        effects.equalizer.bands_db = [0.0; EQ_BAND_COUNT];
        effects.equalizer.preamp_db = 4.0;
        assert_eq!(
            audio_effects_filter_chain(&effects).chain,
            None,
            "headroom compensates positive preamp with flat bands"
        );
        effects.equalizer.preamp_db = -4.0;
        assert_eq!(
            audio_effects_filter_chain(&effects).chain.as_deref(),
            Some("volume=-4dB"),
            "cut preamp stays active"
        );
        effects.equalizer.preamp_db = 0.0;
        effects.equalizer.headroom = false;
        assert_eq!(audio_effects_filter_chain(&effects).chain, None);
    }

    #[test]
    fn each_effect_maps_to_one_filter_in_order() {
        let mut effects = AudioEffects {
            compressor: true,
            normalizer: true,
            stereo_widen: 0.5,
            crossfeed: 0.4,
            spatializer: true,
            stereo_mode: StereoMode::Karaoke,
            pitch_semitones: 12.0,
            ..AudioEffects::default()
        };
        let chain = audio_effects_filter_chain(&effects).chain.expect("chain");
        let filters: Vec<&str> = chain.split(',').collect();
        assert_eq!(
            filters,
            vec![
                "acompressor=threshold=0.125:ratio=4:attack=20:release=250",
                "dynaudnorm",
                "extrastereo=m=2",
                "crossfeed=strength=0.4:range=0.5:slope=0.5",
                "stereowiden",
                "stereotools=mode=lr>l-r",
                "rubberband=pitch-scale=2",
            ]
        );

        effects.crossfeed = 0.01;
        assert!(
            audio_effects_filter_chain(&effects)
                .chain
                .unwrap()
                .contains("crossfeed=strength=0.01:range=0.5:slope=0.5")
        );
        effects.crossfeed = 0.0;
        assert!(
            !audio_effects_filter_chain(&effects)
                .chain
                .unwrap()
                .contains("crossfeed")
        );

        effects.stereo_mode = StereoMode::Mono;
        assert!(
            audio_effects_filter_chain(&effects)
                .chain
                .unwrap()
                .contains("stereotools=mode=lr>l+r")
        );
        effects.stereo_mode = StereoMode::Left;
        assert!(
            audio_effects_filter_chain(&effects)
                .chain
                .unwrap()
                .contains("stereotools=mode=lr>ll")
        );
        effects.stereo_mode = StereoMode::Right;
        assert!(
            audio_effects_filter_chain(&effects)
                .chain
                .unwrap()
                .contains("stereotools=mode=lr>rr")
        );
        effects.stereo_mode = StereoMode::Reverse;
        assert!(
            audio_effects_filter_chain(&effects)
                .chain
                .unwrap()
                .contains("stereotools=mode=lr>rl")
        );
        effects.stereo_mode = StereoMode::Stereo;
        assert!(
            !audio_effects_filter_chain(&effects)
                .chain
                .unwrap()
                .contains("stereotools")
        );
    }

    #[test]
    fn custom_audio_filters_append_and_invalid_or_quoted_filters_are_rejected() {
        let mut effects = AudioEffects {
            custom_filters: "  volume=0.9, stereo tools  ".to_string(),
            ..AudioEffects::default()
        };
        let result = audio_effects_filter_chain(&effects);
        assert_eq!(result.chain, None);
        assert!(
            result.custom_filters_rejected,
            "invalid custom filter is flagged"
        );

        effects.custom_filters = "  volume=0.9 , equalizer=f=100:g=2 ".to_string();
        let result = audio_effects_filter_chain(&effects);
        assert_eq!(
            result.chain.as_deref(),
            Some("volume=0.9,equalizer=f=100:g=2")
        );
        assert!(!result.custom_filters_rejected);

        for invalid in [
            "volume=\"0.5\"",
            "volume='0.5'",
            "volume=0.5;quit",
            "sine=frequency=440",
            "volume=0.5|quit",
            "volume=0.5\\,",
        ] {
            let effects = AudioEffects {
                custom_filters: invalid.to_string(),
                ..AudioEffects::default()
            };
            let result = audio_effects_filter_chain(&effects);
            assert_eq!(result.chain, None, "{invalid:?}");
            assert!(result.custom_filters_rejected, "{invalid:?}");
        }
    }

    #[test]
    fn pitch_factor_and_pitch_correction_mapping() {
        assert!((pitch_factor(0.0) - 1.0).abs() < 1e-9);
        assert!((pitch_factor(12.0) - 2.0).abs() < 1e-9);
        assert!((pitch_factor(-12.0) - 0.5).abs() < 1e-9);
        assert!((pitch_factor(99.0) - 2.0).abs() < 1e-9);
        assert_eq!(sanitize_pitch_semitones(2.34), 2.3);
        assert_eq!(pitch_correction_mpv_value(true), "yes");
        assert_eq!(pitch_correction_mpv_value(false), "no");
    }

    #[test]
    fn plan_maps_effects_pitch_and_custom_filters_to_mpv_properties() {
        let mut effects = AudioEffects {
            compressor: true,
            normalizer: true,
            stereo_widen: 1.0,
            crossfeed: 1.0,
            spatializer: true,
            stereo_mode: StereoMode::Karaoke,
            pitch_semitones: -12.0,
            pitch_correction: false,
            custom_filters: "volume=0.8,acompressor=ratio=2".to_string(),
            ..AudioEffects::default()
        };
        effects.equalizer.enabled = true;
        effects.equalizer.preamp_db = -2.0;
        effects.equalizer.headroom = true;
        effects.equalizer.bands_db[0] = 3.0;
        let plan = plan_audio_effects(&effects);
        let af = plan.af.clone().expect("af chain");
        assert!(af.starts_with("volume=-3dB,equalizer=f=31:t=q:w=1.414:g=3"));
        assert!(af.contains("acompressor=threshold=0.125:ratio=4:attack=20:release=250"));
        assert!(af.contains("dynaudnorm"));
        assert!(af.contains("extrastereo=m=3"));
        assert!(af.contains("crossfeed=strength=1:range=0.5:slope=0.5"));
        assert!(af.contains("stereowiden"));
        assert!(af.contains("stereotools=mode=lr>l-r"));
        assert!(af.contains("rubberband=pitch-scale=0.5"));
        assert!(af.ends_with("volume=0.8,acompressor=ratio=2"));
        assert_eq!(plan.property(AF_PROPERTY), Some(af.as_str()));
        assert_eq!(plan.property(PITCH_CORRECTION_PROPERTY), Some("no"));
        assert!(!plan.custom_filters_rejected);
        assert_eq!(
            plan.properties(),
            [
                (AF_PROPERTY, af),
                (PITCH_CORRECTION_PROPERTY, "no".to_string())
            ]
        );
    }

    #[test]
    fn invalid_custom_filters_are_rejected_in_primary_plan() {
        let plan = plan_audio_effects(&AudioEffects {
            custom_filters: "volume=\"0.5\"".to_string(),
            compressor: true,
            ..AudioEffects::default()
        });
        assert_eq!(
            plan.af.as_deref(),
            Some("acompressor=threshold=0.125:ratio=4:attack=20:release=250")
        );
        assert!(plan.custom_filters_rejected);
        assert_eq!(
            plan_audio_effects_attempt(&AudioEffects {
                custom_filters: "volume=\"0.5\"".to_string(),
                compressor: true,
                ..AudioEffects::default()
            })
            .fallbacks,
            Vec::new()
        );
    }

    #[test]
    fn plan_attempt_builds_fallbacks_without_custom_filters_and_pitch_shift() {
        let effects = AudioEffects {
            compressor: true,
            pitch_semitones: 7.0,
            custom_filters: "volume=0.8".to_string(),
            ..AudioEffects::default()
        };
        let attempt = plan_audio_effects_attempt(&effects);
        assert!(
            attempt
                .primary
                .af
                .as_deref()
                .is_some_and(|af| af.contains("rubberband") && af.ends_with("volume=0.8"))
        );
        assert_eq!(attempt.fallbacks.len(), 3);
        assert!(attempt.fallbacks[0].custom_filters_rejected);
        assert!(
            attempt.fallbacks[0]
                .af
                .as_deref()
                .is_some_and(|af| af.contains("rubberband") && !af.contains("volume=0.8"))
        );
        assert!(
            attempt.fallbacks[1]
                .af
                .as_deref()
                .is_some_and(|af| !af.contains("rubberband") && af.ends_with("volume=0.8"))
        );
        assert_eq!(
            attempt.fallbacks[2].af.as_deref(),
            Some("acompressor=threshold=0.125:ratio=4:attack=20:release=250")
        );
        assert!(attempt.fallbacks[2].pitch_correction);
    }

    #[test]
    fn plan_attempt_falls_back_when_only_pitch_shift_needs_removal() {
        let effects = AudioEffects {
            pitch_semitones: 5.0,
            ..AudioEffects::default()
        };
        let attempt = plan_audio_effects_attempt(&effects);
        assert_eq!(attempt.fallbacks.len(), 1);
        assert_eq!(attempt.fallbacks[0].af, None);
        assert!(attempt.fallbacks[0].pitch_correction);
    }

    #[test]
    fn presets_and_adjustments_feed_filters_consistently() {
        let mut effects = AudioEffects::default();
        effects.equalizer.apply_preset(&EqualizerPreset {
            name: "Custom".to_string(),
            preamp_db: 1.0,
            bands_db: [2.0; 10],
        });
        let plan = plan_audio_effects(&effects);
        let af = plan.af.expect("af");
        assert!(af.starts_with("volume=1dB,equalizer=f=31"));
        assert!(af.contains("equalizer=f=16000:t=q:w=1.414:g=2"));
        assert_eq!(effects.equalizer.saved_presets, Vec::new());
        let mut equalizer = Equalizer::default();
        adjust_audio_effect(
            &mut AudioEffects {
                equalizer: equalizer.clone(),
                ..AudioEffects::default()
            },
            AudioEffectControl::Band(0),
            1.0,
        );
        equalizer.enabled = true;
        equalizer.bands_db[0] = 1.0;
        let plan = plan_audio_effects(&AudioEffects {
            equalizer,
            ..AudioEffects::default()
        });
        assert_eq!(plan.af.as_deref(), Some("equalizer=f=31:t=q:w=1.414:g=1"));
    }
}
