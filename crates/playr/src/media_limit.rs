use std::error::Error;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};

/// Maximum supported size of a single remote video file, in bytes.
pub const MAX_REMOTE_VIDEO_BYTES: u64 = 30 * 1024 * 1024 * 1024;

const BINARY_UNITS: [(&str, u64); 5] = [
    ("TiB", 1 << 40),
    ("GiB", 1 << 30),
    ("MiB", 1 << 20),
    ("KiB", 1 << 10),
    ("B", 1),
];

const DECIMAL_UNITS: [(&str, u64); 5] = [
    ("TB", 1_000_000_000_000),
    ("GB", 1_000_000_000),
    ("MB", 1_000_000),
    ("KB", 1_000),
    ("B", 1),
];

/// Whether `bytes` fits within `limit_bytes`, inclusive.
#[must_use]
pub const fn within_remote_limit(bytes: u64, limit_bytes: u64) -> bool {
    bytes <= limit_bytes
}

/// Atomic media byte allowance shared by concurrent readers through an `Arc`.
///
/// The budget is a plain limit plus atomic used counter: callers wrap it in
/// `Arc` to share one budget across connections, and reserve bytes before
/// reading payload so concurrent readers never allocate more than `limit`.
#[derive(Debug)]
pub struct MediaByteBudget {
    limit: u64,
    used: AtomicU64,
}

impl MediaByteBudget {
    /// Creates a budget that can grant up to `limit` bytes in total.
    #[must_use]
    pub const fn new(limit: u64) -> Self {
        Self {
            limit,
            used: AtomicU64::new(0),
        }
    }

    /// Returns the total byte limit.
    #[must_use]
    pub const fn limit(&self) -> u64 {
        self.limit
    }

    /// Returns the number of bytes reserved or charged so far.
    #[must_use]
    pub fn used(&self) -> u64 {
        self.used.load(Ordering::Acquire)
    }

    /// Returns how many bytes are still available, saturating at zero.
    #[must_use]
    pub fn remaining(&self) -> u64 {
        self.limit.saturating_sub(self.used.load(Ordering::Acquire))
    }

    /// Atomically reserves up to `max_bytes` from the remaining budget.
    ///
    /// Returns the granted byte count, clamped to the remaining budget; a
    /// zero-length request always returns `Ok(0)`.
    ///
    /// # Errors
    ///
    /// Returns [`ByteBudgetExceeded`] when `max_bytes` is nonzero and no
    /// budget remains.
    pub fn try_reserve(&self, max_bytes: u64) -> Result<u64, ByteBudgetExceeded> {
        if max_bytes == 0 {
            return Ok(0);
        }
        let mut used = self.used.load(Ordering::Acquire);
        loop {
            let remaining = self.limit.saturating_sub(used);
            if remaining == 0 {
                return Err(ByteBudgetExceeded {
                    limit: self.limit,
                    used,
                    requested: max_bytes,
                });
            }
            let grant = max_bytes.min(remaining);
            let next = used + grant;
            match self
                .used
                .compare_exchange_weak(used, next, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Ok(grant),
                Err(current) => used = current,
            }
        }
    }

    /// Returns unused reserved bytes so later reservations can grant them.
    ///
    /// The counter saturates at zero, so concurrent reservations cannot
    /// underflow.
    pub fn refund(&self, unused_bytes: u64) {
        if unused_bytes == 0 {
            return;
        }
        let _ = self
            .used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                Some(used.saturating_sub(unused_bytes))
            });
    }
}

/// Error returned when a [`MediaByteBudget`] has no capacity left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub struct ByteBudgetExceeded {
    /// Configured byte limit.
    pub limit: u64,
    /// Bytes already reserved or charged when the reservation was refused.
    pub used: u64,
    /// Bytes requested by the refused reservation.
    pub requested: u64,
}

impl fmt::Display for ByteBudgetExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "media byte budget exhausted: limit {}, used {}, requested {}",
            self.limit, self.used, self.requested
        )
    }
}

