use super::super::audio_effects::{
    AF_PROPERTY, AudioEffectsPlan, PITCH_CORRECTION_PROPERTY, pitch_correction_mpv_value,
    plan_audio_effects_attempt,
};
use super::super::observed::observed_video_rotation;
use super::super::render::DecodeMode;
use super::super::video_adjust::{
    VideoPlanAttempt, VideoPlanCallbacks, VideoPlanOutcome, decode_mode_for_video_plan,
    plan_video_attempt, reconcile_video_plan,
};
use super::{NativeSession, log_command_error};
use crate::state::player_ui_state::{AudioEffects, VideoAdjustments};

impl NativeSession {
    fn current_video_plan_attempt(&self) -> VideoPlanAttempt {
        plan_video_attempt(
            &self.video_adjustments,
            self.rotation_mechanism,
            observed_video_rotation(&self.properties),
            self.observed_video_size(),
        )
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "observed mpv video dimensions are checked finite, positive, and rounded to u32"
    )]
    pub(super) fn observed_video_size(&self) -> Option<(u32, u32)> {
        let width = self
            .properties
            .width
            .filter(|value| value.is_finite() && *value >= 2.0)?;
        let height = self
            .properties
            .height
            .filter(|value| value.is_finite() && *value >= 2.0)?;
        Some((width.round() as u32, height.round() as u32))
    }

    pub(super) fn apply_video_plan(&mut self) {
        let attempt = self.current_video_plan_attempt();
        self.apply_video_plan_attempt(attempt);
    }

    fn apply_video_plan_attempt(&mut self, attempt: VideoPlanAttempt) {
        let primary_target = decode_mode_for_video_plan(self.base_decode_mode, &attempt.primary);
        if self.applied_video_plan.as_ref() == Some(&attempt.primary)
            && self.active_decode_mode == primary_target
            && attempt.primary.high_quality_scaling == self.high_quality_scaler_active
        {
            return;
        }
        let previous_plan = self.applied_video_plan.clone();
        let outcome = {
            let mpv = &self.mpv;
            let mut callbacks = VideoPlanCallbacks::new(
                |mode: DecodeMode| match mpv.set_property_string("hwdec", mode.hwdec()) {
                    Ok(()) => {
                        tracing::info!(
                            hwdec = mode.hwdec(),
                            "native video decode mode changed for video adjustments"
                        );
                        true
                    }
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            hwdec = mode.hwdec(),
                            "native video hwdec update failed"
                        );
                        false
                    }
                },
                |filters: &str| match mpv.set_property_string("vf", filters) {
                    Ok(()) => true,
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            filters = %filters,
                            "native video filter chain rejected"
                        );
                        false
                    }
                },
            );
            reconcile_video_plan(
                self.base_decode_mode,
                self.active_decode_mode,
                previous_plan.as_ref(),
                &attempt,
                &mut callbacks,
            )
        };
        let (plan, used_fallback) = match outcome {
            VideoPlanOutcome::Applied {
                plan,
                decode_mode,
                used_fallback,
            } => {
                self.active_decode_mode = decode_mode;
                (plan, used_fallback)
            }
            VideoPlanOutcome::RolledBack {
                decode_mode,
                restored,
            } => {
                self.active_decode_mode = decode_mode;
                if !restored {
                    self.applied_video_plan = None;
                }
                tracing::warn!(
                    restored,
                    "native video adjustments could not be applied; restored previous video state"
                );
                return;
            }
        };
        if used_fallback {
            tracing::warn!(
                filters = ?plan.filter_chain,
                "native custom video filters rejected by mpv; applied fallback without custom filters"
            );
        }
        if !plan.high_quality_scaling && self.high_quality_scaler_active {
            self.restore_scaler_baseline();
        }
        for (property, value) in &plan.properties {
            if let Err(error) = self.mpv.set_property_string(property, value) {
                tracing::warn!(
                    property = %property,
                    value = %value,
                    %error,
                    "native video adjustment property rejected"
                );
            }
        }
        if plan.high_quality_scaling {
            self.high_quality_scaler_active = true;
        }
        let target_hwdec = decode_mode_for_video_plan(self.base_decode_mode, &plan).hwdec();
        tracing::info!(
            filters = ?plan.filter_chain,
            hwdec = target_hwdec,
            high_quality_scaling = plan.high_quality_scaling,
            fallback = used_fallback,
            "native video adjustments applied"
        );
        self.applied_video_plan = Some(plan);
    }

    fn restore_scaler_baseline(&mut self) {
        let baseline = [
            ("scale", self.scaler_baseline.scale.clone()),
            ("dscale", self.scaler_baseline.dscale.clone()),
            ("cscale", self.scaler_baseline.cscale.clone()),
        ];
        for (property, value) in baseline {
            let Some(value) = value else { continue };
            if let Err(error) = self.mpv.set_property_string(property, &value) {
                tracing::warn!(
                    property,
                    value = %value,
                    %error,
                    "native video scaler reset rejected"
                );
            }
        }
        self.high_quality_scaler_active = false;
    }

    pub(super) fn apply_audio_effects(&mut self, effects: &AudioEffects) {
        self.audio_effects = effects.sanitized();
        self.apply_audio_effects_plan();
    }

    pub(super) fn apply_audio_effects_plan(&mut self) {
        let attempt = plan_audio_effects_attempt(&self.audio_effects);
        if self.applied_audio_plan.as_ref() == Some(&attempt.primary) {
            return;
        }
        let mut fallback_index = None;
        let mut accepted = None;
        if self.try_apply_audio_plan(&attempt.primary) {
            accepted = Some(attempt.primary.clone());
        } else {
            for (index, fallback) in attempt.fallbacks.iter().enumerate() {
                if self.try_apply_audio_plan(fallback) {
                    fallback_index = Some(index);
                    accepted = Some(fallback.clone());
                    break;
                }
            }
        }
        let Some(plan) = accepted else {
            tracing::warn!(
                filters = ?attempt.primary.af,
                "native audio effects could not be applied; clearing audio filter chain"
            );
            log_command_error(
                "clear audio effects",
                self.mpv.set_property_string(AF_PROPERTY, ""),
            );
            log_command_error(
                "restore pitch correction after audio effects rejection",
                self.mpv.set_property_string(
                    PITCH_CORRECTION_PROPERTY,
                    pitch_correction_mpv_value(attempt.primary.pitch_correction),
                ),
            );
            self.applied_audio_plan = None;
            return;
        };
        if attempt.primary.custom_filters_rejected {
            tracing::warn!(
                "native custom audio filters were rejected before applying and were omitted"
            );
        }
        if let Some(index) = fallback_index {
            tracing::warn!(
                fallback_index = index,
                filters = ?plan.af,
                "native audio effects fallback applied after mpv rejected the filter chain"
            );
        }
        tracing::info!(
            filters = ?plan.af,
            pitch_correction = plan.pitch_correction,
            custom_filters_rejected = plan.custom_filters_rejected,
            fallback = fallback_index.is_some(),
            "native audio effects applied"
        );
        self.applied_audio_plan = Some(plan);
    }

    fn try_apply_audio_plan(&self, plan: &AudioEffectsPlan) -> bool {
        for (property, value) in plan.properties() {
            if let Err(error) = self.mpv.set_property_string(property, &value) {
                if property == AF_PROPERTY {
                    tracing::warn!(
                        %error,
                        filters = %value,
                        "native audio filter chain rejected"
                    );
                    return false;
                }
                tracing::warn!(
                    %error,
                    property,
                    value = %value,
                    "native audio property rejected"
                );
            }
        }
        true
    }

    pub(super) fn apply_video_adjustments(&mut self, adjustments: &VideoAdjustments) {
        self.video_adjustments = adjustments.sanitized();
        self.apply_video_plan();
    }
}
