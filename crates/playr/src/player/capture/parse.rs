#[cfg(any(unix, windows, test))]
pub(crate) fn parse_time_pos_event(line: &str) -> Option<u64> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let object = value.as_object()?;
    if object.get("event")?.as_str()? != "property-change" {
        return None;
    }
    if object.get("name")?.as_str()? != "time-pos" {
        return None;
    }
    let data = object.get("data")?.as_f64()?;
    if !data.is_finite() || data < 0.0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "guarded above: data is finite and >= 0.0, so no sign loss; the fractional part is floored by design (whole-second time-pos), and an oversized finite value saturates to u64::MAX instead of wrapping"
    )]
    Some(data as u64)
}

#[cfg(any(unix, test))]
pub(crate) fn parse_rc_time(line: &str) -> Option<u64> {
    line.trim().parse::<u64>().ok()
}
