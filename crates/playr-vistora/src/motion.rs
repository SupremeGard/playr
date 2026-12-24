use std::time::Duration;

pub(crate) const HUD_IN: Duration = Duration::from_millis(120);
pub(crate) const HUD_OUT: Duration = Duration::from_millis(100);
pub(crate) const NOTICE_IN: Duration = Duration::from_millis(120);
pub(crate) const NOTICE_OUT: Duration = Duration::from_millis(160);

fn sample_axis(control_1: f32, control_2: f32, t: f32) -> f32 {
    let inverse = 1.0 - t;
    3.0 * inverse * inverse * t * control_1 + 3.0 * inverse * t * t * control_2 + t * t * t
}

#[must_use]
pub(crate) fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    if x.is_nan() || x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let (mut low, mut high) = (0.0f32, 1.0f32);
    let mut t = x;
    for _ in 0..30 {
        let value = sample_axis(x1, x2, t);
        if (value - x).abs() < 1e-6 {
            break;
        }
        if value < x {
            low = t;
        } else {
            high = t;
        }
        t = low.midpoint(high);
    }
    sample_axis(y1, y2, t).clamp(0.0, 1.0)
}

#[must_use]
pub(crate) fn ease_out(x: f32) -> f32 {
    cubic_bezier(0.23, 1.0, 0.32, 1.0, x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_out_hits_exact_endpoints_and_clamps() {
        assert_eq!(ease_out(0.0), 0.0);
        assert_eq!(ease_out(1.0), 1.0);
        assert_eq!(ease_out(-0.5), 0.0);
        assert_eq!(ease_out(2.0), 1.0);
        assert_eq!(ease_out(f32::NAN), 0.0);
        assert_eq!(ease_out(f32::NEG_INFINITY), 0.0);
        assert_eq!(ease_out(f32::INFINITY), 1.0);
    }

    #[test]
    fn ease_out_is_non_decreasing_and_bounded() {
        let mut previous = 0.0f32;
        for step in 0..=100u8 {
            let value = ease_out(f32::from(step) / 100.0);
            assert!(
                (0.0..=1.0).contains(&value),
                "ease_out must stay in 0..=1, got {value} at {step}%"
            );
            assert!(
                value + 1e-5 >= previous,
                "ease_out must not decrease: {value} after {previous} at {step}%"
            );
            previous = value;
        }
    }

    #[test]
    fn ease_out_midpoint_is_between_one_and_zero() {
        let mid = ease_out(0.5);
        assert!(
            mid > 0.0 && mid < 1.0,
            "midpoint must lie strictly between endpoints, got {mid}"
        );
        assert!(mid > 0.5, "ease-out starts fast, got {mid} at midpoint");
    }

    #[test]
    fn cubic_bezier_clamps_overshooting_curve_output() {
        let value = cubic_bezier(0.5, 2.0, 0.5, 2.0, 0.5);
        assert!(
            (0.0..=1.0).contains(&value),
            "overshooting curve output must clamp, got {value}"
        );
    }
}
