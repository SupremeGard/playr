use std::time::{Duration, Instant};

const SEEK_RUN_GAP: Duration = Duration::from_secs(1);
const SEEK_RUN_REBASE_EPSILON: f64 = 0.5;

#[derive(Debug)]
struct SeekRunState {
    target: f64,
    at: Instant,
}

#[derive(Debug, Default)]
pub(crate) struct SeekRun {
    run: Option<SeekRunState>,
}

impl SeekRun {
    pub(crate) fn step(&mut self, position: f64, delta: f64, duration: f64, now: Instant) -> f64 {
        let from = self
            .run
            .as_ref()
            .filter(|run| now.saturating_duration_since(run.at) < SEEK_RUN_GAP)
            .map_or(position, |run| {
                let near_target = (position - run.target).abs() <= SEEK_RUN_REBASE_EPSILON;
                if near_target { position } else { run.target }
            });
        let origin = if from.is_finite() { from } else { 0.0 };
        let target = relative_seek_target(origin, delta, duration);
        self.run = Some(SeekRunState { target, at: now });
        target
    }

    pub(crate) const fn reset(&mut self) {
        self.run = None;
    }
}

fn relative_seek_target(from: f64, delta: f64, duration: f64) -> f64 {
    let step = if delta.is_finite() { delta } else { 0.0 };
    let raw = from + step;
    if duration.is_finite() && duration > 0.0 {
        raw.clamp(0.0, duration)
    } else {
        raw.max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn quick_seeks_accumulate_from_previous_target() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        assert_eq!(run.step(100.0, 10.0, 600.0, start), 110.0);
        assert_eq!(run.step(100.0, 10.0, 600.0, at(start, 300)), 120.0);
        assert_eq!(run.step(100.0, 10.0, 600.0, at(start, 900)), 130.0);
        assert_eq!(run.step(100.0, -15.0, 600.0, at(start, 1500)), 115.0);
    }

    #[test]
    fn seek_run_gap_resets_and_reset_starts_fresh() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        run.step(100.0, 10.0, 600.0, start);
        assert_eq!(run.step(112.0, 10.0, 600.0, at(start, 1000)), 122.0);
        run.reset();
        assert_eq!(run.step(50.0, -5.0, 600.0, at(start, 1100)), 45.0);
    }

    #[test]
    fn seek_run_counts_only_movement_at_boundaries() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        assert_eq!(run.step(595.0, 10.0, 600.0, start), 600.0);
        assert_eq!(run.step(595.0, 10.0, 600.0, at(start, 200)), 600.0);
        run.reset();
        assert_eq!(run.step(4.0, -10.0, 600.0, start), 0.0);
        assert_eq!(run.step(4.0, -10.0, 600.0, at(start, 200)), 0.0);
    }

    #[test]
    fn seek_run_handles_unknown_duration_without_upper_clamp() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        assert_eq!(run.step(5.0, 10.0, 0.0, start), 15.0);
        assert_eq!(run.step(5.0, 10.0, -1.0, at(start, 100)), 25.0);
        run.reset();
        assert_eq!(run.step(0.0, -10.0, f64::NAN, at(start, 200)), 0.0);
    }

    #[test]
    fn seek_run_rebases_on_small_drift_near_previous_target() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        assert_eq!(run.step(100.0, 10.0, 600.0, start), 110.0);
        assert_eq!(run.step(110.25, 10.0, 600.0, at(start, 300)), 120.25);
        run.reset();
        run.step(100.0, 10.0, 600.0, start);
        assert_eq!(run.step(100.0, 10.0, 600.0, at(start, 300)), 120.0);
    }
}
