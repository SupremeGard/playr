use crate::services::playback::remux_service::{RemuxInput, StreamMetadata, hardware::GpuBackend};

use super::ProgressivePlan;

pub(crate) const HIGH_FPS_OUTPUT_CAP: u32 = 24;
const HIGH_FPS_THRESHOLD: f64 = 30.0;
const SEEK_READY_POSITION_SECS: f64 = 0.05;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct VideoCrop {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct ProgressiveOptions {
    pub hdr: bool,
    pub seek_start_secs: Option<f64>,
    pub fps_cap: Option<u32>,
    pub source_16_9: bool,
    pub crop: Option<VideoCrop>,
}

#[must_use]
pub(crate) fn fps_cap_for_source(source_fps: Option<f64>) -> Option<u32> {
    source_fps
        .filter(|fps| fps.is_finite() && *fps > HIGH_FPS_THRESHOLD)
        .map(|_| HIGH_FPS_OUTPUT_CAP)
}

fn is_16_9(width: u32, height: u32) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let lhs = f64::from(width) * 9.0;
    let rhs = f64::from(height) * 16.0;
    ((lhs - rhs).abs() / rhs.max(1.0)) <= 0.01
}

#[must_use]
pub(crate) fn options_for_metadata(
    metadata: &StreamMetadata,
    seek_start_secs: Option<f64>,
) -> ProgressiveOptions {
    let source_16_9 = metadata
        .width
        .zip(metadata.height)
        .is_some_and(|(width, height)| is_16_9(width, height));
    ProgressiveOptions {
        hdr: metadata.is_hdr(),
        seek_start_secs,
        fps_cap: fps_cap_for_source(metadata.source_fps()),
        source_16_9,
        crop: None,
    }
}

#[must_use]
pub(crate) fn clamp_progressive_seek(target_secs: f64, duration_secs: f64) -> Option<f64> {
    if !target_secs.is_finite() || !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    Some(target_secs.clamp(0.0, duration_secs))
}

#[derive(Debug, Clone)]
pub(crate) struct ProgressiveTimeline {
    pub input: RemuxInput,
    pub plan: ProgressivePlan,
    pub options: ProgressiveOptions,
    pub backend: GpuBackend,
    pub base_secs: f64,
    pub duration_secs: f64,
    pub seek_generation: u64,
    pub awaiting_media: bool,
    pub metadata: StreamMetadata,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ProgressiveSeekPlan {
    Ignore,
    End {
        duration_secs: f64,
    },
    Restart {
        target_secs: f64,
        duration_secs: f64,
        options: ProgressiveOptions,
        input: RemuxInput,
        plan: ProgressivePlan,
        backend: GpuBackend,
        seek_generation: u64,
    },
}

impl ProgressiveTimeline {
    pub(crate) fn new(
        input: RemuxInput,
        plan: ProgressivePlan,
        options: ProgressiveOptions,
        backend: GpuBackend,
        metadata: StreamMetadata,
    ) -> Self {
        Self {
            input,
            plan,
            options,
            backend,
            base_secs: 0.0,
            duration_secs: metadata.known_duration_secs().unwrap_or(0.0),
            seek_generation: 0,
            awaiting_media: true,
            metadata,
        }
    }

    #[must_use]
    pub(crate) fn map_segment_position(&self, segment_secs: f64) -> f64 {
        let segment = if segment_secs.is_finite() {
            segment_secs.max(0.0)
        } else {
            0.0
        };
        let mapped = self.base_secs + segment;
        if self.duration_secs > 0.0 {
            mapped.clamp(0.0, self.duration_secs)
        } else {
            mapped
        }
    }

    pub(crate) fn observe_snapshot(&mut self, segment_position: f64, ready_state: Option<u8>) {
        if segment_position.is_finite() && segment_position > SEEK_READY_POSITION_SECS
            || ready_state.is_some_and(|ready| ready >= 2)
        {
            self.awaiting_media = false;
        }
    }

    pub(crate) fn restart_at(&mut self, target_secs: f64) -> Option<ProgressiveOptions> {
        let target = clamp_progressive_seek(target_secs, self.duration_secs)?;
        self.seek_generation = self.seek_generation.saturating_add(1);
        self.base_secs = target;
        self.awaiting_media = true;
        Some(ProgressiveOptions {
            seek_start_secs: Some(target),
            ..self.options
        })
    }

    #[must_use]
    pub(crate) fn plan_seek(&mut self, target_secs: f64) -> ProgressiveSeekPlan {
        let Some(target) = clamp_progressive_seek(target_secs, self.duration_secs) else {
            return ProgressiveSeekPlan::Ignore;
        };
        if target >= self.duration_secs {
            return ProgressiveSeekPlan::End {
                duration_secs: self.duration_secs,
            };
        }
        let Some(options) = self.restart_at(target) else {
            return ProgressiveSeekPlan::Ignore;
        };
        ProgressiveSeekPlan::Restart {
            target_secs: target,
            duration_secs: self.duration_secs,
            options,
            input: self.input.clone(),
            plan: self.plan,
            backend: self.backend,
            seek_generation: self.seek_generation,
        }
    }
}
