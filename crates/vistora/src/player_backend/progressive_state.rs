use super::super::player_snapshot::PlayerSnapshot;
#[cfg(test)]
use super::super::services::remux_service::RemuxInput;
use super::super::services::remux_service::progressive::{
    ProgressiveSeekPlan, ProgressiveSession, ProgressiveTimeline,
};

#[derive(Debug, Default)]
pub(crate) struct ProgressiveState {
    stream: Option<ProgressiveSession>,
    timeline: Option<ProgressiveTimeline>,
}

impl ProgressiveState {
    pub(crate) const fn new() -> Self {
        Self {
            stream: None,
            timeline: None,
        }
    }

    pub(crate) fn install_stream(&mut self, session: ProgressiveSession) {
        self.stream = Some(session);
    }

    pub(crate) fn install_timeline(&mut self, timeline: ProgressiveTimeline) {
        self.timeline = Some(timeline);
    }

    pub(crate) fn cleanup(&mut self) {
        self.shutdown_stream();
        self.timeline = None;
    }

    pub(crate) fn shutdown_stream(&mut self) {
        if let Some(mut stream) = self.stream.take() {
            stream.shutdown();
        }
    }

    pub(crate) fn finish_at_end(&mut self) {
        self.shutdown_stream();
        if let Some(timeline) = self.timeline.as_mut() {
            timeline.seek_generation = timeline.seek_generation.saturating_add(1);
            timeline.awaiting_media = false;
        }
    }

    pub(crate) fn plan_seek(&mut self, target_secs: f64) -> Option<ProgressiveSeekPlan> {
        Some(self.timeline.as_mut()?.plan_seek(target_secs))
    }

    pub(crate) const fn at_end(&self) -> bool {
        self.timeline.is_some() && self.stream.is_none()
    }

    pub(crate) const fn has_timeline(&self) -> bool {
        self.timeline.is_some()
    }

    pub(crate) fn awaiting_media(&self) -> bool {
        self.timeline
            .as_ref()
            .is_some_and(|timeline| timeline.awaiting_media)
    }

    pub(crate) fn seek_is_current(&self, seek_generation: u64) -> bool {
        self.timeline
            .as_ref()
            .is_some_and(|timeline| timeline.seek_generation == seek_generation)
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    pub(crate) fn seek_generation(&self) -> Option<u64> {
        self.timeline
            .as_ref()
            .map(|timeline| timeline.seek_generation)
    }

    pub(crate) fn map_snapshot(&mut self, snapshot: &PlayerSnapshot) -> Option<PlayerSnapshot> {
        let Some(timeline) = self.timeline.as_mut() else {
            return Some(snapshot.clone());
        };
        if snapshot.source_token != timeline.seek_generation {
            return None;
        }
        let mut mapped = snapshot.clone();
        if let Some(segment_secs) = snapshot.position {
            mapped.position = Some(timeline.map_segment_position(segment_secs));
            timeline.observe_snapshot(segment_secs, snapshot.ready_state);
        }
        if timeline.duration_secs > 0.0 {
            mapped.duration = Some(timeline.duration_secs);
        }
        Some(mapped)
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    pub(crate) const fn test_stream_live(&self) -> bool {
        self.stream.is_some()
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    pub(crate) const fn test_timeline_present(&self) -> bool {
        self.timeline.is_some()
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    pub(crate) const fn test_set_seek_generation(&mut self, generation: u64) {
        if let Some(timeline) = self.timeline.as_mut() {
            timeline.seek_generation = generation;
        }
    }

    #[cfg(test)]
    pub(crate) fn test_input(&self) -> Option<RemuxInput> {
        self.timeline
            .as_ref()
            .map(|timeline| timeline.input.clone())
    }
}