impl Error for ByteBudgetExceeded {}

#[must_use]
pub(crate) fn should_hide_oversized_movie(
    season: Option<u32>,
    episode: Option<u32>,
    is_pack: bool,
    advertised_bytes: Option<u64>,
) -> bool {
    let is_movie = season.is_none() && episode.is_none() && !is_pack;
    is_movie
        && advertised_bytes.is_some_and(|bytes| !within_remote_limit(bytes, MAX_REMOTE_VIDEO_BYTES))
}

#[must_use]
pub(crate) fn parse_size_text(text: &str) -> Option<u64> {
    let text = text.trim();
    let unit_start = text.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, unit) = text.split_at(unit_start);
    let scale = advertised_unit_scale(unit)?;
    let (mantissa, decimals) = parse_mantissa(number)?;
    let divisor = 10u128.checked_pow(decimals)?;
    let product = mantissa.checked_mul(u128::from(scale))?;
    u64::try_from(product.div_ceil(divisor)).ok()
}

fn advertised_unit_scale(unit: &str) -> Option<u64> {
    let unit = unit.trim();
    if unit.is_empty() {
        return None;
    }
    for &(label, scale) in DECIMAL_UNITS.iter().chain(BINARY_UNITS.iter().take(4)) {
        if unit.eq_ignore_ascii_case(label) {
            return Some(scale);
        }
    }
    None
}

fn parse_mantissa(raw: &str) -> Option<(u128, u32)> {
    let raw = raw.trim();
    if raw.is_empty()
        || !raw
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b','))
    {
        return None;
    }
    let dots = raw.matches('.').count();
    let commas = raw.matches(',').count();
    let (decimal_at, grouping) = match (dots, commas) {
        (1, 0) => (raw.find('.').map(|at| (at, '.')), ','),
        (0, 1) => single_comma_layout(raw),
        (0, _) => (None, ','),
        (_, _) if dots > 0 && commas > 0 => {
            let dot = raw.rfind('.')?;
            let comma = raw.rfind(',')?;
            if dot > comma {
                (Some((dot, '.')), ',')
            } else {
                (Some((comma, ',')), '.')
            }
        }
        _ => return None,
    };
    let (integer_text, fraction_text) = match decimal_at {
        Some((at, _)) => (&raw[..at], &raw[at + 1..]),
        None => (raw, ""),
    };
    if integer_text.is_empty() || (decimal_at.is_some() && fraction_text.is_empty()) {
        return None;
    }
    let integer_digits = strip_grouping(integer_text, grouping)?;
    if !fraction_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut digits = String::with_capacity(integer_digits.len() + fraction_text.len());
    digits.push_str(&integer_digits);
    digits.push_str(fraction_text);
    let mantissa = digits.parse::<u128>().ok()?;
    let decimals = u32::try_from(fraction_text.len()).ok()?;
    Some((mantissa, decimals))
}

fn single_comma_layout(raw: &str) -> (Option<(usize, char)>, char) {
    let Some(at) = raw.find(',') else {
        return (None, ',');
    };
    let before = &raw[..at];
    let after = &raw[at + 1..];
    if before != "0" && (1..=3).contains(&before.len()) && after.len() == 3 {
        (None, ',')
    } else {
        (Some((at, ',')), ',')
    }
}

fn strip_grouping(text: &str, separator: char) -> Option<String> {
    if !text.contains(separator) {
        return text
            .bytes()
            .all(|byte| byte.is_ascii_digit())
            .then(|| text.to_string());
    }
    let mut digits = String::with_capacity(text.len());
    for (index, part) in text.split(separator).enumerate() {
        let valid_len = if index == 0 {
            (1..=3).contains(&part.len())
        } else {
            part.len() == 3
        };
        if part.is_empty() || !valid_len || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        digits.push_str(part);
    }
    Some(digits)
}

