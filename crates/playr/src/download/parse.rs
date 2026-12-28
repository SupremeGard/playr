#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParsedProgress {
    pub(crate) progress_bytes: u64,
    pub(crate) total_bytes: u64,
    pub(crate) download_bps: u64,
    pub(crate) eta_secs: Option<u64>,
}

const MAX_PENDING_LINE_BYTES: usize = 8192;

pub(crate) struct LineSplitter {
    pending: Vec<u8>,
}

impl LineSplitter {
    pub(crate) const fn new() -> Self {
        Self {
            pending: Vec::new(),
        }
    }

    pub(crate) fn feed(&mut self, bytes: &[u8], mut on_line: impl FnMut(&str)) {
        for &byte in bytes {
            if byte == b'\r' || byte == b'\n' {
                self.flush(&mut on_line);
            } else {
                if self.pending.len() >= MAX_PENDING_LINE_BYTES {
                    self.flush(&mut on_line);
                }
                self.pending.push(byte);
            }
        }
    }

    pub(crate) fn finish(mut self, mut on_line: impl FnMut(&str)) {
        self.flush(&mut on_line);
    }

    fn flush(&mut self, on_line: &mut impl FnMut(&str)) {
        if self.pending.is_empty() {
            return;
        }
        let line = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        on_line(&line);
    }
}

pub(crate) fn parse_progress_line(line: &str) -> Option<ParsedProgress> {
    let line = line.trim();
    let rest = line.strip_prefix("[download]")?.trim_start();
    let percent_token = rest.split_whitespace().next()?;
    let percent_text = percent_token.strip_suffix('%')?;
    let (percent_num, percent_den) = parse_decimal(percent_text)?;
    let after_of = rest.split_once(" of ")?.1;
    let (total_bytes, after_size) = parse_size_prefix(after_of)?;
    let download_bps = parse_speed(after_size);
    let eta_secs = parse_eta(after_size);
    let progress_bytes = percent_to_bytes(percent_num, percent_den, total_bytes);
    Some(ParsedProgress {
        progress_bytes,
        total_bytes,
        download_bps,
        eta_secs,
    })
}

fn parse_size_prefix(text: &str) -> Option<(u64, &str)> {
    let trimmed = text.trim_start();
    let trimmed = trimmed.strip_prefix('~').map_or(trimmed, str::trim_start);
    let token_len = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let token = &trimmed[..token_len];
    let bytes = parse_size_token(token)?;
    let rest = trimmed[token_len..].trim_start();
    Some((bytes, rest))
}

fn parse_speed(rest: &str) -> u64 {
    let Some(after_at) = rest.strip_prefix("at") else {
        return 0;
    };
    if !after_at.starts_with(char::is_whitespace) {
        return 0;
    }
    let after_at = after_at.trim_start();
    let speed_part = after_at
        .split_once(" ETA ")
        .map_or(after_at, |(speed, _)| speed)
        .trim();
    let speed_part = speed_part
        .split_once(" in ")
        .map_or(speed_part, |(speed, _)| speed)
        .trim();
    if speed_part.is_empty() || is_unknown(speed_part) {
        return 0;
    }
    let token = speed_part.split_whitespace().next().unwrap_or("");
    if token.is_empty() || is_unknown(token) {
        return 0;
    }
    let token = token.strip_suffix("/s").unwrap_or(token);
    parse_size_token(token).unwrap_or(0)
}

fn parse_eta(rest: &str) -> Option<u64> {
    let (_, eta_part) = rest.split_once(" ETA ")?;
    let token = eta_part.split_whitespace().next()?;
    if is_unknown(token) {
        return None;
    }
    let segments: Vec<&str> = token.split(':').collect();
    if !(2..=3).contains(&segments.len()) {
        return None;
    }
    let mut seconds = 0u64;
    for segment in segments {
        if segment.is_empty() || !segment.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let value: u64 = segment.parse().ok()?;
        seconds = seconds.saturating_mul(60).saturating_add(value);
    }
    Some(seconds)
}

fn percent_to_bytes(numerator: u128, denominator: u128, total_bytes: u64) -> u64 {
    if total_bytes == 0 {
        return 0;
    }
    let scaled_total = u128::from(total_bytes);
    let product = scaled_total.saturating_mul(numerator);
    let divisor = denominator.saturating_mul(100);
    let rounded = product.saturating_add(divisor / 2) / divisor;
    u64::try_from(rounded).unwrap_or(u64::MAX).min(total_bytes)
}

