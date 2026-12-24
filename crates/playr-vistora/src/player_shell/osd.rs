use std::time::{Duration, Instant};

use crate::motion::{NOTICE_IN, NOTICE_OUT, ease_out};
use crate::state::player_ui_state::{
    clamp_volume, format_speed_label, format_subtitle_offset, format_subtitle_size_percent,
};

pub(crate) const OSD_SHOW_DURATION: Duration = Duration::from_millis(1200);
const SEEK_RUN_GAP: Duration = Duration::from_secs(1);
const SEEK_RUN_REBASE_EPSILON: f64 = 0.5;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlayerOsdView {
    pub(crate) text: String,
    pub(crate) alpha: f32,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PlayerOsdState {
    text: Option<String>,
    shown_at: Option<Instant>,
    deadline: Option<Instant>,
}

impl PlayerOsdState {
    pub(crate) fn show(&mut self, text: impl Into<String>, now: Instant) {
        if !self.is_active(now) {
            self.shown_at = Some(now);
        }
        self.text = Some(text.into());
        self.deadline = Some(now + OSD_SHOW_DURATION);
    }

    pub(crate) fn clear(&mut self) {
        self.text = None;
        self.shown_at = None;
        self.deadline = None;
    }

    pub(crate) fn is_active(&self, now: Instant) -> bool {
        self.text.is_some() && self.deadline.is_some_and(|deadline| now < deadline)
    }

    pub(crate) fn view(&self, now: Instant, reduce_motion: bool) -> Option<PlayerOsdView> {
        let text = self.text.as_ref()?;
        let deadline = self.deadline?;
        if now >= deadline {
            return None;
        }
        let alpha = if reduce_motion {
            1.0
        } else {
            let shown_at = self.shown_at?;
            let elapsed = now.saturating_duration_since(shown_at);
            let fade_out_at = deadline.checked_sub(NOTICE_OUT).unwrap_or(deadline);
            if elapsed < NOTICE_IN {
                ease_out(elapsed.as_secs_f32() / NOTICE_IN.as_secs_f32())
            } else if now > fade_out_at {
                let remaining = deadline.saturating_duration_since(now).as_secs_f32()
                    / NOTICE_OUT.as_secs_f32();
                1.0 - ease_out(1.0 - remaining.clamp(0.0, 1.0))
            } else {
                1.0
            }
        };
        Some(PlayerOsdView {
            text: text.clone(),
            alpha: alpha.clamp(0.0, 1.0),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SeekStep {
    pub(crate) target: f64,
    pub(crate) total: f64,
}

#[derive(Debug)]
struct SeekRunState {
    target: f64,
    total: f64,
    at: Instant,
}

#[derive(Debug, Default)]
pub(crate) struct SeekRun {
    run: Option<SeekRunState>,
}

impl SeekRun {
    pub(crate) fn step(
        &mut self,
        position: f64,
        delta: f64,
        duration: f64,
        now: Instant,
    ) -> SeekStep {
        let (from, total) = self
            .run
            .as_ref()
            .filter(|run| now.saturating_duration_since(run.at) < SEEK_RUN_GAP)
            .map_or((position, 0.0), |run| {
                let near_target = (position - run.target).abs() <= SEEK_RUN_REBASE_EPSILON;
                (if near_target { position } else { run.target }, run.total)
            });
        let origin = if from.is_finite() { from } else { 0.0 };
        let target = relative_seek_target(origin, delta, duration);
        let total = total + (target - origin);
        self.run = Some(SeekRunState {
            target,
            total,
            at: now,
        });
        SeekStep { target, total }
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

pub(crate) fn seek_total_label(total: f64) -> String {
    let seconds = if total.is_finite() {
        total.round()
    } else {
        0.0
    };
    let sign = if seconds > 0.0 {
        "+"
    } else if seconds < 0.0 {
        "\u{2212}"
    } else {
        ""
    };
    format!("{sign}{} s", seconds.abs())
}

pub(crate) fn volume_status_label(volume: f32, muted: bool) -> String {
    if muted {
        "Muted".to_string()
    } else {
        format!("Volume {:.0}%", clamp_volume(volume) * 100.0)
    }
}

pub(crate) fn speed_status_label(speed: f32) -> String {
    format!("Speed {}", format_speed_label(speed))
}

pub(crate) const fn subtitle_toggle_label(enabled: bool) -> &'static str {
    if enabled {
        "Subtitles on"
    } else {
        "Subtitles off"
    }
}

pub(crate) fn subtitle_delay_label(offset_secs: f64) -> String {
    format!("Subtitle delay {}", format_subtitle_offset(offset_secs))
}

pub(crate) fn subtitle_size_label(percent: u32) -> String {
    format!("Subtitle size {}", format_subtitle_size_percent(percent))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, millis: u64) -> Instant {
        start + Duration::from_millis(millis)
    }

    #[test]
    fn osd_fades_in_holds_and_fades_out() {
        let start = Instant::now();
        let mut osd = PlayerOsdState::default();
        assert_eq!(osd.view(start, false), None);
        assert!(!osd.is_active(start));

        osd.show("Volume 80%", start);
        let shown = osd.view(start, false).expect("visible at show");
        assert_eq!(shown.text, "Volume 80%");
        assert_eq!(shown.alpha, 0.0, "new OSD fades in from zero");

        let half_in = osd
            .view(start + NOTICE_IN / 2, false)
            .expect("visible mid fade in");
        assert!(
            half_in.alpha > 0.0 && half_in.alpha < 1.0,
            "fade in should be partial, got {}",
            half_in.alpha
        );
        assert_eq!(
            osd.view(start + NOTICE_IN, false)
                .expect("visible after fade in")
                .alpha,
            1.0
        );
        assert_eq!(
            osd.view(at(start, 600), false)
                .expect("visible while held")
                .alpha,
            1.0
        );
        let hold_end = start + OSD_SHOW_DURATION.saturating_sub(NOTICE_OUT);
        assert_eq!(
            osd.view(hold_end, false)
                .expect("visible at hold end")
                .alpha,
            1.0
        );
        let half_out = osd
            .view(hold_end + NOTICE_OUT / 2, false)
            .expect("visible mid fade out");
        assert!(
            half_out.alpha > 0.0 && half_out.alpha < 1.0,
            "fade out should be partial, got {}",
            half_out.alpha
        );
        assert!(osd.is_active(start + OSD_SHOW_DURATION.saturating_sub(Duration::from_millis(1))));
        assert_eq!(osd.view(start + OSD_SHOW_DURATION, false), None);
        assert!(!osd.is_active(start + OSD_SHOW_DURATION));
    }

    #[test]
    fn repeated_osd_show_changes_text_and_extends_hold_without_blinking() {
        let start = Instant::now();
        let mut osd = PlayerOsdState::default();
        osd.show("Volume 80%", start);
        let at_600 = at(start, 600);
        let before = osd.view(at_600, false).expect("visible before repeat");
        assert_eq!(before.alpha, 1.0);

        osd.show("Volume 90%", at_600);
        let after = osd.view(at_600, false).expect("visible after repeat");
        assert_eq!(after.text, "Volume 90%");
        assert_eq!(
            after.alpha, 1.0,
            "repeat while visible must not restart fade from zero"
        );
        let past_old_deadline = at(start, 1300);
        assert!(
            osd.view(past_old_deadline, false).is_some(),
            "repeat extends the hold deadline"
        );
        assert!(osd.is_active(at(start, 1799)));
        assert_eq!(osd.view(at(start, 1800), false), None);
    }

    #[test]
    fn cleared_osd_disappears_immediately() {
        let start = Instant::now();
        let mut osd = PlayerOsdState::default();
        osd.show("Loop cleared", start);
        osd.clear();
        assert_eq!(osd.view(start, false), None);
        assert!(!osd.is_active(start));
    }

    #[test]
    fn reduce_motion_shows_full_alpha_until_deadline_then_hides() {
        let start = Instant::now();
        let mut osd = PlayerOsdState::default();
        osd.show("Muted", start);
        assert_eq!(
            osd.view(start, true).expect("visible immediately").alpha,
            1.0
        );
        assert_eq!(
            osd.view(
                start + OSD_SHOW_DURATION.saturating_sub(Duration::from_millis(1)),
                true
            )
            .expect("visible until deadline")
            .alpha,
            1.0
        );
        assert_eq!(osd.view(start + OSD_SHOW_DURATION, true), None);
    }

    #[test]
    fn quick_seeks_accumulate_from_previous_target() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        assert_eq!(
            run.step(100.0, 10.0, 600.0, start),
            SeekStep {
                target: 110.0,
                total: 10.0
            }
        );
        assert_eq!(
            run.step(100.0, 10.0, 600.0, at(start, 300)),
            SeekStep {
                target: 120.0,
                total: 20.0
            }
        );
        assert_eq!(
            run.step(100.0, 10.0, 600.0, at(start, 900)),
            SeekStep {
                target: 130.0,
                total: 30.0
            }
        );
        assert_eq!(
            run.step(100.0, -15.0, 600.0, at(start, 1500)),
            SeekStep {
                target: 115.0,
                total: 15.0
            }
        );
    }

    #[test]
    fn seek_run_gap_resets_and_reset_starts_fresh() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        run.step(100.0, 10.0, 600.0, start);
        assert_eq!(
            run.step(112.0, 10.0, 600.0, at(start, 1000)),
            SeekStep {
                target: 122.0,
                total: 10.0
            }
        );
        run.reset();
        assert_eq!(
            run.step(50.0, -5.0, 600.0, at(start, 1100)),
            SeekStep {
                target: 45.0,
                total: -5.0
            }
        );
    }

    #[test]
    fn seek_run_counts_only_movement_at_boundaries() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        assert_eq!(
            run.step(595.0, 10.0, 600.0, start),
            SeekStep {
                target: 600.0,
                total: 5.0
            }
        );
        assert_eq!(
            run.step(595.0, 10.0, 600.0, at(start, 200)),
            SeekStep {
                target: 600.0,
                total: 5.0
            }
        );
        run.reset();
        assert_eq!(
            run.step(4.0, -10.0, 600.0, start),
            SeekStep {
                target: 0.0,
                total: -4.0
            }
        );
        assert_eq!(
            run.step(4.0, -10.0, 600.0, at(start, 200)),
            SeekStep {
                target: 0.0,
                total: -4.0
            }
        );
    }

    #[test]
    fn seek_run_handles_unknown_duration_without_upper_clamp() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        assert_eq!(
            run.step(5.0, 10.0, 0.0, start),
            SeekStep {
                target: 15.0,
                total: 10.0
            }
        );
        assert_eq!(
            run.step(5.0, 10.0, -1.0, at(start, 100)),
            SeekStep {
                target: 25.0,
                total: 20.0
            }
        );
        run.reset();
        assert_eq!(
            run.step(0.0, -10.0, f64::NAN, at(start, 200)),
            SeekStep {
                target: 0.0,
                total: 0.0
            }
        );
    }

    #[test]
    fn seek_run_rebases_on_small_drift_near_previous_target() {
        let start = Instant::now();
        let mut run = SeekRun::default();
        assert_eq!(
            run.step(100.0, 10.0, 600.0, start),
            SeekStep {
                target: 110.0,
                total: 10.0
            }
        );
        assert_eq!(
            run.step(110.25, 10.0, 600.0, at(start, 300)),
            SeekStep {
                target: 120.25,
                total: 20.0
            }
        );
        run.reset();
        run.step(100.0, 10.0, 600.0, start);
        assert_eq!(
            run.step(100.0, 10.0, 600.0, at(start, 300)),
            SeekStep {
                target: 120.0,
                total: 20.0
            }
        );
    }

    #[test]
    fn seek_total_label_is_signed_whole_seconds() {
        assert_eq!(seek_total_label(30.0), "+30 s");
        assert_eq!(seek_total_label(-15.0), "\u{2212}15 s");
        assert_eq!(seek_total_label(0.2), "0 s");
        assert_eq!(seek_total_label(-0.2), "0 s");
        assert_eq!(seek_total_label(4.6), "+5 s");
        assert_eq!(seek_total_label(0.0), "0 s");
    }

    #[test]
    fn status_labels_format_player_feedback() {
        assert_eq!(volume_status_label(0.8, false), "Volume 80%");
        assert_eq!(volume_status_label(0.8, true), "Muted");
        assert_eq!(volume_status_label(1.0, false), "Volume 100%");
        assert_eq!(speed_status_label(1.5), "Speed 1.5x");
        assert_eq!(speed_status_label(1.25), "Speed 1.25x");
        assert_eq!(subtitle_toggle_label(true), "Subtitles on");
        assert_eq!(subtitle_toggle_label(false), "Subtitles off");
        assert_eq!(subtitle_delay_label(0.5), "Subtitle delay +0.5s");
        assert_eq!(subtitle_delay_label(0.0), "Subtitle delay 0.0s");
        assert_eq!(subtitle_size_label(125), "Subtitle size 125%");
    }
}