/// Effective remote video size limit in bytes.
#[cfg(not(test))]
#[must_use]
pub const fn remote_video_limit() -> u64 {
    MAX_REMOTE_VIDEO_BYTES
}

/// Effective remote video size limit in bytes.
#[cfg(test)]
#[must_use]
pub fn remote_video_limit() -> u64 {
    if let Some(bytes) = TEST_REMOTE_VIDEO_LIMIT_BYTES.with(std::cell::Cell::get) {
        return bytes;
    }
    MAX_REMOTE_VIDEO_BYTES
}

#[cfg(test)]
std::thread_local! {
    static TEST_REMOTE_VIDEO_LIMIT_BYTES: std::cell::Cell<Option<u64>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
pub(crate) struct TestRemoteVideoLimit(Option<u64>);

#[cfg(test)]
impl TestRemoteVideoLimit {
    pub(crate) fn set(bytes: u64) -> Self {
        Self(TEST_REMOTE_VIDEO_LIMIT_BYTES.replace(Some(bytes)))
    }
}

#[cfg(test)]
impl Drop for TestRemoteVideoLimit {
    fn drop(&mut self) {
        TEST_REMOTE_VIDEO_LIMIT_BYTES.set(self.0);
    }
}

#[must_use]
pub(crate) fn format_size_both(bytes: u64) -> String {
    format!(
        "{} ({})",
        format_scaled(bytes, &BINARY_UNITS),
        format_scaled(bytes, &DECIMAL_UNITS)
    )
}

/// Format a byte limit for display in error messages.
#[must_use]
pub fn format_limit(limit_bytes: u64) -> String {
    format_size_both(limit_bytes)
}

fn format_scaled(bytes: u64, units: &[(&str, u64)]) -> String {
    for (index, &(unit, scale)) in units.iter().enumerate() {
        if scale == 1 {
            return format!("{bytes} {unit}");
        }
        if bytes >= scale {
            let mut whole = bytes / scale;
            let mut tenths = ((bytes % scale) * 10 + scale / 2) / scale;
            if tenths >= 10 {
                whole += 1;
                tenths -= 10;
            }
            if tenths == 0 {
                let larger = index
                    .checked_sub(1)
                    .and_then(|previous| units.get(previous));
                if let Some(&(larger_unit, larger_scale)) = larger
                    && larger_scale % scale == 0
                    && whole == larger_scale / scale
                {
                    return format!("1 {larger_unit}");
                }
                return format!("{whole} {unit}");
            }
            return format!("{whole}.{tenths} {unit}");
        }
    }
    format!("{bytes} B")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_constant_is_30_gib_and_boundary_is_inclusive() {
        assert_eq!(MAX_REMOTE_VIDEO_BYTES, 32_212_254_720);
        assert!(within_remote_limit(
            MAX_REMOTE_VIDEO_BYTES,
            MAX_REMOTE_VIDEO_BYTES
        ));
        assert!(!within_remote_limit(
            MAX_REMOTE_VIDEO_BYTES + 1,
            MAX_REMOTE_VIDEO_BYTES
        ));
        assert_eq!(remote_video_limit(), MAX_REMOTE_VIDEO_BYTES);
    }

    #[test]
    fn size_formatting_shows_binary_and_decimal_units() {
        assert_eq!(format_size_both(MAX_REMOTE_VIDEO_BYTES), "30 GiB (32.2 GB)");
        assert_eq!(format_limit(MAX_REMOTE_VIDEO_BYTES), "30 GiB (32.2 GB)");
        assert_eq!(format_size_both(78_275_778_970), "72.9 GiB (78.3 GB)");
        assert_eq!(format_size_both(8 * 1024), "8 KiB (8.2 KB)");
        assert_eq!(format_size_both(4096), "4 KiB (4.1 KB)");
        assert_eq!(format_size_both(0), "0 B (0 B)");
    }

    #[test]
    fn size_formatting_carries_rounded_units_to_the_next_unit() {
        assert_eq!(format_scaled((1 << 30) - 1, &BINARY_UNITS), "1 GiB");
        assert_eq!(format_scaled(1_000_000_000 - 1, &DECIMAL_UNITS), "1 GB");
        assert_eq!(format_scaled((1 << 40) - 1, &BINARY_UNITS), "1 TiB");
    }

    #[test]
    fn test_cap_override_is_scoped_to_the_guard() {
        assert_eq!(remote_video_limit(), MAX_REMOTE_VIDEO_BYTES);
        {
            let _guard = TestRemoteVideoLimit::set(4096);
            assert_eq!(remote_video_limit(), 4096);
            assert!(within_remote_limit(4096, remote_video_limit()));
            assert!(!within_remote_limit(4097, remote_video_limit()));
        }
        assert_eq!(remote_video_limit(), MAX_REMOTE_VIDEO_BYTES);
    }

    #[test]
    fn oversized_movie_filter_respects_cap_boundary_and_unknown_size() {
        assert!(!should_hide_oversized_movie(
            None,
            None,
            false,
            Some(MAX_REMOTE_VIDEO_BYTES)
        ));
        assert!(should_hide_oversized_movie(
            None,
            None,
            false,
            Some(MAX_REMOTE_VIDEO_BYTES + 1)
        ));
        assert!(!should_hide_oversized_movie(None, None, false, None));
    }

    #[test]
    fn oversized_movie_filter_keeps_episodes_seasons_and_packs() {
        let huge = Some(MAX_REMOTE_VIDEO_BYTES * 3);
        assert!(!should_hide_oversized_movie(None, Some(1), false, huge));
        assert!(!should_hide_oversized_movie(Some(1), None, false, huge));
        assert!(!should_hide_oversized_movie(Some(1), Some(2), false, huge));
        assert!(!should_hide_oversized_movie(None, None, true, huge));
    }

    #[test]
    fn advertised_size_text_parses_common_formats_with_decimal_units() {
        assert_eq!(parse_size_text("78.3 GB"), Some(78_300_000_000));
        assert_eq!(parse_size_text("1.4 GB"), Some(1_400_000_000));
        assert_eq!(parse_size_text("800 MB"), Some(800_000_000));
        assert_eq!(parse_size_text("1.5 TB"), Some(1_500_000_000_000));
        assert_eq!(parse_size_text("500 KB"), Some(500_000));
        assert_eq!(parse_size_text("0 B"), Some(0));
        assert_eq!(parse_size_text(" 1.4gb "), Some(1_400_000_000));
        assert_eq!(parse_size_text("1,4 GB"), Some(1_400_000_000));
        assert_eq!(parse_size_text("1,234 MB"), Some(1_234_000_000));
        assert_eq!(parse_size_text("30 GiB"), Some(MAX_REMOTE_VIDEO_BYTES));
        assert_eq!(
            parse_size_text("30.0000000001 GiB"),
            Some(MAX_REMOTE_VIDEO_BYTES + 1)
        );
        assert_eq!(parse_size_text("32.2 GB"), Some(32_200_000_000));
    }

    #[test]
    fn advertised_size_text_rejects_missing_or_malformed_values() {
        for input in [
            "", "   ", "GB", "abc", "12", "1.2 XB", "-1 GB", "1.2.3 GB", "1,2,3 GB", "1,,2 GB",
            "N/A",
        ] {
            assert_eq!(parse_size_text(input), None, "input {input:?}");
        }
    }

    #[test]
    fn budget_grants_inclusive_limit_and_refuses_exhaustion() {
        let budget = MediaByteBudget::new(10);
        assert_eq!(budget.limit(), 10);
        assert_eq!(budget.used(), 0);
        assert_eq!(budget.remaining(), 10);
        assert_eq!(budget.try_reserve(10), Ok(10));
        assert_eq!(budget.used(), 10);
        assert_eq!(budget.remaining(), 0);
        let error = budget
            .try_reserve(1)
            .expect_err("exhausted budget must refuse");
        assert_eq!(
            error,
            ByteBudgetExceeded {
                limit: 10,
                used: 10,
                requested: 1,
            }
        );
        assert_eq!(budget.used(), 10);
    }

    #[test]
    fn budget_try_reserve_clamps_to_remaining_and_reports_overflow_requests() {
        let cap_plus_one = MediaByteBudget::new(10);
        assert_eq!(cap_plus_one.try_reserve(11), Ok(10));
        assert_eq!(cap_plus_one.remaining(), 0);

        let budget = MediaByteBudget::new(10);
        assert_eq!(budget.try_reserve(4), Ok(4));
        assert_eq!(budget.try_reserve(9), Ok(6));
        assert_eq!(budget.used(), 10);
        assert_eq!(budget.remaining(), 0);

        let max_budget = MediaByteBudget::new(u64::MAX);
        assert_eq!(max_budget.try_reserve(u64::MAX), Ok(u64::MAX));
        assert_eq!(max_budget.remaining(), 0);
        assert_eq!(
            max_budget.try_reserve(u64::MAX),
            Err(ByteBudgetExceeded {
                limit: u64::MAX,
                used: u64::MAX,
                requested: u64::MAX,
            })
        );
    }

    #[test]
    fn budget_zero_requests_succeed_even_when_exhausted_or_zero_limit() {
        let zero_limit = MediaByteBudget::new(0);
        assert_eq!(zero_limit.try_reserve(0), Ok(0));
        let error = zero_limit
            .try_reserve(1)
            .expect_err("zero limit must refuse");
        assert_eq!(error.limit, 0);
        assert_eq!(error.used, 0);
        assert_eq!(error.requested, 1);

        let budget = MediaByteBudget::new(8);
        assert_eq!(budget.try_reserve(8), Ok(8));
        assert_eq!(budget.try_reserve(0), Ok(0));
        assert_eq!(budget.used(), 8);
    }

    #[test]
    fn budget_refund_returns_unused_bytes_and_saturates_at_zero() {
        let budget = MediaByteBudget::new(10);
        assert_eq!(budget.try_reserve(8), Ok(8));
        budget.refund(3);
        assert_eq!(budget.used(), 5);
        assert_eq!(budget.remaining(), 5);
        assert_eq!(budget.try_reserve(5), Ok(5));
        budget.refund(0);
        assert_eq!(budget.used(), 10);
        budget.refund(99);
        assert_eq!(budget.used(), 0);
        assert_eq!(budget.remaining(), 10);
    }

    #[test]
    fn budget_error_display_and_error_trait_report_state() {
        let error = ByteBudgetExceeded {
            limit: 8,
            used: 8,
            requested: 3,
        };
        assert_eq!(
            error.to_string(),
            "media byte budget exhausted: limit 8, used 8, requested 3"
        );
        let source: &dyn Error = &error;
        assert!(source.source().is_none());
    }

    #[test]
    fn budget_concurrent_reservations_never_exceed_limit() {
        use std::sync::{Arc, Barrier};

        const THREADS: usize = 8;
        let budget = Arc::new(MediaByteBudget::new(10_000));
        let barrier = Arc::new(Barrier::new(THREADS));
        let handles: Vec<_> = (0..THREADS)
            .map(|_| {
                let budget = Arc::clone(&budget);
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    let mut reserved = 0u64;
                    while let Ok(grant) = budget.try_reserve(7) {
                        assert!(grant > 0, "positive request must grant bytes");
                        reserved += grant;
                    }
                    reserved
                })
            })
            .collect();
        let reserved: u64 = handles
            .into_iter()
            .map(|handle| handle.join().expect("budget worker thread"))
            .sum();
        assert_eq!(reserved, 10_000);
        assert_eq!(budget.used(), 10_000);
        assert_eq!(budget.remaining(), 0);
    }
}