fn parse_size_token(token: &str) -> Option<u64> {
    let token = token.trim();
    if token.is_empty() {
        return None;
    }
    let unit_start = token.find(|ch: char| ch.is_ascii_alphabetic())?;
    let (number, unit) = token.split_at(unit_start);
    let multiplier = match unit.to_ascii_lowercase().as_str() {
        "b" => 1u128,
        "k" | "kb" | "kib" => 1024u128,
        "m" | "mb" | "mib" => 1024u128 * 1024,
        "g" | "gb" | "gib" => 1024u128 * 1024 * 1024,
        "t" | "tb" | "tib" => 1024u128 * 1024 * 1024 * 1024,
        _ => return None,
    };
    let (numerator, denominator) = parse_decimal(number)?;
    let scaled = numerator.checked_mul(multiplier)?;
    let rounded = scaled.checked_add(denominator / 2)? / denominator;
    Some(u64::try_from(rounded).unwrap_or(u64::MAX))
}

fn parse_decimal(text: &str) -> Option<(u128, u128)> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (int_part, frac_part) = text.split_once('.').unwrap_or((text, ""));
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.bytes().all(|byte| byte.is_ascii_digit())
        || !frac_part.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let digits = format!("{int_part}{frac_part}");
    if digits.is_empty() {
        return None;
    }
    let numerator: u128 = digits.parse().ok()?;
    let frac_digits = u32::try_from(frac_part.len()).ok()?;
    let denominator = 10u128.checked_pow(frac_digits)?;
    Some((numerator, denominator))
}

fn is_unknown(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.starts_with("unknown")
        || lower == "na"
        || lower == "n/a"
        || lower == "none"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_percent_size_speed_and_eta() {
        let parsed = parse_progress_line("[download]  50.0% of 10.00MiB at 1.50MiB/s ETA 00:04")
            .expect("progress line");
        assert_eq!(parsed.total_bytes, 10 * 1024 * 1024);
        assert_eq!(parsed.progress_bytes, 5 * 1024 * 1024);
        assert_eq!(parsed.download_bps, 1_536 * 1024);
        assert_eq!(parsed.eta_secs, Some(4));
    }

    #[test]
    fn parses_tilde_sizes_unknown_speed_and_na_fields() {
        let parsed =
            parse_progress_line("[download]  25.0% of ~ 1.50GiB at Unknown B/s ETA Unknown")
                .expect("progress line");
        assert_eq!(parsed.total_bytes, 3 * 512 * 1024 * 1024);
        assert_eq!(parsed.progress_bytes, parsed.total_bytes / 4);
        assert_eq!(parsed.download_bps, 0);
        assert_eq!(parsed.eta_secs, None);

        let parsed = parse_progress_line("[download] 100% of 512.00KiB at NA ETA NA")
            .expect("progress line");
        assert_eq!(parsed.total_bytes, 512 * 1024);
        assert_eq!(parsed.progress_bytes, 512 * 1024);
        assert_eq!(parsed.download_bps, 0);
        assert_eq!(parsed.eta_secs, None);
    }

    #[test]
    fn parses_carriage_return_completion_and_fragment_suffixes() {
        let parsed = parse_progress_line(
            "[download]  12.5% of 8.00MiB at 250.50KiB/s ETA 00:10 (frag 1/10)\r",
        )
        .expect("progress line");
        assert_eq!(parsed.total_bytes, 8 * 1024 * 1024);
        assert_eq!(parsed.progress_bytes, 1024 * 1024);
        assert_eq!(parsed.eta_secs, Some(10));
        assert!(
            parsed.download_bps > 250 * 1024 && parsed.download_bps < 251 * 1024,
            "speed {}",
            parsed.download_bps
        );

        let parsed =
            parse_progress_line("[download] 100% of 10.00MiB in 00:05").expect("completion line");
        assert_eq!(parsed.progress_bytes, 10 * 1024 * 1024);
        assert_eq!(parsed.download_bps, 0);
        assert_eq!(parsed.eta_secs, None);
    }

    #[test]
    fn parses_eta_hours_and_rejects_malformed_lines() {
        let parsed = parse_progress_line("[download]  10.0% of 1.00GiB at 1.00GiB/s ETA 01:02:03")
            .expect("hour eta line");
        assert_eq!(parsed.eta_secs, Some(3_723));

        let parsed = parse_progress_line("[download]  50% of 1MiB at 1MiB/s ETA 12")
            .expect("unparseable eta keeps progress");
        assert_eq!(parsed.eta_secs, None);
        assert_eq!(parsed.total_bytes, 1024 * 1024);

        for line in [
            "",
            "[download] Destination: movie.mp4",
            "[download] 12.3%",
            "[download] abc% of 1MiB at 1MiB/s ETA 00:01",
            "[download] 12.3% of 1XB at 1MiB/s ETA 00:01",
            "noise",
        ] {
            assert!(
                parse_progress_line(line).is_none(),
                "line should not parse: {line:?}"
            );
        }
    }

    #[test]
    fn line_splitter_handles_cr_lf_and_unterminated_tail() {
        let mut splitter = LineSplitter::new();
        let mut lines = Vec::new();
        splitter.feed(b"one\rtwo\nthree\r\nfour", |line| {
            lines.push(line.to_string());
        });
        splitter.finish(|line| lines.push(line.to_string()));
        assert_eq!(lines, ["one", "two", "three", "four"]);
    }
}
