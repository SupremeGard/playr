use serde_json::{Value, json};

pub(crate) const TEXT_SCALE_MIN_PERCENT: u32 = 85;
pub(crate) const TEXT_SCALE_MAX_PERCENT: u32 = 150;
pub(crate) const TEXT_SCALE_DEFAULT_PERCENT: u32 = 100;
pub(crate) const TEXT_SCALE_CHOICES: [u32; 5] = [85, 100, 115, 130, 150];

#[must_use]
pub(crate) fn sanitize_text_scale_percent(percent: u32) -> u32 {
    percent.clamp(TEXT_SCALE_MIN_PERCENT, TEXT_SCALE_MAX_PERCENT)
}

#[must_use]
pub(crate) fn next_text_scale_percent(current: u32) -> u32 {
    if current < TEXT_SCALE_MIN_PERCENT {
        return TEXT_SCALE_MIN_PERCENT;
    }
    let clean = sanitize_text_scale_percent(current);
    TEXT_SCALE_CHOICES
        .iter()
        .copied()
        .find(|choice| *choice > clean)
        .unwrap_or(TEXT_SCALE_CHOICES[0])
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ReduceMotionSetting {
    #[default]
    System,
    Reduced,
    Full,
}

impl ReduceMotionSetting {
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Reduced => "reduced",
            Self::Full => "full",
        }
    }

    #[must_use]
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "system" | "follow" => Some(Self::System),
            "reduced" | "reduce" => Some(Self::Reduced),
            "full" => Some(Self::Full),
            _ => None,
        }
    }

    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::System => "Follow system",
            Self::Reduced => "Reduce motion",
            Self::Full => "Full motion",
        }
    }

    #[must_use]
    pub(crate) const fn next(self) -> Self {
        match self {
            Self::System => Self::Reduced,
            Self::Reduced => Self::Full,
            Self::Full => Self::System,
        }
    }

    #[must_use]
    pub(crate) const fn effective(
        self,
        system_reduce_motion: bool,
        env_reduce_motion: bool,
    ) -> bool {
        if env_reduce_motion {
            return true;
        }
        match self {
            Self::System => system_reduce_motion,
            Self::Reduced => true,
            Self::Full => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AccessibilitySettings {
    pub(crate) text_scale_percent: u32,
    pub(crate) high_contrast: bool,
    pub(crate) reduce_motion: ReduceMotionSetting,
}

impl Default for AccessibilitySettings {
    fn default() -> Self {
        Self {
            text_scale_percent: TEXT_SCALE_DEFAULT_PERCENT,
            high_contrast: false,
            reduce_motion: ReduceMotionSetting::System,
        }
    }
}

impl AccessibilitySettings {
    #[must_use]
    pub(crate) fn sanitized(&self) -> Self {
        Self {
            text_scale_percent: sanitize_text_scale_percent(self.text_scale_percent),
            high_contrast: self.high_contrast,
            reduce_motion: self.reduce_motion,
        }
    }

    pub(crate) fn cycle_text_scale(&mut self) {
        self.text_scale_percent = next_text_scale_percent(self.text_scale_percent);
    }

    pub(crate) const fn toggle_high_contrast(&mut self) {
        self.high_contrast = !self.high_contrast;
    }

    pub(crate) const fn cycle_reduce_motion(&mut self) {
        self.reduce_motion = self.reduce_motion.next();
    }

    #[must_use]
    pub(crate) fn to_json_value(&self) -> Value {
        let settings = self.sanitized();
        json!({
            "text_scale_percent": settings.text_scale_percent,
            "high_contrast": settings.high_contrast,
            "reduce_motion": settings.reduce_motion.as_str(),
        })
    }

    #[must_use]
    pub(crate) fn from_json_value(value: Option<&Value>) -> Self {
        let Some(object) = value.and_then(Value::as_object) else {
            return Self::default();
        };
        let text_scale_percent = object
            .get("text_scale_percent")
            .and_then(Value::as_u64)
            .map_or(TEXT_SCALE_DEFAULT_PERCENT, |percent| {
                u32::try_from(percent).map_or(TEXT_SCALE_MAX_PERCENT, sanitize_text_scale_percent)
            });
        let high_contrast = object
            .get("high_contrast")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let reduce_motion = object
            .get("reduce_motion")
            .and_then(Value::as_str)
            .and_then(ReduceMotionSetting::parse)
            .unwrap_or_default();
        Self {
            text_scale_percent,
            high_contrast,
            reduce_motion,
        }
        .sanitized()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_scale_clamps_to_85_150_and_cycles_through_choices() {
        assert_eq!(sanitize_text_scale_percent(0), 85);
        assert_eq!(sanitize_text_scale_percent(84), 85);
        assert_eq!(sanitize_text_scale_percent(85), 85);
        assert_eq!(sanitize_text_scale_percent(120), 120);
        assert_eq!(sanitize_text_scale_percent(150), 150);
        assert_eq!(sanitize_text_scale_percent(151), 150);
        assert_eq!(sanitize_text_scale_percent(u32::MAX), 150);

        let mut current = 100;
        let mut visited = vec![current];
        for _ in 0..TEXT_SCALE_CHOICES.len() {
            current = next_text_scale_percent(current);
            visited.push(current);
        }
        assert_eq!(visited, vec![100, 115, 130, 150, 85, 100]);
        assert_eq!(next_text_scale_percent(0), 85);
        assert_eq!(next_text_scale_percent(999), 85);
    }

    #[test]
    fn reduce_motion_mapping_follows_system_and_env() {
        for (setting, system, env, expected) in [
            (ReduceMotionSetting::System, false, false, false),
            (ReduceMotionSetting::System, true, false, true),
            (ReduceMotionSetting::System, false, true, true),
            (ReduceMotionSetting::System, true, true, true),
            (ReduceMotionSetting::Reduced, false, false, true),
            (ReduceMotionSetting::Reduced, true, false, true),
            (ReduceMotionSetting::Full, false, false, false),
            (ReduceMotionSetting::Full, true, false, false),
            (ReduceMotionSetting::Full, false, true, true),
        ] {
            assert_eq!(
                setting.effective(system, env),
                expected,
                "{setting:?} system={system} env={env}"
            );
        }
        assert_eq!(
            ReduceMotionSetting::System.next(),
            ReduceMotionSetting::Reduced
        );
        assert_eq!(
            ReduceMotionSetting::Reduced.next(),
            ReduceMotionSetting::Full
        );
        assert_eq!(
            ReduceMotionSetting::Full.next(),
            ReduceMotionSetting::System
        );
        assert_eq!(
            ReduceMotionSetting::parse(" SYSTEM "),
            Some(ReduceMotionSetting::System)
        );
        assert_eq!(
            ReduceMotionSetting::parse("reduce"),
            Some(ReduceMotionSetting::Reduced)
        );
        assert_eq!(
            ReduceMotionSetting::parse("full"),
            Some(ReduceMotionSetting::Full)
        );
        assert_eq!(ReduceMotionSetting::parse("nope"), None);
    }

    #[test]
    fn accessibility_json_roundtrips_and_sanitizes() {
        let defaults = AccessibilitySettings::default();
        assert_eq!(defaults.text_scale_percent, 100);
        assert!(!defaults.high_contrast);
        assert_eq!(defaults.reduce_motion, ReduceMotionSetting::System);
        assert_eq!(
            AccessibilitySettings::from_json_value(Some(&defaults.to_json_value())),
            defaults
        );
        assert_eq!(AccessibilitySettings::from_json_value(None), defaults);
        assert_eq!(
            AccessibilitySettings::from_json_value(Some(&json!({}))),
            defaults
        );

        let custom = AccessibilitySettings {
            text_scale_percent: 150,
            high_contrast: true,
            reduce_motion: ReduceMotionSetting::Reduced,
        };
        assert_eq!(
            AccessibilitySettings::from_json_value(Some(&custom.to_json_value())),
            custom
        );
        let clamped = AccessibilitySettings::from_json_value(Some(&json!({
            "text_scale_percent": 900,
            "high_contrast": "yes",
            "reduce_motion": "invalid",
        })));
        assert_eq!(clamped.text_scale_percent, 150);
        assert!(!clamped.high_contrast);
        assert_eq!(clamped.reduce_motion, ReduceMotionSetting::System);

        for overflow in [u64::from(u32::MAX) + 1, 1_u64 << 40, u64::MAX] {
            let clamped = AccessibilitySettings::from_json_value(Some(&json!({
                "text_scale_percent": overflow,
            })));
            assert_eq!(
                clamped.text_scale_percent, 150,
                "u64 overflow {overflow} clamps to the 150 maximum"
            );
        }
        let missing_number = AccessibilitySettings::from_json_value(Some(&json!({
            "text_scale_percent": "large",
        })));
        assert_eq!(missing_number.text_scale_percent, 100);
        let negative = AccessibilitySettings::from_json_value(Some(&json!({
            "text_scale_percent": -5,
        })));
        assert_eq!(negative.text_scale_percent, 100);
        let low = AccessibilitySettings::from_json_value(Some(&json!({
            "text_scale_percent": 0,
        })));
        assert_eq!(low.text_scale_percent, 85);

        let mut settings = AccessibilitySettings {
            text_scale_percent: 120,
            ..AccessibilitySettings::default()
        };
        settings.cycle_text_scale();
        assert_eq!(settings.text_scale_percent, 130);
        settings.toggle_high_contrast();
        assert!(settings.high_contrast);
        settings.cycle_reduce_motion();
        assert_eq!(settings.reduce_motion, ReduceMotionSetting::Reduced);
    }
}
